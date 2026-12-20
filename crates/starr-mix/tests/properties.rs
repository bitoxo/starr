//! What holds for every mix, over many invented histories.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Datelike, Timelike};
use common::{DAY, Dice, HOUR, World, at, edition, in_turn, song, tracks};
use starr_core::listening::TimeZone;
use starr_mix::{
    About, Edition, Family, MAX_TRACKS, MIN_TRACKS, Mix, Outcome, PartOfDay, Period, Reason, build,
};

const NOW: &str = "2026-12-18T09:00:00Z";
const ZONES: [&str; 4] = ["UTC", "Europe/Berlin", "America/New_York", "Asia/Kolkata"];

/// A household and a member, and who is credited on each track.
struct Case {
    world: World,
    artists: HashMap<i64, Vec<i64>>,
    /// Some tracks credit two artists.
    shared: bool,
}

/// Small and large libraries, short and long histories, favourites or none.
fn case(seed: u64) -> Case {
    let mut dice = Dice(seed);
    let dice = &mut dice;
    let shared = dice.roll(2) == 0;
    let everyone = 20 + dice.roll(150);
    let count = 30 + dice.roll(600);
    let mut artists = HashMap::new();
    let mut owned = Vec::new();
    for id in 1..=count {
        let mut credited = vec![dice.favour(everyone)];
        let guest = dice.favour(everyone);
        if shared && dice.roll(3) == 0 && guest != credited[0] {
            credited.push(guest);
        }
        let names: Vec<String> = credited.iter().map(|a| format!("Artist {a}")).collect();
        let written = names.join([", ", " & ", " feat. "][usize::try_from(id % 3).unwrap()]);
        owned.push((id, song(&written, &format!("Track {id}"))));
        artists.insert(id, credited);
    }
    let days = 5 + dice.roll(2_000);
    let tastes = 20 + dice.roll(count);
    let mut plays = Vec::new();
    for _ in 0..150 + dice.roll(6_000) {
        let day = dice.roll(days);
        let hour = if dice.roll(3) == 0 {
            dice.roll(24)
        } else {
            7 + dice.favour(16)
        };
        let time = at(NOW) - day * DAY - hour * HOUR - dice.roll(HOUR);
        plays.push(common::played(time, 1 + dice.favour(tastes.min(count))));
    }
    // Nobody plays a track twice in one second.
    plays.sort_by_key(|play| (play.at, play.track));
    plays.dedup_by_key(|play| (play.at, play.track));
    let zone = ZONES[usize::try_from(dice.roll(4)).unwrap()];
    Case {
        world: World {
            zone: TimeZone::parse(zone).unwrap(),
            tracks: owned,
            plays,
        },
        artists,
        shared,
    }
}

impl Case {
    /// How many places apart the closest two tracks of an artist are, and
    /// the most tracks of one.
    fn artists(&self, mix: &Mix) -> (usize, usize) {
        let mut places: HashMap<i64, Vec<usize>> = HashMap::new();
        for (place, track) in tracks(mix).iter().enumerate() {
            for artist in &self.artists[track] {
                places.entry(*artist).or_default().push(place);
            }
        }
        let gaps = places
            .values()
            .flat_map(|p| p.windows(2).map(|w| w[1] - w[0]));
        let most = places.values().map(Vec::len).max().unwrap();
        (gaps.min().unwrap_or(usize::MAX), most)
    }

    /// The largest distance up to 4 that one artist per track allows.
    fn possible_gap(&self, mix: &Mix) -> usize {
        let mut counts: HashMap<i64, usize> = HashMap::new();
        for track in tracks(mix) {
            *counts.entry(self.artists[&track][0]).or_default() += 1;
        }
        let most = *counts.values().max().unwrap();
        let as_many = counts.values().filter(|count| **count == most).count();
        (1..=4)
            .rev()
            .find(|gap| (most - 1) * gap + as_many <= mix.tracks.len())
            .unwrap_or(1)
    }

    fn check(&self, family: Family, mix: &Mix, editions: &[Edition], now: i64) {
        let length = mix.tracks.len();
        assert!((MIN_TRACKS..=MAX_TRACKS).contains(&length), "{length}");
        let different: HashSet<i64> = tracks(mix).into_iter().collect();
        assert_eq!(different.len(), length);

        let (gap, most) = self.artists(mix);
        if family != Family::OnRepeat {
            assert!(most <= 3, "{most} of one artist");
            assert!(gap >= 4, "{gap} apart");
        } else if !self.shared {
            assert!(gap >= self.possible_gap(mix), "{gap} apart");
        }

        let unfamiliar = |reason| matches!(reason, Reason::ArtistPlayedAt { .. });
        let others = mix.tracks.iter().filter(|pick| unfamiliar(pick.reason));
        assert!(others.count() * 2 <= length);
        assert!(!unfamiliar(mix.tracks[0].reason) && !unfamiliar(mix.tracks[length - 1].reason));

        if let About::YourDay { part, .. } = mix.about {
            let same_part = |about| matches!(about, About::YourDay { part: p, .. } if p == part);
            let previous = editions.last();
            let yesterday = editions.iter().rev().find(|e| same_part(e.about));
            let repeated = |before: &Edition| {
                let of_yesterday = now - before.built_at <= DAY;
                let repeated = before.tracks.iter().filter(|t| different.contains(t));
                if of_yesterday {
                    repeated.count() * 3
                } else {
                    0
                }
            };
            assert!(previous.is_none_or(|before| repeated(before) <= length));
            if let Some(before) = yesterday.filter(|before| repeated(before) > length) {
                // Only because there would have been too little else.
                let mut fresh: HashMap<i64, usize> = HashMap::new();
                for (track, plays) in self.plays_by_part(part, now) {
                    if plays >= 2 && !before.tracks.contains(&track) {
                        *fresh.entry(self.artists[&track][0]).or_default() += 1;
                    }
                }
                let fresh: usize = fresh.values().map(|songs| songs.min(&3)).sum();
                assert!(fresh < MAX_TRACKS, "{fresh}");
            }
        }
        self.check_reasons(mix, now);
    }

    /// Year, month and hour on the member's clock.
    fn local(&self, at: i64) -> (i32, u32, u32) {
        let offset = self.world.zone.spans(at, at)[0].offset_seconds;
        let local = DateTime::from_timestamp(at + i64::from(offset), 0).unwrap();
        (local.year(), local.month(), local.hour())
    }

    fn plays_by_part(&self, part: PartOfDay, now: i64) -> HashMap<i64, usize> {
        let mut plays = HashMap::new();
        for play in self.world.plays.iter().filter(|play| play.at <= now) {
            let of = match self.local(play.at).2 {
                5..=11 => PartOfDay::Morning,
                12..=16 => PartOfDay::Afternoon,
                17..=21 => PartOfDay::Evening,
                _ => PartOfDay::Night,
            };
            *plays.entry(play.track).or_default() += usize::from(of == part);
        }
        plays
    }

    /// Every figure can be counted again in the plays.
    fn check_reasons(&self, mix: &Mix, now: i64) {
        let by_part = match mix.about {
            About::YourDay { part, .. } => self.plays_by_part(part, now),
            _ => HashMap::new(),
        };
        for pick in &mix.tracks {
            let plays = self.world.plays.iter();
            let own = plays.filter(|play| play.track == pick.track && play.at <= now);
            let (told, counted) = match pick.reason {
                Reason::PlayedSince { since, plays } => {
                    (plays, own.filter(|play| play.at >= since).count())
                }
                Reason::PlayedIn { period, plays } => {
                    let within = |at| match (period, self.local(at)) {
                        (Period::Year(year), (y, ..)) => year == y,
                        (Period::Month { year, month }, (y, m, _)) => (year, month) == (y, m),
                    };
                    (plays, own.filter(|play| within(play.at)).count())
                }
                Reason::PlayedAt { plays, .. } => (plays, by_part[&pick.track]),
                Reason::ArtistPlayedAt { plays, .. } => {
                    let leading = |track: &i64| self.artists[track][0];
                    let of_artist = by_part
                        .iter()
                        .filter(|(track, _)| leading(track) == leading(&pick.track));
                    (plays, of_artist.map(|(_, plays)| plays).sum())
                }
            };
            assert_eq!(told as usize, counted, "{:?}", pick.reason);
        }
    }
}

#[test]
fn every_mix_keeps_to_the_rules() {
    let mut built: HashMap<Family, usize> = HashMap::new();
    for seed in 0..60 {
        let case = case(seed);
        let library = case.world.library();
        let history = case.world.history(&library);
        for (family, step) in [
            (Family::OnRepeat, 7 * DAY),
            (Family::BackThen, 7 * DAY),
            (Family::YourDay, 6 * HOUR),
        ] {
            let mut editions: Vec<Edition> = Vec::new();
            for n in 0..8_u32 {
                let now = at(NOW) + i64::from(n) * step;
                match build(
                    &history,
                    family,
                    in_turn(&editions),
                    now,
                    seed + u64::from(n),
                ) {
                    Outcome::Build(mix) => {
                        case.check(family, &mix, &editions, now);
                        editions.push(edition(&mix, now));
                        *built.entry(family).or_default() += 1;
                    }
                    Outcome::Leave(_) => assert_ne!(editions.len(), 0),
                    Outcome::Withdraw(_) => editions.clear(),
                }
            }
        }
    }
    // The rules were put to the test.
    for family in Family::ALL {
        assert!(built[&family] > 120, "{built:?}");
    }
}

#[test]
fn the_same_input_and_seed_give_the_same_mix_in_any_order() {
    let mut differs_by_seed = 0;
    for seed in 0..40 {
        let case = case(seed);
        let mut shuffled = case.world.clone();
        let mut dice = Dice(seed + 1);
        dice.shuffle(&mut shuffled.tracks);
        dice.shuffle(&mut shuffled.plays);
        for family in Family::ALL {
            let outcome = case.world.build(family, &[], at(NOW), seed);
            assert_eq!(shuffled.build(family, &[], at(NOW), seed), outcome);
            let other = case.world.build(family, &[], at(NOW), seed + 1);
            differs_by_seed += usize::from(other != outcome);
        }
    }
    assert!(differs_by_seed > 40, "{differs_by_seed}");
}

/// How long one member takes in a large household. Run on its own:
/// `cargo test --release -p starr-mix --test properties -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, not a check"]
fn a_large_history_takes_this_long() {
    let mut dice = Dice(1);
    let dice = &mut dice;
    let owned: Vec<_> = (1..=50_000)
        .map(|id| {
            let artist = format!("Artist {}, Artist {}", dice.favour(5_000), dice.roll(5_000));
            (id, song(&artist, &format!("Track {id} (feat. Guest {id})")))
        })
        .collect();
    let plays: Vec<_> = (0..400_000)
        .map(|_| common::played(at(NOW) - dice.roll(11 * 365 * DAY), 1 + dice.favour(50_000)))
        .collect();
    let zone = TimeZone::parse("Europe/Berlin").unwrap();
    let start = std::time::Instant::now();
    let library = starr_mix::Library::new(owned.iter().map(|(id, song)| (*id, song)));
    println!("library: {:?}", start.elapsed());
    let start = std::time::Instant::now();
    let history = starr_mix::History::new(&library, &zone, plays);
    println!("history: {:?}", start.elapsed());
    for family in Family::ALL {
        let start = std::time::Instant::now();
        let outcome = build(&history, family, in_turn(&[]), at(NOW), 1);
        println!("{family:?}: {:?}", start.elapsed());
        common::built(outcome);
    }
}
