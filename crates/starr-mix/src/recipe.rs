//! What makes a family: values for the steps of the one pipeline.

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

/// Enough for a favourite album to show, too few for it to take over.
const PER_ARTIST: usize = 3;

impl Family {
    pub const ALL: [Self; 3] = [Self::OnRepeat, Self::BackThen, Self::YourDay];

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
