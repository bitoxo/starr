//! All releases of a release group with their tracks (`GET
//! /ws/2/release?release-group=`), for telling which one files are.

use serde::Deserialize;
use starr_core::adapters::AdapterError;
use starr_core::editions::{Credit, Edition, EditionTrack, Editions, Medium};
use uuid::Uuid;

use crate::wire::{CreditWire, IdWire, has_more, mbid, mbid_text};
use crate::{DETAILS_CACHE, MusicBrainz};

/// `inc` of the browse: everything a tag is written from.
const EDITIONS_INC: &str = "recordings+artist-credits+media+release-groups";

/// Requests spent on one album at most. `MusicBrainz` puts up to 500 tracks
/// into an answer, so this is about 100 editions of a usual album.
pub const EDITION_PAGES: usize = 3;

#[derive(Debug, Deserialize)]
struct PageWire {
    #[serde(rename = "release-count")]
    count: u64,
    releases: Vec<ReleaseWire>,
}

#[derive(Debug, Deserialize)]
struct ReleaseWire {
    id: String,
    title: String,
    #[serde(default)]
    date: Option<String>,
    #[serde(default)]
    country: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    barcode: Option<String>,
    #[serde(default)]
    media: Vec<MediumWire>,
    #[serde(rename = "release-group", default)]
    group: Option<GroupWire>,
}

#[derive(Debug, Deserialize)]
struct GroupWire {
    #[serde(rename = "artist-credit", default)]
    artist_credit: Vec<CreditWire>,
}

#[derive(Debug, Deserialize)]
struct MediumWire {
    #[serde(default)]
    position: Option<u32>,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    tracks: Vec<TrackWire>,
}

#[derive(Debug, Deserialize)]
struct TrackWire {
    id: String,
    #[serde(default)]
    position: Option<u32>,
    title: String,
    #[serde(default)]
    length: Option<u32>,
    #[serde(default)]
    recording: Option<IdWire>,
    #[serde(rename = "artist-credit", default)]
    artist_credit: Vec<CreditWire>,
}

impl MusicBrainz {
    /// The releases of `release_group`, in [`EDITION_PAGES`] requests at
    /// most, each cached like album details.
    pub async fn editions(&self, release_group: Uuid) -> Result<Editions, AdapterError> {
        let mut releases = Vec::new();
        let mut complete = false;
        for _ in 0..EDITION_PAGES {
            let page: PageWire = self
                .ws(
                    "release",
                    vec![
                        ("release-group", mbid_text(release_group)),
                        ("inc", EDITIONS_INC.to_owned()),
                        ("limit", "100".to_owned()),
                        ("offset", releases.len().to_string()),
                    ],
                    DETAILS_CACHE,
                )
                .await?;
            // A page holds as many as fit into 500 tracks, whatever the
            // limit; the next one starts where it ended.
            let empty = page.releases.is_empty();
            releases.extend(page.releases);
            complete = !has_more(0, releases.len(), page.count);
            if complete || empty {
                break;
            }
        }
        let artists = releases
            .iter()
            .find_map(|r| r.group.as_ref())
            .map(|group| credits(&group.artist_credit))
            .unwrap_or_default();
        Ok(Editions {
            editions: releases
                .into_iter()
                .filter_map(|release| edition(release, &artists))
                .collect(),
            artists,
            complete,
        })
    }
}

fn credits(wire: &[CreditWire]) -> Vec<Credit> {
    wire.iter()
        .filter_map(|c| {
            Some(Credit {
                id: mbid(&c.artist.id)?,
                name: c.name.as_ref().unwrap_or(&c.artist.name).clone(),
                join: c.joinphrase.clone().unwrap_or_default(),
            })
        })
        .collect()
}

fn edition(wire: ReleaseWire, album_artists: &[Credit]) -> Option<Edition> {
    let known = |text: Option<String>| text.filter(|t| !t.trim().is_empty());
    Some(Edition {
        id: mbid(&wire.id)?,
        title: wire.title,
        date: known(wire.date),
        country: known(wire.country),
        status: known(wire.status),
        barcode: known(wire.barcode),
        media: (1..)
            .zip(wire.media)
            .map(|(place, medium)| Medium {
                position: medium.position.unwrap_or(place),
                format: known(medium.format),
                tracks: (1..)
                    .zip(medium.tracks)
                    .filter_map(|(place, track)| {
                        let artists = credits(&track.artist_credit);
                        Some(EditionTrack {
                            id: mbid(&track.id)?,
                            recording: track.recording.and_then(|r| mbid(&r.id)),
                            position: track.position.unwrap_or(place),
                            title: track.title,
                            length_ms: track.length,
                            artists: if artists == album_artists {
                                Vec::new()
                            } else {
                                artists
                            },
                        })
                    })
                    .collect(),
            })
            .collect(),
    })
}
