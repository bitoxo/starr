//! Which artists have a name: a search for matching the artists in a
//! member's listening history. What is searched for says what somebody
//! listens to, so an answer that is an error or not understood is neither
//! logged nor quoted.

use serde::{Deserialize, Deserializer, Serialize};
use starr_core::adapters::AdapterError;
use starr_core::heard_artists::ArtistHit;

use crate::wire::mbid;
use crate::{MusicBrainz, SEARCH_CACHE, escape_query};

const PATH: &str = "ws/2/artist";

/// The most `MusicBrainz` gives at once: artists of one name must not hide
/// on a second page.
const LIMIT: u32 = 100;

/// `GET /ws/2/artist?query=`: only what tells artists apart. Also the form
/// the answer is cached in; the whole one is some 60 KB.
#[derive(Deserialize, Serialize)]
struct Found {
    artists: Vec<Artist>,
}

#[derive(Deserialize, Serialize)]
struct Artist {
    id: String,
    name: String,
    #[serde(default, deserialize_with = "score")]
    score: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    disambiguation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    country: Option<String>,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
}

/// A number, or one in quotes. Anything else fits badly.
fn score<'de, D: Deserializer<'de>>(score: D) -> Result<u8, D::Error> {
    let score = serde_json::Value::deserialize(score)?;
    let number = score
        .as_u64()
        .or_else(|| score.as_str().and_then(|text| text.parse().ok()));
    Ok(number
        .and_then(|number| u8::try_from(number).ok())
        .unwrap_or(0))
}

impl Found {
    fn hits(self) -> Vec<ArtistHit> {
        let filled = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
        self.artists
            .into_iter()
            .filter_map(|artist| {
                Some(ArtistHit {
                    mbid: mbid(&artist.id)?,
                    name: artist.name,
                    score: artist.score,
                    disambiguation: filled(artist.disambiguation),
                    country: filled(artist.country),
                    kind: filled(artist.kind),
                })
            })
            .collect()
    }
}

/// `name` in lower case as [`starr_core::listening::reading`] gives it: a
/// name with "AND", "OR" or "NOT" in capitals would be read as a condition.
fn request(name: &str) -> Vec<(&'static str, String)> {
    vec![
        ("query", escape_query(name)),
        ("limit", LIMIT.to_string()),
        ("fmt", "json".to_owned()),
    ]
}

impl MusicBrainz {
    /// The artists `MusicBrainz` finds for `name`
    /// ([`starr_core::heard_artists::HeardArtist::key`]): one request, or
    /// none if it was asked within the last day. Only the name is sent.
    pub async fn artists_named(&self, name: &str) -> Result<Vec<ArtistHit>, AdapterError> {
        if let Some(cached) = self.cached_artists_named(name).await {
            return Ok(cached);
        }
        let query = request(name);
        let (found, _): (Found, _) = self.client.get_json_counted_private(PATH, &query).await?;
        if let Some(cache) = self.cache.as_deref() {
            let body = serde_json::to_vec(&found)
                .map_err(|_| AdapterError::Unknown("found artists cannot be cached".to_owned()))?;
            let key = starr_adapter_kit::cache_key(PATH, &query);
            cache.put(&key, &body, SEARCH_CACHE.min_ttl).await;
        }
        Ok(found.hits())
    }

    /// [`Self::artists_named`], always asked and kept nowhere: for a name
    /// that must not be stored.
    pub async fn artists_named_unkept(&self, name: &str) -> Result<Vec<ArtistHit>, AdapterError> {
        let (found, _): (Found, _) = self
            .client
            .get_json_counted_private(PATH, &request(name))
            .await?;
        Ok(found.hits())
    }

    /// What [`Self::artists_named`] found within the last day, without any
    /// request; `None` if it was not asked.
    pub async fn cached_artists_named(&self, name: &str) -> Option<Vec<ArtistHit>> {
        let cache = self.cache.as_deref()?;
        let found: Found = self
            .client
            .get_json_cache_only(PATH, &request(name), cache)
            .await?;
        Some(found.hits())
    }
}
