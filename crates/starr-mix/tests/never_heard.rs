//! "Already here, never heard", with invented names only.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::{HashMap, HashSet};

use common::{DAY, HOUR, World, at, built, edition, song, tracks};
use starr_core::language::Language;
use starr_mix::{About, Family, MIN_TRACKS, Mix, Outcome, Play, Reason, Withdrawn};

const NOW: &str = "2026-12-18T09:00:00Z"; // a Friday

/// Tracks per artist: the first five on one album, the next five on another.
const EACH: i64 = 10;
/// Artists the member plays, the first the most.
const PLAYED: i64 = 30;
/// Artists never played: the first five in a genre the member plays, the
/// next five in one they never do.
const NEVER: i64 = 10;

fn artist_of(track: i64) -> i64 {
    (track - 1) / EACH
}

fn album_of(track: i64) -> i64 {
    (track - 1) % EACH / 5
}

/// The member played the first three tracks of the first album of each
/// played artist, the first artist most. A guest of the first artist is on
/// one track of a never-played polka artist; one track is in the library
/// twice.
fn library() -> World {
    let mut world = World::new("UTC", PLAYED + NEVER, EACH);
    for (id, song) in &mut world.tracks {
        let artist = artist_of(*id);
        song.album = Some(format!("Album {artist}-{}", album_of(*id)));
        let genre = if artist < PLAYED + 5 { "Rock" } else { "Polka" };
        world.genres.push((*id, vec![genre.to_owned()]));
    }
    // A polka track with a guest the member plays.
    let guest = (PLAYED + 7) * EACH + 1;
    world.tracks[usize::try_from(guest - 1).unwrap()].1 = song(
        &format!("Artist {} feat. Artist 0", PLAYED + 7),
        "Guest track",
    );
    // A second copy of a track the member played.
    world.tracks.push((10_000, song("Artist 0", "Track 0")));
    for artist in 0..PLAYED {
        for n in 0..3 {
            let track = artist * EACH + n + 1;
            let times = 2 + (PLAYED - artist) / 3;
            world.play(track, times, at(NOW) - 300 * DAY + artist * HOUR, 7 * DAY);
        }
    }
    world
}

fn mix(world: &World) -> Mix {
    built(world.build(Family::NeverHeard, &[], at(NOW), 1))
}

#[test]
fn every_track_is_one_the_member_never_played() {
    let world = library();
    let mix = mix(&world);
    let heard: HashSet<i64> = world.plays.iter().map(|play| play.track).collect();
    for track in tracks(&mix) {
        assert!(!heard.contains(&track), "{track}");
        // Nor a copy of a song that was played.
        assert_ne!(track, 10_000);
    }
    assert!(mix.tracks.len() >= MIN_TRACKS);
}

/// A song the member skipped is not one they don't know: it stays out.
#[test]
fn a_song_only_skipped_is_not_never_heard() {
    let mut world = library();
    let picked = tracks(&mix(&world));
    for track in &picked {
        world.plays.push(Play {
            at: at(NOW) - DAY,
            track: *track,
            streamed_ms: Some(4_000),
        });
    }
    let again = tracks(&mix(&world));
    assert!(
        again.iter().all(|track| !picked.contains(track)),
        "{again:?}"
    );
}

#[test]
fn it_holds_many_artists_and_starts_and_ends_with_known_ones() {
    let world = library();
    let mix = mix(&world);
    let tracks = tracks(&mix);
    let mut per_artist: HashMap<i64, usize> = HashMap::new();
    for track in &tracks {
        *per_artist.entry(artist_of(*track)).or_default() += 1;
    }
    assert!(per_artist.values().all(|n| *n <= 3), "{per_artist:?}");
    assert!(per_artist.len() >= tracks.len() / 3);
    let known = |track: &i64| artist_of(*track) < PLAYED;
    assert!(known(&tracks[0]) && known(&tracks[tracks.len() - 1]));
    // Mostly artists the member plays, a few new ones, never most.
    let new = tracks.iter().filter(|t| !known(t)).count();
    assert!(new >= 1 && new * 2 <= tracks.len(), "{new}");
    // Spread: never the same artist within four tracks.
    for pair in tracks.windows(4) {
        let artists: HashSet<i64> = pair.iter().map(|t| artist_of(*t)).collect();
        assert_eq!(artists.len(), 4, "{tracks:?}");
    }
}

#[test]
fn songs_on_albums_never_played_come_before_an_albums_fillers() {
    let world = library();
    let mix = mix(&world);
    let known: Vec<i64> = tracks(&mix)
        .into_iter()
        .filter(|t| artist_of(*t) < PLAYED)
        .collect();
    let fillers = known.iter().filter(|t| album_of(**t) == 0).count();
    assert!(fillers * 4 < known.len(), "{fillers} of {}", known.len());
}

#[test]
fn new_artists_come_by_genre_or_by_a_guest_and_say_so() {
    let world = library();
    let mix = mix(&world);
    let guest = (PLAYED + 7) * EACH + 1;
    for pick in &mix.tracks {
        let artist = artist_of(pick.track);
        match pick.reason {
            Reason::ArtistPlayed { plays } => {
                assert!(artist < PLAYED);
                let of_artist = world.plays.iter().filter(|p| artist_of(p.track) == artist);
                assert_eq!(plays as usize, of_artist.count());
            }
            Reason::GenrePlayed { plays } => {
                assert!((PLAYED..PLAYED + 5).contains(&artist), "{artist}");
                assert_eq!(plays as usize, world.plays.len());
            }
            Reason::GuestPlayed { .. } => assert_eq!(pick.track, guest),
            other => panic!("{other:?}"),
        }
    }
    // The guest brings the polka track in: drawn among many new songs, but
    // more often than one of those, which come by their genre alone. (Not
    // twice as often: the guest counts towards their own limit of three.)
    let mut picked: HashMap<i64, usize> = HashMap::new();
    for seed in 1..=100 {
        for track in tracks(&built(world.build(Family::NeverHeard, &[], at(NOW), seed))) {
            *picked.entry(track).or_default() += 1;
        }
    }
    let by_genre: usize = picked
        .iter()
        .filter(|(track, _)| (PLAYED..PLAYED + 5).contains(&artist_of(**track)))
        .map(|(_, times)| *times)
        .sum();
    // Per song, among the 50 by the five new rock artists.
    let times = picked[&guest];
    assert!(times * 50 > by_genre, "{times} {by_genre}");
    // The polka artists never played come only by their guest.
    assert!(
        tracks(&mix)
            .iter()
            .all(|t| artist_of(*t) < PLAYED + 5 || *t == guest)
    );
}

#[test]
fn its_title_is_the_same_every_week() {
    let world = library();
    let mix = mix(&world);
    assert_eq!(
        mix.about.title(Language::English),
        "Already here, never heard"
    );
    assert_eq!(mix.about.title(Language::German), "Schon da, nie gehört");
    let About::NeverHeard { songs, plays } = mix.about else {
        panic!("{:?}", mix.about);
    };
    // All songs but the 90 played, and the extra copy is one of them.
    assert_eq!(songs, u32::try_from((PLAYED + NEVER) * EACH - 90).unwrap());
    assert_eq!(plays as usize, world.plays.len());
    assert_eq!(Family::parse("never_heard"), Some(Family::NeverHeard));
}

#[test]
fn a_new_one_comes_on_monday_with_at_most_a_third_again() {
    let mut world = library();
    let first = mix(&world);
    // Built on Friday: due on Monday, 00:00.
    assert_eq!(
        Family::NeverHeard.renewed_at(&world.zone, at(NOW)),
        at("2026-12-21T00:00:00Z")
    );
    let editions = [edition(&first, at(NOW))];
    let sunday = world.build(Family::NeverHeard, &editions, at(NOW) + 2 * DAY, 2);
    assert!(matches!(sunday, Outcome::Leave(_)), "{sunday:?}");
    // Meanwhile the member played the first track of the mix.
    world.play(tracks(&first)[0], 3, at(NOW) + DAY, HOUR);
    let monday = at("2026-12-21T06:00:00Z");
    let next = built(world.build(Family::NeverHeard, &editions, monday, 3));
    let before: HashSet<i64> = tracks(&first).into_iter().collect();
    let again = tracks(&next).iter().filter(|t| before.contains(t)).count();
    assert!(again * 3 <= next.tracks.len(), "{again}");
    assert!(!tracks(&next).contains(&tracks(&first)[0]));
}

#[test]
fn too_few_songs_never_heard_give_no_mix() {
    let mut world = library();
    // Only the never-played polka artists' tracks are left unheard, and the
    // member never played polka.
    for track in 1..=(PLAYED + 5) * EACH {
        if !world.plays.iter().any(|p| p.track == track) {
            world.play(track, 1, at(NOW) - 2 * DAY, 0);
        }
    }
    let outcome = world.build(Family::NeverHeard, &[], at(NOW), 1);
    assert_eq!(
        outcome,
        Outcome::Withdraw(Withdrawn::TooFewTracks {
            found: 1,
            needed: MIN_TRACKS
        })
    );
}

#[test]
fn too_little_heard_gives_no_mix() {
    let mut world = library();
    world.plays.truncate(100);
    let outcome = world.build(Family::NeverHeard, &[], at(NOW), 1);
    assert!(
        matches!(outcome, Outcome::Withdraw(Withdrawn::TooLittleHeard { .. })),
        "{outcome:?}"
    );
}
