//! The iTunes Search API and Apple marketing RSS shapes Starr reads, and
//! their mapping to catalog entries. Fields Starr does not use are not
//! read; missing optional fields are `None`.

use chrono::NaiveDate;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use starr_core::catalog::{CatalogEntry, CatalogRef, MediaKind, PodcastFacts};

use crate::artwork;

/// Apple's genre id of "Podcasts" itself: listed on every podcast, never
/// shown.
const PODCASTS_GENRE_ID: u64 = 26;
const PODCASTS_GENRE_NAME: &str = "Podcasts";

/// A list whose entries are read one by one: an entry Starr cannot read
/// (a missing id, a number sent as text) is left out instead of failing
/// the whole answer.
fn lenient<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let raw = Vec::<serde_json::Value>::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .filter_map(|entry| serde_json::from_value(entry).ok())
        .collect())
}

/// `GET /search` and `GET /lookup`.
#[derive(Debug, Deserialize)]
pub(crate) struct ResultsWire {
    #[serde(default, deserialize_with = "lenient")]
    pub(crate) results: Vec<ResultWire>,
}

/// One search or lookup result. Lookups can answer other kinds (artists,
/// albums) for an id: only `kind == "podcast"` is a podcast.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResultWire {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    pub(crate) collection_id: Option<u64>,
    #[serde(default)]
    collection_name: Option<String>,
    #[serde(default)]
    track_name: Option<String>,
    #[serde(default)]
    artist_name: Option<String>,
    #[serde(default)]
    collection_view_url: Option<String>,
    #[serde(default)]
    feed_url: Option<String>,
    #[serde(default)]
    artwork_url600: Option<String>,
    #[serde(default)]
    artwork_url100: Option<String>,
    #[serde(default)]
    release_date: Option<String>,
    #[serde(default)]
    collection_explicitness: Option<String>,
    #[serde(default)]
    track_count: Option<u32>,
    #[serde(default)]
    genre_ids: Vec<String>,
    #[serde(default)]
    genres: Vec<String>,
}

impl ResultWire {
    /// Whether this result is a podcast (and not an artist or album of
    /// the same id).
    pub(crate) fn is_podcast(&self) -> bool {
        self.kind.as_deref() == Some("podcast") && self.collection_id.is_some_and(|id| id > 0)
    }

    /// The feed's key ([`starr_adapter_kit::feed_hash`]); the URL itself
    /// goes nowhere else.
    pub(crate) fn feed_hash(&self) -> Option<String> {
        self.feed_url
            .as_deref()
            .and_then(starr_adapter_kit::feed_hash)
    }

    /// What subscribing the podcast needs; `None` without a title or an
    /// http(s) feed.
    pub(crate) fn into_feed(self) -> Option<crate::PodcastFeed> {
        let title = self
            .collection_name
            .or(self.track_name)
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())?;
        let feed = self
            .feed_url
            .filter(|f| f.starts_with("https://") || f.starts_with("http://"))?;
        let image_url = self
            .artwork_url600
            .or(self.artwork_url100)
            .filter(|u| u.starts_with("https://") && artwork::poster(u).is_some());
        Some(crate::PodcastFeed {
            title,
            author: self
                .artist_name
                .map(|a| a.trim().to_owned())
                .filter(|a| !a.is_empty()),
            feed_url: starr_core::source::FeedUrl::new(feed),
            image_url,
        })
    }

    /// The entry of a podcast result; `None` for anything else.
    pub(crate) fn into_entry(self) -> Option<CatalogEntry> {
        if !self.is_podcast() {
            return None;
        }
        let id = self.collection_id?;
        let feed_hash = self.feed_hash();
        let title = self
            .collection_name
            .or(self.track_name)
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())?;
        let genre_ids = self
            .genre_ids
            .iter()
            .filter_map(|g| g.parse::<u64>().ok())
            .filter(|g| *g != PODCASTS_GENRE_ID)
            .collect();
        let poster = self
            .artwork_url600
            .as_deref()
            .or(self.artwork_url100.as_deref())
            .and_then(artwork::poster);
        Some(CatalogEntry {
            item: CatalogRef {
                kind: MediaKind::Podcast,
                id: id.to_string(),
            },
            original_title: title.clone(),
            title,
            original_language: String::new(),
            overview: String::new(),
            release_date: self.release_date.as_deref().and_then(date),
            poster,
            backdrop: None,
            genre_ids,
            rating: None,
            vote_count: 0,
            album: None,
            scene: None,
            podcast: Some(PodcastFacts {
                author: self.artist_name.unwrap_or_default().trim().to_owned(),
                genres: genre_names(self.genres),
                episode_count: self.track_count,
                store_url: self.collection_view_url.as_deref().and_then(store_url),
                explicit: self.collection_explicitness.as_deref() == Some("explicit"),
                feed_hash,
            }),
            label: None,
        })
    }
}

/// The marketing RSS chart (`/api/v2/{country}/podcasts/top/{n}/podcasts.json`).
#[derive(Debug, Deserialize)]
pub(crate) struct ChartWire {
    pub(crate) feed: ChartFeedWire,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ChartFeedWire {
    #[serde(default, deserialize_with = "lenient")]
    pub(crate) results: Vec<ChartEntryWire>,
}

/// One chart place: no feed URL, no episode count, no dates.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChartEntryWire {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    artist_name: Option<String>,
    #[serde(default)]
    artwork_url100: Option<String>,
    #[serde(default)]
    genres: Vec<ChartGenreWire>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    content_advisory_rating: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChartGenreWire {
    #[serde(default)]
    genre_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

impl ChartEntryWire {
    /// The entry of a chart place; `None` without a canonical numeric id
    /// or a name.
    pub(crate) fn into_entry(self) -> Option<CatalogEntry> {
        let id = self.id.parse::<u64>().ok().filter(|id| *id > 0)?;
        if id.to_string() != self.id {
            return None;
        }
        let title = self
            .name
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())?;
        let genre_ids = self
            .genres
            .iter()
            .filter_map(|g| g.genre_id.as_deref()?.parse::<u64>().ok())
            .filter(|g| *g != PODCASTS_GENRE_ID)
            .collect();
        let genres = genre_names(self.genres.into_iter().filter_map(|g| g.name).collect());
        Some(CatalogEntry {
            item: CatalogRef {
                kind: MediaKind::Podcast,
                id: self.id,
            },
            original_title: title.clone(),
            title,
            original_language: String::new(),
            overview: String::new(),
            release_date: None,
            poster: self.artwork_url100.as_deref().and_then(artwork::poster),
            backdrop: None,
            genre_ids,
            rating: None,
            vote_count: 0,
            album: None,
            scene: None,
            podcast: Some(PodcastFacts {
                author: self.artist_name.unwrap_or_default().trim().to_owned(),
                genres,
                episode_count: None,
                store_url: self.url.as_deref().and_then(store_url),
                // Apple's charts spell it "Explict" (sic); take both.
                explicit: matches!(
                    self.content_advisory_rating.as_deref(),
                    Some("Explicit" | "Explict")
                ),
                feed_hash: None,
            }),
            label: None,
        })
    }
}

/// Genre names without the directory's own "Podcasts", each once.
fn genre_names(names: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names {
        let name = name.trim();
        if !name.is_empty() && name != PODCASTS_GENRE_NAME && !out.iter().any(|n| n == name) {
            out.push(name.to_owned());
        }
    }
    out
}

/// The date part of an iTunes timestamp (`2026-12-07T04:00:00Z`).
fn date(raw: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(raw.get(..10)?, "%Y-%m-%d").ok()
}

/// A link to the podcast's Apple Podcasts page: https on an Apple host
/// only, without Apple's tracking parameter `uo`.
pub(crate) fn store_url(raw: &str) -> Option<String> {
    let mut url = url::Url::parse(raw).ok()?;
    let host = url.host_str()?;
    let apple = host == "apple.com" || host.ends_with(".apple.com");
    if url.scheme() != "https"
        || !apple
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| k != "uo")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if kept.is_empty() {
        url.set_query(None);
    } else {
        url.query_pairs_mut().clear().extend_pairs(kept);
    }
    url.set_fragment(None);
    Some(url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unreadable_entry_is_left_out_not_the_answer() {
        let chart: ChartWire = serde_json::from_str(
            r#"{"feed": {"results": [
                {"id": "1200361736", "name": "A"},
                {"name": "no id"},
                {"id": "1451109634", "name": "B"}
            ]}}"#,
        )
        .unwrap();
        assert_eq!(chart.feed.results.len(), 2);
        let found: ResultsWire = serde_json::from_str(
            r#"{"resultCount": 2, "results": [
                {"kind": "podcast", "collectionId": 1, "collectionName": "A", "trackCount": "many"},
                {"kind": "podcast", "collectionId": 2, "collectionName": "B", "trackCount": 3}
            ]}"#,
        )
        .unwrap();
        assert_eq!(found.results.len(), 1);
    }

    #[test]
    fn a_chart_place_is_explicit_in_either_spelling() {
        let explicit = |rating: &str| {
            let wire: ChartEntryWire = serde_json::from_str(&format!(
                r#"{{"id": "1", "name": "A", "contentAdvisoryRating": "{rating}"}}"#
            ))
            .unwrap();
            wire.into_entry().unwrap().podcast.unwrap().explicit
        };
        // Apple's charts send "Explict" (sic).
        assert!(explicit("Explict"));
        assert!(explicit("Explicit"));
        assert!(!explicit("Clean"));
        assert!(!explicit(""));
    }

    #[test]
    fn store_links_stay_on_apple_over_https() {
        assert_eq!(
            store_url("https://podcasts.apple.com/us/podcast/throughline/id1451109634?uo=4")
                .as_deref(),
            Some("https://podcasts.apple.com/us/podcast/throughline/id1451109634")
        );
        for bad in [
            "http://podcasts.apple.com/us/podcast/x/id1",
            "https://podcasts.apple.com.evil.example/us/podcast/x/id1",
            "https://evilapple.com/x",
            "https://user@podcasts.apple.com/x",
            "https://podcasts.apple.com:8443/x",
            "javascript:alert(1)",
            "",
        ] {
            assert_eq!(store_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn genres_leave_out_the_directory_itself() {
        assert_eq!(
            genre_names(vec![
                "History".into(),
                "Podcasts".into(),
                "Education".into(),
                "History".into(),
                " ".into()
            ]),
            ["History", "Education"]
        );
    }

    #[test]
    fn dates_are_the_day_of_the_timestamp() {
        assert_eq!(
            date("2026-12-07T04:00:00Z"),
            NaiveDate::from_ymd_opt(2026, 12, 7)
        );
        assert_eq!(date("soon"), None);
    }
}
