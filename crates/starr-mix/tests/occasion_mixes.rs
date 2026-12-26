//! The mixes to wind down, for a party and for sport, with invented names
//! only.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::{HashMap, HashSet};

use common::{DAY, HOUR, World, at, built, dull, edition, played, tracks};
use starr_core::language::Language;
use starr_mix::{
    About, Family, Kept, MIN_TRACKS, Measured, Mix, Occasion, Outcome, Play, Reason,
    TooLittleMeasured, Withdrawn, build_anew,
};

const NOW: &str = "2026-12-18T09:00:00Z"; // a Friday

const OCCASIONS: [Occasion; 3] = [Occasion::WindDown, Occasion::Party, Occasion::Sport];

/// Tracks per artist: of ten, the first goes with winding down, the second
/// with a party and the third with sport.
const EACH: i64 = 10;
const ARTISTS: i64 = 200;

fn artist_of(track: i64) -> i64 {
    (track - 1) / EACH
}

fn kind_of(track: i64) -> i64 {
    (track - 1) % EACH
}

fn place(occasion: Occasion) -> i64 {
    match occasion {
        Occasion::WindDown => 0,
        Occasion::Party => 1,
        Occasion::Sport => 2,
    }
}

/// The track of an artist for the occasion.
fn fit(artist: i64, occasion: Occasion) -> i64 {
    artist * EACH + place(occasion) + 1
}

/// Two hundred artists, each with a track for every occasion. The later the
/// artist, the better their tracks fit. The others are too long for one.
fn household() -> World {
    let mut world = World::new("UTC", ARTISTS, EACH);
    for (track, song) in &mut world.tracks {
        if kind_of(*track) > 2 {
            song.duration_ms = Some(16 * 60_000);
        }
    }
    for (track, _) in &world.tracks {
        let how_well = 1.0 + f32::from(u8::try_from(artist_of(*track)).unwrap()) / 1_000.0;
        let mut sound = Measured {
            wind_down: -1.0,
            ..dull(*track)
        };
        match kind_of(*track) {
            0 => sound.wind_down = how_well,
            1 => (sound.party, sound.bpm) = (how_well, Some(120.0)),
            2 => (sound.sport, sound.bpm) = (how_well, Some(160.0)),
            _ => sound.wind_down = 0.0,
        }
        world.sounds.push(sound);
    }
    world
}

/// The member played everything by the first `artists` that goes with no
/// occasion, and of the first `known` what does.
fn member(artists: i64, known: i64) -> World {
    let mut world = household();
    for artist in 0..artists {
        for n in 3..EACH {
            world.play(artist * EACH + n + 1, 3, at(NOW) - 200 * DAY, 20 * DAY);
        }
    }
    for artist in 0..known {
        for occasion in OCCASIONS {
            world.play(fit(artist, occasion), 5, at(NOW) - 100 * DAY, 10 * DAY);
        }
    }
    world
}

fn known(world: &World, mix: &Mix) -> usize {
    let heard: HashSet<i64> = world.plays.iter().map(|play| play.track).collect();
    tracks(mix).iter().filter(|t| heard.contains(t)).count()
}

#[test]
fn only_songs_that_fit_get_in_whatever_the_member_plays() {
    let mut world = member(100, 60);
    // What they play day and night fits nothing.
    world.play(8, 500, at(NOW) - 30 * DAY, HOUR);
    for occasion in OCCASIONS {
        let mix = world.mix(Family::Occasion(occasion), &[], at(NOW));
        assert_eq!(mix.tracks.len(), 40);
        for track in tracks(&mix) {
            assert_eq!(kind_of(track), place(occasion), "{occasion:?}: {track}");
        }
    }
}

#[test]
fn what_the_member_plays_comes_first_and_says_how_often() {
    let world = member(100, 60);
    for occasion in OCCASIONS {
        let mix = world.mix(Family::Occasion(occasion), &[], at(NOW));
        assert_eq!(known(&world, &mix), 40);
        for pick in &mix.tracks {
            let last = at(NOW) - 60 * DAY;
            assert_eq!(pick.reason, Reason::PlayedLast { plays: 5, last });
        }
    }
}

/// Of the songs played equally often, those that fit best are drawn more.
#[test]
fn of_songs_played_alike_the_ones_that_fit_better_come_more_often() {
    let world = member(200, 200);
    let mut better = 0;
    for seed in 0..100 {
        let family = Family::Occasion(Occasion::Party);
        let mix = built(world.build(family, &[], at(NOW), seed));
        let picked = tracks(&mix);
        better += picked.iter().filter(|t| artist_of(**t) >= 100).count();
    }
    assert!(better > 2_400, "{better} of 4000");
}

/// Of the songs that fit alike, those played more are drawn more.
#[test]
fn of_songs_that_fit_alike_the_ones_played_more_come_more_often() {
    let mut world = member(100, 100);
    for sound in &mut world.sounds {
        sound.party = sound.party.min(1.0);
    }
    for artist in 0..50 {
        let track = fit(artist, Occasion::Party);
        world.play(track, 40, at(NOW) - 50 * DAY, DAY);
    }
    let mut more = 0;
    for seed in 0..100 {
        let family = Family::Occasion(Occasion::Party);
        let mix = built(world.build(family, &[], at(NOW), seed));
        more += tracks(&mix).iter().filter(|t| artist_of(**t) < 50).count();
    }
    assert!(more > 2_600, "{more} of 4000");
}

#[test]
fn at_most_half_is_new_to_the_member_and_by_artists_they_play() {
    // Twelve songs they know, and of 88 artists they play the one that fits
    // is new to them.
    let world = member(100, 12);
    for occasion in OCCASIONS {
        let mix = world.mix(Family::Occasion(occasion), &[], at(NOW));
        assert_eq!((mix.tracks.len(), known(&world, &mix)), (24, 12));
        for pick in &mix.tracks {
            assert!(artist_of(pick.track) < 100);
            let expected = if artist_of(pick.track) < 12 {
                Reason::PlayedLast {
                    plays: 5,
                    last: at(NOW) - 60 * DAY,
                }
            } else {
                Reason::ArtistPlayed { plays: 21 }
            };
            assert_eq!(pick.reason, expected);
        }
        let ends = [mix.tracks[0], mix.tracks[23]].map(|pick| artist_of(pick.track) < 12);
        assert_eq!(ends, [true, true]);
    }
}

/// An artist they play comes before one only the genre is known of, and one
/// nothing is known of does not come at all.
#[test]
fn strangers_come_only_by_what_the_member_plays() {
    let mut world = member(100, 12);
    for (track, _) in &world.tracks {
        let genre = if artist_of(*track) < 150 {
            "Rock"
        } else {
            "Polka"
        };
        world.genres.push((*track, vec![genre.to_owned()]));
    }
    let (mut theirs, mut by_genre) = (0, 0);
    for seed in 0..50 {
        let family = Family::Occasion(Occasion::Sport);
        for pick in built(world.build(family, &[], at(NOW), seed)).tracks {
            match (pick.reason, artist_of(pick.track)) {
                (Reason::PlayedLast { .. }, 0..12) => {}
                (Reason::ArtistPlayed { .. }, 12..100) => theirs += 1,
                (Reason::GenrePlayed { .. }, 100..150) => by_genre += 1,
                other => panic!("{other:?}"),
            }
        }
    }
    // Per song: 88 by artists they play, 50 by others.
    assert!(theirs * 50 > by_genre * 88 * 3, "{theirs}, {by_genre}");
    assert!(by_genre > 0);
}

/// Skipped at once, it is neither a song they play nor one they never heard.
#[test]
fn a_song_only_skipped_stays_out() {
    let mut world = member(100, 60);
    for artist in 60..100 {
        world.plays.push(Play {
            streamed_ms: Some(4_000),
            ..played(at(NOW) - DAY, fit(artist, Occasion::Party))
        });
    }
    let mix = world.mix(Family::Occasion(Occasion::Party), &[], at(NOW));
    assert!(tracks(&mix).iter().all(|track| artist_of(*track) < 60));
}

#[test]
fn three_songs_of_an_artist_at_most() {
    let mut world = member(100, 60);
    // All that fits is by thirty artists.
    for (track, song) in &mut world.tracks {
        if kind_of(*track) < 3 {
            song.artist = format!("Artist {}", artist_of(*track) % 30);
        }
    }
    for occasion in OCCASIONS {
        let mix = world.mix(Family::Occasion(occasion), &[], at(NOW));
        let mut of_artist: HashMap<i64, usize> = HashMap::new();
        for track in tracks(&mix) {
            *of_artist.entry(artist_of(track) % 30).or_default() += 1;
        }
        assert!(of_artist.values().all(|n| *n <= 3), "{of_artist:?}");
    }
}

/// The weeks after `first`, each on Monday morning: how many songs of the
/// week before each edition holds, and its length.
fn weeks(world: &World, family: Family, weeks: i64) -> Vec<(usize, usize)> {
    let mut editions = vec![edition(&world.mix(family, &[], at(NOW)), at(NOW))];
    let monday = at("2026-12-21T00:00:00Z");
    (0..weeks)
        .map(|week| {
            let now = monday + week * 7 * DAY;
            let before: HashSet<i64> = editions.last().unwrap().tracks.iter().copied().collect();
            let mix = built(world.build(family, &editions, now, week.cast_unsigned()));
            editions.push(edition(&mix, now));
            let again = tracks(&mix).iter().filter(|t| before.contains(t)).count();
            (again, mix.tracks.len())
        })
        .collect()
}

#[test]
fn a_new_one_comes_on_monday_with_at_most_a_third_again() {
    // Many songs they know, or few.
    for known in [100, 60, 45, 30] {
        let world = member(150, known);
        for occasion in OCCASIONS {
            let family = Family::Occasion(occasion);
            assert_eq!(
                family.renewed_at(&world.zone, at(NOW)),
                at("2026-12-21T00:00:00Z")
            );
            let first = edition(&world.mix(family, &[], at(NOW)), at(NOW));
            let sunday = world.build(family, &[first], at("2026-12-20T23:59:59Z"), 2);
            assert_eq!(sunday, Outcome::Leave(Kept::Current));
            for (again, length) in weeks(&world, family, 8) {
                assert!(again * 3 <= length, "{known}: {again} of {length}");
            }
        }
    }
}

/// So few songs they know that a third is not enough: another mix all the
/// same, half of it new.
#[test]
fn with_very_few_songs_the_mix_still_changes() {
    for known in [10, 18] {
        let world = member(150, known);
        for (again, length) in weeks(&world, Family::Occasion(Occasion::Party), 6) {
            assert!(length >= MIN_TRACKS);
            assert!(again * 2 <= length, "{known}: {again} of {length}");
        }
    }
}

const OTHERS: [Family; 4] = [
    Family::OnRepeat,
    Family::YourDay,
    Family::NeverHeard,
    Family::AroundArtist,
];

#[test]
fn without_enough_sounds_there_is_none_and_it_says_so() {
    let mut world = member(100, 60);
    // Nothing but the occasions goes by the sounds.
    let others = |world: &World| OTHERS.map(|family| world.build(family, &[], at(NOW), 1));
    let before = others(&world);
    let songs = 2_000;
    for measured in [999, 0] {
        world.sounds.truncate(measured);
        for occasion in OCCASIONS {
            let outcome = world.build(Family::Occasion(occasion), &[], at(NOW), 1);
            let why = TooLittleMeasured { measured, songs };
            assert_eq!(why.needed(), 1_000);
            assert_eq!(
                outcome,
                Outcome::Withdraw(Withdrawn::TooLittleMeasured(why))
            );
        }
        assert_eq!(others(&world), before);
    }
}

#[test]
fn too_few_songs_that_fit_say_so() {
    // Nine songs they know, and as many new ones at most.
    let world = member(40, 9);
    let outcome = world.build(Family::Occasion(Occasion::Party), &[], at(NOW), 1);
    let (found, needed) = (19, MIN_TRACKS);
    assert_eq!(
        outcome,
        Outcome::Withdraw(Withdrawn::TooFewTracks { found, needed })
    );
}

/// New albums push the measured share below what it takes, or a song too
/// many is gone: the mix stays for four weeks, and only then goes.
#[test]
fn a_mix_does_not_come_and_go_with_what_is_measured() {
    let world = member(100, 60);
    let family = Family::Occasion(Occasion::Sport);
    let first = [edition(&world.mix(family, &[], at(NOW)), at(NOW))];
    let mut less = world.clone();
    less.sounds.truncate(900);
    let why = TooLittleMeasured {
        measured: 900,
        songs: 2_000,
    };
    let mut fewer = world.clone();
    for sound in &mut fewer.sounds {
        if artist_of(sound.track) >= 9 {
            sound.bpm = None;
        }
    }
    let few = |outcome: &Outcome| match outcome {
        Outcome::Leave(Kept::TooFewTracks { found, .. })
        | Outcome::Withdraw(Withdrawn::TooFewTracks { found, .. }) => *found,
        other => panic!("{other:?}"),
    };
    for days in [4, 14, 28] {
        let now = at(NOW) + days * DAY;
        assert_eq!(
            less.build(family, &first, now, 1),
            Outcome::Leave(Kept::TooLittleMeasured(why))
        );
        let outcome = fewer.build(family, &first, now, 1);
        assert!(matches!(outcome, Outcome::Leave(_)), "{outcome:?}");
        assert_eq!(few(&outcome), 9);
    }
    let later = at(NOW) + 28 * DAY + 1;
    assert_eq!(
        less.build(family, &first, later, 1),
        Outcome::Withdraw(Withdrawn::TooLittleMeasured(why))
    );
    let outcome = fewer.build(family, &first, later, 1);
    assert!(matches!(outcome, Outcome::Withdraw(_)), "{outcome:?}");
    // Enough again, and it is back.
    built(world.build(family, &first, later, 1));
}

/// Another mix before its time needs the sounds like any other.
#[test]
fn it_can_be_built_anew_before_it_is_due() {
    let world = member(100, 60);
    let family = Family::Occasion(Occasion::WindDown);
    let first = [edition(&world.mix(family, &[], at(NOW)), at(NOW))];
    let library = world.library();
    let history = world.history(&library);
    let anew = build_anew(&history, family, common::in_turn(&first), at(NOW) + HOUR, 5);
    assert!(
        tracks(&built(anew))
            .iter()
            .all(|track| kind_of(*track) == 0)
    );
}

#[test]
fn their_names_are_plain_and_what_they_are_about_is_stored() {
    let of = |occasion| About::Occasion {
        occasion,
        songs: 120,
    };
    for (occasion, name, english, german) in [
        (Occasion::WindDown, "wind_down", "Wind down", "Runterkommen"),
        (Occasion::Party, "party", "Party", "Party"),
        (Occasion::Sport, "sport", "Sport", "Sport"),
    ] {
        let about = of(occasion);
        assert_eq!(about.title(Language::English), english);
        assert_eq!(about.title(Language::German), german);
        assert_eq!(Family::Occasion(occasion).as_str(), name);
        assert_eq!(Family::parse(name), Some(Family::Occasion(occasion)));
        let stored = format!(r#"{{"occasion":{{"occasion":"{name}","songs":120}}}}"#);
        assert_eq!(serde_json::to_string(&about).unwrap(), stored);
        assert_eq!(serde_json::from_str::<About>(&stored).unwrap(), about);
    }
    let world = member(100, 60);
    let mix = world.mix(Family::Occasion(Occasion::Party), &[], at(NOW));
    // One of each artist's fits.
    let songs = u32::try_from(ARTISTS).unwrap();
    assert_eq!(
        mix.about,
        About::Occasion {
            occasion: Occasion::Party,
            songs
        }
    );
}

/// Sounds of tracks nobody has any more, or no numbers, change nothing.
#[test]
fn sounds_of_other_tracks_do_not_count() {
    let mut world = member(100, 60);
    let family = Family::Occasion(Occasion::Party);
    let mix = world.mix(family, &[], at(NOW));
    world.sounds.push(Measured {
        party: 9.0,
        ..dull(77_777)
    });
    assert_eq!(world.mix(family, &[], at(NOW)), mix);
}

/// What fits is by few artists, and there is more by them than the limit
/// lets in: the songs they know are not pushed out by new ones.
#[test]
fn many_songs_by_few_artists_leave_room_for_the_known_ones() {
    for (artists, others) in [(4, 8), (5, 6), (5, 10), (6, 10)] {
        // Everything of the first artists fits, and what the member played of
        // them; of the others one song each.
        let mut world = member(100, 0);
        for (sound, (_, song)) in world.sounds.iter_mut().zip(&mut world.tracks) {
            let artist = artist_of(sound.track);
            let fits = artist < artists || (artist < artists + others && kind_of(sound.track) == 1);
            sound.party = if fits { 1.0 } else { 0.0 };
            sound.bpm = Some(120.0);
            if fits {
                song.duration_ms = Some(200_000);
            }
        }
        let theirs = |play: &Play| artist_of(play.track) >= artists || kind_of(play.track) < 6;
        world.plays.retain(theirs);
        for seed in 0..20 {
            let family = Family::Occasion(Occasion::Party);
            let mix = built(world.build(family, &[], at(NOW), seed));
            let known = known(&world, &mix);
            assert_eq!(known, usize::try_from(artists * 3).unwrap(), "{artists}");
        }
    }
}
