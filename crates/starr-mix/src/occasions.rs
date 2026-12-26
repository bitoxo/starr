//! Which songs of a household go with an occasion, by how they sound: the
//! same for every member, whatever they play.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::library::{Library, OwnedSong};

/// Among so many percent of the measured songs that score best is a song that
/// fits.
const BEST_PERCENT: usize = 15;

/// What a party dances to, in beats per minute.
const PARTY_BPM: RangeInclusive<f32> = 110.0..=137.0;

/// Steps and pedals, in beats per minute. Half of it is the same to run to:
/// one step on every half beat.
const SPORT_BPM: RangeInclusive<f32> = 138.0..=185.0;

/// Shorter ones are interludes, longer ones carry an occasion alone.
const LENGTH_MS: RangeInclusive<u32> = 90_000..=15 * 60_000;

/// "Among the best" says something once half of the songs are measured, or so
/// many.
const ENOUGH_SONGS: usize = 1_000;

/// What a mix can be for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Occasion {
    WindDown,
    Party,
    Sport,
}

/// What was measured of a track. The scores say how well it goes with each
/// occasion and can be compared between tracks, not between occasions.
#[derive(Clone, Copy, PartialEq)]
pub struct Measured {
    pub track: i64,
    pub wind_down: f32,
    pub party: f32,
    pub sport: f32,
    /// Beats per minute, if it has a beat.
    pub bpm: Option<f32>,
}

/// Names no track, like [`Library`].
impl std::fmt::Debug for Measured {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Measured(..)")
    }
}

/// A song that goes with an occasion.
#[derive(Clone, Copy, PartialEq)]
pub struct Fit {
    /// The copy that goes into a mix. If it was not measured itself, another
    /// copy of the song was.
    pub track: i64,
    /// Its place among all measured songs, from 1 for the best down to more
    /// than 0; equals follow each other by track.
    pub score: f64,
}

impl Fit {
    /// Its place among those that could fit at all: from 1 for the best down
    /// to more than 0.
    pub(crate) fn place(&self) -> f64 {
        #[allow(clippy::cast_precision_loss)] // a percentage
        let best = BEST_PERCENT as f64 / 100.0;
        1.0 - (1.0 - self.score) / best
    }
}

/// Names no track, like [`Library`].
impl std::fmt::Debug for Fit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Fit({})", self.score)
    }
}

/// Too few songs are measured to say which are among the best.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooLittleMeasured {
    pub measured: usize,
    /// All the household has.
    pub songs: usize,
}

impl TooLittleMeasured {
    /// So many measured songs are enough.
    #[must_use]
    pub fn needed(self) -> usize {
        self.songs.div_ceil(2).clamp(1, ENOUGH_SONGS)
    }
}

/// The songs of a household that go with each occasion, the best first.
#[derive(Clone, PartialEq)]
pub struct Occasions {
    wind_down: Vec<Fit>,
    party: Vec<Fit>,
    sport: Vec<Fit>,
}

/// Names no track, like [`Library`].
impl std::fmt::Debug for Occasions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (wind_down, party) = (self.wind_down.len(), self.party.len());
        let sport = self.sport.len();
        write!(f, "Occasions({wind_down}, {party} and {sport} songs)")
    }
}

impl Occasions {
    /// Of the household whose tracks `library` holds; `measured` in any order.
    /// Tracks it does not have are left out, and scores that are no numbers
    /// count as not measured.
    ///
    /// Songs are counted, not tracks: one that is also on ten samplers would
    /// take eleven of the best places and pull the mean its way, and a mix
    /// holds it once. The songs a member wants in no mix count as the
    /// household's, but do not fit.
    pub fn of(
        library: &Library,
        measured: impl IntoIterator<Item = Measured>,
    ) -> Result<Self, TooLittleMeasured> {
        let songs = heard(library, measured);
        let too_little = TooLittleMeasured {
            measured: songs.len(),
            songs: library.song_count(),
        };
        if songs.len() < too_little.needed() {
            return Err(too_little);
        }
        let party = Spread::of(songs.iter().map(|song| song.sound.party));
        let sport = Spread::of(songs.iter().map(|song| song.sound.sport));
        // Of equals it is a party.
        let is_party = |sound: &Measured| party.place(sound.party) >= sport.place(sound.sport);
        let is_run = |bpm| SPORT_BPM.contains(&bpm) || SPORT_BPM.contains(&(bpm * 2.0));
        Ok(Self {
            wind_down: best(&songs, |sound| sound.wind_down, |_| true),
            party: best(
                &songs,
                |sound| sound.party,
                |sound| is_party(sound) && sound.bpm.is_some_and(|bpm| PARTY_BPM.contains(&bpm)),
            ),
            sport: best(
                &songs,
                |sound| sound.sport,
                |sound| !is_party(sound) && sound.bpm.is_some_and(is_run),
            ),
        })
    }

    /// The best first. Party and sport have no song in common.
    #[must_use]
    pub fn fitting(&self, occasion: Occasion) -> &[Fit] {
        match occasion {
            Occasion::WindDown => &self.wind_down,
            Occasion::Party => &self.party,
            Occasion::Sport => &self.sport,
        }
    }
}

/// A measured song.
struct Heard<'a> {
    song: &'a OwnedSong,
    sound: Measured,
}

/// Each measured song once: as the copy that goes into a mix sounds, or else
/// the first of the others that was measured.
fn heard(library: &Library, measured: impl IntoIterator<Item = Measured>) -> Vec<Heard<'_>> {
    let mut sounds: Vec<Option<Measured>> = vec![None; library.song_count()];
    for sound in measured {
        let scores = [sound.wind_down, sound.party, sound.sport];
        let Some(index) = library.song_of(sound.track) else {
            continue;
        };
        if !scores.iter().all(|score| score.is_finite()) {
            continue;
        }
        let place = |track: i64| (track != library.song(index).track, track);
        let known = &mut sounds[index as usize];
        if known.is_none_or(|known| place(sound.track) < place(known.track)) {
            *known = Some(sound);
        }
    }
    let songs = library.songs().zip(sounds);
    songs
        .filter_map(|((_, song), sound)| sound.map(|sound| Heard { song, sound }))
        .collect()
}

/// The songs with the best scores, as far as they may be in a mix and are
/// `right` for the occasion otherwise.
fn best(
    songs: &[Heard<'_>],
    score: impl Fn(&Measured) -> f32,
    right: impl Fn(&Measured) -> bool,
) -> Vec<Fit> {
    let mut ranking: Vec<&Heard<'_>> = songs.iter().collect();
    ranking.sort_unstable_by(|a, b| {
        let by_score = score(&b.sound).total_cmp(&score(&a.sound));
        by_score.then(a.song.track.cmp(&b.song.track))
    });
    #[allow(clippy::cast_precision_loss)] // no household has so many
    let share = |place: usize| (songs.len() - place) as f64 / songs.len() as f64;
    ranking
        .into_iter()
        .take(songs.len() * BEST_PERCENT / 100)
        .enumerate()
        .filter(|(_, heard)| {
            let length = heard.song.duration_ms;
            heard.song.fits && length.is_some_and(|ms| LENGTH_MS.contains(&ms))
        })
        .filter(|(_, heard)| right(&heard.sound))
        .map(|(place, heard)| Fit {
            track: heard.song.track,
            score: share(place),
        })
        .collect()
}

/// Where the scores for one occasion lie, to compare them with another's.
struct Spread {
    mean: f64,
    deviation: f64,
}

impl Spread {
    /// Of 32-bit numbers: in 64 bits their squares and sums stay finite, and
    /// the mean of equal ones is exact.
    fn of(scores: impl Iterator<Item = f32> + Clone) -> Self {
        #[allow(clippy::cast_precision_loss)] // no household has so many
        let count = scores.clone().count().max(1) as f64;
        let mean = scores.clone().map(f64::from).sum::<f64>() / count;
        let squares = scores.map(|score| (f64::from(score) - mean).powi(2));
        Self {
            mean,
            deviation: (squares.sum::<f64>() / count).sqrt(),
        }
    }

    /// How many deviations above the mean; 0 where all are equal.
    fn place(&self, score: f32) -> f64 {
        if self.deviation > 0.0 {
            (f64::from(score) - self.mean) / self.deviation
        } else {
            0.0
        }
    }
}
