//! What a member says about an artist in their mixes.
//!
//! - **Not this artist:** no song they are credited on is in a mix,
//!   whoever else is ([`Library::without`]).
//! - **That was a phase** ([`Phase`]): what the member played of them up to
//!   that moment no longer counts
//!   ([`crate::History::with_phases`]). It bans nothing: a song can still be
//!   in a mix because of anything else.
//!
//! An artist is who the library's tracks credit ([`Library::credited`]), so
//! "A & B" is one or two as in the mixes themselves. Statements outlive the
//! library they were made in, whose tracks may come to be credited in
//! another way. So one about "A" also holds for an act with A in its name,
//! and one about the act "A & B", where no track lists it as one artist any
//! more, for the songs by both.

use serde::{Deserialize, Serialize};

use crate::library::Library;
use crate::pipeline::Edition;
use crate::title::About;

/// With fewer tracks left there is nothing of the mix the member knows:
/// another one takes its place at once.
pub const MIN_LEFT: usize = 5;

/// What an artist is told apart by, however a track writes them.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ArtistKey(pub Vec<String>);

/// An artist a track credits.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artist {
    pub key: ArtistKey,
    /// As the household's tracks write it.
    pub name: String,
}

/// An artist the member had a phase with, until then (Unix seconds).
#[derive(Clone, PartialEq, Eq)]
pub struct Phase {
    pub artist: ArtistKey,
    pub until: i64,
}

/// Names no artist: what a member listens to stays out of logs.
macro_rules! nameless_debug {
    ($($type:ident),+) => {$(
        impl std::fmt::Debug for $type {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($type), "(..)"))
            }
        }
    )+};
}
nameless_debug!(ArtistKey, Artist, Phase);

/// What is left of an edition without the artists the member wants in no
/// mix ([`Library::without`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Left {
    /// Without their songs, in the same order, and not named after them.
    pub edition: Edition,
    /// Nothing was taken away.
    whole: bool,
    /// Tracks left that the library has.
    present: usize,
    /// The mix was around one of them.
    lead_gone: bool,
}

impl Left {
    /// The edition is as it was.
    #[must_use]
    pub const fn is_whole(&self) -> bool {
        self.whole
    }

    /// Enough is left for it to stay the mix the member knows.
    #[must_use]
    pub const fn is_enough(&self) -> bool {
        self.whole || (!self.lead_gone && self.present >= MIN_LEFT)
    }

    /// Something is left that can stay if there is no other mix.
    #[must_use]
    pub const fn is_better_than_none(&self) -> bool {
        self.whole || (!self.lead_gone && self.present > 0)
    }
}

/// What is left of an edition in a library [without](Library::without) some
/// artists.
#[must_use]
pub fn left_of(library: &Library, edition: &Edition) -> Left {
    let song = |track: &i64| library.song_of(*track).map(|song| library.song(song));
    let mut left = edition.clone();
    left.tracks
        .retain(|track| song(track).is_none_or(|song| !song.unwanted));
    let mut lead_gone = false;
    match &mut left.about {
        About::YourMix { artists, .. } => artists.0.retain(|name| !library.is_unwanted(name)),
        About::AroundArtist { artist, .. } => lead_gone = library.is_unwanted(&artist.0),
        About::OnRepeat { .. }
        | About::BackThen { .. }
        | About::YourDay { .. }
        | About::NeverHeard { .. }
        | About::Occasion { .. } => {}
    }
    Left {
        whole: !lead_gone && left == *edition,
        present: left.tracks.iter().filter_map(song).count(),
        lead_gone,
        edition: left,
    }
}
