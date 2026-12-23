//! "Around an artist", with invented names only.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::{HashMap, HashSet};

use common::{DAY, HOUR, World, at, built, edition, tracks};
use starr_core::language::Language;
use starr_mix::{About, Edition, Family, Mix, NoLead, Outcome, Reason, Slot, Withdrawn};

const NOW: &str = "2026-12-18T09:00:00Z"; // a Friday

/// Tracks per artist: the member played the first five of each.
const EACH: i64 = 10;
/// Artists in each of three circles the member plays together.
const CIRCLE: i64 = 10;
const ARTISTS: i64 = 3 * CIRCLE;

fn artist_of(track: i64) -> i64 {
    (track - 1) / EACH
}

fn circle_of(artist: i64) -> i64 {
    artist / CIRCLE
}

/// Every evening one listening session of eight tracks, of one circle in
/// turn; the first artist of the first circle in every one of its sessions
/// as well. Two circles are rock, one is jazz. Tracks 6 to 10 of each
/// artist are played once at most.
fn library() -> World {
    let mut world = World::new("UTC", ARTISTS, EACH);
    for (id, song) in &mut world.tracks {
        let artist = artist_of(*id);
        song.artist = format!("Bänd {artist}");
        let genre = if circle_of(artist) < 2 {
            "Rock"
        } else {
            "Jazz"
        };
        world.genres.push((*id, vec![genre.to_owned()]));
    }
    for day in 0..240 {
        let circle = day % 3;
        let turn = day / 3;
        let evening = at(NOW) - (day + 1) * DAY + 19 * HOUR;
        let mut artists: Vec<i64> = (0..8)
            .map(|k| circle * CIRCLE + (turn + k) % CIRCLE)
            .collect();
        if circle == 0 {
            artists.push(0);
        }
        for (k, artist) in (0..).zip(artists) {
            let track = artist * EACH + 1 + (turn + k) % 5;
            world.play(track, 1, evening + k * 4 * 60, 0);
        }
    }
    // Once, each artist in a morning session with one of another circle:
    // once is chance.
    for artist in 0..ARTISTS {
        let morning = at(NOW) - (artist + 1) * DAY + 8 * HOUR;
        let stranger = (artist + CIRCLE) % ARTISTS;
        world.play(artist * EACH + 6, 1, morning, 0);
        world.play(stranger * EACH + 7, 1, morning + 4 * 60, 0);
    }
    world
}

fn mix_at(world: &World, editions: &[Edition], now: i64) -> Mix {
    built(world.build(Family::AroundArtist, editions, now, 1))
}

/// The artist the mix is around, as its title has it.
fn centre(mix: &Mix) -> i64 {
    let About::AroundArtist { artist, .. } = &mix.about else {
        panic!("{:?}", mix.about);
    };
    artist.0.strip_prefix("Bänd ").unwrap().parse().unwrap()
}

#[test]
fn it_holds_the_artist_and_those_played_beside_them() {
    let world = library();
    let mix = mix_at(&world, &[], at(NOW));
    let centre = centre(&mix);
    let length = mix.tracks.len();
    let theirs = tracks(&mix)
        .iter()
        .filter(|t| artist_of(**t) == centre)
        .count();
    // Every fifth track or so: the artist leads, and it is no best-of.
    assert!(
        theirs * 5 <= length && theirs * 6 >= length,
        "{theirs} of {length}"
    );
    let mut others: HashMap<i64, usize> = HashMap::new();
    for track in tracks(&mix) {
        let artist = artist_of(track);
        // Only artists of the circle the member plays them in.
        assert_eq!(circle_of(artist), circle_of(centre), "{artist}");
        if artist != centre {
            *others.entry(artist).or_default() += 1;
        }
    }
    assert!(others.values().all(|n| *n <= 3), "{others:?}");
    assert!(others.len() >= 5, "{others:?}");
}

#[test]
fn its_title_names_the_artist_as_the_tracks_write_them() {
    let world = library();
    let mix = mix_at(&world, &[], at(NOW));
    let name = format!("Bänd {}", centre(&mix));
    assert_eq!(mix.about.title(Language::English), format!("Around {name}"));
    assert_eq!(mix.about.title(Language::German), format!("Rund um {name}"));
    // No artist's name is in what may be logged.
    assert!(!format!("{mix:?}").contains("Bänd"));
}

#[test]
fn each_track_says_why_it_is_there() {
    let world = library();
    let mix = mix_at(&world, &[], at(NOW));
    let centre = centre(&mix);
    let plays_of = |track: i64| world.plays.iter().filter(|p| p.track == track).count();
    for pick in &mix.tracks {
        let own = plays_of(pick.track);
        match pick.reason {
            Reason::PlayedLast { plays, .. } if artist_of(pick.track) == centre => {
                assert_eq!(plays as usize, own);
            }
            Reason::ArtistPlayed { plays } if artist_of(pick.track) == centre => {
                assert_eq!(own, 0);
                let theirs = world.plays.iter().filter(|p| artist_of(p.track) == centre);
                assert_eq!(plays as usize, theirs.count());
            }
            Reason::Beside { sessions, plays } => {
                assert_ne!(artist_of(pick.track), centre);
                assert_eq!(plays as usize, own);
                assert!(sessions >= 2, "{sessions}");
            }
            other => panic!("{other:?}"),
        }
    }
    // It begins and ends with songs the member knows.
    for pick in [mix.tracks.first(), mix.tracks.last()] {
        let pick = pick.unwrap();
        assert!(plays_of(pick.track) > 0);
    }
}

#[test]
fn another_artist_comes_each_monday_and_none_again_soon() {
    let world = library();
    let mut editions = Vec::new();
    let mut seen = Vec::new();
    for week in 0..10 {
        let now = at(NOW) + week * 7 * DAY;
        let mix = mix_at(&world, &editions, now);
        seen.push(centre(&mix));
        editions.push(edition(&mix, now));
        // The same week, it stays.
        let later = world.build(Family::AroundArtist, &editions, now + DAY, 1);
        assert!(matches!(later, Outcome::Leave(_)), "{later:?}");
    }
    let different: HashSet<i64> = seen.iter().copied().collect();
    assert_eq!(different.len(), seen.len(), "{seen:?}");
}

/// Once every artist had their turn, the one shown longest ago comes again.
#[test]
fn after_all_had_their_turn_it_goes_round_again() {
    let world = library();
    let mut editions = Vec::new();
    let mut seen = Vec::new();
    for week in 0..24 {
        let now = at(NOW) + week * 7 * DAY;
        let mix = mix_at(&world, &editions, now);
        seen.push(centre(&mix));
        editions.push(edition(&mix, now));
    }
    let round: HashSet<i64> = seen.iter().copied().collect();
    let length = round.len();
    assert!(length >= 15, "{length}");
    // Each round in the same order as the first.
    assert_eq!(seen[length..], seen[..seen.len() - length]);
}

/// Artists after whom "Your mixes" are named come after the others: the mix
/// is not to be one of those again.
#[test]
fn it_begins_with_artists_no_corner_is_named_after() {
    let world = library();
    let mut named = HashSet::new();
    for slot in Slot::ALL {
        if let Outcome::Build(mix) = world.build(Family::YourMix(slot), &[], at(NOW), 1)
            && let About::YourMix { artists, .. } = mix.about
        {
            named.extend(artists.0);
        }
    }
    assert!(!named.is_empty());
    let mut editions = Vec::new();
    for week in 0..3 {
        let now = at(NOW) + week * 7 * DAY;
        let mix = mix_at(&world, &editions, now);
        assert!(!named.contains(&format!("Bänd {}", centre(&mix))));
        editions.push(edition(&mix, now));
    }
}

#[test]
fn an_artist_always_played_alone_gives_no_mix() {
    let mut world = library();
    // Hours apart: every play a session of its own.
    for (n, play) in world.plays.iter_mut().enumerate() {
        play.at = at(NOW) - i64::try_from(n).unwrap() * 3 * HOUR - HOUR;
    }
    let outcome = world.build(Family::AroundArtist, &[], at(NOW), 1);
    assert!(
        matches!(outcome, Outcome::Withdraw(Withdrawn::NoLead(NoLead::Alone))),
        "{outcome:?}"
    );
}

/// Seven songs of each artist in the library, or nine plays: either is too
/// little to lead a mix, however many they are played beside.
#[test]
fn artists_with_few_songs_or_few_plays_lead_no_mix() {
    let mut few_songs = library();
    few_songs.tracks.retain(|(id, _)| (id - 1) % EACH < 7);
    let mut few_plays = library();
    let mut plays_of: HashMap<i64, u32> = HashMap::new();
    few_plays.plays.retain(|play| {
        let plays = plays_of.entry(artist_of(play.track)).or_default();
        *plays += 1;
        *plays <= 9
    });
    for world in [few_songs, few_plays] {
        let outcome = world.build(Family::AroundArtist, &[], at(NOW), 1);
        assert!(
            matches!(
                outcome,
                Outcome::Withdraw(Withdrawn::NoLead(NoLead::TooSmall))
            ),
            "{outcome:?}"
        );
    }
}

#[test]
fn too_little_heard_gives_no_mix() {
    let mut world = library();
    world.plays.truncate(100);
    let outcome = world.build(Family::AroundArtist, &[], at(NOW), 1);
    assert!(
        matches!(outcome, Outcome::Withdraw(Withdrawn::TooLittleHeard { .. })),
        "{outcome:?}"
    );
}

/// A duo is one artist by its whole name. An edition stored under half of it
/// is of nobody known: the duo has its turn as if never shown.
#[test]
fn a_duo_is_named_in_full() {
    let mut world = library();
    for (track, song) in &mut world.tracks {
        song.artist = format!("Bänd {0} & Sön {0}", artist_of(*track));
        song.artist_names = vec![Some(song.artist.clone())];
    }
    let mix = mix_at(&world, &[], at(NOW));
    let title = mix.about.title(Language::English);
    assert!(title.contains(" & Sön "), "{title}");

    let half = title.trim_start_matches("Around ").split(" & ").next();
    let mut earlier = edition(&mix, at(NOW) - 7 * DAY);
    let About::AroundArtist { artist, .. } = &mut earlier.about else {
        panic!("{:?}", earlier.about);
    };
    artist.0 = half.unwrap().to_lowercase();
    let next = mix_at(&world, &[earlier], at(NOW));
    assert_eq!(next.about.title(Language::English), title);
}
