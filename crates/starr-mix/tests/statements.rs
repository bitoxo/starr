//! What a member says about artists in their mixes, with invented names
//! only.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::{HashMap, HashSet};

use common::{DAY, Dice, HOUR, World, at, edition, in_turn, played, song, tracks};
use starr_mix::{
    About, ArtistKey, Edition, Editions, Family, History, Kept, Library, MIN_LEFT, MIN_TRACKS, Mix,
    Name, Names, Occasion, Outcome, Phase, Play, Reason, Slot, Withdrawn, build, build_anew,
    left_of,
};

const NOW: &str = "2026-12-18T09:00:00Z"; // a Friday

/// The kinds of mix, each once.
const FAMILIES: [Family; 9] = [
    Family::OnRepeat,
    Family::BackThen,
    Family::YourDay,
    Family::YourMix(Slot::ALL[0]),
    Family::NeverHeard,
    Family::AroundArtist,
    Family::Occasion(Occasion::WindDown),
    Family::Occasion(Occasion::Party),
    Family::Occasion(Occasion::Sport),
];

const ARTISTS: i64 = 40;
/// Of each artist: the last three were never played.
const EACH: i64 = 10;

/// What a mix is made of.
struct Case {
    world: World,
    /// Who is on each track.
    artists: HashMap<i64, Vec<i64>>,
}

/// Forty artists the member plays in sessions, the first ones most, for two
/// years; some tracks have a guest, or are by two of them.
fn case(seed: u64) -> Case {
    let mut dice = Dice(seed);
    let mut world = World::new("UTC", ARTISTS, EACH);
    let mut artists = HashMap::new();
    for (id, song) in &mut world.tracks {
        let own = (*id - 1) / EACH;
        let other = dice.roll(ARTISTS);
        let mut credited = vec![own];
        song.artist = format!("Artist {own}");
        if other != own && dice.roll(4) == 0 {
            credited.push(other);
            match dice.roll(4) {
                0 => song.artist = format!("Artist {own} & Artist {other}"),
                1 => song.artist = format!("ARTIST {own} feat. artist {other}"),
                2 => song.title = format!("{} (feat. Artist {other})", song.title),
                _ => song.artist_names = [own, other].map(|n| Some(format!("Artist {n}"))).into(),
            }
        }
        artists.insert(*id, credited);
        world.genres.push((*id, vec![format!("Genre {}", own % 3)]));
        let mut sound = common::dull(*id);
        match *id % 6 {
            0 => sound.wind_down = 1.0,
            1 => (sound.party, sound.bpm) = (1.0, Some(120.0)),
            2 => (sound.sport, sound.bpm) = (1.0, Some(160.0)),
            _ => {}
        }
        world.sounds.push(sound);
    }
    for day in 1..=300 {
        let from = at(NOW) - day * DAY - 2 * HOUR + dice.roll(4) * 5 * HOUR;
        for n in 0..10 {
            let track = dice.favour(ARTISTS) * EACH + 1 + dice.favour(EACH - 3);
            world.plays.push(played(from + n * 200, track));
        }
    }
    Case { world, artists }
}

/// The key of "Artist n", as a track of theirs has it.
fn key(library: &Library, artist: i64) -> ArtistKey {
    named(library, &format!("Artist {artist}"))
}

fn named(library: &Library, name: &str) -> ArtistKey {
    let mut credited = (1..1_000).flat_map(|track| library.credited(track));
    credited.find(|artist| artist.name == name).unwrap().key
}

fn mix_of(outcome: Outcome) -> Option<Mix> {
    match outcome {
        Outcome::Build(mix) => Some(mix),
        _ => None,
    }
}

/// Whoever a member wants in no mix is in none, neither as a guest nor as
/// one of two, and nothing is named after them or around them; the rest is
/// a mix like any other.
#[test]
fn not_this_artist_holds_in_every_family() {
    let mut made: HashMap<Family, usize> = HashMap::new();
    let mut would_be = 0;
    for seed in 0..8 {
        let case = case(seed);
        // The most played, and one played now and then.
        let unwanted = [i64::try_from(seed).unwrap() % 4, 12];
        let is_theirs = |track: &i64| case.artists[track].iter().any(|a| unwanted.contains(a));
        let library = case.world.library();
        let keys = unwanted.map(|artist| key(&library, artist));
        let before = case.world.history(&library);
        let without = case.world.library().without(&keys);
        let history = case.world.history(&without);
        for family in FAMILIES {
            let build =
                |history| mix_of(build(history, family, Editions::default(), at(NOW), seed));
            would_be +=
                usize::from(build(&before).is_some_and(|m| tracks(&m).iter().any(is_theirs)));
            let Some(mix) = build(&history) else {
                continue;
            };
            *made.entry(family).or_default() += 1;
            assert!(!tracks(&mix).iter().any(is_theirs), "{family:?} {seed}");
            assert!(mix.tracks.len() >= MIN_TRACKS);
            let named = match &mix.about {
                About::YourMix { artists, .. } => artists.0.clone(),
                About::AroundArtist { artist, .. } => vec![artist.0.clone()],
                _ => Vec::new(),
            };
            for artist in unwanted {
                assert!(!named.contains(&format!("Artist {artist}")), "{family:?}");
            }
            assert_eq!(build(&history), Some(mix), "{family:?}: another mix");
        }
    }
    for family in FAMILIES {
        assert!(made.get(&family) >= Some(&6), "{made:?}");
    }
    assert!(would_be > 25, "{would_be}");
}

#[test]
fn without_a_statement_nothing_changes() {
    let case = case(3);
    let library = case.world.library();
    let plain = case.world.history(&library);
    let without = case.world.library().without(&[]);
    let plays = case.world.plays.iter().copied();
    let told = History::with_phases(&without, &case.world.zone, plays, &[]);
    for family in Family::ALL {
        let of = |history| build(history, family, Editions::default(), at(NOW), 5);
        assert_eq!(of(&plain), of(&told), "{family:?}");
    }
}

/// How often the reason says that something was played; 0 for a song that
/// was not.
fn plays_in(reason: Reason) -> u32 {
    match reason {
        Reason::PlayedSince { plays, .. }
        | Reason::PlayedIn { plays, .. }
        | Reason::PlayedAt { plays, .. }
        | Reason::PlayedLast { plays, .. }
        | Reason::Beside { plays, .. } => plays,
        Reason::ArtistPlayedAt { .. }
        | Reason::ArtistPlayed { .. }
        | Reason::GuestPlayed { .. }
        | Reason::GenrePlayed { .. } => 0,
    }
}

/// After "That was a phase" no old play of the artist is a reason for
/// anything, and no song from that time comes as one never heard. The mixes
/// are those of a member who never played them, but for that.
#[test]
fn a_phase_ends_in_every_family() {
    let mut built: HashMap<Family, usize> = HashMap::new();
    for seed in 0..8 {
        let case = case(seed);
        let phase = i64::try_from(seed).unwrap() % 4;
        let library = case.world.library();
        let phases = [Phase {
            artist: key(&library, phase),
            until: at(NOW),
        }];
        let plays = case.world.plays.iter().copied();
        let history = History::with_phases(&library, &case.world.zone, plays, &phases);
        let heard: HashSet<i64> = case.world.plays.iter().map(|play| play.track).collect();
        for family in FAMILIES {
            let outcome = build(&history, family, Editions::default(), at(NOW), seed);
            let Some(mix) = mix_of(outcome) else { continue };
            *built.entry(family).or_default() += 1;
            for pick in &mix.tracks {
                if case.artists[&pick.track].contains(&phase) {
                    assert_eq!(plays_in(pick.reason), 0, "{family:?} {seed}");
                    assert!(!heard.contains(&pick.track), "{family:?} {seed}");
                }
            }
            if let About::AroundArtist { artist, .. } = &mix.about {
                assert_ne!(artist.0, format!("Artist {phase}"));
            }
        }
    }
    for family in FAMILIES {
        assert!(built.get(&family) >= Some(&6), "{built:?}");
    }
}

/// Plays from then on count again: what is played anew is in the mixes, with
/// the new plays alone.
#[test]
fn what_is_played_after_a_phase_counts() {
    let mut case = case(1);
    let until = at(NOW) - 10 * DAY;
    // A play at the very second still is one of the phase.
    case.world.plays.retain(|play| play.at <= until);
    case.world.plays.push(played(until, 1));
    for n in 0..40 {
        case.world.play(1, 1, until + 1 + n * 5 * HOUR, 0);
        case.world.play(2, 1, until + 300 + n * 5 * HOUR, 0);
    }
    let library = case.world.library();
    let phases = [Phase {
        artist: key(&library, 0),
        until,
    }];
    let plays = case.world.plays.iter().copied();
    let history = History::with_phases(&library, &case.world.zone, plays, &phases);
    let mix = mix_of(build(
        &history,
        Family::OnRepeat,
        Editions::default(),
        at(NOW),
        1,
    ))
    .unwrap();
    let theirs: HashMap<i64, u32> = mix
        .tracks
        .iter()
        .filter(|pick| case.artists[&pick.track].contains(&0))
        .map(|pick| (pick.track, plays_in(pick.reason)))
        .collect();
    assert_eq!(theirs, HashMap::from([(1, 40), (2, 40)]));
}

/// A song of the phase that was only skipped then is known as well.
#[test]
fn a_song_skipped_in_a_phase_is_not_never_heard() {
    let mut case = case(2);
    for track in 1..=EACH {
        case.world.plays.push(Play {
            at: at(NOW) - 300 * DAY,
            track,
            streamed_ms: Some(2_000),
        });
    }
    // And they play the artist again.
    for n in 0..30 {
        case.world.play(1, 1, at(NOW) - 2 * DAY + n * 200, 0);
    }
    let library = case.world.library();
    let phases = [Phase {
        artist: key(&library, 0),
        until: at(NOW) - 100 * DAY,
    }];
    let plays = case.world.plays.iter().copied();
    let history = History::with_phases(&library, &case.world.zone, plays, &phases);
    for seed in 0..20 {
        let outcome = build(
            &history,
            Family::NeverHeard,
            Editions::default(),
            at(NOW),
            seed,
        );
        let mix = mix_of(outcome).unwrap();
        assert!(tracks(&mix).iter().all(|track| *track > EACH), "{seed}");
    }
}

/// With the plays of a phase gone there can be too few for any mix.
#[test]
fn a_phase_can_leave_too_little() {
    let mut world = World::new("UTC", 30, 5);
    for track in 1..=150 {
        world.play(track, 1, at(NOW) - 40 * DAY + track * 200, 0);
    }
    world.play(1, 100, at(NOW) - 20 * DAY, 200);
    let library = world.library();
    let phases = [Phase {
        artist: key(&library, 0),
        until: at(NOW),
    }];
    let plays = world.plays.iter().copied();
    let history = History::with_phases(&library, &world.zone, plays, &phases);
    let too_little = Withdrawn::TooLittleHeard {
        plays: 145,
        artists: 29,
    };
    let outcome = build(&history, Family::OnRepeat, Editions::default(), at(NOW), 1);
    assert_eq!(outcome, Outcome::Withdraw(too_little));
}

/// "Lorem & Ipsum" is one act where the server lists them as one, and
/// written in whatever way.
#[test]
fn an_act_of_two_is_told_from_its_members_as_in_the_mixes() {
    let duo = |title: &str, artist: &str, listed: &[&str]| {
        let mut song = song(artist, title);
        song.artist_names = listed.iter().map(|name| Some((*name).to_owned())).collect();
        song
    };
    let act = "Lorem & Ipsum";
    let songs = [
        duo("1", act, &[act]),
        duo("2", "LOREM and ipsum feat. Dolor", &[]),
        duo("3", "Dolor", &["Dolor"]),
        duo("4 (feat. Lorem & Ipsum)", "Dolor", &[]),
        duo("5", "Sit", &[]),
    ];
    let library = |songs: &[starr_core::plays::Song]| Library::new((1..).zip(songs));
    let out = |library: Library, artist: &ArtistKey| -> Vec<i64> {
        let library = library.without([artist]);
        let all = Edition {
            built_at: 0,
            about: About::NeverHeard { songs: 1, plays: 1 },
            tracks: (1..=5).collect(),
        };
        let left = left_of(&library, &all).edition.tracks;
        (1..=5).filter(|track| !left.contains(track)).collect()
    };
    let names = |track| -> Vec<String> {
        let credited = library(&songs).credited(track);
        credited.into_iter().map(|artist| artist.name).collect()
    };
    assert_eq!(names(2), [act, "Dolor"]);
    assert_eq!(names(99), [] as [&str; 0]);
    let whole = named(&library(&songs), act);
    let dolor = named(&library(&songs), "Dolor");
    assert_eq!(out(library(&songs), &whole), [1, 2, 4]);
    assert_eq!(out(library(&songs), &dolor), [2, 3, 4]);

    // Later the server lists the act nowhere as one: it still holds.
    let mut apart = songs.clone();
    apart[0].artist_names = Vec::new();
    assert_eq!(library(&apart).credited(1).len(), 2);
    assert_eq!(out(library(&apart), &whole), [1, 2, 4]);
    // One of two alone is not the act.
    apart[4] = song("Lorem", "5");
    assert_eq!(out(library(&apart), &whole), [1, 2, 4]);
    // A statement about one of them, made while they were known alone, holds
    // for the act after that, too.
    let lorem = named(&library(&apart), "Lorem");
    assert_eq!(out(library(&songs), &lorem), [1, 2, 4]);
    // Nobody is nobody.
    assert_eq!(out(library(&songs), &ArtistKey(Vec::new())), [] as [i64; 0]);
}

fn an_edition(about: About, tracks: impl Iterator<Item = i64>) -> Edition {
    Edition {
        built_at: at(NOW) - HOUR,
        about,
        tracks: tracks.collect(),
    }
}

#[test]
fn what_is_left_of_an_edition_keeps_its_order_and_its_time() {
    // Artist n has the tracks 5n + 1 to 5n + 5.
    let library = World::new("UTC", 10, 5).library();
    let (one, two) = (key(&library, 0), key(&library, 1));
    let library = library.without([&one, &two]);
    let repeat = || About::OnRepeat { since: 0, plays: 9 };

    let untouched = an_edition(repeat(), 11..=12);
    let left = left_of(&library, &untouched);
    assert!(left.is_whole() && left.is_enough());
    assert_eq!(left.edition, untouched);

    let some = an_edition(repeat(), [30, 1, 11, 7, 25, 12, 13, 2].into_iter());
    let left = left_of(&library, &some);
    assert!(!left.is_whole() && left.is_enough());
    assert_eq!(left.edition.tracks, [30, 11, 25, 12, 13]);
    assert_eq!(left.edition.tracks.len(), MIN_LEFT);
    assert_eq!(left.edition.built_at, some.built_at);

    // Tracks the library lost do not count, but stay.
    let few = an_edition(repeat(), [900, 1, 11, 25, 12, 13].into_iter());
    let left = left_of(&library, &few);
    assert!(!left.is_enough() && left.is_better_than_none());
    assert_eq!(left.edition.tracks, [900, 11, 25, 12, 13]);
    let none = an_edition(repeat(), [900, 1, 6].into_iter());
    let left = left_of(&library, &none);
    assert!(!left.is_enough() && !left.is_better_than_none());

    // Around one of them, nothing of it can stay.
    let around = |name: &str| About::AroundArtist {
        artist: Name(name.into()),
        plays: 1,
        beside: 1,
    };
    let left = left_of(&library, &an_edition(around("Artist 0"), 11..=50));
    assert!(!left.is_enough() && !left.is_better_than_none());
    assert!(left_of(&library, &an_edition(around("Artist 2"), 11..=50)).is_whole());
    // Titled when the library wrote the name in another way.
    let left = left_of(&library, &an_edition(around("ARTIST  0"), 11..=50));
    assert!(!left.is_enough());

    // Named after one of them, it loses the name.
    let corner = |names: &[&str]| About::YourMix {
        slot: 1,
        artists: Names(names.iter().map(|name| (*name).to_owned()).collect()),
        plays: 1,
    };
    let left = left_of(
        &library,
        &an_edition(corner(&["Artist 1", "Artist 3"]), 11..=50),
    );
    assert!(!left.is_whole() && left.is_enough());
    assert_eq!(left.edition.about, corner(&["Artist 3"]));
}

/// An edition that is not due yet can be replaced, by one around another
/// artist or about another time; "Your mixes" keep their corner.
#[test]
fn an_edition_can_be_replaced_before_it_is_due() {
    let case = case(4);
    let library = case.world.library();
    let history = case.world.history(&library);
    for family in FAMILIES {
        let first = mix_of(build(&history, family, Editions::default(), at(NOW), 1)).unwrap();
        let first = edition(&first, at(NOW));
        let editions = std::slice::from_ref(&first);
        let later = at(NOW) + 60;
        assert_eq!(
            build(&history, family, in_turn(editions), later, 2),
            Outcome::Leave(Kept::Current),
        );
        let mix = mix_of(build_anew(&history, family, in_turn(editions), later, 2)).unwrap();
        match (&first.about, &mix.about) {
            (About::BackThen { period, .. }, About::BackThen { period: next, .. }) => {
                assert_ne!(period, next);
            }
            (About::AroundArtist { artist, .. }, About::AroundArtist { artist: next, .. }) => {
                assert_ne!(artist, next);
            }
            (About::YourMix { slot, .. }, About::YourMix { slot: next, .. }) => {
                assert_eq!(slot, next);
            }
            _ => {}
        }
    }
}
