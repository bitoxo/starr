//! Which of the services an admin runs has an album of the wishlist.
//!
//! One at a time, in the admin's order: whoever says it cannot get the
//! album, or says nothing for a day, passes it on to the next. When all had
//! their turn, the album rests and then starts again with the first, on the
//! same days as an album Lidarr did not find.

use chrono::{DateTime, NaiveDate, Utc};

use crate::requests::{search_day, search_start};

/// What a service may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServiceRole {
    /// Gets albums and brings files.
    Adapter,
    /// Tags and sorts what adapters delivered; there is one at most.
    Sorter,
}

impl ServiceRole {
    /// Stable name used in the database.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Adapter => "adapter",
            Self::Sorter => "sorter",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        [Self::Adapter, Self::Sorter]
            .into_iter()
            .find(|r| r.as_str() == raw)
    }
}

/// In which quality the admin wants music.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum WishedQuality {
    /// The best there is, whatever that is.
    #[default]
    Best,
    /// Lossless, or nothing.
    Lossless,
    /// Compressed, to save space.
    Compact,
}

impl WishedQuality {
    /// Stable name used in the database.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Best => "best",
            Self::Lossless => "lossless",
            Self::Compact => "compact",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        [Self::Best, Self::Lossless, Self::Compact]
            .into_iter()
            .find(|q| q.as_str() == raw)
    }
}

/// Why an adapter no longer has an album.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pass {
    NotFound,
    Unavailable,
    /// What it delivered is only a part of the album.
    Partial,
    /// The sorter sent its delivery back, and not for the first time.
    Returned,
    /// No news for a day.
    Silent,
}

impl Pass {
    pub const ALL: [Self; 5] = [
        Self::NotFound,
        Self::Unavailable,
        Self::Partial,
        Self::Returned,
        Self::Silent,
    ];

    /// Stable name used in the database.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::Unavailable => "unavailable",
            Self::Partial => "partial",
            Self::Returned => "returned",
            Self::Silent => "silent",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == raw)
    }
}

/// What happens next with an album nobody has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// This adapter gets it.
    Offer(i64),
    /// Nobody answered at all, so nobody looked: this one, the first, gets
    /// it again right away.
    StartOver(i64),
    /// All had it, and at least one of them looked.
    Rest {
        /// All of them say that it cannot be had.
        unavailable: bool,
    },
    /// There is no adapter.
    Nobody,
}

/// Whose turn it is. `adapters` are those that take albums, in the admin's
/// order, each with how it passed the album on since the album started with
/// the first.
#[must_use]
pub fn next_turn(adapters: &[(i64, Option<Pass>)]) -> Turn {
    let Some((first, _)) = adapters.first() else {
        return Turn::Nobody;
    };
    if let Some((id, _)) = adapters.iter().find(|(_, pass)| pass.is_none()) {
        return Turn::Offer(*id);
    }
    let all = |wanted| adapters.iter().all(|(_, pass)| *pass == Some(wanted));
    if all(Pass::Silent) {
        return Turn::StartOver(*first);
    }
    Turn::Rest {
        unavailable: all(Pass::Unavailable),
    }
}

/// Until when an album rests that all adapters passed on by `now`: the next
/// of the days on which an album that was not found is searched again.
#[must_use]
pub fn rest_until(
    submitted_at: DateTime<Utc>,
    release_date: Option<NaiveDate>,
    now: DateTime<Utc>,
) -> DateTime<Utc> {
    search_day(search_start(submitted_at, release_date), now)
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;

    use super::*;

    #[test]
    fn names_are_read_back() {
        for pass in Pass::ALL {
            assert_eq!(Pass::parse(pass.as_str()), Some(pass));
        }
        for role in [ServiceRole::Adapter, ServiceRole::Sorter] {
            assert_eq!(ServiceRole::parse(role.as_str()), Some(role));
        }
        assert_eq!((Pass::parse("x"), ServiceRole::parse("x")), (None, None));
    }

    #[test]
    fn an_album_goes_from_one_to_the_next_and_then_rests() {
        use Pass::{NotFound, Partial, Returned, Silent, Unavailable};
        let turn = |passes: &[Option<Pass>]| {
            let adapters: Vec<_> = (10_i64..).zip(passes.iter().copied()).collect();
            next_turn(&adapters)
        };
        assert_eq!(turn(&[]), Turn::Nobody);
        assert_eq!(turn(&[None, None]), Turn::Offer(10));
        for pass in Pass::ALL {
            assert_eq!(turn(&[Some(pass), None]), Turn::Offer(11));
        }
        // One that was added, or moved to the front, gets it first.
        assert_eq!(turn(&[None, Some(NotFound)]), Turn::Offer(10));

        let rest = |unavailable| Turn::Rest { unavailable };
        assert_eq!(turn(&[Some(NotFound)]), rest(false));
        assert_eq!(turn(&[Some(Unavailable), Some(Unavailable)]), rest(true));
        for other in [NotFound, Partial, Returned, Silent] {
            assert_eq!(turn(&[Some(Unavailable), Some(other)]), rest(false));
        }
        // Silence alone says nothing about the album.
        assert_eq!(turn(&[Some(Silent), Some(Silent)]), Turn::StartOver(10));
    }

    #[test]
    fn an_album_rests_until_the_next_day_of_the_search_schedule() {
        let start = DateTime::UNIX_EPOCH + TimeDelta::days(20_000);
        let rest = |days, minutes| {
            let now = start + TimeDelta::days(days) + TimeDelta::minutes(minutes);
            (rest_until(start, None, now) - start).num_days()
        };
        let found: Vec<i64> = [0, 1, 3, 7, 14, 30, 60, 90].map(|day| rest(day, 5)).into();
        assert_eq!(found, [1, 3, 7, 14, 30, 60, 90, 120]);
        // Two slow adapters take days; missed ones are not made up for.
        assert_eq!(rest(2, 0), 3);
        // Counted from the release, if that is later.
        let released = (start + TimeDelta::days(10)).date_naive();
        let now = start + TimeDelta::days(10) + TimeDelta::hours(2);
        assert_eq!(
            rest_until(start, Some(released), now),
            start + TimeDelta::days(11)
        );
    }
}
