//! "Your mixes", the corners of a member's taste, with invented names only.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::{HashMap, HashSet};

use common::{DAY, HOUR, World, at, edition, played, tracks};
use starr_core::language::Language;
use starr_mix::{
    About, Edition, Editions, Family, History, Kept, MIN_TRACKS, Mix, Names, Outcome, Reason, Slot,
    Withdrawn, build,
};

const NOW: &str = "2026-12-18T09:00:00Z"; // a Friday

/// Artists in a circle, tracks per artist.
const CIRCLE: i64 = 10;
const EACH: i64 = 6;

fn artist_of(track: i64) -> i64 {
    (track - 1) / EACH
}

fn circle_of(track: i64) -> i64 {
    artist_of(track) / CIRCLE
}

/// Three circles of ten artists with six tracks each. Every evening for
/// `days` days the member plays one circle, the next circle the next
/// evening: twenty plays of the first four tracks of its artists. The fifth
/// and sixth track of every artist were never played.
fn circles(days: i64) -> World {
    circles_of_many(3, days)
}

/// As [`circles`], with `count` circles in turn.
fn circles_of_many(count: i64, days: i64) -> World {
    let mut world = World::new("UTC", count * CIRCLE, EACH);
    for day in 0..days {
        let circle = day % count;
        let evening = at(NOW) - (days - day) * DAY + 9 * HOUR;
        for n in 0..20 {
            let artist = circle * CIRCLE + (n + day) % CIRCLE;
            let track = artist * EACH + 1 + (n / CIRCLE + day) % 4;
            world.plays.push(played(evening + n * 180, track));
        }
    }
    world
}

/// Every slot of "Your mixes" at `now`, each with its earlier editions.
fn build_all(
    world: &World,
    editions: &HashMap<Slot, Vec<Edition>>,
    now: i64,
    seed: u64,
) -> Vec<(Slot, Outcome)> {
    let library = world.library();
    let history = world.history(&library);
    all_of(&history, editions, &[], now, seed)
}

/// Every slot but the `closed` ones, which the member let go.
fn all_of(
    history: &History<'_>,
    editions: &HashMap<Slot, Vec<Edition>>,
    closed: &[Slot],
    now: i64,
    seed: u64,
) -> Vec<(Slot, Outcome)> {
    let beside: Vec<Edition> = editions
        .values()
        .filter_map(|editions| editions.last().cloned())
        .collect();
    Slot::ALL
        .into_iter()
        .filter(|slot| !closed.contains(slot))
        .map(|slot| {
            let own = editions.get(&slot).map_or(&[][..], Vec::as_slice);
            let (current, earlier) = own.split_last().unzip();
            let editions = Editions {
                current,
                earlier: earlier.unwrap_or_default(),
                beside: &beside,
                closed,
            };
            let outcome = build(history, Family::YourMix(slot), editions, now, seed);
            (slot, outcome)
        })
        .collect()
}

/// The mixes that were built, by slot, kept as the next editions.
fn keep(
    outcomes: Vec<(Slot, Outcome)>,
    editions: &mut HashMap<Slot, Vec<Edition>>,
    now: i64,
) -> HashMap<Slot, Mix> {
    let mut built = HashMap::new();
    for (slot, outcome) in outcomes {
        match outcome {
            Outcome::Build(mix) => {
                editions.entry(slot).or_default().push(edition(&mix, now));
                built.insert(slot, mix);
            }
            Outcome::Withdraw(_) => {
                editions.remove(&slot);
            }
            Outcome::Leave(_) => {}
        }
    }
    built
}

fn circles_of(mix: &Mix) -> HashSet<i64> {
    tracks(mix).into_iter().map(circle_of).collect()
}

#[test]
fn each_corner_holds_the_artists_played_together() {
    let world = circles(60);
    let outcomes = build_all(&world, &HashMap::new(), at(NOW), 1);
    let mut seen = HashSet::new();
    for (slot, outcome) in &outcomes[..3] {
        let Outcome::Build(mix) = outcome else {
            panic!("{slot:?}: {outcome:?}");
        };
        let circles = circles_of(mix);
        assert_eq!(circles.len(), 1, "{slot:?}: {circles:?}");
        assert!(seen.insert(circles.into_iter().next().unwrap()));
        assert!(matches!(mix.about, About::YourMix { slot: s, .. } if s == slot.number()));
        // Three of each of the ten artists.
        assert_eq!(mix.tracks.len(), 30);
    }
    // There are no more corners.
    for (_, outcome) in &outcomes[3..] {
        assert_eq!(
            *outcome,
            Outcome::Withdraw(Withdrawn::TooFewTracks {
                found: 0,
                needed: MIN_TRACKS
            })
        );
    }
}

#[test]
fn genres_join_artists_never_played_together() {
    // Every artist on their own, hours apart from the next, every day.
    let mut world = World::new("UTC", 3 * CIRCLE, EACH);
    for day in 0..20 {
        for artist in 0..3 * CIRCLE {
            let at = at(NOW) - (20 - day) * DAY + artist * 2 * HOUR / 3;
            world.play(artist * EACH + 1 + day % 3, 1, at, 0);
        }
    }
    let genres = ["Jazz", "Punk", "Techno"];
    world.genres = world
        .tracks
        .iter()
        .map(|(id, _)| {
            (
                *id,
                vec![genres[usize::try_from(circle_of(*id)).unwrap()].to_owned()],
            )
        })
        .collect();
    let outcomes = build_all(&world, &HashMap::new(), at(NOW), 1);
    let mut seen = HashSet::new();
    for (slot, outcome) in &outcomes[..3] {
        let Outcome::Build(mix) = outcome else {
            panic!("{slot:?}: {outcome:?}");
        };
        let circles = circles_of(mix);
        assert_eq!(circles.len(), 1, "{slot:?}: {circles:?}");
        assert!(seen.insert(circles.into_iter().next().unwrap()));
    }
}

#[test]
fn a_corner_keeps_its_slot_and_name_while_its_tracks_rotate() {
    let mut world = circles(60);
    let mut editions = HashMap::new();
    let first = keep(
        build_all(&world, &editions, at(NOW), 1),
        &mut editions,
        at(NOW),
    );
    assert_eq!(first.len(), 3);
    for day in 1..=6 {
        let now = at(NOW) + day * DAY;
        // Another evening of the circle that is next.
        let circle = (60 + day - 1) % 3;
        for n in 0..20 {
            let artist = circle * CIRCLE + n % CIRCLE;
            world.play(
                artist * EACH + 1 + n / CIRCLE,
                1,
                now - 10 * HOUR + n * 180,
                0,
            );
        }
        let before = editions.clone();
        let next = keep(
            build_all(&world, &editions, now, 1 + day.cast_unsigned()),
            &mut editions,
            now,
        );
        assert_eq!(next.len(), 3, "day {day}");
        for (slot, mix) in &next {
            assert_eq!(circles_of(mix), circles_of(&first[slot]), "day {day}");
            assert_eq!(
                mix.about.title(Language::English),
                first[slot].about.title(Language::English)
            );
            let yesterday: HashSet<i64> = before[slot]
                .last()
                .unwrap()
                .tracks
                .iter()
                .copied()
                .collect();
            let repeated = tracks(mix).iter().filter(|t| yesterday.contains(t)).count();
            assert!(repeated * 3 <= mix.tracks.len(), "day {day}: {repeated}");
        }
    }
}

#[test]
fn a_corner_that_grows_keeps_its_slot() {
    let mut world = circles(60);
    let mut editions = HashMap::new();
    let first = keep(
        build_all(&world, &editions, at(NOW), 1),
        &mut editions,
        at(NOW),
    );
    let last = Slot::of(3).unwrap();
    let circle = circles_of(&first[&last]).into_iter().next().unwrap();
    // The member now plays this circle most, by far.
    for day in 0..20 {
        for n in 0..40 {
            let artist = circle * CIRCLE + n % CIRCLE;
            let at = at(NOW) - day * DAY + 4 * HOUR + n * 180;
            world.play(artist * EACH + 1 + n % 4, 1, at, 0);
        }
    }
    let later = at(NOW) + DAY;
    let next = keep(build_all(&world, &editions, later, 2), &mut editions, later);
    assert_eq!(circles_of(&next[&last]), HashSet::from([circle]));
}

#[test]
fn a_mix_holds_loved_neglected_and_new_songs_and_familiar_ends() {
    let world = circles(60);
    let outcomes = build_all(&world, &HashMap::new(), at(NOW), 1);
    for (_, outcome) in outcomes.into_iter().take(3) {
        let Outcome::Build(mix) = outcome else {
            panic!("{outcome:?}");
        };
        let new = mix
            .tracks
            .iter()
            .filter(|pick| matches!(pick.reason, Reason::ArtistPlayed { .. }))
            .count();
        let new_tracks: HashSet<i64> = mix
            .tracks
            .iter()
            .filter(|pick| matches!(pick.reason, Reason::ArtistPlayed { .. }))
            .map(|pick| pick.track)
            .collect();
        // Fifth and sixth tracks were never played.
        assert!(new_tracks.iter().all(|track| (track - 1) % EACH >= 4));
        // 15 % of 30, give or take one.
        assert!((4..=5).contains(&new), "{new} new");
        assert!(new * 2 <= mix.tracks.len());
        let ends = [&mix.tracks[0], mix.tracks.last().unwrap()];
        assert!(
            ends.iter()
                .all(|pick| matches!(pick.reason, Reason::PlayedLast { .. }))
        );
        // Three of each artist at most, at least four places apart.
        let mut places: HashMap<i64, Vec<usize>> = HashMap::new();
        for (place, track) in tracks(&mix).into_iter().enumerate() {
            places.entry(artist_of(track)).or_default().push(place);
        }
        for places in places.values() {
            assert!(places.len() <= 3);
            assert!(places.windows(2).all(|w| w[1] - w[0] >= 4), "{places:?}");
        }
    }
}

#[test]
fn loved_is_a_share_of_the_most_played_not_a_time() {
    // One circle only, heard long ago: nothing was played in the last year.
    let mut world = World::new("UTC", 3 * CIRCLE, EACH);
    for day in 0..60 {
        let evening = at(NOW) - (800 + day) * DAY;
        for n in 0..30 {
            let artist = n % (3 * CIRCLE);
            // The first track of each artist three times as often.
            let track = artist * EACH + 1 + if n % 3 == 0 { (day % 3) + 1 } else { 0 };
            world
                .plays
                .push(played(evening + n * 60 + (n / CIRCLE) * HOUR, track));
        }
    }
    let outcomes = build_all(&world, &HashMap::new(), at(NOW), 1);
    let loved: usize = outcomes
        .iter()
        .filter_map(|(_, outcome)| match outcome {
            Outcome::Build(mix) => Some(mix),
            _ => None,
        })
        .flat_map(|mix| &mix.tracks)
        .filter(|pick| {
            matches!(pick.reason, Reason::PlayedLast { .. }) && (pick.track - 1) % EACH == 0
        })
        .count();
    assert!(loved > 0);
}

#[test]
fn a_corner_is_named_after_its_leading_artists() {
    let world = circles(60);
    let outcomes = build_all(&world, &HashMap::new(), at(NOW), 1);
    let Outcome::Build(mix) = &outcomes[0].1 else {
        panic!("{outcomes:?}");
    };
    let About::YourMix { artists, plays, .. } = &mix.about else {
        panic!("{mix:?}");
    };
    assert_eq!(artists.0.len(), 2);
    assert_eq!(*plays, 400);
    let [first, second] = [&artists.0[0], &artists.0[1]];
    assert!(first.starts_with("Artist ") && second.starts_with("Artist "));
    assert_eq!(
        mix.about.title(Language::English),
        format!("{first}, {second} and more")
    );
    assert_eq!(
        mix.about.title(Language::German),
        format!("{first}, {second} und mehr")
    );
    assert!(!format!("{:?}", mix.about).contains("Artist"));
}

#[test]
fn a_name_is_written_as_the_tracks_write_it() {
    let mut world = World::new("UTC", 1, 1);
    world.tracks = (0..30 * EACH)
        .map(|n| {
            let artist = n / EACH;
            let name = format!("Ä Band {artist}");
            (n + 1, common::song(&name, &format!("Song {n}")))
        })
        .collect();
    for day in 0..40 {
        for n in 0..10 {
            let track = (day % 3) * CIRCLE * EACH + n * EACH + 1 + day % 4;
            world.play(track, 1, at(NOW) - (40 - day) * DAY + n * 180, 0);
        }
    }
    let outcomes = build_all(&world, &HashMap::new(), at(NOW), 1);
    let Outcome::Build(mix) = &outcomes[0].1 else {
        panic!("{outcomes:?}");
    };
    assert!(mix.about.title(Language::English).starts_with("Ä Band "));
}

#[test]
fn a_name_stays_while_its_artists_still_lead() {
    let world = circles(60);
    let outcomes = build_all(&world, &HashMap::new(), at(NOW), 1);
    let Outcome::Build(mix) = &outcomes[0].1 else {
        panic!("{outcomes:?}");
    };
    let About::YourMix {
        slot,
        artists,
        plays,
    } = mix.about.clone()
    else {
        panic!("{mix:?}");
    };
    // Yesterday the second came first.
    let swapped = Names(vec![artists.0[1].clone(), artists.0[0].clone()]);
    let mut yesterday = edition(mix, at(NOW) - DAY);
    yesterday.about = About::YourMix {
        slot,
        artists: swapped.clone(),
        plays,
    };
    let editions = HashMap::from([(Slot::of(slot).unwrap(), vec![yesterday.clone()])]);
    let outcomes = build_all(&world, &editions, at(NOW), 2);
    let Outcome::Build(today) = &outcomes[usize::from(slot) - 1].1 else {
        panic!("{outcomes:?}");
    };
    assert!(matches!(&today.about, About::YourMix { artists, .. } if *artists == swapped));

    // A name that no longer leads goes.
    yesterday.about = About::YourMix {
        slot,
        artists: Names(vec!["Somebody else".to_owned()]),
        plays,
    };
    let editions = HashMap::from([(Slot::of(slot).unwrap(), vec![yesterday])]);
    let outcomes = build_all(&world, &editions, at(NOW), 2);
    let Outcome::Build(today) = &outcomes[usize::from(slot) - 1].1 else {
        panic!("{outcomes:?}");
    };
    assert!(matches!(&today.about, About::YourMix { artists: a, .. } if *a == artists));
}

/// A corner that is gone for a day or two keeps its playlist as it is; only
/// after some days without it does the playlist go.
#[test]
fn a_corner_that_fades_keeps_its_playlist_for_a_few_days() {
    let mut world = circles_of_many(4, 80);
    let mut editions = HashMap::new();
    let first = keep(
        build_all(&world, &editions, at(NOW), 1),
        &mut editions,
        at(NOW),
    );
    let slot = Slot::of(2).unwrap();
    let circle = circles_of(&first[&slot]).into_iter().next().unwrap();
    // As if this circle had never been played.
    world.plays.retain(|play| circle_of(play.track) != circle);
    let gone = |outcomes: &[(Slot, Outcome)]| outcomes[1].1.clone();
    let next = build_all(&world, &editions, at(NOW) + DAY, 2);
    assert!(
        matches!(gone(&next), Outcome::Leave(Kept::TooFewTracks { .. })),
        "{next:?}"
    );
    // The others keep theirs.
    for (other, outcome) in &next {
        if let Outcome::Build(mix) = outcome {
            assert_eq!(circles_of(mix), circles_of(&first[other]), "{other:?}");
        }
    }
    let later = build_all(&world, &editions, at(NOW) + 4 * DAY, 3);
    assert!(
        matches!(
            gone(&later),
            Outcome::Withdraw(Withdrawn::TooFewTracks { .. })
        ),
        "{later:?}"
    );
}

/// A slot the member let go keeps its corner: it comes back in no other
/// slot, and a new corner goes to a slot that is still on.
#[test]
fn a_corner_let_go_does_not_come_back_elsewhere() {
    let mut world = World::new("UTC", 4 * CIRCLE, EACH);
    world.plays = circles(60).plays;
    let mut editions = HashMap::new();
    let first = keep(
        build_all(&world, &editions, at(NOW), 1),
        &mut editions,
        at(NOW),
    );
    let closed = Slot::of(2).unwrap();
    let let_go = circles_of(&first[&closed]).into_iter().next().unwrap();
    // A fourth circle, played most of all from now on.
    for day in 0..20 {
        for n in 0..40 {
            let artist = 3 * CIRCLE + n % CIRCLE;
            let at = at(NOW) - day * DAY + 4 * HOUR + n * 180;
            world.play(artist * EACH + 1 + n % 4, 1, at, 0);
        }
    }
    let later = at(NOW) + DAY;
    let library = world.library();
    let history = world.history(&library);
    let outcomes = all_of(&history, &editions, &[closed], later, 2);
    let built: HashMap<Slot, HashSet<i64>> = outcomes
        .iter()
        .filter_map(|(slot, outcome)| match outcome {
            Outcome::Build(mix) => Some((*slot, circles_of(mix))),
            _ => None,
        })
        .collect();
    assert!(
        built.values().all(|circles| !circles.contains(&let_go)),
        "{built:?}"
    );
    assert_eq!(built[&Slot::of(4).unwrap()], HashSet::from([3]));
}

#[test]
fn too_little_heard_gives_no_corner() {
    let world = circles(5);
    for (_, outcome) in build_all(&world, &HashMap::new(), at(NOW), 1) {
        assert_eq!(
            outcome,
            Outcome::Withdraw(Withdrawn::TooLittleHeard {
                plays: 100,
                artists: 30
            })
        );
    }
}

/// A corner too small for a third at most to come again still changes every
/// day: shorter, with as few songs of the day before as it can.
#[test]
fn a_small_corner_still_changes_as_much_as_it_can() {
    // Ten artists with three tracks each, two of them heard: all thirty in
    // the first mix.
    let mut world = World::new("UTC", 3 * CIRCLE, 3);
    for day in 0..60 {
        let circle = day % 3;
        let evening = at(NOW) - (60 - day) * DAY + 9 * HOUR;
        for n in 0..20 {
            let artist = circle * CIRCLE + (n + day) % CIRCLE;
            let track = artist * 3 + 1 + (n / CIRCLE + day) % 3;
            world.plays.push(played(evening + n * 180, track));
        }
    }
    let mut editions = HashMap::new();
    let mut last = keep(
        build_all(&world, &editions, at(NOW), 1),
        &mut editions,
        at(NOW),
    );
    assert_eq!(last.len(), 3);
    assert!(last.values().all(|mix| mix.tracks.len() == 30));
    let heard: HashSet<i64> = world.plays.iter().map(|play| play.track).collect();
    for day in 1..=6 {
        let now = at(NOW) + day * DAY;
        let outcomes = build_all(&world, &editions, now, 1 + day.cast_unsigned());
        let next = keep(outcomes, &mut editions, now);
        assert_eq!(next.len(), 3, "day {day}");
        for (slot, mix) in &next {
            let before: HashSet<i64> = tracks(&last[slot]).into_iter().collect();
            let again = tracks(mix).iter().filter(|t| before.contains(t)).count();
            // All of the corner's songs not there the day before, of those
            // never heard as many as usual, and the fewest of the rest.
            let circle = (tracks(&last[slot])[0] - 1) / 3 / CIRCLE;
            let corner = (circle * CIRCLE * 3 + 1..=(circle + 1) * CIRCLE * 3)
                .filter(|track| !before.contains(track));
            let (known, unknown): (Vec<i64>, Vec<i64>) = corner.partition(|t| heard.contains(t));
            let fresh = known.len() + unknown.len().min(3);
            assert_eq!(mix.tracks.len(), MIN_TRACKS, "day {day}");
            assert_eq!(again, MIN_TRACKS - fresh.min(MIN_TRACKS), "day {day}");
            assert_ne!(tracks(mix).into_iter().collect::<HashSet<_>>(), before);
        }
        last = next;
    }
}

/// Ten artists with `known` tracks each that the member heard every other
/// evening, and `unknown` more each they never heard.
fn small_corners(known: i64, unknown: i64) -> World {
    let each = known + unknown;
    let mut world = World::new("UTC", 3 * CIRCLE, each);
    for day in 0..60 {
        let circle = day % 3;
        let evening = at(NOW) - (60 - day) * DAY + 9 * HOUR;
        for n in 0..20 {
            let artist = circle * CIRCLE + (n + day) % CIRCLE;
            let track = artist * each + 1 + (n / CIRCLE + day) % known;
            world.plays.push(played(evening + n * 180, track));
        }
    }
    world
}

/// When every mix a corner can have is the one there is, it stays.
#[test]
fn a_corner_with_no_other_mix_stays_as_it_is() {
    let world = small_corners(2, 0);
    let mut editions = HashMap::new();
    let first = keep(
        build_all(&world, &editions, at(NOW), 1),
        &mut editions,
        at(NOW),
    );
    assert!(first.values().all(|mix| mix.tracks.len() == MIN_TRACKS));
    let next = build_all(&world, &editions, at(NOW) + DAY, 2);
    for (_, outcome) in next.into_iter().take(first.len()) {
        assert_eq!(outcome, Outcome::Leave(Kept::NothingNew));
    }
}

/// A small corner changes with songs the member knows before unknown ones:
/// these keep to their usual share.
#[test]
fn a_small_corner_changes_with_few_unknown_songs() {
    let world = small_corners(3, 1);
    let mut editions = HashMap::new();
    let mut last = keep(
        build_all(&world, &editions, at(NOW), 1),
        &mut editions,
        at(NOW),
    );
    assert_eq!(last.len(), 3);
    let library = world.library();
    let heard: HashSet<i64> = world.plays.iter().map(|play| play.track).collect();
    for day in 1..=4 {
        let now = at(NOW) + day * DAY;
        let history = world.history(&library);
        let next = keep(
            all_of(&history, &editions, &[], now, 9 + day.cast_unsigned()),
            &mut editions,
            now,
        );
        assert_eq!(next.len(), 3, "day {day}");
        for (slot, mix) in &next {
            let tracks = tracks(mix);
            assert_ne!(tracks, common::tracks(&last[slot]));
            let unknown = tracks.iter().filter(|t| !heard.contains(t)).count();
            assert!(unknown <= 3, "day {day}: {unknown}");
            assert!(heard.contains(&tracks[0]) && heard.contains(&tracks[tracks.len() - 1]));
        }
        last = next;
    }
}

#[test]
fn your_mixes_are_renewed_every_morning() {
    let world = circles(60);
    let mut editions = HashMap::new();
    keep(
        build_all(&world, &editions, at(NOW), 1),
        &mut editions,
        at(NOW),
    );
    let slot = Slot::of(1).unwrap();
    let family = Family::YourMix(slot);
    // Built at 9 on Friday: new on Saturday at 5.
    assert_eq!(
        family.renewed_at(&world.zone, at(NOW)),
        at("2026-12-19T05:00:00Z")
    );
    let evening = build_all(&world, &editions, at(NOW) + 12 * HOUR, 2);
    assert_eq!(evening[0].1, Outcome::Leave(Kept::Current));
    assert_eq!(family.as_str(), "your_mix_1");
    assert_eq!(
        Family::parse("your_mix_5"),
        Some(Family::YourMix(Slot::of(5).unwrap()))
    );
    assert_eq!(Slot::of(6), None);
}
