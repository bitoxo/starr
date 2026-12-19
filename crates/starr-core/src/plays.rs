//! What Starr accepts as a play of music, wherever it comes from, and what
//! a check of a member's past plays found.

use chrono::{DateTime, TimeDelta, Utc};

/// Longest artist, title or album in characters (classical works with all
/// their performers get long). A longer album counts as missing.
pub const MAX_NAME_CHARS: usize = 500;

/// 2000-01-01: no play is older, a player without a clock says 1970.
const EARLIEST_PLAY: i64 = 946_684_800;

/// How far ahead the sender's clock may be.
const MAX_CLOCK_AHEAD: TimeDelta = TimeDelta::hours(1);

/// The time of a play from Unix seconds; `None` if it is implausible.
#[must_use]
pub fn play_time(unix_seconds: i64, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(unix_seconds, 0)
        .filter(|at| at.timestamp() >= EARLIEST_PLAY && *at <= now + MAX_CLOCK_AHEAD)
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
