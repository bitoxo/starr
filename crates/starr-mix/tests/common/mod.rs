//! Invented households and histories.
#![allow(dead_code, clippy::unwrap_used)]

use starr_core::listening::TimeZone;
use starr_core::plays::Song;
use starr_mix::{Edition, Editions, Family, History, Library, Measured, Mix, Outcome, Play, build};

pub const HOUR: i64 = 3_600;
pub const DAY: i64 = 24 * HOUR;

pub fn song(artist: &str, title: &str) -> Song {
    Song {
        artist: artist.into(),
        title: title.into(),
        album: None,
        track_number: None,
        duration_ms: Some(200_000),
        recording_mbid: None,
        release_mbid: None,
        release_group_mbid: None,
        artist_names: Vec::new(),
        artist_mbids: Vec::new(),
    }
}

pub fn played(at: i64, track: i64) -> Play {
    Play {
        at,
        track,
        streamed_ms: None,
    }
}

/// Unix seconds of a time written as `2026-03-29T01:00:00Z`.
pub fn at(time: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(time)
        .unwrap()
        .timestamp()
}

/// What the household owns and one member heard.
#[derive(Clone)]
pub struct World {
    pub zone: TimeZone,
    pub tracks: Vec<(i64, Song)>,
    pub plays: Vec<Play>,
    /// The genres of tagged tracks.
    pub genres: Vec<(i64, Vec<String>)>,
    /// How the measured tracks sound.
    pub sounds: Vec<Measured>,
}

/// How a track sounds that goes with no occasion.
pub fn dull(track: i64) -> Measured {
    Measured {
        track,
        wind_down: 0.0,
        party: 0.0,
        sport: 0.0,
        bpm: Some(100.0),
    }
}

impl World {
    /// `artists` with `each` tracks: track 1 to `each` are by the first.
    pub fn new(zone: &str, artists: i64, each: i64) -> Self {
        let tracks = (0..artists * each).map(|n| {
            let artist = format!("Artist {}", n / each);
            (n + 1, song(&artist, &format!("Track {n}")))
        });
        Self {
            zone: TimeZone::parse(zone).unwrap(),
            tracks: tracks.collect(),
            plays: Vec::new(),
            genres: Vec::new(),
            sounds: Vec::new(),
        }
    }

    pub fn play(&mut self, track: i64, times: i64, first: i64, every: i64) {
        self.plays
            .extend((0..times).map(|n| played(first + n * every, track)));
    }

    /// The last of `editions` is the current one.
    pub fn build(&self, family: Family, editions: &[Edition], now: i64, seed: u64) -> Outcome {
        let editions = in_turn(editions);
        build(&self.history(&self.library()), family, editions, now, seed)
    }

    pub fn library(&self) -> Library {
        Library::new(self.tracks.iter().map(|(id, song)| (*id, song)))
            .with_genres(
                self.genres
                    .iter()
                    .map(|(id, genres)| (*id, genres.as_slice())),
            )
            .with_sounds(self.sounds.iter().copied())
    }

    pub fn history<'a>(&'a self, library: &'a Library) -> History<'a> {
        History::new(library, &self.zone, self.plays.iter().copied())
    }

    pub fn mix(&self, family: Family, editions: &[Edition], now: i64) -> Mix {
        built(self.build(family, editions, now, 1))
    }
}

pub fn in_turn(editions: &[Edition]) -> Editions<'_> {
    let (current, earlier) = editions.split_last().unzip();
    Editions {
        current,
        earlier: earlier.unwrap_or_default(),
        beside: &[],
        closed: &[],
    }
}

#[track_caller]
pub fn built(outcome: Outcome) -> Mix {
    match outcome {
        Outcome::Build(mix) => mix,
        other => panic!("{other:?}"),
    }
}

pub fn edition(mix: &Mix, built_at: i64) -> Edition {
    Edition {
        built_at,
        about: mix.about.clone(),
        tracks: tracks(mix),
    }
}

pub fn tracks(mix: &Mix) -> Vec<i64> {
    mix.tracks.iter().map(|pick| pick.track).collect()
}

/// Numbers that look random and are the same every time.
pub struct Dice(pub u64);

impl Dice {
    /// From 0 to below `sides`.
    pub fn roll(&mut self, sides: i64) -> i64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        i64::try_from(self.0 >> 33).unwrap() % sides
    }

    /// Small numbers come up much more often.
    pub fn favour(&mut self, sides: i64) -> i64 {
        self.roll(sides).min(self.roll(sides)).min(self.roll(sides))
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.roll(i64::try_from(i).unwrap() + 1);
            items.swap(i, usize::try_from(j).unwrap());
        }
    }
}
