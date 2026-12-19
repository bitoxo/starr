//! What Starr accepts as a play of music, wherever it comes from, what a
//! check of a member's past plays found, and the contract of a music server
//! whose recorded plays Starr can read ([`PlayHistory`]).

use std::collections::HashMap;
use std::future::Future;

use chrono::{DateTime, TimeDelta, Utc};
use secrecy::SecretString;
use uuid::Uuid;

use crate::adapters::AdapterError;

/// Longest artist, title or album in characters (classical works with all
/// their performers get long). A longer album counts as missing.
pub const MAX_NAME_CHARS: usize = 500;

/// Longest list of single artists or their IDs. A longer one counts as
/// missing: a choir's members are no reason to lose the play.
const MAX_ARTISTS: usize = 100;

/// Longest list of single artists in characters, all names together.
const MAX_ARTIST_NAMES_CHARS: usize = 2000;

/// 2000-01-01: no play is older, a player without a clock says 1970.
const EARLIEST_PLAY: i64 = 946_684_800;

/// How far ahead the sender's clock may be.
const MAX_CLOCK_AHEAD: TimeDelta = TimeDelta::hours(1);

/// How long after a member asked Spotify for their history Starr asks, once,
/// whether the file has come.
pub const SPOTIFY_REMINDER_AFTER: TimeDelta = TimeDelta::days(7);
/// Heard for less, an entry of a streaming history is stored but is no play
/// in what Starr tells a member about their listening. A music server decides
/// for itself what it reports as a play.
pub const MIN_HEARD_MS: u32 = 30_000;

/// The time of a play from Unix seconds; `None` if it is implausible.
#[must_use]
pub fn play_time(unix_seconds: i64, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(unix_seconds, 0)
        .filter(|at| at.timestamp() >= EARLIEST_PLAY && *at <= now + MAX_CLOCK_AHEAD)
}

/// A song as a player described it, cleaned ([`SongDescription::clean`]). No
/// field is an empty string or zero: what is missing is `None`.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Song {
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
    pub track_number: Option<u32>,
    pub duration_ms: Option<u32>,
    /// `MusicBrainz` IDs, lower case with hyphens.
    pub recording_mbid: Option<String>,
    pub release_mbid: Option<String>,
    pub release_group_mbid: Option<String>,
    /// The single artists and their IDs, each in the order sent, with `None`
    /// in the place of an unusable entry: lists of equal length pair up.
    pub artist_names: Vec<Option<String>>,
    pub artist_mbids: Vec<Option<String>>,
}

/// Names no song: what a member listens to stays out of logs.
impl std::fmt::Debug for Song {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Song(..)")
    }
}

/// A song in a player's words, before cleaning. Plays sent live and plays
/// read from the server's history go through the same cleaning, so that both
/// give the same [`Song`].
#[derive(Clone, Default)]
pub struct SongDescription {
    pub artist: String,
    pub title: String,
    pub album: String,
    pub track_number: Option<u64>,
    pub duration_ms: Option<u64>,
    pub recording_mbid: Option<String>,
    pub release_mbid: Option<String>,
    pub release_group_mbid: Option<String>,
    /// `None` for an entry that is no text.
    pub artist_names: Vec<Option<String>>,
    pub artist_mbids: Vec<Option<String>>,
}

/// Names no song, like [`Song`].
impl std::fmt::Debug for SongDescription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SongDescription(..)")
    }
}

/// Why a description names no song.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnusableSong {
    NoArtist,
    NoTitle,
    /// Artist or title is longer than [`MAX_NAME_CHARS`].
    NameTooLong,
}

impl SongDescription {
    /// The song. Only artist and title are needed; any other detail that is
    /// unusable counts as missing.
    pub fn clean(self) -> Result<Song, UnusableSong> {
        Ok(Song {
            artist: text(&self.artist)?.ok_or(UnusableSong::NoArtist)?,
            title: text(&self.title)?.ok_or(UnusableSong::NoTitle)?,
            album: text(&self.album).unwrap_or_default(),
            track_number: positive(self.track_number),
            duration_ms: positive(self.duration_ms),
            recording_mbid: mbid(self.recording_mbid),
            release_mbid: mbid(self.release_mbid),
            release_group_mbid: mbid(self.release_group_mbid),
            artist_names: artist_names(self.artist_names),
            artist_mbids: list(self.artist_mbids, mbid),
        })
    }
}

/// Trimmed; `None` when nothing is left.
fn text(value: &str) -> Result<Option<String>, UnusableSong> {
    let value = value.trim();
    if value.chars().count() > MAX_NAME_CHARS {
        return Err(UnusableSong::NameTooLong);
    }
    Ok((!value.is_empty()).then(|| value.to_owned()))
}

fn positive(value: Option<u64>) -> Option<u32> {
    u32::try_from(value?).ok().filter(|number| *number > 0)
}

fn mbid(value: Option<String>) -> Option<String> {
    Uuid::parse_str(&value?)
        .ok()
        .map(|id| id.hyphenated().to_string())
}

/// A list about the single artists, cleaned with `entry`. An unusable entry
/// keeps its place, so names and IDs stay side by side.
fn list(
    entries: Vec<Option<String>>,
    entry: fn(Option<String>) -> Option<String>,
) -> Vec<Option<String>> {
    if entries.len() > MAX_ARTISTS {
        return Vec::new();
    }
    entries.into_iter().map(entry).collect()
}

/// All names or, when they are too long together, none.
fn artist_names(entries: Vec<Option<String>>) -> Vec<Option<String>> {
    let names = list(entries, |name| {
        name.map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
    });
    let chars: usize = names.iter().flatten().map(|n| n.chars().count()).sum();
    if chars > MAX_ARTIST_NAMES_CHARS {
        return Vec::new();
    }
    names
}

/// The plays a music server recorded for one of its accounts, read as that
/// account: servers show them to nobody else, not even to their
/// administrator. One value is one session, held in memory only. Reads only.
pub trait PlayHistory: Send {
    /// Make sure the server is new enough, then log in. The password is sent
    /// to no server that cannot do this, and not kept.
    fn log_in(
        &mut self,
        username: &str,
        password: &SecretString,
    ) -> impl Future<Output = Result<(), AdapterError>> + Send;

    /// A page of recorded plays, the one recorded last first; `before` is
    /// [`PlayPage::next`] of the page before it. Plays recorded after the
    /// first page was read are not part of the reading. If it cannot be told
    /// for sure that nothing was left out (plays were deleted meanwhile),
    /// this is an [`AdapterError::Unknown`], and reading starts over.
    fn plays(
        &mut self,
        before: Option<PlayCursor>,
    ) -> impl Future<Output = Result<PlayPage, AdapterError>> + Send;

    /// The songs with these server IDs, as the server describes them in
    /// plays it sends live. One that is gone, hidden from the account or
    /// unusable is missing.
    fn songs(
        &mut self,
        ids: &[String],
    ) -> impl Future<Output = Result<HashMap<String, Song>, AdapterError>> + Send;
}

/// Where the next page of a [`PlayHistory`] begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayCursor {
    /// How many plays were recorded before the last one read.
    pub position: u64,
    /// The server's ID of the last play read.
    pub play_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayPage {
    pub plays: Vec<RecordedPlay>,
    /// How many plays the whole history had when reading began. Only
    /// meaningful on the first page.
    pub total: u64,
    /// `None` when everything was read.
    pub next: Option<PlayCursor>,
}

/// One play as a music server recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedPlay {
    /// The server's ID of the song ([`PlayHistory::songs`]).
    pub song_id: String,
    /// Unix seconds.
    pub played_at: i64,
}

/// Why an import of plays from a music server failed, for the member to act
/// on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportFailure {
    /// The server refused user name or password.
    WrongLogin,
    /// The server lets nobody log in from Starr's address for a moment:
    /// nothing is known about the password.
    LoginLocked,
    Unreachable,
    /// The server is older than what can hand out its history.
    TooOld,
    /// The server has no play of this account. It does not tell whether it
    /// records none or nothing was played yet.
    NoPlays,
    /// The password was used or an hour old when Starr had to log in (again):
    /// it was interrupted, or busy for that long.
    Interrupted,
    /// The server's answers were not the expected ones, or its history kept
    /// changing while it was read.
    UnexpectedAnswer,
}

impl ImportFailure {
    pub const ALL: [Self; 7] = [
        Self::WrongLogin,
        Self::LoginLocked,
        Self::Unreachable,
        Self::TooOld,
        Self::NoPlays,
        Self::Interrupted,
        Self::UnexpectedAnswer,
    ];

    /// Stable name used in the database.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WrongLogin => "wrong_login",
            Self::LoginLocked => "login_locked",
            Self::Unreachable => "unreachable",
            Self::TooOld => "too_old",
            Self::NoPlays => "no_plays",
            Self::Interrupted => "interrupted",
            Self::UnexpectedAnswer => "unexpected_answer",
        }
    }

    /// `None` for one this build does not know.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.as_str() == value)
    }
}

/// What a file of past plays contains, told to the member before anything
/// is imported.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlaySummary {
    /// Plays that can be imported, short ones included.
    pub plays: u64,
    /// Those of `plays` heard for less than 30 seconds.
    pub short_plays: u64,
    pub first_played_at: Option<DateTime<Utc>>,
    pub last_played_at: Option<DateTime<Utc>>,
    pub left_out: LeftOut,
}

/// Entries that are not imported, each counted once.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LeftOut {
    /// Heard in a private session.
    pub private_session: u64,
    /// Podcasts, audiobooks and videos.
    pub not_music: u64,
    /// Without a usable time, artist or title.
    pub incomplete: u64,
    /// Nothing was heard.
    pub not_heard: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn described() -> SongDescription {
        SongDescription {
            artist: " The Placeholders ".into(),
            title: "Blank Page".into(),
            ..SongDescription::default()
        }
    }

    #[test]
    fn unusable_details_of_a_song_count_as_missing() {
        let some = |s: &str| Some(s.to_owned());
        let song = SongDescription {
            album: "x".repeat(MAX_NAME_CHARS + 1),
            track_number: Some(0),
            duration_ms: Some(u64::from(u32::MAX) + 1),
            recording_mbid: some("ABCDEF00-0000-4000-8000-000000000001"),
            release_mbid: some("no id"),
            artist_names: vec![some(" A "), some(" "), None],
            artist_mbids: vec![some(""), some("00000000000040008000000000000002")],
            ..described()
        }
        .clean()
        .unwrap();
        assert_eq!(
            (&*song.artist, &*song.title),
            ("The Placeholders", "Blank Page")
        );
        assert_eq!(
            (song.album, song.track_number, song.duration_ms),
            (None, None, None)
        );
        assert_eq!(
            song.recording_mbid.as_deref(),
            Some("abcdef00-0000-4000-8000-000000000001")
        );
        assert_eq!(song.release_mbid, None);
        assert_eq!(song.artist_names, [some("A"), None, None]);
        assert_eq!(
            song.artist_mbids,
            [None, some("00000000-0000-4000-8000-000000000002")]
        );
        let song = SongDescription {
            artist_names: vec![some("A"); MAX_ARTISTS + 1],
            ..described()
        };
        assert_eq!(song.clean().unwrap().artist_names, []);
    }

    #[test]
    fn a_song_needs_an_artist_and_a_title() {
        let long = "x".repeat(MAX_NAME_CHARS + 1);
        for (artist, title, why) in [
            (" ", "B", UnusableSong::NoArtist),
            ("A", "", UnusableSong::NoTitle),
            ("A", &*long, UnusableSong::NameTooLong),
        ] {
            let song = SongDescription {
                artist: artist.into(),
                title: title.into(),
                ..SongDescription::default()
            };
            assert_eq!(song.clean(), Err(why));
        }
    }

    #[test]
    fn failure_names_round_trip() {
        for failure in ImportFailure::ALL {
            assert_eq!(ImportFailure::parse(failure.as_str()), Some(failure));
        }
        assert_eq!(ImportFailure::parse("nope"), None);
    }

    #[test]
    fn implausible_times_are_no_plays() {
        let now = DateTime::from_timestamp(1_790_000_000, 0).unwrap();
        assert_eq!(play_time(1_790_000_000, now), Some(now));
        assert!(play_time(EARLIEST_PLAY, now).is_some());
        assert!(play_time(1_790_003_600, now).is_some());
        for at in [0, -1, EARLIEST_PLAY - 1, 1_790_003_601, i64::MAX, i64::MIN] {
            assert_eq!(play_time(at, now), None, "{at}");
        }
    }
}
