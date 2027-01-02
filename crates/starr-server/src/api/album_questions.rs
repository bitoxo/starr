//! EXPERIMENTAL: the albums at which the sorter waits for an admin, one by
//! one, for the Inbox and the request; and what it decided by itself, for the
//! list of requests. The answers are given in [`super::sorting`] and
//! [`super::corrections`].

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use starr_core::service_report::ReportStatus;
use starr_core::sorting::Candidate;
use starr_db::requests::AcquisitionRecord;
use starr_db::sorter_questions::{AskedAlbum, Came, NewestDecision};
use starr_db::wishlist::WishlistEntry;
use utoipa::ToSchema;

use super::catalog::file_name;
use super::decisions::DecisionKindDto;
use super::sorting::NamesDto;
use super::stations::AdminNeed;
use super::wishlist::WishlistReport;

/// The sorter reported this about an album that was delivered, while there is
/// no finished folder: its set-up is at fault, not the album.
pub(super) const NO_FILES: &str = "no_files";

/// What Starr decided by itself is told for this long.
pub(super) const DECIDED_LATELY: TimeDelta = TimeDelta::days(7);

/// An album that needs an admin, by its name.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NamedAlbum {
    acquisition_id: i64,
    /// The oldest open request for it.
    request_id: Option<i64>,
    artist: String,
    title: String,
}

impl NamedAlbum {
    /// The album acquisition `a` is for, and the oldest open request for it.
    pub(super) fn new(a: &AcquisitionRecord, request_id: Option<i64>) -> Self {
        Self {
            acquisition_id: a.id,
            request_id,
            artist: a.title.clone(),
            title: a
                .album
                .as_ref()
                .map_or_else(String::new, |album| album.title.clone()),
        }
    }
}

impl From<&WishlistEntry> for NamedAlbum {
    fn from(entry: &WishlistEntry) -> Self {
        Self {
            acquisition_id: entry.id,
            request_id: entry.requests.first().map(|r| r.id),
            artist: entry.artist.clone(),
            title: entry.title.clone(),
        }
    }
}

impl From<&AskedAlbum> for NamedAlbum {
    fn from(album: &AskedAlbum) -> Self {
        Self {
            acquisition_id: album.id,
            request_id: album.request,
            artist: album.artist.clone(),
            title: album.title.clone(),
        }
    }
}

/// An album at which the sorter waits for an admin.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumQuestion {
    #[serde(flatten)]
    album: NamedAlbum,
    /// Reference for `/api/v1/images/caa/{size}/{ref}`.
    cover: Option<String>,
    /// Why, as a short word.
    code: Option<String>,
    /// `answer`, or what has to be done by hand.
    needs: AdminNeed,
    /// The sorter's own words, in English.
    message: Option<String>,
    /// The album is there. These are other files for it, and it stays
    /// available whatever is answered.
    available: bool,
    /// The number of the delivery: what `POST …/wrong-album` takes to say
    /// that it is another album.
    delivery: i64,
    /// The service that brought the files; absent for `own` ones and when it
    /// is not known.
    service: Option<String>,
    came: CameDto,
    /// Better files than those that are there are looked for. That ends once
    /// these are sorted.
    searching: bool,
    /// The sorter has given these files up: `POST /api/v1/admin/sorting/retry`
    /// has it try them again.
    retry: bool,
    /// What the files can be taken as; absent when they cannot be sorted as
    /// they are.
    answer: Option<QuestionAnswer>,
}

/// How the files in question got to the sorter.
///
/// `own`: an admin put them there. They stay where they are, so nobody can
/// send them back. `brought`: a service did. `revived`: all services had their
/// turn; these were sent back before and are the best there were. `taken`:
/// they were set aside before, and an admin wants them after all.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum CameDto {
    Own,
    Brought,
    Revived,
    Taken,
}

impl From<Came> for CameDto {
    fn from(came: Came) -> Self {
        match came {
            Came::Own => Self::Own,
            Came::Brought => Self::Brought,
            Came::Revived => Self::Revived,
            Came::Taken => Self::Taken,
        }
    }
}

/// What `PUT …/sorting/edition` or `POST …/sorting/replace` takes.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct QuestionAnswer {
    /// The ID of the question: goes with the answer.
    question: String,
    /// The likeliest edition; absent when old files are in question.
    edition: Option<SuggestedEdition>,
    /// How many editions there are to choose from.
    editions: usize,
    /// So many old files would go to the bin; absent when none are in the
    /// way.
    old_files: Option<usize>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedEdition {
    /// Its release ID at `MusicBrainz`.
    id: String,
    /// When it came out: `1997`, `1997-06` or `1997-06-16`; absent when the
    /// sorter did not say it.
    date: Option<String>,
    /// Tracks it has.
    tracks: u32,
    /// Files that are one of them.
    fit: u32,
    /// Files that are none.
    left: u32,
    /// Tracks without a file: the album would lack them.
    missing: NamesDto,
}

impl From<Candidate> for SuggestedEdition {
    fn from(candidate: Candidate) -> Self {
        Self {
            id: candidate.edition.to_string(),
            tracks: candidate.tracks,
            fit: candidate.fit,
            left: candidate.left.count,
            date: candidate.date,
            missing: candidate.missing.into(),
        }
    }
}

impl From<AskedAlbum> for AlbumQuestion {
    fn from(asked: AskedAlbum) -> Self {
        let album = NamedAlbum::from(&asked);
        let answer = asked.question.and_then(|(question, found)| {
            let old_files = found.replacement.map(|old| old.files.len());
            let editions = found.candidates.len();
            let edition = found.candidates.into_iter().next().map(Into::into);
            (old_files.is_some() || edition.is_some()).then_some(QuestionAnswer {
                question,
                edition,
                editions,
                old_files,
            })
        });
        Self {
            album,
            cover: file_name(asked.poster_path),
            needs: AdminNeed::of_sorter(asked.report.code.as_deref()),
            code: asked.report.code,
            message: asked.report.text,
            available: asked.available,
            delivery: asked.delivery,
            service: asked.service,
            came: asked.came.into(),
            searching: asked.searching,
            retry: asked.report.status == ReportStatus::Rejected,
            answer,
        }
    }
}

/// What a service said last about an album of a request.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumReport {
    pub(super) acquisition_id: i64,
    pub(super) report: WishlistReport,
    /// The sorter waits for an admin.
    pub(super) question: Option<AlbumQuestion>,
}

/// The newest thing Starr decided by itself about the files of a request:
/// which of several editions they are, what it sent back or set aside, and
/// whether old files stayed or went.
#[derive(Debug, Serialize, ToSchema)]
pub struct DecidedByStarr {
    kind: DecisionKindDto,
    at: DateTime<Utc>,
}

impl From<NewestDecision> for DecidedByStarr {
    fn from(newest: NewestDecision) -> Self {
        Self {
            kind: newest.kind.into(),
            at: newest.at,
        }
    }
}

/// What Starr decided by itself in the last seven days.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DecidedThisWeek {
    /// Albums it decided something about; `GET /api/v1/admin/requests` with
    /// `decided=week` lists their requests.
    pub(super) albums: u32,
    /// Those of them whose old files it replaced.
    pub(super) replaced: u32,
}
