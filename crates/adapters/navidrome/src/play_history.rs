//! Navidrome's [`PlayHistory`]: the plays it recorded for the account that
//! logs in. Verified against throwaway 0.64.0 and 0.65.0 servers
//! (`fixtures/0.65.0/recorded/`).
//!
//! Requests sent (and nothing else):
//! - `GET /rest/ping` without a credential, for the version;
//! - `POST /auth/login` with the account's own login: `GET /api/scrobble`
//!   answers with the plays of the logged-in account only;
//! - `GET /api/scrobble?_sort=id&_order=ASC&_start=&_end=` (since 0.64.0;
//!   404 before), with the total in `X-Total-Count`;
//! - `GET /api/song?id=…&id=…`: the songs with these IDs; one that was
//!   purged or lies in a library the account cannot see is left out;
//! - `GET /api/artist?id=…&id=…`: the artists' `MusicBrainz` IDs, which the
//!   native API leaves out of a song's participants, while plays sent live
//!   carry them.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use starr_adapter_kit::ServiceClient;
use starr_core::adapters::{AdapterError, Version};
use starr_core::plays::{PlayCursor, PlayHistory, PlayPage, RecordedPlay, Song, SongDescription};

use crate::{DESCRIPTOR, LoginBody, LoginReply, Navidrome};

/// `GET /api/scrobble` exists since this version.
pub const MIN_VERSION: Version = Version::new(0, 64, 0, 0);

/// Plays per page.
const PLAYS: u64 = 1_000;

/// Songs or artists asked for at once: their IDs of 22 characters make an
/// address of some 2,700, well below what proxies accept.
const IDS: usize = 100;

/// Artists kept in memory, so that each is read once; past that many the
/// reading begins to collect them anew.
const MAX_ARTISTS: usize = 50_000;

/// An account's play history on one Navidrome.
#[derive(Debug)]
pub struct NavidromePlays {
    server: Navidrome,
    /// The artists' `MusicBrainz` IDs read so far; `None` without one.
    artists: HashMap<String, Option<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireScrobble {
    id: u64,
    media_file_id: String,
    submission_time: i64,
}

/// One song of `GET /api/song` as far as a play sent live describes it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireSong {
    pub(crate) id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    artist: String,
    #[serde(default)]
    album: String,
    #[serde(default)]
    track_number: i64,
    /// Seconds. Navidrome computes with 32 bits, and so must Starr to get
    /// the same milliseconds.
    #[serde(default)]
    duration: f32,
    #[serde(default, rename = "mbzRecordingID")]
    mbz_recording_id: Option<String>,
    #[serde(default)]
    mbz_album_id: Option<String>,
    #[serde(default)]
    mbz_release_group_id: Option<String>,
    #[serde(default)]
    participants: Participants,
}

#[derive(Default, Deserialize)]
struct Participants {
    #[serde(default)]
    artist: Vec<WireParticipant>,
}

#[derive(Deserialize)]
struct WireParticipant {
    id: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireArtist {
    id: String,
    #[serde(default)]
    mbz_artist_id: Option<String>,
}

impl NavidromePlays {
    /// `client` needs no login of its own; [`PlayHistory::log_in`] gives it
    /// a session.
    #[must_use]
    pub fn new(client: ServiceClient) -> Self {
        Self {
            server: Navidrome::new(client),
            artists: HashMap::new(),
        }
    }

    /// `GET` with the session as it is: there is no password to log in
    /// again with.
    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<(T, Option<u64>), AdapterError> {
        self.server.client.get_json_counted(path, query).await
    }

    /// The plays at these positions, oldest first, and how many there are.
    async fn scrobbles(
        &self,
        positions: Range<u64>,
    ) -> Result<(Vec<WireScrobble>, u64), AdapterError> {
        // By ID, the order of recording: new plays come last and move none.
        let query = [
            ("_sort", "id".to_owned()),
            ("_order", "ASC".to_owned()),
            ("_start", positions.start.to_string()),
            ("_end", positions.end.to_string()),
        ];
        let (plays, total) = self.get("api/scrobble", &query).await?;
        let total = total
            .ok_or_else(|| AdapterError::Unknown("the play history has no total".to_owned()))?;
        Ok((plays, total))
    }

    /// Those of `path` with these IDs that the account can see.
    async fn by_id<T: DeserializeOwned>(
        &self,
        path: &str,
        ids: &[String],
    ) -> Result<Vec<T>, AdapterError> {
        let mut query: Vec<_> = ids.iter().map(|id| ("id", id.clone())).collect();
        query.push(("_start", "0".to_owned()));
        query.push(("_end", ids.len().to_string()));
        Ok(self.get(path, &query).await?.0)
    }
}

impl WireSong {
    /// The song as Navidrome describes it to `ListenBrainz`
    /// (`adapters/listenbrainz/agent.go`, `formatListen`), with the single
    /// artists' `MusicBrainz` IDs from `artist_mbid`.
    pub(crate) fn describe(self, artist_mbid: impl Fn(&str) -> Option<String>) -> SongDescription {
        let song = self;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // saturates
        let duration_ms = (song.duration * 1000.0) as u64;
        let artists = song.participants.artist;
        SongDescription {
            artist: song.artist,
            title: song.title,
            album: song.album,
            track_number: u64::try_from(song.track_number).ok(),
            duration_ms: Some(duration_ms),
            recording_mbid: song.mbz_recording_id,
            release_mbid: song.mbz_album_id,
            release_group_mbid: song.mbz_release_group_id,
            artist_mbids: artists
                .iter()
                .map(|artist| artist_mbid(&artist.id))
                .collect(),
            artist_names: artists.into_iter().map(|a| Some(a.name)).collect(),
        }
    }
}

impl PlayHistory for NavidromePlays {
    async fn log_in(
        &mut self,
        username: &str,
        password: &SecretString,
    ) -> Result<(), AdapterError> {
        let found = match self.server.version().await {
            // Only the answer to the login says anything about the login.
            Err(AdapterError::CredentialsInvalid) => Err(AdapterError::Unknown(
                "the server asks for a login before it tells its version".to_owned(),
            )),
            found => found,
        }?;
        let min = MIN_VERSION.max(DESCRIPTOR.min_version);
        if found < min {
            return Err(AdapterError::VersionUnsupported { found, min });
        }
        let client = &self.server.client;
        let body = LoginBody {
            username,
            password: password.expose_secret(),
        };
        let reply: LoginReply = client
            .post_json_sensitive("auth/login", &body, true)
            .await?;
        client.set_session_token(&reply.token)
    }

    async fn plays(&mut self, before: Option<PlayCursor>) -> Result<PlayPage, AdapterError> {
        let changed =
            || AdapterError::Unknown("the play history changed while it was read".to_owned());
        let end = match before {
            Some(cursor) => cursor.position,
            None => self.scrobbles(0..1).await?.1,
        };
        let start = end.saturating_sub(PLAYS);
        // With the last play of the page before: if it is not in its place,
        // plays before it were deleted (Navidrome forgets the plays of files
        // it purges), and others moved out of reach.
        let overlap = u64::from(before.is_some());
        let mut plays = if end == 0 {
            Vec::new()
        } else {
            self.scrobbles(start..end + overlap).await?.0
        };
        if plays.len() as u64 != end - start + overlap
            || !plays.is_sorted_by(|a, b| a.id < b.id)
            || before.is_some_and(|cursor| plays.pop().map(|p| p.id) != Some(cursor.play_id))
        {
            return Err(changed());
        }
        Ok(PlayPage {
            total: end,
            next: plays
                .first()
                .filter(|_| start > 0)
                .map(|oldest| PlayCursor {
                    position: start,
                    play_id: oldest.id,
                }),
            plays: plays
                .into_iter()
                .rev()
                .map(|play| RecordedPlay {
                    song_id: play.media_file_id,
                    played_at: play.submission_time,
                })
                .collect(),
        })
    }

    async fn songs(&mut self, ids: &[String]) -> Result<HashMap<String, Song>, AdapterError> {
        let mut found = HashMap::new();
        for ids in ids.chunks(IDS) {
            let songs: Vec<WireSong> = self.by_id("api/song", ids).await?;
            if self.artists.len() > MAX_ARTISTS {
                self.artists.clear();
            }
            let unknown: BTreeSet<String> = songs
                .iter()
                .flat_map(|song| &song.participants.artist)
                .map(|artist| artist.id.clone())
                .filter(|id| !self.artists.contains_key(id))
                .collect();
            let unknown: Vec<String> = unknown.into_iter().collect();
            for ids in unknown.chunks(IDS) {
                let artists: Vec<WireArtist> = self.by_id("api/artist", ids).await?;
                self.artists.extend(ids.iter().map(|id| (id.clone(), None)));
                self.artists
                    .extend(artists.into_iter().map(|a| (a.id, a.mbz_artist_id)));
            }
            for song in songs {
                let id = song.id.clone();
                let mbid = |id: &str| self.artists.get(id).cloned().flatten();
                if let Ok(song) = song.describe(mbid).clean() {
                    found.insert(id, song);
                }
            }
        }
        Ok(found)
    }
}
