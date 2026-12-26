//! Personal playlists from what a member heard and what the household owns.
//! Pure logic: no IO, no clock, no database.
//!
//! The tracks become a [`Library`] once, a member's plays a [`History`] once,
//! and [`build`] makes of them one mix of a [`Family`]. Every family goes
//! through the same steps:
//!
//! candidates → filter → score → quotas → order → title and reasons
//!
//! What differs is a value, the family's recipe. Where it is known how the
//! chosen tracks sound, [`Mix::order_by_sound`] then puts similar ones next to
//! each other. The same input and the same seed give the same mix. No `Debug`
//! output names a song, an artist or a track.
//!
//! The mixes for an occasion need to know how the household's songs sound
//! ([`Library::with_sounds`]): [`Occasions`] tells which ones go with it.

mod around;
mod artists;
mod candidates;
mod corners;
mod for_occasion;
mod history;
mod library;
mod never_heard;
mod occasions;
mod order;
mod pipeline;
mod recipe;
mod seed;
mod statements;
mod title;

pub use around::{MIN_CENTRE_PLAYS, MIN_CENTRE_SONGS, MIN_TOGETHER, NoLead};
pub use history::{History, MIN_ARTISTS, MIN_PLAYS, PartOfDay, Play};
pub use library::Library;
pub use occasions::{Fit, Measured, Occasion, Occasions, TooLittleMeasured};
pub use pipeline::{Edition, Editions, Kept, Mix, Outcome, Pick, Withdrawn, build, build_anew};
pub use recipe::{Family, MAX_TRACKS, MIN_TRACKS, Slot};
pub use statements::{Artist, ArtistKey, Left, MIN_LEFT, Phase, left_of};
pub use title::{About, Name, Names, Period, Reason};

/// Raised with every change that gives another mix for the same input. What the
/// member said about artists is input, like their plays.
pub const ENGINE_VERSION: u32 = 3;
