//! Reads that tie another catalog's titles to `MusicBrainz` IDs without
//! names: URL relations (`GET /ws/2/url?resource=…`, up to 100 URLs in one
//! request) and releases by barcode (`GET /ws/2/release?query=barcode:…`),
//! plus the release group of a release. None of them is cached: whoever
//! maps keeps the result (and a "not found" must be asked again later).

use std::collections::{BTreeSet, HashMap};

use starr_core::adapters::AdapterError;
use starr_core::catalog::{CatalogDetails, CatalogRef};
use uuid::Uuid;

use crate::wire::{self, mbid, mbid_text};
use crate::{DETAILS_CACHE, MusicBrainz, parse_artist};

/// URLs one URL lookup takes at most (`MusicBrainz`'s limit).
pub const URL_BATCH: usize = 100;

/// Barcodes one barcode search asks for at most.
pub const BARCODE_BATCH: usize = 25;

/// Releases one barcode search returns at most.
const BARCODE_LIMIT: u32 = 100;

/// The relationship includes of a URL lookup: what the URL is linked to.
const URL_INC: &str = "artist-rels+release-rels+release-group-rels";

/// What `MusicBrainz` links one URL to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UrlLinks {
    /// The URL as `MusicBrainz` stores it.
    pub resource: String,
    pub artists: BTreeSet<Uuid>,
    pub releases: BTreeSet<Uuid>,
    pub release_groups: BTreeSet<Uuid>,
}

/// The ways a barcode may be written: as given, and an EAN-13 with a
/// leading zero also as its UPC-A (12 digits). Only digits are barcodes.
fn barcode_terms(barcode: &str) -> Vec<String> {
    let code = barcode.trim();
    if code.is_empty() || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Vec::new();
    }
    let mut terms = vec![code.to_owned()];
    if code.len() == 13
        && let Some(upc) = code.strip_prefix('0')
    {
        terms.push(upc.to_owned());
    }
    terms
}

/// Two barcodes are the same when they differ only by leading zeros.
fn same_barcode(a: &str, b: &str) -> bool {
    let (a, b) = (
        a.trim().trim_start_matches('0'),
        b.trim().trim_start_matches('0'),
    );
    !a.is_empty() && a == b
}

impl MusicBrainz {
    /// Whether `MusicBrainz` asked Starr to slow down and the pause still
    /// holds: every request fails at once until it ends, so a caller can
    /// skip work that would need one.
    #[must_use]
    pub fn paused(&self) -> bool {
        self.client.throttled_for().is_some()
    }

    /// What `MusicBrainz` links each of `resources` (full URLs) to: one
    /// request per [`URL_BATCH`] URLs. URLs it does not know are left
    /// out. Lookups keep answering while search is overloaded, if slowly.
    pub async fn url_links(&self, resources: &[String]) -> Result<Vec<UrlLinks>, AdapterError> {
        let mut found = Vec::new();
        for batch in resources.chunks(URL_BATCH) {
            let mut query: Vec<(&str, String)> =
                batch.iter().map(|r| ("resource", r.clone())).collect();
            query.push(("inc", URL_INC.to_owned()));
            query.push(("fmt", "json".to_owned()));
            let raw: serde_json::Value =
                match self.client.get_json_cached("ws/2/url", &query, None).await {
                    Ok(raw) => raw,
                    // One URL it does not know: 404 (several: left out).
                    Err(AdapterError::NotFound(_)) => continue,
                    Err(err) => return Err(err),
                };
            let urls: Vec<wire::UrlWire> = if raw.get("urls").is_some() {
                serde_json::from_value::<wire::UrlListWire>(raw).map(|l| l.urls)
            } else {
                serde_json::from_value::<wire::UrlWire>(raw).map(|u| vec![u])
            }
            .map_err(|err| AdapterError::Unknown(format!("url lookup: {err}")))?;
            found.extend(urls.into_iter().map(|url| {
                let mut links = UrlLinks {
                    resource: url.resource,
                    ..UrlLinks::default()
                };
                for relation in url.relations {
                    let id = |target: Option<wire::IdWire>| target.and_then(|t| mbid(&t.id));
                    links.artists.extend(id(relation.artist));
                    links.releases.extend(id(relation.release));
                    links.release_groups.extend(id(relation.release_group));
                }
                links
            }));
        }
        Ok(found)
    }

    /// The release group of `release` (a lookup, cached like album
    /// details).
    pub async fn release_group_of(&self, release: Uuid) -> Result<Uuid, AdapterError> {
        let found: wire::ReleaseGroupOfWire = self
            .ws(
                &format!("release/{}", mbid_text(release)),
                vec![("inc", "release-groups".to_owned())],
                DETAILS_CACHE,
            )
            .await?;
        mbid(&found.release_group.id)
            .ok_or_else(|| AdapterError::Unknown("release group without a valid id".to_owned()))
    }

    /// The release groups of the releases carrying each of `barcodes`
    /// (keyed as given; leading zeros do not count): one search per
    /// [`BARCODE_BATCH`] barcodes, `OR`ed. A barcode nobody carries maps
    /// to an empty set; one that is no run of digits is not asked.
    pub async fn barcode_release_groups(
        &self,
        barcodes: &[String],
    ) -> Result<HashMap<String, BTreeSet<Uuid>>, AdapterError> {
        let mut found: HashMap<String, BTreeSet<Uuid>> = HashMap::new();
        let asked: Vec<&String> = barcodes
            .iter()
            .filter(|b| !barcode_terms(b).is_empty())
            .collect();
        for batch in asked.chunks(BARCODE_BATCH) {
            let terms: Vec<String> = batch
                .iter()
                .flat_map(|b| barcode_terms(b))
                .map(|t| format!("barcode:{t}"))
                .collect();
            let page: wire::BarcodeSearchWire = self
                .client
                .get_json_cached(
                    "ws/2/release",
                    &[
                        ("query", terms.join(" OR ")),
                        ("limit", BARCODE_LIMIT.to_string()),
                        ("fmt", "json".to_owned()),
                    ],
                    None,
                )
                .await?;
            for barcode in batch {
                let groups = page
                    .releases
                    .iter()
                    .filter(|r| {
                        r.barcode
                            .as_deref()
                            .is_some_and(|b| same_barcode(b, barcode))
                    })
                    .filter_map(|r| r.release_group.as_ref().and_then(|g| mbid(&g.id)))
                    .collect();
                found.insert((*barcode).clone(), groups);
            }
        }
        Ok(found)
    }

    /// Artist `item` alone, without a discography (one lookup with its
    /// genres, cached like details): what a request records when the
    /// album it asks for credits the artist.
    pub async fn artist_alone(&self, item: &CatalogRef) -> Result<CatalogDetails, AdapterError> {
        let id = parse_artist(item)?;
        let (entry, genres) = self.artist_lookup(id).await?;
        Ok(self.artist_details(id, entry, genres, Vec::new()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn barcodes_are_digits_asked_as_ean_and_upc() {
        assert_eq!(
            barcode_terms("0724384260927"),
            ["0724384260927", "724384260927"]
        );
        assert_eq!(barcode_terms(" 724384260927 "), ["724384260927"]);
        assert_eq!(barcode_terms("5099902893624"), ["5099902893624"]);
        assert_eq!(barcode_terms("").len(), 0);
        assert_eq!(barcode_terms("0724 OR barcode:1").len(), 0);
        assert!(same_barcode("0724384260927", "724384260927"));
        assert!(!same_barcode("0724384260927", "724384260928"));
        assert!(!same_barcode("000", "0"));
    }
}
