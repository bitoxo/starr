//! The `Scan` capability: have a music server look at its files, and tell
//! whether it is still at it. An album is in its list only after a scan that
//! began once the files were in place.
//!
//! Rules every implementation follows:
//! - it starts scans and reads how they go; no setting of the server changes;
//! - only what is new or changed is scanned, never everything from scratch;
//! - whoever starts one asks first: on some servers a second call breaks off
//!   the scan under way, or queues another one.

use std::future::Future;

use chrono::{DateTime, TimeDelta, Utc};

use crate::adapters::{AdapterError, Probe};

/// How a server is with its scans.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanState {
    /// One runs, or waits for its turn, whoever started it.
    pub running: bool,
    /// The last one broke off or ended with an error, where the server says
    /// so. Never while one runs.
    pub failed: bool,
    /// When the last one of the whole server began, if it ended well and none
    /// runs now, by the server's clock; `None` where it does not say.
    pub last_began: Option<DateTime<Utc>>,
}

/// A server that scans its files on demand.
pub trait Scan: Probe {
    /// How scans of `libraries` (IDs as [`MediaLibrary::id`]), or of all of
    /// the server, are going.
    ///
    /// [`MediaLibrary::id`]: crate::library::MediaLibrary::id
    fn scan_state(
        &self,
        libraries: &[String],
    ) -> impl Future<Output = Result<ScanState, AdapterError>> + Send;

    /// Start a scan of `libraries`, or of everything where the server holds
    /// nothing but music. It has only been asked for when this returns: a
    /// server that is idle right after may not have begun.
    fn start_scan(
        &self,
        libraries: &[String],
    ) -> impl Future<Output = Result<(), AdapterError>> + Send;
}

/// How long Starr waits for more albums before it asks for a scan.
pub const TOGETHER: TimeDelta = TimeDelta::minutes(1);

/// At most one scan of Starr's in this time, however many albums come.
pub const BETWEEN: TimeDelta = TimeDelta::minutes(5);

/// Files in place for longer than this are no longer a reason to ask: the
/// server took no scan all this time, and admins were told.
pub const TRIED_FOR: TimeDelta = TimeDelta::hours(24);

/// A scan that takes longer is no longer waited for.
pub const WAITED_FOR: TimeDelta = TimeDelta::hours(24);

/// How far the clock of a server may be ahead of Starr's. What it says about
/// its own scans counts only by this margin.
pub const CLOCK_MARGIN: TimeDelta = TimeDelta::minutes(1);

/// What Starr knows of the scans of one music server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanRound {
    /// When Starr last asked for one.
    pub asked_at: Option<DateTime<Utc>>,
    /// The end of that one was not seen yet.
    pub under_way: bool,
    /// Not before this, whatever is to be done.
    pub look_at: Option<DateTime<Utc>>,
    /// Since when an admin waits for one.
    pub wanted_at: Option<DateTime<Utc>>,
}

impl ScanRound {
    /// When there is something to do for this server: to look how its scan is
    /// going, or to ask for one because of files in place since `files_at`
    /// that no scan was asked for yet. `None`: nothing.
    #[must_use]
    pub fn due_at(&self, files_at: Option<DateTime<Utc>>) -> Option<DateTime<Utc>> {
        if self.under_way {
            return self.look_at.or(self.asked_at);
        }
        let reason = files_at.map(|at| at + TOGETHER);
        let since = [reason, self.wanted_at].into_iter().flatten().min()?;
        let allowed = [self.asked_at.map(|at| at + BETWEEN), self.look_at];
        allowed.into_iter().flatten().chain([since]).max()
    }

    /// When Starr asks for the next scan at the earliest, by what is known
    /// now; `None`: there is no reason for one.
    #[must_use]
    pub fn next_scan_at(&self, files_at: Option<DateTime<Utc>>) -> Option<DateTime<Utc>> {
        Self {
            under_way: false,
            ..*self
        }
        .due_at(files_at)
    }
}

/// When to look again at something that began at `since`: soon at first, then
/// after a quarter of the time it has taken, between three seconds and five
/// minutes.
#[must_use]
pub fn look_again(since: DateTime<Utc>, now: DateTime<Utc>) -> DateTime<Utc> {
    now + ((now - since) / 4).clamp(TimeDelta::seconds(3), TimeDelta::minutes(5))
}

/// When to ask again after a server took no scan for files in place since
/// `since`: after five minutes at first, then ever later.
#[must_use]
pub fn try_again(since: DateTime<Utc>, now: DateTime<Utc>) -> DateTime<Utc> {
    now + ((now - since) / 2).max(BETWEEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(minutes: i64) -> DateTime<Utc> {
        DateTime::UNIX_EPOCH + TimeDelta::minutes(minutes)
    }

    #[test]
    fn a_scan_waits_for_more_albums_and_for_the_one_before() {
        let new = ScanRound::default();
        assert_eq!(new.due_at(None), None);
        assert_eq!(new.due_at(Some(after(10))), Some(after(11)));

        let scanned = ScanRound {
            asked_at: Some(after(8)),
            ..new
        };
        assert_eq!(scanned.due_at(None), None);
        assert_eq!(scanned.due_at(Some(after(10))), Some(after(13)));
        assert_eq!(scanned.due_at(Some(after(30))), Some(after(31)));
    }

    #[test]
    fn an_admin_waits_for_no_other_album_but_for_the_limits() {
        let wanted = ScanRound {
            wanted_at: Some(after(10)),
            ..ScanRound::default()
        };
        assert_eq!(wanted.due_at(None), Some(after(10)));
        assert_eq!(wanted.due_at(Some(after(10))), Some(after(10)));
        let early = ScanRound {
            asked_at: Some(after(9)),
            ..wanted
        };
        assert_eq!(early.due_at(None), Some(after(14)));
        let refused = ScanRound {
            look_at: Some(after(20)),
            ..wanted
        };
        assert_eq!(refused.due_at(None), Some(after(20)));
    }

    #[test]
    fn nothing_new_is_asked_while_a_scan_is_under_way() {
        let under_way = ScanRound {
            asked_at: Some(after(8)),
            under_way: true,
            ..ScanRound::default()
        };
        assert_eq!(under_way.due_at(Some(after(9))), Some(after(8)));
        let looked = ScanRound {
            look_at: Some(after(12)),
            wanted_at: Some(after(9)),
            ..under_way
        };
        assert_eq!(looked.due_at(Some(after(9))), Some(after(12)));
        assert_eq!(looked.next_scan_at(None), Some(after(13)));
        assert_eq!(under_way.next_scan_at(None), None);
    }

    #[test]
    fn looks_and_tries_become_rarer() {
        let seconds = |now, since| (look_again(since, now) - now).num_seconds();
        assert_eq!(seconds(after(0), after(0)), 3);
        assert_eq!(seconds(after(4), after(0)), 60);
        assert_eq!(seconds(after(600), after(0)), 300);
        assert_eq!(try_again(after(0), after(1)), after(6));
        assert_eq!(try_again(after(0), after(60)), after(90));
    }
}
