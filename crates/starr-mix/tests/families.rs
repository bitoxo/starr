//! Each family by example, with invented names only.

#![allow(clippy::unwrap_used)]

mod common;

use chrono::Weekday;
use common::{DAY, HOUR, World, at, built, edition, played, song, tracks};
use starr_core::language::Language;
use starr_core::listening::TimeZone;
use starr_mix::{
    About, Edition, Editions, Family, Kept, MAX_TRACKS, MIN_TRACKS, Mix, Outcome, PartOfDay,
    Period, Pick, Reason, Withdrawn,
};

const NOW: &str = "2026-12-18T09:00:00Z"; // a Friday

/// Sixty artists with five tracks each. Every first track was played four
/// times in the last month.
fn recently_heard() -> World {
    let mut world = World::new("UTC", 60, 5);
    for artist in 0..60 {
        let first = at(NOW) - 30 * DAY + artist * 60;
        world.play(artist * 5 + 1, 4, first, 5 * DAY);
    }
    world
}

#[test]
fn on_repeat_holds_what_was_played_most_lately_and_says_how_often() {
    let mut world = recently_heard();
    world.play(7, 12, at(NOW) - 12 * DAY, DAY);
    // Often, but long ago.
    world.play(12, 300, at(NOW) - 900 * DAY, DAY);
    let mix = world.mix(Family::OnRepeat, &[], at(NOW));
    assert_eq!(mix.tracks.len(), MAX_TRACKS);
    assert_eq!(mix.tracks[0].track, 7);
    assert_eq!(
        mix.tracks[0].reason,
        Reason::PlayedSince {
            since: at(NOW) - 12 * DAY,
            plays: 12
        }
    );
    assert!(!tracks(&mix).contains(&12));
    assert_eq!(
        mix.about,
        About::OnRepeat {
            since: at(NOW) - 30 * DAY,
            plays: 252
        }
    );
}

#[test]
fn on_repeat_shows_an_artist_as_often_as_the_member_played_them() {
    let mut world = World::new("UTC", 60, 8);
    for track in 1..=8 {
        world.play(track, 20, at(NOW) - 20 * DAY, DAY);
    }
    for artist in 1..60 {
        world.play(artist * 8 + 1, 4, at(NOW) - 20 * DAY, 5 * DAY);
    }
    let mix = world.mix(Family::OnRepeat, &[], at(NOW));
    let of_first: Vec<usize> = tracks(&mix)
        .iter()
        .enumerate()
        .filter(|(_, track)| **track <= 8)
        .map(|(place, _)| place)
        .collect();
    assert_eq!(of_first, [0, 4, 8, 12, 16, 20, 24, 28]);
}

#[test]
fn on_repeat_looks_further_back_only_when_it_has_to() {
    let mut world = recently_heard();
    // Enough songs in the latest 500 plays: what came before does not count.
    for artist in 0..60 {
        world.play(artist * 5 + 1, 5, at(NOW) - 25 * DAY, DAY);
        world.play(artist * 5 + 2, 50, at(NOW) - 100 * DAY, DAY);
    }
    let mix = world.mix(Family::OnRepeat, &[], at(NOW));
    assert!(mix.tracks.iter().all(|pick| pick.track % 5 == 1));
    let About::OnRepeat { plays, .. } = mix.about else {
        panic!("{mix:?}");
    };
    assert_eq!(plays, 500);
}

#[test]
fn on_repeat_looks_back_until_it_finds_enough() {
    // The latest 600 plays are of ten songs; the others were played before.
    let mut world = World::new("UTC", 60, 1);
    for track in 1..=10 {
        world.play(track, 60, at(NOW) - 20 * DAY + track, 6 * HOUR);
    }
    for track in 11..=60 {
        world.play(track, 4, at(NOW) - 60 * DAY + track, DAY);
    }
    let mix = world.mix(Family::OnRepeat, &[], at(NOW));
    assert_eq!(mix.tracks.len(), MAX_TRACKS);
    assert!(matches!(mix.about, About::OnRepeat { plays: 800, .. }));
}

#[test]
fn on_repeat_ends_when_nothing_was_heard_for_half_a_year() {
    let world = recently_heard();
    let later = at(NOW) + 200 * DAY;
    assert_eq!(
        world.build(Family::OnRepeat, &[], later, 1),
        Outcome::Withdraw(Withdrawn::TooFewTracks {
            found: 0,
            needed: MIN_TRACKS
        })
    );
}

#[test]
fn a_weekly_mix_stays_until_monday() {
    let mut world = recently_heard();
    world.zone = starr_core::listening::TimeZone::parse("Europe/Berlin").unwrap();
    let first = edition(&world.mix(Family::OnRepeat, &[], at(NOW)), at(NOW));
    let again = |now: &str| world.build(Family::OnRepeat, std::slice::from_ref(&first), at(now), 2);
    assert_eq!(again(NOW), Outcome::Leave(Kept::Current));
    // Sunday, 23:59 in Berlin, and a minute later.
    assert_eq!(again("2026-12-20T22:59:00Z"), Outcome::Leave(Kept::Current));
    built(again("2026-12-20T23:00:00Z"));
}

/// Forty songs each in October 2024 and in May 2023, twice a song.
fn years_ago() -> World {
    let mut world = World::new("UTC", 60, 5);
    for artist in 0..40 {
        world.play(
            artist * 5 + 1,
            3,
            at("2024-10-03T10:00:00Z") + artist * 60,
            DAY,
        );
        world.play(
            artist * 5 + 2,
            3,
            at("2023-05-03T10:00:00Z") + artist * 60,
            DAY,
        );
    }
    world
}

#[test]
fn back_then_changes_every_week_and_names_its_period() {
    let world = years_ago();
    let mut now = at(NOW);
    let mut editions: Vec<Edition> = Vec::new();
    let mut titles = Vec::new();
    for _ in 0..8 {
        let mix = world.mix(Family::BackThen, &editions, now);
        let About::BackThen { period, plays } = mix.about else {
            panic!("{mix:?}");
        };
        assert_eq!(plays, 120);
        for pick in &mix.tracks {
            assert_eq!(pick.reason, Reason::PlayedIn { period, plays: 3 });
        }
        let title = mix.about.title(Language::English);
        assert_ne!(titles.last(), Some(&title));
        titles.push(title);
        editions.push(edition(&mix, now));
        now += 7 * DAY;
    }
    assert_eq!(titles[..4], titles[4..], "all four before one comes again");
    for title in [
        "Your October 2024",
        "Your May 2023",
        "Your 2024",
        "Your 2023",
    ] {
        assert!(titles.iter().any(|t| t == title), "{title}: {titles:?}");
    }
}

#[test]
fn back_then_takes_months_by_the_members_calendar() {
    let mut world = World::new("Pacific/Auckland", 40, 5);
    // The last evening of September in UTC is October in Auckland.
    for artist in 0..40 {
        world.play(artist * 5 + 1, 6, at("2024-09-30T12:00:00Z") + artist, 60);
    }
    let period = |mix: &Mix| match &mix.about {
        About::BackThen { period, .. } => *period,
        about => panic!("{about:?}"),
    };
    let october = Period::Month {
        year: 2024,
        month: 10,
    };
    let first = world.mix(Family::BackThen, &[], at(NOW));
    let later = at(NOW) + 7 * DAY;
    let second = world.mix(Family::BackThen, &[edition(&first, at(NOW))], later);
    let mut both = [period(&first), period(&second)];
    both.sort_by_key(|period| matches!(period, Period::Year(_)));
    assert_eq!(both, [october, Period::Year(2024)]);
}

#[test]
fn back_then_waits_until_a_period_is_half_a_year_old_and_does_not_repeat_itself() {
    let mut world = World::new("UTC", 40, 5);
    for artist in 0..40 {
        world.play(
            artist * 5 + 1,
            6,
            at("2026-01-10T10:00:00Z") + artist * 60,
            DAY,
        );
    }
    // January was over for 179 days on July 30, for 180 on the day after.
    assert_eq!(
        world.build(Family::BackThen, &[], at("2026-07-30T10:00:00Z"), 1),
        Outcome::Withdraw(Withdrawn::TooFewTracks {
            found: 0,
            needed: MIN_TRACKS
        })
    );
    let now = at("2026-07-31T10:00:00Z");
    let mix = world.mix(Family::BackThen, &[], now);
    assert_eq!(mix.about.title(Language::German), "Dein Januar 2026");
    // It is the only one: no second edition of the same.
    let first = [edition(&mix, now)];
    assert_eq!(
        world.build(Family::BackThen, &first, now + 7 * DAY, 1),
        Outcome::Leave(Kept::NothingNew)
    );
}

/// For every artist one track for each part of the day, played ten times at
/// 7, 14, 19 and 23 o'clock, and a fifth one never.
fn all_day_long(zone: &str, first_day: &str) -> World {
    let mut world = World::new(zone, 60, 5);
    let zone = offset(zone, first_day);
    for artist in 0..60 {
        for (n, hour) in (1..).zip([7, 14, 19, 23]) {
            let first = at(first_day) - zone + hour * HOUR + artist * 30;
            world.play(artist * 5 + n, 10, first, DAY);
        }
    }
    world
}

/// The offset of a zone at a time, for zones without a change in the test's
/// plays.
fn offset(zone: &str, time: &str) -> i64 {
    let zone = starr_core::listening::TimeZone::parse(zone).unwrap();
    i64::from(zone.spans(at(time), at(time))[0].offset_seconds)
}

#[test]
fn your_day_fits_the_part_of_the_day_where_the_member_is() {
    let world = all_day_long("Asia/Tokyo", "2026-12-01T00:00:00Z");
    for (now, n, part, title) in [
        // 18:00 in UTC is 3 in the morning in Tokyo: still Friday's night.
        (
            "2026-12-18T18:00:00Z",
            4,
            PartOfDay::Night,
            "Your Friday night",
        ),
        (
            "2026-12-18T20:00:00Z",
            1,
            PartOfDay::Morning,
            "Your Saturday morning",
        ),
        (
            "2026-12-19T03:00:00Z",
            2,
            PartOfDay::Afternoon,
            "Your Saturday afternoon",
        ),
        (
            "2026-12-19T08:00:00Z",
            3,
            PartOfDay::Evening,
            "Your Saturday evening",
        ),
        (
            "2026-12-19T13:00:00Z",
            4,
            PartOfDay::Night,
            "Your Saturday night",
        ),
    ] {
        let mix = world.mix(Family::YourDay, &[], at(now));
        assert_eq!(mix.about.title(Language::English), title);
        assert_eq!(mix.tracks.len(), MAX_TRACKS);
        for pick in &mix.tracks {
            assert_eq!(pick.track % 5, n % 5, "{title}");
            assert_eq!(pick.reason, Reason::PlayedAt { part, plays: 10 });
        }
    }
}

#[test]
fn a_part_of_the_day_begins_on_the_hour() {
    let world = all_day_long("UTC", "2026-12-01T00:00:00Z");
    let part = |time: &str| {
        let now = at(&format!("2026-12-18T{time}Z"));
        match world.mix(Family::YourDay, &[], now).about {
            About::YourDay { part, weekday, .. } => (part, weekday),
            about => panic!("{about:?}"),
        }
    };
    for (before, from, part_before, part_from) in [
        ("04:59:59", "05:00:00", PartOfDay::Night, PartOfDay::Morning),
        (
            "11:59:59",
            "12:00:00",
            PartOfDay::Morning,
            PartOfDay::Afternoon,
        ),
        (
            "16:59:59",
            "17:00:00",
            PartOfDay::Afternoon,
            PartOfDay::Evening,
        ),
        ("21:59:59", "22:00:00", PartOfDay::Evening, PartOfDay::Night),
    ] {
        assert_eq!(part(before).0, part_before, "{before}");
        assert_eq!(part(from), (part_from, Weekday::Fri), "{from}");
    }
    assert_eq!(part("04:59:59").1, Weekday::Thu);
}

#[test]
fn plays_keep_their_hour_when_the_clocks_change() {
    // Berlin: summer time until 2026-10-25. At 10:30 UTC it was 12:30 before
    // that and 11:30 since: afternoon, then morning.
    let mut world = World::new("Europe/Berlin", 60, 2);
    for artist in 0..60 {
        world.play(artist * 2 + 1, 5, at("2026-10-15T10:30:00Z") + artist, DAY);
        world.play(artist * 2 + 2, 5, at("2026-10-26T10:30:00Z") + artist, DAY);
    }
    for (now, odd) in [("2026-11-02T08:00:00Z", 0), ("2026-11-02T12:00:00Z", 1)] {
        let mix = world.mix(Family::YourDay, &[], at(now));
        assert!(tracks(&mix).iter().all(|track| track % 2 == odd), "{now}");
    }
    // The night with 25 hours is one night, from 22:00 to 4:59.
    let night = at("2026-10-24T20:00:00Z");
    let mut world = all_day_long("Europe/Berlin", "2026-10-01T00:00:00Z");
    world.plays.retain(|play| play.at < night);
    let first = [edition(&world.mix(Family::YourDay, &[], night), night)];
    assert_eq!(
        world.build(Family::YourDay, &first, at("2026-10-25T03:59:59Z"), 1),
        Outcome::Leave(Kept::Current)
    );
    let morning = world.mix(Family::YourDay, &first, at("2026-10-25T04:00:00Z"));
    assert_eq!(morning.about.title(Language::German), "Dein Sonntagmorgen");
}

#[test]
fn your_day_takes_other_songs_of_the_artists_when_too_little_is_known() {
    let mut world = World::new("UTC", 30, 10);
    // 15 songs in the morning, the rest of the artists in the evening.
    for artist in 0..15 {
        world.play(artist * 10 + 1, 8, at("2026-12-01T08:00:00Z") + artist, DAY);
    }
    for artist in 15..30 {
        world.play(artist * 10 + 1, 8, at("2026-12-01T19:00:00Z") + artist, DAY);
    }
    let mix = world.mix(Family::YourDay, &[], at(NOW));
    let part = PartOfDay::Morning;
    let (familiar, other): (Vec<&Pick>, Vec<&Pick>) = mix
        .tracks
        .iter()
        .partition(|pick| pick.reason == Reason::PlayedAt { part, plays: 8 });
    assert_eq!((familiar.len(), other.len()), (15, 15), "at most half");
    for pick in other {
        assert_eq!(pick.reason, Reason::ArtistPlayedAt { part, plays: 8 });
        assert!(pick.track <= 150);
    }
}

#[test]
fn your_day_prefers_what_is_played_then_to_what_is_always_played() {
    let mut world = World::new("UTC", 80, 1);
    for track in 1..=40 {
        world.play(track, 10, at("2026-12-01T08:00:00Z") + track, DAY);
        // More often in the morning, but as often all day.
        for hour in [8, 14, 19, 23] {
            let first = at("2026-12-01T00:00:00Z") + hour * HOUR + track;
            world.play(track + 40, 12, first, DAY);
        }
    }
    let fitting: usize = (0..10)
        .map(|seed| built(world.build(Family::YourDay, &[], at(NOW), seed)))
        .map(|mix| tracks(&mix).iter().filter(|track| **track <= 40).count())
        .sum();
    assert!(fitting > 240, "{fitting} of 400");
}

#[test]
fn your_day_draws_from_the_best_so_that_two_editions_differ() {
    let mut world = World::new("UTC", 200, 1);
    for track in 1..=200 {
        let times = if track <= 120 { 6 } else { 5 };
        world.play(track, times, at("2026-12-01T08:00:00Z") + track, DAY);
    }
    let editions = [1, 2].map(|seed| {
        let mix = built(world.build(Family::YourDay, &[], at(NOW), seed));
        let mut tracks = tracks(&mix);
        tracks.sort_unstable();
        tracks
    });
    assert_ne!(editions[0], editions[1]);
    assert!(editions.iter().flatten().all(|track| *track <= 120));

    // The draw follows the score: what is played most is nearly always in.
    for track in 1..=10 {
        world.play(track, 300, at("2026-12-01T08:00:00Z") + track * 300, 1);
    }
    let mix = tracks(&world.mix(Family::YourDay, &[], at(NOW)));
    assert_eq!(mix.iter().filter(|track| **track <= 10).count(), 10);
}

#[test]
fn your_day_gives_equals_at_the_cut_their_fair_chance() {
    // 60 songs rated higher, 340 alike: the cut goes through the equals.
    let mut world = World::new("UTC", 400, 1);
    for track in 1..=400 {
        let times = if track <= 60 { 8 } else { 4 };
        // All in one second, or the later ones would count a little more.
        world.play(track, times, at("2026-12-01T08:00:00Z"), DAY);
    }
    let of_equals: usize = (0..10)
        .map(|seed| built(world.build(Family::YourDay, &[], at(NOW), seed)))
        .map(|mix| tracks(&mix).iter().filter(|track| **track > 60).count())
        .sum();
    assert!((80..200).contains(&of_equals), "{of_equals} of 400");
}

#[test]
fn who_never_listens_at_night_keeps_the_evenings_mix_until_morning() {
    let mut world = all_day_long("UTC", "2026-12-01T00:00:00Z");
    world.plays.retain(|play| play.at % DAY < 22 * HOUR);
    let evening = at("2026-12-17T18:00:00Z");
    let editions = [edition(&world.mix(Family::YourDay, &[], evening), evening)];
    let (found, needed) = (0, MIN_TRACKS);
    let build = |editions: &[Edition], now| world.build(Family::YourDay, editions, now, 1);
    let night = evening + 5 * HOUR;
    assert_eq!(
        build(&editions, night),
        Outcome::Leave(Kept::TooFewTracks { found, needed })
    );
    built(build(&editions, evening + 12 * HOUR));
    // An old one does not stay for that, and without one there is nothing.
    let days_later = night + 3 * DAY;
    for outcome in [build(&editions, days_later), build(&[], night)] {
        let none = Withdrawn::TooFewTracks { found, needed };
        assert_eq!(outcome, Outcome::Withdraw(none));
    }
}

#[test]
fn too_little_to_change_leaves_the_mix_as_it_is() {
    // Only 25 songs, and nothing else by their artists.
    let mut world = World::new("UTC", 25, 1);
    for track in 1..=25 {
        world.play(track, 12, at("2026-12-01T08:00:00Z") + track, DAY);
    }
    let yesterday = [edition(
        &world.mix(Family::YourDay, &[], at(NOW) - DAY),
        at(NOW) - DAY,
    )];
    assert_eq!(
        world.build(Family::YourDay, &yesterday, at(NOW), 1),
        Outcome::Leave(Kept::NothingNew)
    );
    // The day after, yesterday's edition is none from yesterday any more.
    built(world.build(Family::YourDay, &yesterday, at(NOW) + DAY, 1));
}

#[test]
fn with_few_songs_the_mix_still_is_for_the_time_it_is() {
    // 25 songs for each part of the day, and nothing else by their artists.
    let mut world = World::new("UTC", 100, 1);
    let parts = [
        (6, PartOfDay::Morning),
        (13, PartOfDay::Afternoon),
        (18, PartOfDay::Evening),
        (23, PartOfDay::Night),
    ];
    for (n, (hour, _)) in (0..).zip(parts) {
        for track in 1..=25 {
            let first = at("2026-12-01T00:00:00Z") + hour * HOUR + track;
            world.play(n * 25 + track, 10, first, DAY);
        }
    }
    let mut editions = Vec::new();
    for day in 0..3 {
        for (hour, part) in parts {
            let now = at("2026-12-18T00:00:00Z") + day * DAY + hour * HOUR;
            let mix = world.mix(Family::YourDay, &editions, now);
            assert!(matches!(mix.about, About::YourDay { part: p, .. } if p == part));
            editions.push(edition(&mix, now));
        }
    }
}

#[test]
fn yesterdays_songs_come_again_only_as_far_as_needed() {
    // Mornings with `songs` songs, and evenings with others in between.
    let repeated = |songs: i64| {
        let mut world = World::new("UTC", 160, 1);
        for track in 1..=songs {
            world.play(track, 10, at("2026-12-01T08:00:00Z") + track, DAY);
        }
        for track in 61..=160 {
            world.play(track, 10, at("2026-12-01T18:00:00Z") + track, DAY);
        }
        let mut editions = Vec::new();
        for now in [at(NOW), at(NOW) + 10 * HOUR, at(NOW) + DAY] {
            editions.push(edition(&world.mix(Family::YourDay, &editions, now), now));
        }
        let (yesterday, today) = (&editions[0].tracks, &editions[2].tracks);
        let again = today.iter().filter(|track| yesterday.contains(track));
        (again.count(), today.len())
    };
    // 14 new songs and a third of 21 make a mix; 13 do not, but all are in.
    assert_eq!(repeated(54), (7, 21));
    assert_eq!(repeated(53), (27, 40));
}

#[test]
fn the_same_few_songs_all_day_give_no_new_mix_for_a_day_and_a_half() {
    let mut world = World::new("UTC", 50, 1);
    for track in 1..=50 {
        world.play(track, 60, at("2026-12-01T00:00:00Z") + track, 6 * HOUR);
    }
    let night = at("2026-12-17T23:00:00Z");
    let first = [edition(&world.mix(Family::YourDay, &[], night), night)];
    let later = |hours| world.build(Family::YourDay, &first, night + hours * HOUR, 1);
    for hours in [7, 14, 19, 24, 31] {
        assert_eq!(later(hours), Outcome::Leave(Kept::NothingNew), "{hours}");
    }
    built(later(37));
}

#[test]
fn who_listens_only_in_the_evening_keeps_the_playlist() {
    let mut world = World::new("UTC", 25, 1);
    for track in 1..=25 {
        world.play(track, 12, at("2026-12-01T18:00:00Z") + track, DAY);
    }
    let mut editions = Vec::new();
    for hours in (0..14 * 24).step_by(6) {
        let now = at("2026-12-14T18:00:00Z") + hours * HOUR;
        match world.build(Family::YourDay, &editions, now, 1) {
            Outcome::Build(mix) => editions.push(edition(&mix, now)),
            Outcome::Leave(_) => {}
            Outcome::Withdraw(why) => panic!("{why:?} after {hours} hours"),
        }
    }
    assert!(editions.len() >= 7, "{}", editions.len());
}

#[test]
fn a_mix_returns_as_soon_as_what_it_lacked_is_there_again() {
    let now = at(NOW);
    for (world, family) in [
        (recently_heard(), Family::OnRepeat),
        (recently_heard(), Family::YourDay),
        (years_ago(), Family::BackThen),
    ] {
        let first = [edition(&world.mix(family, &[], now), now)];
        let withdrawn = Editions {
            current: None,
            earlier: &first,
            beside: &[],
            closed: &[],
        };
        let library = world.library();
        let history = world.history(&library);
        built(starr_mix::build(&history, family, withdrawn, now + HOUR, 1));
    }
}

#[test]
fn no_mix_without_enough_plays_and_artists() {
    let too_little = |world: &World| {
        let outcomes = Family::ALL.map(|family| world.build(family, &[], at(NOW), 1));
        assert!(outcomes.iter().all(|outcome| *outcome == outcomes[0]));
        match outcomes[0] {
            Outcome::Withdraw(Withdrawn::TooLittleHeard { plays, artists }) => (plays, artists),
            ref other => panic!("{other:?}"),
        }
    };
    let mut world = World::new("UTC", 25, 10);
    for track in 1..=240 {
        world.play(track, 1, at(NOW) - 10 * DAY + track, 1);
    }
    assert_eq!(too_little(&world), (240, 24));
    world.play(241, 1, at(NOW) - DAY, 1);
    assert!(!matches!(
        world.build(Family::YourDay, &[], at(NOW), 1),
        Outcome::Withdraw(Withdrawn::TooLittleHeard { .. })
    ));

    // What was skipped, is not in the library or lies ahead is no play, and
    // a history that was deleted takes the mix with it at once.
    // 42 fewer, and still every artist.
    world
        .plays
        .retain(|play| play.track > 210 || play.track % 10 < 8);
    world.plays.push(played(at(NOW) + 60, 1));
    world.plays.push(played(at(NOW) - DAY, 9_999));
    let mut skipped = played(at(NOW) - DAY, 1);
    skipped.streamed_ms = Some(29_999);
    world.plays.push(skipped);
    assert_eq!(too_little(&world).0, 199);
    skipped.streamed_ms = Some(30_000);
    world.plays.push(skipped);
    assert!(!matches!(
        world.build(Family::YourDay, &[], at(NOW), 1),
        Outcome::Withdraw(Withdrawn::TooLittleHeard { .. })
    ));
    let before = edition(
        &recently_heard().mix(Family::OnRepeat, &[], at(NOW)),
        at(NOW),
    );
    world.plays.clear();
    assert!(matches!(
        world.build(Family::OnRepeat, &[before], at(NOW), 1),
        Outcome::Withdraw(Withdrawn::TooLittleHeard { .. })
    ));
}

#[test]
fn a_song_owned_twice_is_one_and_its_plays_add_up() {
    let mut world = recently_heard();
    let copy = |title: &str, album: &str| {
        let mut copy = song("Artist 0", title);
        copy.album = Some(album.into());
        copy
    };
    world
        .tracks
        .push((901, copy("Track 0 (Remastered 2011)", "Best of")));
    world.tracks.push((902, copy("Track 0 (Live)", "On Stage")));
    world.play(901, 4, at(NOW) - 5 * DAY, HOUR);
    world.play(902, 3, at(NOW) - 4 * DAY, HOUR);
    // One play that two sources describe, each as another copy.
    world.play(1, 4, at(NOW) - 5 * DAY, HOUR);
    let mix = world.mix(Family::OnRepeat, &[], at(NOW));
    let plays = |track| {
        let pick = mix.tracks.iter().find(|pick| pick.track == track)?;
        match pick.reason {
            Reason::PlayedSince { plays, .. } => Some(plays),
            reason => panic!("{reason:?}"),
        }
    };
    assert_eq!((plays(1), plays(901)), (Some(8), None));
}

#[test]
fn two_movements_of_the_same_name_are_two_songs() {
    let mut world = recently_heard();
    // A copy without a length does not join the two.
    for (track, ms) in [(900, None), (901, Some(180_000)), (902, Some(540_000))] {
        let mut movement = song("Artist 0", "Allegro");
        movement.duration_ms = ms;
        world.tracks.push((track, movement));
    }
    world.play(902, 12, at(NOW) - 5 * DAY, HOUR);
    let mix = tracks(&world.mix(Family::OnRepeat, &[], at(NOW)));
    assert!(mix.contains(&902) && !mix.contains(&901));
}

#[test]
fn neither_jingles_nor_dj_sets_are_in_a_mix() {
    let mut world = recently_heard();
    for (track, ms) in [
        (7, 29_999),
        (12, 20 * 60_000 + 1),
        (17, 30_000),
        (22, 1_200_000),
    ] {
        world.tracks[track - 1].1.duration_ms = Some(ms);
        world.play(i64::try_from(track).unwrap(), 20, at(NOW) - 5 * DAY, HOUR);
    }
    world.tracks[26].1.duration_ms = None;
    world.play(27, 20, at(NOW) - 5 * DAY, HOUR);
    let mix = tracks(&world.mix(Family::OnRepeat, &[], at(NOW)));
    let held = [7, 12, 17, 22, 27].map(|track| mix.contains(&track));
    assert_eq!(held, [false, false, true, true, true]);
}

#[test]
fn titles_are_plain_in_both_languages() {
    let both = |about: About| [Language::English, Language::German].map(|l| about.title(l));
    let month = |month| About::BackThen {
        period: Period::Month { year: 2024, month },
        plays: 1,
    };
    let day = |weekday, part| About::YourDay {
        weekday,
        part,
        plays: 1,
    };
    let year = About::BackThen {
        period: Period::Year(2019),
        plays: 1,
    };
    for (about, english, german) in [
        (
            About::OnRepeat { since: 0, plays: 1 },
            "On repeat",
            "In Dauerschleife",
        ),
        (year, "Your 2019", "Dein 2019"),
        (month(1), "Your January 2024", "Dein Januar 2024"),
        (month(10), "Your October 2024", "Dein Oktober 2024"),
        (month(12), "Your December 2024", "Dein Dezember 2024"),
        (
            day(Weekday::Fri, PartOfDay::Morning),
            "Your Friday morning",
            "Dein Freitagmorgen",
        ),
        (
            day(Weekday::Sat, PartOfDay::Afternoon),
            "Your Saturday afternoon",
            "Dein Samstagnachmittag",
        ),
        (
            day(Weekday::Sun, PartOfDay::Evening),
            "Your Sunday evening",
            "Dein Sonntagabend",
        ),
        (
            day(Weekday::Mon, PartOfDay::Night),
            "Your Monday night",
            "Deine Montagnacht",
        ),
    ] {
        assert_eq!(both(about), [english, german]);
    }
}

#[test]
fn debug_output_names_nothing() {
    let mut world = recently_heard();
    world.tracks.push((777_777, song("Secret", "Secret")));
    world.play(777_777, 30, at(NOW) - 5 * DAY, HOUR);
    let library = world.library();
    let history = world.history(&library);
    let outcome = world.build(Family::OnRepeat, &[], at(NOW), 1);
    let mix = built(outcome.clone());
    assert_eq!(mix.tracks[0].track, 777_777);
    let shown = format!(
        "{library:?} {history:?} {outcome:?} {:?} {:?} {:?}",
        mix.tracks,
        edition(&mix, at(NOW)),
        world.plays[0],
    );
    assert!(
        !shown.contains("Secret") && !shown.contains("777"),
        "{shown}"
    );
}

#[test]
fn a_mix_is_renewed_when_the_engine_calls_it_due() {
    let zone = TimeZone::parse("Europe/Vienna").unwrap();
    for (family, built, renewed) in [
        // Friday evening, until the night begins.
        (
            Family::YourDay,
            "2026-12-18T16:00:00Z",
            "2026-12-18T21:00:00Z",
        ),
        // The night belongs to one day, across midnight.
        (
            Family::YourDay,
            "2026-12-18T21:00:00Z",
            "2026-12-19T04:00:00Z",
        ),
        // The clocks go forward at 01:00 UTC, so 5 o'clock comes earlier.
        (
            Family::YourDay,
            "2026-03-28T21:30:00Z",
            "2026-03-29T03:00:00Z",
        ),
        // And back: the night has an hour more.
        (
            Family::YourDay,
            "2026-10-24T20:07:00Z",
            "2026-10-25T04:00:00Z",
        ),
        (
            Family::OnRepeat,
            "2026-12-18T16:00:00Z",
            "2026-12-20T23:00:00Z",
        ),
        (
            Family::BackThen,
            "2026-10-18T22:00:00Z",
            "2026-10-25T23:00:00Z",
        ),
    ] {
        assert_eq!(family.renewed_at(&zone, at(built)), at(renewed), "{built}");
    }
    let kathmandu = TimeZone::parse("Asia/Kathmandu").unwrap();
    assert_eq!(
        Family::YourDay.renewed_at(&kathmandu, at("2026-12-18T00:00:00Z")),
        at("2026-12-18T06:15:00Z")
    );
}

#[test]
fn what_a_mix_says_of_itself_is_stored_as_it_always_was() {
    for (about, stored) in [
        (
            About::OnRepeat { since: 5, plays: 7 },
            r#"{"on_repeat":{"since":5,"plays":7}}"#,
        ),
        (
            About::BackThen {
                period: Period::Month {
                    year: 2024,
                    month: 10,
                },
                plays: 7,
            },
            r#"{"back_then":{"period":{"month":{"year":2024,"month":10}},"plays":7}}"#,
        ),
        (
            About::YourDay {
                weekday: Weekday::Fri,
                part: PartOfDay::Evening,
                plays: 7,
            },
            r#"{"your_day":{"weekday":"Fri","part":"evening","plays":7}}"#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&about).unwrap(), stored);
        assert_eq!(serde_json::from_str::<About>(stored).unwrap(), about);
    }
    let reason = r#"{"played_in":{"period":{"year":2019},"plays":3}}"#;
    assert_eq!(
        serde_json::from_str::<Reason>(reason).unwrap(),
        Reason::PlayedIn {
            period: Period::Year(2019),
            plays: 3
        }
    );
    for family in Family::ALL {
        assert_eq!(Family::parse(family.as_str()), Some(family));
    }
}

#[test]
fn a_kept_edition_is_named_after_the_mix_and_its_day() {
    let about = About::OnRepeat { since: 0, plays: 9 };
    let zone = TimeZone::parse("Europe/Vienna").unwrap();
    // Already the next day there.
    let built_at = at("2026-03-04T23:30:00Z");
    assert_eq!(
        about.kept_title(Language::English, &zone, built_at),
        "On repeat (March 5, 2026)"
    );
    assert_eq!(
        about.kept_title(Language::German, &zone, built_at),
        "In Dauerschleife (5. März 2026)"
    );
}
