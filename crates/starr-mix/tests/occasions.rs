//! Which songs go with an occasion.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::{HashMap, HashSet};

use common::{Dice, song};
use starr_core::plays::Song;
use starr_mix::Occasion::{Party, Sport, WindDown};
use starr_mix::{ArtistKey, Fit, Library, Measured, Occasion, Occasions, TooLittleMeasured};

const ALL: [Occasion; 3] = [WindDown, Party, Sport];

fn track(id: i64) -> (i64, Song) {
    (id, song(&format!("Artist {id}"), &format!("Track {id}")))
}

fn lasting(id: i64, duration_ms: Option<u32>) -> (i64, Song) {
    let (id, song) = track(id);
    (
        id,
        Song {
            duration_ms,
            ..song
        },
    )
}

fn library(tracks: &[(i64, Song)]) -> Library {
    Library::new(tracks.iter().map(|(id, song)| (*id, song)))
}

/// Goes with nothing in particular.
fn dull(track: i64) -> Measured {
    Measured {
        track,
        wind_down: 0.0,
        party: 0.0,
        sport: 0.0,
        bpm: Some(100.0),
    }
}

fn ids(fits: &[Fit]) -> Vec<i64> {
    fits.iter().map(|fit| fit.track).collect()
}

/// The tracks of 1 to 100 that fit, where the first ones are as given and the
/// others go with nothing.
fn fitting(occasion: Occasion, first: &[Measured]) -> Vec<i64> {
    let tracks: Vec<_> = (1..=100).map(track).collect();
    fitting_of(&tracks, occasion, first)
}

fn fitting_of(tracks: &[(i64, Song)], occasion: Occasion, first: &[Measured]) -> Vec<i64> {
    let given: HashSet<i64> = first.iter().map(|sound| sound.track).collect();
    let others = tracks.iter().map(|(id, _)| dull(*id));
    let others = others.filter(|sound| !given.contains(&sound.track));
    let sounds = first.iter().copied().chain(others);
    let found = Occasions::of(&library(tracks), sounds).unwrap();
    ids(found.fitting(occasion))
}

#[test]
fn the_best_fifteen_percent_fit_the_best_first() {
    // A place of its own for each, in an order that is not theirs.
    let place = |id: i64| u8::try_from(id * 43 % 101).unwrap();
    let sounds = (1..=100).map(|id| Measured {
        wind_down: -f32::from(place(id)),
        ..dull(id)
    });
    let tracks: Vec<_> = (1..=100).map(track).collect();
    let found = Occasions::of(&library(&tracks), sounds).unwrap();
    let mut expected: Vec<i64> = (1..=100).collect();
    expected.sort_by_key(|id| place(*id));
    let fits = found.fitting(WindDown);
    assert_eq!(ids(fits), expected[..15]);
    assert!((fits[0].score - 1.0).abs() < 1e-9);
    assert!((fits[14].score - 0.86).abs() < 1e-9);
}

/// By their number, so that it is always the same ones.
#[test]
fn equals_are_told_apart_by_track() {
    let tracks: Vec<_> = (1..=100).map(track).collect();
    for backwards in [false, true] {
        let mut sounds: Vec<_> = (1..=100).map(dull).collect();
        if backwards {
            sounds.reverse();
        }
        let found = Occasions::of(&library(&tracks), sounds).unwrap();
        let expected: Vec<i64> = (1..=15).collect();
        assert_eq!(ids(found.fitting(WindDown)), expected);
    }
}

#[test]
fn party_and_sport_have_a_tempo_and_wind_down_has_none() {
    let bpm = [
        None,
        Some(f32::NAN),
        Some(0.0),
        Some(68.9),
        Some(69.0),
        Some(92.5),
        Some(92.6),
        Some(109.9),
        Some(110.0),
        Some(137.0),
        Some(137.5),
        Some(138.0),
        Some(185.0),
        Some(185.1),
    ];
    let with = |good: &dyn Fn(Measured) -> Measured| -> Vec<Measured> {
        let sounds = (1..).zip(bpm);
        sounds
            .map(|(id, bpm)| Measured {
                bpm,
                ..good(dull(id))
            })
            .collect()
    };
    let party = with(&|sound| Measured {
        party: 1.0,
        ..sound
    });
    assert_eq!(fitting(Party, &party), [9, 10]);
    let sport = with(&|sound| Measured {
        sport: 1.0,
        ..sound
    });
    assert_eq!(fitting(Sport, &sport), [5, 6, 12, 13]);
    let calm = with(&|sound| Measured {
        wind_down: 1.0,
        ..sound
    });
    assert_eq!(fitting(WindDown, &calm)[..14], (1..=14).collect::<Vec<_>>());
}

/// A song that is more of the other is neither, for its tempo is wrong there.
#[test]
fn a_song_is_for_party_or_sport_whichever_stands_out_more() {
    // Party scores lie ten times as far apart as those for sport.
    let sound = |track, party, sport, bpm| Measured {
        party,
        sport,
        bpm: Some(bpm),
        ..dull(track)
    };
    let sounds = [
        sound(1, 20.0, 1.0, 120.0),
        sound(2, 10.0, 2.0, 120.0),
        sound(3, 20.0, 1.0, 150.0),
        sound(4, 10.0, 2.0, 150.0),
    ];
    assert_eq!(fitting(Party, &sounds), [1]);
    assert_eq!(fitting(Sport, &sounds), [4]);

    // Nor does it count that all score higher for one of them.
    let tracks: Vec<_> = (1..=100).map(track).collect();
    for (more_party, more_sport) in [(1_000.0, 0.0), (0.0, 1_000.0)] {
        let all = sounds.into_iter().chain((5..=100).map(dull));
        let all = all.map(|sound| Measured {
            party: sound.party + more_party,
            sport: sound.sport + more_sport,
            ..sound
        });
        let found = Occasions::of(&library(&tracks), all).unwrap();
        assert_eq!(ids(found.fitting(Party)), [1]);
        assert_eq!(ids(found.fitting(Sport)), [4]);
    }
}

#[test]
fn a_song_that_fits_lasts_from_ninety_seconds_to_a_quarter_of_an_hour() {
    let lengths = [
        None,
        Some(0),
        Some(89_999),
        Some(90_000),
        Some(900_000),
        Some(900_001),
    ];
    let mut tracks: Vec<_> = (1..).zip(lengths).map(|(id, ms)| lasting(id, ms)).collect();
    tracks.extend((7..=100).map(track));
    let good = |bpm: f32| -> Vec<Measured> {
        let good = |id| Measured {
            wind_down: 1.0,
            party: f32::from(bpm < 138.0),
            sport: f32::from(bpm >= 138.0),
            bpm: Some(bpm),
            ..dull(id)
        };
        (1..=6).map(good).collect()
    };
    assert_eq!(fitting_of(&tracks, WindDown, &good(120.0))[..2], [4, 5]);
    assert_eq!(fitting_of(&tracks, Party, &good(120.0)), [4, 5]);
    assert_eq!(fitting_of(&tracks, Sport, &good(150.0)), [4, 5]);
}

/// Copies are as long as each other, or they would be two songs.
#[test]
fn the_length_of_a_song_can_come_from_another_copy() {
    let calmest = |lengths: [Option<u32>; 2]| {
        let mut tracks: Vec<_> = (1..=100).map(track).collect();
        for ((_, copy), duration_ms) in tracks.iter_mut().zip(lengths) {
            *copy = Song {
                duration_ms,
                ..song("Artist 1", "Track 1")
            };
        }
        let good = Measured {
            wind_down: 1.0,
            ..dull(1)
        };
        fitting_of(&tracks, WindDown, &[good])[0]
    };
    assert_eq!(calmest([None, Some(200_000)]), 1);
    assert_eq!(calmest([None, Some(1_000_000)]), 3);
    assert_eq!(calmest([None, None]), 3);
}

#[test]
fn too_little_measured_is_an_answer_of_its_own() {
    let found = |songs: i64, measured: i64| {
        let tracks: Vec<_> = (1..=songs).map(track).collect();
        let found = Occasions::of(&library(&tracks), (1..=measured).map(dull));
        found.map(|found| found.fitting(WindDown).len())
    };
    let too_little = |measured, songs| Err(TooLittleMeasured { measured, songs });
    assert_eq!(found(100, 49), too_little(49, 100));
    assert_eq!(found(100, 50), Ok(7));
    assert_eq!(found(101, 50), too_little(50, 101));
    assert_eq!(found(3_000, 999), too_little(999, 3_000));
    assert_eq!(found(3_000, 1_000), Ok(150));
    assert_eq!(found(0, 0), too_little(0, 0));
    assert_eq!(found(1, 0), too_little(0, 1));
    // One is not among the best 15 % of one.
    assert_eq!(found(1, 1), Ok(0));
}

/// A song that is also on ten samplers is one of the best once, not eleven
/// times, and is measured once one copy is.
#[test]
fn copies_of_a_song_count_once() {
    // Tracks 1 to 11 are copies of one song, which leaves 90.
    let mut tracks: Vec<_> = (1..=100).map(track).collect();
    for (_, copy) in &mut tracks[..11] {
        *copy = song("Artist 1", "Track 1");
    }
    let good = |id, wind_down| Measured {
        wind_down,
        ..dull(id)
    };
    let sounds = (1..=100).map(|id| good(id, if id <= 11 { 1.0 } else { 0.0 }));
    let found = Occasions::of(&library(&tracks), sounds).unwrap();
    let expected: Vec<i64> = [1].into_iter().chain(12..24).collect();
    assert_eq!(ids(found.fitting(WindDown)), expected);

    // Its first copy speaks for it, or the first of those that are measured.
    let of_copies = |copies: &[Measured]| {
        let others = (12..=100).map(|id| good(id, 0.5));
        let sounds = copies.iter().copied().chain(others);
        let found = Occasions::of(&library(&tracks), sounds).unwrap();
        found.fitting(WindDown)[0].track == 1
    };
    assert!(of_copies(&[good(3, 0.0), good(1, 1.0)]));
    assert!(!of_copies(&[good(3, 1.0), good(1, 0.0)]));
    assert!(of_copies(&[good(5, 0.0), good(3, 1.0)]));

    let too_little = Occasions::of(&library(&tracks), (1..=50).map(dull));
    let expected = TooLittleMeasured {
        measured: 40,
        songs: 90,
    };
    assert_eq!(too_little, Err(expected));
}

/// What nobody can have measured, and tracks the library does not have.
#[test]
fn damaged_scores_count_as_not_measured() {
    let tracks: Vec<_> = (1..=100).map(track).collect();
    let mut sounds: Vec<_> = (1..=52).map(dull).collect();
    sounds[0].party = f32::NAN;
    sounds[1].sport = f32::INFINITY;
    sounds[2].wind_down = f32::NEG_INFINITY;
    sounds.extend((200..300).map(dull));
    let expected = TooLittleMeasured {
        measured: 49,
        songs: 100,
    };
    let found = Occasions::of(&library(&tracks), sounds.iter().copied());
    assert_eq!(found, Err(expected));
    // Large, but numbers.
    sounds[0].party = f32::MAX;
    sounds[1].sport = f32::MIN;
    let found = Occasions::of(&library(&tracks), sounds).unwrap();
    assert_eq!(found.fitting(WindDown).len(), 7);
}

/// Another member's household is the same: what is among its best does not
/// change with whom a member wants in no mix.
#[test]
fn the_songs_of_an_unwanted_artist_leave_no_room_for_others() {
    let tracks: Vec<_> = (1..=100).map(track).collect();
    let unwanted = ArtistKey(vec!["artist 1".into()]);
    let library = library(&tracks).without([&unwanted]);
    let found = Occasions::of(&library, (1..=100).map(dull)).unwrap();
    let expected: Vec<i64> = (2..=15).collect();
    assert_eq!(ids(found.fitting(WindDown)), expected);
}

/// Over invented households with copies, gaps, equal and damaged scores.
#[test]
fn every_song_that_fits_keeps_all_rules() {
    let mut fitted = [0; 3];
    for seed in 0..300 {
        let mut dice = Dice(seed);
        let count = dice.roll(500);
        let songs = 1 + dice.roll(500);
        // Few steps make many equals.
        let steps = [2, 20, 10_000][usize::try_from(dice.roll(3)).unwrap()];
        let mut owned = Vec::new();
        let mut sounds = Vec::new();
        for id in 1..=count {
            let number = dice.roll(songs);
            let length = (dice.roll(10) > 0).then(|| u32::try_from(dice.roll(1_000_000)).unwrap());
            let copy = song("Artist", &format!("Track {number}"));
            owned.push((
                id,
                Song {
                    duration_ms: length,
                    ..copy
                },
            ));
            let mut score = || {
                #[allow(clippy::cast_precision_loss)]
                let score = dice.roll(steps) as f32 / 100.0;
                if dice.roll(100) == 0 { f32::NAN } else { score }
            };
            let (wind_down, party, sport) = (score(), score(), score());
            #[allow(clippy::cast_precision_loss)]
            let bpm = (dice.roll(10) > 0).then(|| 60.0 + dice.roll(1_400) as f32 / 10.0);
            if dice.roll(4) > 0 {
                sounds.push(Measured {
                    track: id,
                    wind_down,
                    party,
                    sport,
                    bpm,
                });
            }
        }
        let library = library(&owned);
        let found = Occasions::of(&library, sounds.iter().copied());
        dice.shuffle(&mut sounds);
        assert_eq!(found, Occasions::of(&library, sounds.iter().copied()));
        let found = match found {
            Ok(found) => found,
            Err(TooLittleMeasured { measured, songs }) => {
                assert!(measured == 0 || (measured * 2 < songs && measured < 1_000));
                continue;
            }
        };

        let lengths: HashMap<i64, Option<u32>> = owned
            .iter()
            .map(|(id, song)| (*id, song.duration_ms))
            .collect();
        let numbers = |s: &&Measured| {
            [s.wind_down, s.party, s.sport]
                .iter()
                .all(|v| v.is_finite())
        };
        let measured = sounds.iter().filter(numbers);
        let tempos: HashMap<i64, Option<f32>> = measured.map(|s| (s.track, s.bpm)).collect();
        let party: HashSet<i64> = ids(found.fitting(Party)).into_iter().collect();
        assert!(ids(found.fitting(Sport)).iter().all(|t| !party.contains(t)));
        for (occasion, fitted) in ALL.into_iter().zip(&mut fitted) {
            let fits = found.fitting(occasion);
            *fitted += fits.len();
            assert!(fits.len() * 100 <= sounds.len() * 15);
            let different: HashSet<i64> = ids(fits).into_iter().collect();
            assert_eq!(different.len(), fits.len());
            assert!(fits.windows(2).all(|pair| pair[0].score > pair[1].score));
            for fit in fits {
                assert!(fit.score > 0.85 && fit.score <= 1.0, "{fit:?}");
                if let Some(length) = lengths[&fit.track] {
                    assert!((90_000..=900_000).contains(&length), "{length}");
                }
                // If not this copy, another one was measured.
                let Some(bpm) = tempos.get(&fit.track) else {
                    continue;
                };
                let right = |bpm: f32| match occasion {
                    WindDown => true,
                    Party => (110.0..=137.0).contains(&bpm),
                    Sport => [bpm, bpm * 2.0].iter().any(|b| (138.0..=185.0).contains(b)),
                };
                assert!(occasion == WindDown || bpm.is_some_and(right), "{bpm:?}");
            }
        }
    }
    assert!(fitted.iter().all(|fitted| *fitted > 100), "{fitted:?}");
}
