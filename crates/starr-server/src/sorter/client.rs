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
use url::Url;
use uuid::Uuid;

use super::Stop;

const VERSION: u64 = 2;
/// Half of what Starr allows one key.
const CALLS: RateLimit = RateLimit {
    requests: 60,
    per: Duration::from_secs(60),
};
/// After a 429 that does not say how long.
const SLOW: Duration = Duration::from_secs(60);
/// Longest text Starr takes, in characters.
const MAX_TEXT: usize = 200;
const WANTED: &str = "api/v1/acquisition/wanted";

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
}

#[derive(Debug, Deserialize)]
pub struct Page {
    pub orders: Vec<Listed>,
    pub next: String,
    pub more: bool,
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
}

impl Report {
    pub fn new(status: &'static str, code: Option<&'static str>, message: Option<&str>) -> Self {
        Self {
            status,
            code,
            message: message.map(one_line),
        }
    }
}

/// `text` as Starr takes it: file names and tags end up in there.
fn one_line(text: &str) -> String {
    let plain = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    if text.chars().count() <= MAX_TEXT {
        plain.collect()
    } else {
        plain.take(MAX_TEXT - 1).chain(['…']).collect()
    }
}

/// Where Starr says the order stands after a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// The report was taken.
    Open,
    Arrived,
    /// Not, or no longer, the sorter's: the report was not taken.
    Withdrawn,
}

#[derive(Deserialize)]
struct Taken {
    order: Standing,
}

#[derive(Debug)]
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

    /// The orders whose files the sorter may take, whoever brought them.
    pub async fn may_take(&self) -> Result<Vec<i64>, Trip> {
        #[derive(Deserialize)]
        struct Open {
            ids: Vec<i64>,
        }
        let open: Open = read(self.0.get_json("api/v1/acquisition/open").await?)?;
        Ok(open.ids)
    }

    pub async fn details(&self, id: i64) -> Result<Details, Trip> {
        read(self.0.get_json(&format!("{WANTED}/{id}")).await?)
    }

    pub async fn report(&self, id: i64, report: &Report) -> Result<Standing, Trip> {
        let taken: Result<Taken, _> = self
            .0
            .post_json(&format!("{WANTED}/{id}/status"), report)
            .await;
        match taken.map_err(Trip::from) {
            Ok(taken) => Ok(taken.order),
            // Of an order the sorter never had.
            Err(Trip::NotFound) if report.status == "sorting" => Ok(Standing::Withdrawn),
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
                    "releaseDate": null, "releaseDatePrecision": null, "status": "polishing" }],
            }))
        };
        assert_eq!(page(2).unwrap().orders[0].status, Some(Status::Other));
        assert!(matches!(page(3), Err(Trip::Stop(Stop::Version(3)))));
        let html = read::<Page>(serde_json::json!({ "hello": 1 }));
        assert!(matches!(html, Err(Trip::Away(_))));
    }
}
