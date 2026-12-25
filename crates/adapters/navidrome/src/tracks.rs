//! Navidrome's [`TrackInventory`]: every track it knows, read with the admin
//! login, which sees every library. Verified against throwaway 0.58.0 and
//! 0.65.0 servers (`fixtures/0.65.0/recorded/song_list.json`).
//!
//! Requests sent (and nothing else): `GET /rest/ping` without a credential,
//! for the version, and
//! `GET /api/song?_sort=id&_order=ASC&_start=&_end=`, with the total in
//! `X-Total-Count`. The list includes tracks whose file is gone (`missing`)
//! until Navidrome purges them.

use serde::Deserialize;
use starr_core::adapters::AdapterError;
use starr_core::plays::Song;
use starr_core::tracks::{Track, TrackInventory, TrackPage};

use crate::play_history::WireSong;
use crate::{DESCRIPTOR, Navidrome};

/// Tracks per page: some 1 MB, more with lyrics in the tags.
const TRACKS: u64 = 500;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireTrack {
    #[serde(flatten)]
    song: WireSong,
    library_id: u64,
    path: String,
    #[serde(default)]
    disc_number: i64,
    #[serde(default)]
    album_artist: String,
    /// Of the recording, as tagged; 0 without one.
    #[serde(default)]
    year: i64,
    #[serde(default)]
    genres: Option<Vec<WireGenre>>,
    #[serde(default)]
    compilation: bool,
    #[serde(default)]
    missing: bool,
    /// Bytes.
    #[serde(default)]
    size: u64,
    /// When the file was last changed, by its own date (seen with 0.65.0:
    /// new tags and `touch` move it, a file that was away gets it back).
    #[serde(default)]
    updated_at: String,
}

#[derive(Deserialize)]
struct WireGenre {
    name: String,
}

impl WireTrack {
    /// `None` without its file, an artist or a title.
    fn track(self) -> Option<Track> {
        if self.missing {
            return None;
        }
        let number = |n: i64| u32::try_from(n).ok().filter(|n| *n > 0);
        Some(Track {
            remote_id: self.song.id.clone(),
            library_id: self.library_id.to_string(),
            path: self.path,
            song: Song {
                // Not in this answer.
                artist_mbids: Vec::new(),
                ..self.song.describe(|_| None).clean().ok()?
            },
            disc_number: number(self.disc_number),
            album_artist: Some(self.album_artist.trim().to_owned()).filter(|a| !a.is_empty()),
            year: number(self.year),
            genres: self
                .genres
                .unwrap_or_default()
                .into_iter()
                .map(|genre| genre.name)
                .collect(),
            compilation: self.compilation,
            // Alone, the size misses new tags and a repaired file, the date
            // a file copied with an old one.
            file: Some(format!("{} {}", self.size, self.updated_at)),
        })
    }
}

impl TrackInventory for Navidrome {
    async fn tracks(&self, from: u64) -> Result<TrackPage, AdapterError> {
        if from == 0 {
            DESCRIPTOR.check_version(self.version().await?)?;
        }
        let query = [
            ("_sort", "id".to_owned()),
            ("_order", "ASC".to_owned()),
            ("_start", from.to_string()),
            ("_end", (from + TRACKS).to_string()),
        ];
        // What the household owns stays out of logs and errors.
        let (page, total): (Vec<WireTrack>, _) = session!(
            self,
            self.client.get_json_counted_private("api/song", &query)
        )?;
        let end = from + page.len() as u64;
        Ok(TrackPage {
            listed: page.iter().map(|track| track.song.id.clone()).collect(),
            next: (!page.is_empty() && total.is_some_and(|total| end < total)).then_some(end),
            total,
            tracks: page.into_iter().filter_map(WireTrack::track).collect(),
        })
    }
}
