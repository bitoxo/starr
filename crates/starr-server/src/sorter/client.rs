//! The sorter's side of the interface for services (`/api/v1/acquisition`),
//! version 2. Read leniently, as its rules ask for: unknown fields and
//! statuses are no error.

use std::time::Duration;

use secrecy::SecretString;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use starr_adapter_kit::ServiceClient;
use starr_core::adapters::{AdapterError, RateLimit};
use starr_core::sorting::{
    Delivered, Findings, Holds, Names, OtherEditions, SortedAlbum, SorterDecision, kept_old,
};
use url::Url;
use uuid::Uuid;

use super::Stop;
use super::text::{MAX_TEXT, start};

const VERSION: u64 = 2;
/// Half of what Starr allows one key.
const CALLS: RateLimit = RateLimit {
    requests: 60,
    per: Duration::from_secs(60),
};
/// After a 429 that does not say how long.
const SLOW: Duration = Duration::from_secs(60);
/// An album with hundreds of editions: Starr asks `MusicBrainz` a dozen times
/// then, and on a busy day each answer takes more than ten seconds.
const LONG: Duration = Duration::from_mins(3);
const MAX_DETAILS: usize = 32 * 1024 * 1024;
/// Largest cover, in bytes.
const MAX_COVER: usize = 10 * 1024 * 1024;
const WANTED: &str = "api/v1/acquisition/wanted";
const CORRECTIONS: &str = "api/v1/acquisition/corrections";

/// Why a call brought nothing.
#[derive(Debug)]
pub enum Trip {
    /// Trying again is no use.
    Stop(Stop),
    /// Starr asks to wait.
    Slow(Duration),
    /// No answer, or none of Starr's.
    Away(String),
    /// Starr understood and says no.
    Refused(String),
    NotFound,
}

impl From<AdapterError> for Trip {
    fn from(err: AdapterError) -> Self {
        match err {
            AdapterError::CredentialsInvalid => Self::Stop(Stop::Key),
            AdapterError::Throttled { retry_after } => Self::Slow(retry_after.unwrap_or(SLOW)),
            AdapterError::NotFound(_) => Self::NotFound,
            AdapterError::Rejected(why) => Self::Refused(why),
            err => Self::Away(err.to_string()),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Welcome {
    pub name: String,
    pub role: String,
    #[serde(default)]
    pub paused: bool,
}

#[derive(Debug, Deserialize)]
pub struct Page {
    pub orders: Vec<Listed>,
    pub next: String,
    pub more: bool,
    /// What an admin took back. An earlier Starr knows no such thing.
    #[serde(default)]
    pub corrections: Vec<Correction>,
    /// Albums that may be another edition. Nor does it know these.
    #[serde(default, rename = "otherEditions")]
    pub other_editions: Vec<EditionTask>,
}

/// What an album in the music folder could be, or shall be, instead.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditionTask {
    pub id: Uuid,
    pub order: i64,
    pub release_group: Uuid,
    /// The state of the folder it is for.
    pub run: Uuid,
    /// Without it, Starr only wants to know what it could be.
    pub choose: Option<ChosenEdition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChosenEdition {
    pub edition: Uuid,
    /// `starr-sort`'s word for all that happens then.
    pub plan: String,
}

/// Something to do in the music folder for an admin.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Correction {
    pub id: Uuid,
    pub order: i64,
    pub release_group: Uuid,
    pub kind: CorrectionKind,
    /// The state of the folder it is for.
    pub run: Uuid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CorrectionKind {
    Wrong,
    PutBack,
    /// Of a later Starr: nothing is moved for it.
    #[serde(other)]
    Other,
}

/// Files an admin, or the sorter, did not want for the album before.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RefusedFiles {
    pub reason: String,
    pub audio: Vec<String>,
}

/// Files that went back once and are taken as they are.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Take {
    pub edition: Uuid,
    pub audio: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct MayReplace {
    pub run: Uuid,
    pub worse: bool,
}

/// Which folders the sorter may touch.
#[derive(Debug, Deserialize)]
pub struct Folders {
    /// The orders whose files the sorter may take, whoever brought them.
    pub ids: Vec<i64>,
    /// Those whose files are left over. An earlier Starr does not say.
    #[serde(default)]
    pub abandoned: Vec<i64>,
}

/// What was reported last on an order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Delivered,
    Sorting,
    Unclear,
    Rejected,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub id: i64,
    pub release_group: Option<Uuid>,
    pub title: String,
    pub primary_type: Option<String>,
    #[serde(default)]
    pub secondary_types: Vec<String>,
    pub release_date: Option<String>,
    pub release_date_precision: Option<String>,
    pub status: Option<Status>,
    /// What came before it was not right.
    pub again: Option<Again>,
    /// The number of the delivery. A Starr that does not say it would take
    /// reports on another one.
    pub delivery: i64,
    pub decision: Option<Decision>,
    /// In which quality the admin wants music.
    #[serde(default)]
    pub quality: Quality,
    /// The edition the admin chose for an earlier delivery.
    pub earlier_edition: Option<Uuid>,
    /// Lengths that files of other services had which went back for it.
    #[serde(default)]
    pub earlier_lengths: Vec<EarlierLength>,
    /// These are the files that went back as this delivery: nothing better
    /// came, and the admin is to be asked about them.
    pub revived: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Lossless,
    Compact,
    #[default]
    #[serde(other)]
    Best,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EarlierLength {
    pub recording: Uuid,
    pub length_ms: u32,
}

/// The admin's last answer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Decision {
    pub id: String,
    /// The state of the files it is for.
    pub basis: String,
    pub edition: Option<Uuid>,
    /// `starr-sort`'s permit for the old files.
    pub replace: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Again {
    pub reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub order: Listed,
    pub artists: Vec<Credit>,
    pub editions: Vec<Edition>,
    pub editions_complete: bool,
    #[serde(default)]
    pub refused: Vec<RefusedFiles>,
    pub take: Option<Take>,
    pub may_replace: Option<MayReplace>,
    /// Leave to decide about old files without a question. An earlier Starr
    /// gives none.
    pub old_files: Option<OldFiles>,
}

/// What must not lose anything if old files go.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct OldFiles {
    /// The kinds of all music servers that have the album. Without any, old
    /// files may only stay.
    pub servers: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Credit {
    pub id: Uuid,
    pub name: String,
    pub join: String,
}

#[derive(Debug, Deserialize)]
pub struct Edition {
    pub id: Uuid,
    pub date: Option<String>,
    pub status: Option<String>,
    pub media: Vec<Medium>,
}

#[derive(Debug, Deserialize)]
pub struct Medium {
    pub position: u32,
    pub format: Option<String>,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: Uuid,
    pub recording: Option<Uuid>,
    pub position: u32,
    pub title: String,
    pub length_ms: Option<u32>,
    pub artists: Vec<Credit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What the admin can decide, with `unclear`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub findings: Option<Findings>,
    /// What is in the music folder now, with `sorted`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<SortedAlbum>,
    /// What was decided without asking, with `sorted` and `returned`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<SorterDecision>,
    /// The files as they came.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivered: Option<Delivered>,
    /// What can be taken back now, with `sorted`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holds: Option<Holds>,
}

/// What came of a [`Correction`] or an [`EditionTask`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CorrectionReport {
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<&'static str>,
    pub returned: u32,
    pub kept: Names,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<SortedAlbum>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holds: Option<Holds>,
    /// The answer to an [`EditionTask`] that chooses nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editions: Option<OtherEditions>,
}

impl CorrectionReport {
    pub fn refused(code: &'static str, holds: Option<Holds>) -> Self {
        Self {
            state: "refused",
            code: Some(code),
            returned: 0,
            kept: Names::default(),
            album: None,
            holds,
            editions: None,
        }
    }
}

/// Which files a report is about, and the last answer it takes into account.
#[derive(Debug, Clone, Default, Serialize)]
pub struct About {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
}

impl Report {
    pub fn new(status: &'static str, code: Option<&'static str>, message: Option<&str>) -> Self {
        Self {
            status,
            code,
            message: message.map(one_line),
            findings: None,
            album: None,
            decisions: Vec::new(),
            delivered: None,
            holds: None,
        }
    }
}

/// `text` as Starr takes it: file names and tags end up in there.
fn one_line(text: &str) -> String {
    let plain: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    start(&plain, MAX_TEXT)
}

/// Where Starr says the order stands after a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// The report was taken.
    Open,
    Arrived,
    /// Not, or no longer, the sorter's, or delivered anew or decided since:
    /// the report was not taken.
    Withdrawn,
}

/// What Starr answers to a report.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Taken {
    pub order: Standing,
    /// As in [`Details`], but as it is by now; with `sorting`.
    pub old_files: Option<OldFiles>,
}

#[derive(Debug, Clone)]
pub struct Starr(ServiceClient);

impl Starr {
    pub fn new(url: Url, key: SecretString) -> Result<Self, AdapterError> {
        ServiceClient::with_bearer("starr", CALLS, url, key).map(Self)
    }

    /// `attention`: what the admin has to do.
    pub async fn hello(&self, attention: Option<&str>) -> Result<Welcome, Trip> {
        #[derive(Serialize)]
        struct Hello<'a> {
            version: &'a str,
            state: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            message: Option<String>,
        }
        let hello = Hello {
            version: starr_core::VERSION,
            state: attention.map_or("ready", |_| "attention"),
            message: attention.map(one_line),
        };
        read(self.0.post_json("api/v1/acquisition/hello", &hello).await?)
    }

    pub async fn page(&self, since: Option<&str>) -> Result<Page, Trip> {
        let query: Vec<_> = since.map(|s| ("since", s.to_owned())).into_iter().collect();
        read(self.0.get_json_cached(WANTED, &query, None).await?)
    }

    pub async fn folders(&self) -> Result<Folders, Trip> {
        read(self.0.get_json("api/v1/acquisition/open").await?)
    }

    pub async fn details(&self, id: i64) -> Result<Details, Trip> {
        let path = format!("{WANTED}/{id}");
        read(self.0.get_json_large(&path, MAX_DETAILS, LONG).await?)
    }

    /// The album of an [`EditionTask`].
    pub async fn album_of(&self, task: Uuid) -> Result<Details, Trip> {
        let path = format!("{CORRECTIONS}/{task}");
        read(self.0.get_json_large(&path, MAX_DETAILS, LONG).await?)
    }

    /// Whether the order is no longer the sorter's. An answer that takes long
    /// is one, too.
    pub async fn is_gone(&self, id: i64) -> bool {
        let answer = self.0.get_json::<Value>(&format!("{WANTED}/{id}")).await;
        matches!(answer, Err(AdapterError::NotFound(_)))
    }

    /// The album's cover; `None` if there is none now. Only a key that is
    /// no longer good is worth more than that.
    pub async fn cover(&self, id: i64) -> Result<Option<Vec<u8>>, Stop> {
        let path = format!("{WANTED}/{id}/cover");
        match self.0.get_bytes(&path, None, MAX_COVER).await {
            Ok(image) => Ok(Some(image.body)),
            Err(AdapterError::CredentialsInvalid) => Err(Stop::Key),
            Err(err) => {
                tracing::debug!(order = id, error = %err, "no cover from Starr");
                Ok(None)
            }
        }
    }

    /// A Starr from before it took a field refuses all of the report: then
    /// it goes without what that Starr may not know, the newest first. Such
    /// a one remembers less, but takes the outcome. That old files stayed is
    /// said with all there is or not at all: Starr could never find the files
    /// again that were set aside.
    pub async fn report(&self, id: i64, report: &Report, about: &About) -> Result<Standing, Trip> {
        let mut known = report.clone();
        let mut answer = self.send(id, &known, about).await;
        if kept_old(&known.decisions) {
            return answer.map(|taken| taken.order);
        }
        if matches!(answer, Err(Trip::Refused(_))) && known.holds.take().is_some() {
            answer = self.send(id, &known, about).await;
        }
        if matches!(answer, Err(Trip::Refused(_)))
            && (!known.decisions.is_empty() || known.delivered.is_some())
        {
            tracing::info!(
                order = id,
                "Starr takes the report only without the reasons"
            );
            (known.decisions, known.delivered) = (Vec::new(), None);
            answer = self.send(id, &known, about).await;
        }
        if matches!(answer, Err(Trip::Refused(_))) && known.album.take().is_some() {
            answer = self.send(id, &known, about).await;
        }
        answer.map(|taken| taken.order)
    }

    /// Reports `sorting` once more, right before old files go.
    pub async fn sorting(&self, id: i64, about: &About) -> Result<Taken, Trip> {
        self.send(id, &Report::new("sorting", None, None), about)
            .await
    }

    /// Says what came of an admin's word. One Starr no longer knows needs no
    /// answer. A Starr from before other editions refuses to hear that the bin
    /// has the same audio.
    pub async fn corrected(&self, id: Uuid, report: &CorrectionReport) -> Result<(), Trip> {
        let path = format!("{CORRECTIONS}/{id}");
        let send = async |report: &CorrectionReport| {
            let answer: Result<Value, _> = self.0.post_json(&path, report).await;
            answer.map_err(Trip::from)
        };
        let mut answer = send(report).await;
        if matches!(answer, Err(Trip::Refused(_))) {
            let mut known = report.clone();
            let bin = known.holds.as_mut().and_then(|holds| holds.bin.as_mut());
            if let Some(bin) = bin.filter(|bin| bin.same) {
                bin.same = false;
                answer = send(&known).await;
            }
        }
        match answer {
            Ok(_) | Err(Trip::NotFound) => Ok(()),
            Err(trip) => Err(trip),
        }
    }

    async fn send(&self, id: i64, report: &Report, about: &About) -> Result<Taken, Trip> {
        #[derive(Serialize)]
        struct Body<'a> {
            #[serde(flatten)]
            report: &'a Report,
            #[serde(flatten)]
            about: &'a About,
        }
        let taken: Result<Taken, _> = self
            .0
            .post_json(&format!("{WANTED}/{id}/status"), &Body { report, about })
            .await;
        match taken.map_err(Trip::from) {
            Ok(taken) => Ok(taken),
            // Of an order the sorter never had.
            Err(Trip::NotFound) if report.status == "sorting" => Ok(Taken {
                order: Standing::Withdrawn,
                old_files: None,
            }),
            // Starr knows every order it once listed: this was somebody
            // else, for example a proxy while Starr restarts.
            Err(Trip::NotFound) => Err(Trip::Away("a report was answered 404".to_owned())),
            Err(trip) => Err(trip),
        }
    }
}

/// An answer that carries the version of the interface.
fn read<T: DeserializeOwned>(answer: Value) -> Result<T, Trip> {
    match answer.get("version").and_then(Value::as_u64) {
        Some(VERSION) => {}
        Some(found) => return Err(Trip::Stop(Stop::Version(found))),
        None => return Err(Trip::Away("the answer is not one of Starr's".to_owned())),
    }
    serde_json::from_value(answer)
        .map_err(|err| Trip::Refused(format!("an answer that cannot be read: {err}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_one_line_that_starr_takes() {
        assert_eq!(one_line("a\nb\u{1b}[31m"), "a b [31m");
        let long = one_line(&"ü".repeat(300));
        assert_eq!(long.chars().count(), MAX_TEXT);
        assert!(long.ends_with('…'));
        assert_eq!(one_line(&"ü".repeat(200)), "ü".repeat(200));
    }

    #[test]
    fn what_a_later_starr_adds_is_ignored_and_another_version_is_not() {
        let page = |version: u64| {
            read::<Page>(serde_json::json!({
                "version": version, "next": "1", "more": false, "new": 1,
                "orders": [{ "id": 7, "releaseGroup": null, "title": "T", "primaryType": null,
                    "releaseDate": null, "releaseDatePrecision": null, "status": "polishing",
                    "delivery": 1 }],
            }))
        };
        assert_eq!(page(2).unwrap().orders[0].status, Some(Status::Other));
        assert!(matches!(page(3), Err(Trip::Stop(Stop::Version(3)))));
        let html = read::<Page>(serde_json::json!({ "hello": 1 }));
        assert!(matches!(html, Err(Trip::Away(_))));
    }
}
