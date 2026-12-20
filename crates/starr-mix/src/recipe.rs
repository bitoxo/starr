//! What makes a family: values for the steps of the one pipeline.

use starr_core::listening::TimeZone;

use crate::history::{DayPart, local, week};

/// Tracks in a mix: two to three hours, longer than most listen in one go.
pub const MAX_TRACKS: usize = 40;

/// With fewer there is no mix: it would be over within the hour, and look
/// like an accident.
pub const MIN_TRACKS: usize = 20;

/// A kind of mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    /// What the member can't stop playing.
    OnRepeat,
    /// One month or year of theirs, another one every week.
    BackThen,
    /// What fits the time of day, four times a day.
    YourDay,
}

pub(crate) struct Recipe {
    pub(crate) source: Source,
    pub(crate) renewal: Renewal,
    /// The most tracks of one artist, however many share the credit.
    pub(crate) per_artist: Option<usize>,
    /// Whether chance has a say in which of the best candidates come first;
    /// without it, only between equals.
    pub(crate) drawn: bool,
}

/// Where a family's candidates come from.
pub(crate) enum Source {
    LatestPlays,
    PastPeriods,
    TimeOfDay,
}

/// When a family's next edition is due.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Renewal {
    /// On Monday.
    Weekly,
    /// With the next part of the day. Such a mix may repeat only a part of
    /// its earlier editions.
    PartOfDay,
}

impl Renewal {
    /// Whether what was built at one time is due for renewal at another.
    pub(crate) fn is_due(self, zone: &TimeZone, built_at: i64, now: i64) -> bool {
        let (then, now) = (local(zone, built_at), local(zone, now));
        match self {
            Self::Weekly => week(then.date()) != week(now.date()),
            Self::PartOfDay => DayPart::of(then) != DayPart::of(now),
        }
    }
}

/// Every time zone's clocks differ from UTC by a multiple of this (a few did
/// not a century ago), so parts of the day and weeks begin on one.
const QUARTER_HOUR: i64 = 15 * 60;

/// Enough of them for a week in which the clocks were set back.
const QUARTERS: i64 = 8 * 24 * 4;

/// Enough for a favourite album to show, too few for it to take over.
const PER_ARTIST: usize = 3;

impl Family {
    pub const ALL: [Self; 3] = [Self::OnRepeat, Self::BackThen, Self::YourDay];

    /// Its name where it is stored; never change one.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OnRepeat => "on_repeat",
            Self::BackThen => "back_then",
            Self::YourDay => "your_day",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|family| family.as_str() == name)
    }

    /// When an edition built at `built_at` is due for renewal by the clock of
    /// `zone` (Unix seconds).
    #[must_use]
    pub fn renewed_at(self, zone: &TimeZone, built_at: i64) -> i64 {
        let renewal = self.recipe().renewal;
        let first = (built_at.div_euclid(QUARTER_HOUR) + 1) * QUARTER_HOUR;
        (0..QUARTERS)
            .map(|quarter| first + quarter * QUARTER_HOUR)
            .find(|at| renewal.is_due(zone, built_at, *at))
            .unwrap_or(first + QUARTERS * QUARTER_HOUR)
    }

    pub(crate) const fn recipe(self) -> Recipe {
        match self {
            Self::OnRepeat => Recipe {
                source: Source::LatestPlays,
                renewal: Renewal::Weekly,
                // Who plays seven songs of one artist all week is to see it.
                per_artist: None,
                drawn: false,
            },
            Self::BackThen => Recipe {
                source: Source::PastPeriods,
                renewal: Renewal::Weekly,
                per_artist: Some(PER_ARTIST),
                drawn: false,
            },
            Self::YourDay => Recipe {
                source: Source::TimeOfDay,
                renewal: Renewal::PartOfDay,
                per_artist: Some(PER_ARTIST),
                drawn: true,
            },
        }
    }
}
