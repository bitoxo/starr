//! What makes a family: values for the steps of the one pipeline.

use starr_core::listening::TimeZone;

use crate::corners::CORNERS;
use crate::history::{DayPart, local, week};
use crate::occasions::Occasion;

/// Tracks in a mix: two to three hours, longer than most listen in one go.
pub const MAX_TRACKS: usize = 40;

/// With fewer there is no mix: it would be over within the hour, and look
/// like an accident.
pub const MIN_TRACKS: usize = 20;

/// A kind of mix. One of a kind that has several ("Your mixes") is a
/// family of its own here: each has its own playlist and editions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    /// What the member can't stop playing.
    OnRepeat,
    /// One month or year of theirs, another one every week.
    BackThen,
    /// What fits the time of day, four times a day.
    YourDay,
    /// One corner of their taste, new every day.
    YourMix(Slot),
    /// Songs in the library they never played, another selection every week.
    NeverHeard,
    /// An artist they play a lot and those they play beside them, another
    /// artist every week.
    AroundArtist,
    /// Songs that sound right for an occasion, most of which the member
    /// plays, another selection every week.
    Occasion(Occasion),
}

/// Which of the member's "Your mixes" it is: a corner of their taste keeps
/// its slot from day to day, and so its playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Slot(u8);

impl Slot {
    /// From the first to the last, [`CORNERS`] of them.
    pub const ALL: [Self; CORNERS as usize] = [Self(1), Self(2), Self(3), Self(4), Self(5)];

    /// From 1 to [`CORNERS`].
    #[must_use]
    pub const fn number(self) -> u8 {
        self.0
    }

    #[must_use]
    pub fn of(number: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|slot| slot.0 == number)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Recipe {
    pub(crate) source: Source,
    /// Loved, neglected and new songs in fixed shares
    /// ([`crate::corners::SHARES`]); otherwise familiar ones first.
    pub(crate) quotas: bool,
    pub(crate) renewal: Renewal,
    /// The most tracks of one artist, however many share the credit.
    pub(crate) per_artist: Option<usize>,
    /// Whether chance has a say in which of the best candidates come first;
    /// without it, only between equals.
    pub(crate) drawn: bool,
    /// Whether an edition may repeat only a third of the one before
    /// ([`Renewal::PartOfDay`] has rules of its own).
    pub(crate) fresh: bool,
}

/// Where a family's candidates come from.
#[derive(Clone, Copy)]
pub(crate) enum Source {
    LatestPlays,
    PastPeriods,
    TimeOfDay,
    /// The corner of the member's taste that belongs to the slot.
    Corner(Slot),
    /// Songs never played.
    NeverHeard,
    /// One artist the member plays a lot, and those played beside them.
    AroundArtist,
    /// Songs that go with an occasion.
    Occasion(Occasion),
}

/// When a family's next edition is due.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Renewal {
    /// On Monday.
    Weekly,
    /// With the next part of the day. Such a mix may repeat only a part of
    /// its earlier editions.
    PartOfDay,
    /// With the next day, which begins in the early morning. Such a mix may
    /// repeat only a part of the edition before.
    Daily,
}

impl Renewal {
    /// Whether what was built at one time is due for renewal at another.
    pub(crate) fn is_due(self, zone: &TimeZone, built_at: i64, now: i64) -> bool {
        let (then, now) = (local(zone, built_at), local(zone, now));
        match self {
            Self::Weekly => week(then.date()) != week(now.date()),
            Self::PartOfDay => DayPart::of(then) != DayPart::of(now),
            Self::Daily => DayPart::of(then).day() != DayPart::of(now).day(),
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
    pub const ALL: [Self; 8 + CORNERS as usize] = [
        Self::OnRepeat,
        Self::BackThen,
        Self::YourDay,
        Self::YourMix(Slot(1)),
        Self::YourMix(Slot(2)),
        Self::YourMix(Slot(3)),
        Self::YourMix(Slot(4)),
        Self::YourMix(Slot(5)),
        Self::NeverHeard,
        Self::AroundArtist,
        Self::Occasion(Occasion::WindDown),
        Self::Occasion(Occasion::Party),
        Self::Occasion(Occasion::Sport),
    ];

    /// Its name where it is stored; never change one.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OnRepeat => "on_repeat",
            Self::BackThen => "back_then",
            Self::YourDay => "your_day",
            Self::YourMix(Slot(1)) => "your_mix_1",
            Self::YourMix(Slot(2)) => "your_mix_2",
            Self::YourMix(Slot(3)) => "your_mix_3",
            Self::YourMix(Slot(4)) => "your_mix_4",
            Self::YourMix(_) => "your_mix_5",
            Self::NeverHeard => "never_heard",
            Self::AroundArtist => "around_artist",
            Self::Occasion(Occasion::WindDown) => "wind_down",
            Self::Occasion(Occasion::Party) => "party",
            Self::Occasion(Occasion::Sport) => "sport",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|family| family.as_str() == name)
    }

    /// Whether its editions are to be kept after a week: those that go round
    /// what they are about ("Back then" round periods, "Around an artist"
    /// round artists) choose the next by when each was last shown.
    #[must_use]
    pub const fn keeps_earlier(self) -> bool {
        matches!(self, Self::BackThen | Self::AroundArtist)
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
                quotas: false,
                renewal: Renewal::Weekly,
                // Who plays seven songs of one artist all week is to see it.
                per_artist: None,
                drawn: false,
                fresh: false,
            },
            Self::BackThen => Recipe {
                source: Source::PastPeriods,
                quotas: false,
                renewal: Renewal::Weekly,
                per_artist: Some(PER_ARTIST),
                drawn: false,
                fresh: false,
            },
            Self::YourDay => Recipe {
                source: Source::TimeOfDay,
                quotas: false,
                renewal: Renewal::PartOfDay,
                per_artist: Some(PER_ARTIST),
                drawn: true,
                fresh: false,
            },
            Self::YourMix(slot) => Recipe {
                source: Source::Corner(slot),
                quotas: true,
                renewal: Renewal::Daily,
                per_artist: Some(PER_ARTIST),
                drawn: true,
                fresh: true,
            },
            // A week to listen: what the member did not take to comes again
            // only in part, and what they played is no longer in it.
            Self::NeverHeard => Recipe {
                source: Source::NeverHeard,
                quotas: true,
                renewal: Renewal::Weekly,
                per_artist: Some(PER_ARTIST),
                drawn: true,
                fresh: true,
            },
            // The limit per artist holds for all but the artist the mix is
            // around ([`crate::around::CENTRE_IN`]). Another artist each
            // week: the tracks change with them.
            Self::AroundArtist => Recipe {
                source: Source::AroundArtist,
                quotas: true,
                renewal: Renewal::Weekly,
                per_artist: Some(PER_ARTIST),
                drawn: true,
                fresh: false,
            },
            // What the member plays comes first; what they do not know fills
            // the mix up.
            Self::Occasion(occasion) => Recipe {
                source: Source::Occasion(occasion),
                quotas: false,
                renewal: Renewal::Weekly,
                per_artist: Some(PER_ARTIST),
                drawn: true,
                fresh: true,
            },
        }
    }
}
