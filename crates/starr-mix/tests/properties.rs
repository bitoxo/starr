//! What holds for every mix, over many invented histories.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Datelike, Timelike};
use common::{DAY, Dice, HOUR, World, at, edition, in_turn, song, tracks};
use starr_core::listening::TimeZone;
use starr_mix::{
    About, Edition, Editions, Family, MAX_TRACKS, MIN_TRACKS, Measured, Mix, Occasion, Occasions,
    Outcome, PartOfDay, Period, Reason, Slot, build,
};

const NOW: &str = "2026-12-18T09:00:00Z";
const ZONES: [&str; 4] = ["UTC", "Europe/Berlin", "America/New_York", "Asia/Kolkata"];

/// A household and a member, and who is credited on each track.
struct Case {
    world: World,
    artists: HashMap<i64, Vec<i64>>,
    /// Some tracks credit two artists.
    shared: bool,
    /// What goes with each occasion.
    fitting: HashMap<Occasion, HashSet<i64>>,
}

/// One track in five each is one to wind down, for a party or for sport.
fn heard(track: i64, dice: &mut Dice) -> Measured {
    let mut score = || f32::from(u8::try_from(dice.roll(100)).unwrap()) / 100.0;
    let mut sound = Measured {
        wind_down: score(),
        party: score(),
        sport: score(),
        ..common::dull(track)
    };
    match dice.roll(5) {
        0 => sound.wind_down += 1.0,
        1 => (sound.party, sound.bpm) = (sound.party + 1.0, Some(120.0)),
        2 => (sound.sport, sound.bpm) = (sound.sport + 1.0, Some(160.0)),
        _ => {}
    }
    sound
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
    let sounds = (1..=count).map(|track| heard(track, dice)).collect();
    let world = World {
        zone: TimeZone::parse(zone).unwrap(),
        tracks: owned,
        plays,
        genres: Vec::new(),
        sounds,
    };
    let found = Occasions::of(&world.library(), world.sounds.iter().copied()).unwrap();
    let fitting = [Occasion::WindDown, Occasion::Party, Occasion::Sport].map(|occasion| {
        let fits = found.fitting(occasion).iter();
        (occasion, fits.map(|fit| fit.track).collect())
    });
    Case {
        world,
        artists,
        shared,
        fitting: fitting.into(),
    }
}

impl Case {
    /// How many places apart the closest two tracks of an artist are, and
    /// the most tracks of one but `lead`.
    fn artists(&self, mix: &Mix, lead: Option<i64>) -> (usize, usize) {
        let mut places: HashMap<i64, Vec<usize>> = HashMap::new();
        for (place, track) in tracks(mix).iter().enumerate() {
            for artist in &self.artists[track] {
                places.entry(*artist).or_default().push(place);
            }
        }
        let gaps = places
            .values()
            .flat_map(|p| p.windows(2).map(|w| w[1] - w[0]));
        let most = places
            .iter()
            .filter(|(artist, _)| Some(**artist) != lead)
            .map(|(_, places)| places.len())
            .max()
            .unwrap_or(0);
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

    /// Of a mix for an occasion: all of it fits, and it changes every week.
    fn check_occasion(&self, family: Family, mix: &Mix, editions: &[Edition]) {
        let Family::Occasion(occasion) = family else {
            return;
        };
        let picked: HashSet<i64> = tracks(mix).into_iter().collect();
        assert!(picked.is_subset(&self.fitting[&occasion]));
        // At most a third of last week's again. Only where too few songs are
        // left for that it is more, in a mix as short as may be.
        if let Some(before) = editions.last() {
            let again = before.tracks.iter().filter(|t| picked.contains(t));
            let (again, length) = (again.count(), picked.len());
            assert!(again * 3 <= length || length == MIN_TRACKS, "{again}");
        }
    }

    fn check(&self, family: Family, mix: &Mix, editions: &[Edition], now: i64) {
        let length = mix.tracks.len();
        assert!((MIN_TRACKS..=MAX_TRACKS).contains(&length), "{length}");
        let different: HashSet<i64> = tracks(mix).into_iter().collect();
        assert_eq!(different.len(), length);

        // "Around an artist" holds a fifth of tracks by its artist.
        let lead = match &mix.about {
            About::AroundArtist { artist, .. } => {
                let lead: i64 = artist.0.strip_prefix("Artist ").unwrap().parse().unwrap();
                let theirs = tracks(mix)
                    .iter()
                    .filter(|track| self.artists[*track].contains(&lead))
                    .count();
                assert!(theirs * 5 <= length, "{theirs} of {length}");
                Some(lead)
            }
            _ => None,
        };
        let (gap, most) = self.artists(mix, lead);
        if family != Family::OnRepeat {
            assert!(most <= 3, "{most} of one artist");
            assert!(gap >= 4, "{gap} apart");
        } else if !self.shared {
            assert!(gap >= self.possible_gap(mix), "{gap} apart");
        }

        // In "Already here, never heard" every song is unheard: there,
        // artists the member never played are the unfamiliar ones.
        let unfamiliar = |reason| {
            if family == Family::AroundArtist {
                matches!(
                    reason,
                    Reason::ArtistPlayed { .. } | Reason::Beside { plays: 0, .. }
                )
            } else if family == Family::NeverHeard {
                matches!(
                    reason,
                    Reason::GuestPlayed { .. } | Reason::GenrePlayed { .. }
                )
            } else if matches!(family, Family::Occasion(_)) {
                !matches!(reason, Reason::PlayedLast { .. })
            } else {
                matches!(
                    reason,
                    Reason::ArtistPlayedAt { .. } | Reason::ArtistPlayed { .. }
                )
            }
        };
        if family == Family::NeverHeard {
            let song = |track: i64| {
                let (_, song) = self
                    .world
                    .tracks
                    .iter()
                    .find(|(id, _)| *id == track)
                    .unwrap();
                (song.artist.to_lowercase(), song.title.to_lowercase())
            };
            let heard: HashSet<(String, String)> = self
                .world
                .plays
                .iter()
                .filter(|play| play.at <= now)
                .map(|play| song(play.track))
                .collect();
            assert!(
                tracks(mix)
                    .into_iter()
                    .all(|track| !heard.contains(&song(track)))
            );
        }
        self.check_occasion(family, mix, editions);
        let others = mix.tracks.iter().filter(|pick| unfamiliar(pick.reason));
        assert!(others.count() * 2 <= length);
        assert!(!unfamiliar(mix.tracks[0].reason) && !unfamiliar(mix.tracks[length - 1].reason));

        if let About::YourDay { part, .. } = &mix.about {
            let part = *part;
            let same_part = |about| matches!(about, About::YourDay { part: p, .. } if p == part);
            let previous = editions.last();
            let yesterday = editions.iter().rev().find(|e| same_part(e.about.clone()));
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
        let by_part = match &mix.about {
            About::YourDay { part, .. } => self.plays_by_part(*part, now),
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
                Reason::PlayedLast { plays, last } => {
                    let own: Vec<i64> = own.map(|play| play.at).collect();
                    assert_eq!(own.iter().max(), Some(&last));
                    (plays, own.len())
                }
                Reason::ArtistPlayed { plays } => {
                    let leading = self.artists[&pick.track][0];
                    let by_artist = self.world.plays.iter().filter(|play| {
                        play.at <= now && self.artists[&play.track].contains(&leading)
                    });
                    assert_eq!(own.count(), 0);
                    (plays, by_artist.count())
                }
                Reason::GuestPlayed { plays } => {
                    // One of its guests was played so often.
                    assert_eq!(own.count(), 0);
                    let guests = &self.artists[&pick.track][1..];
                    let of = |guest: i64| {
                        self.world
                            .plays
                            .iter()
                            .filter(|play| {
                                play.at <= now && self.artists[&play.track].contains(&guest)
                            })
                            .count()
                    };
                    let counts: Vec<usize> = guests.iter().map(|g| of(*g)).collect();
                    assert!(counts.contains(&(plays as usize)), "{counts:?}");
                    (plays, plays as usize)
                }
                Reason::Beside { sessions, plays } => {
                    assert!(sessions >= 2, "{sessions}");
                    (plays, own.count())
                }
                // These worlds have no genres.
                Reason::GenrePlayed { .. } => panic!("{:?}", pick.reason),
            };
            assert_eq!(told as usize, counted, "{:?}", pick.reason);
        }
    }
}

/// How nine in ten of the tracks sound.
fn sounds(case: &Case, seed: u64) -> HashMap<i64, Vec<f32>> {
    let mut dice = Dice(!seed);
    let mut sounds = HashMap::new();
    for (track, _) in &case.world.tracks {
        let sound = [(); 5].map(|()| f32::from(i16::try_from(dice.roll(200)).unwrap()) - 80.0);
        if dice.roll(10) > 0 {
            sounds.insert(*track, sound.to_vec());
        }
    }
    sounds
}

#[test]
fn every_mix_keeps_to_the_rules() {
    let mut built: HashMap<Family, usize> = HashMap::new();
    let mut by_sound = 0;
    for seed in 0..60 {
        let case = case(seed);
        let sounds = sounds(&case, seed);
        let library = case.world.library();
        let history = case.world.history(&library);
        for (family, step) in [
            (Family::OnRepeat, 7 * DAY),
            (Family::BackThen, 7 * DAY),
            (Family::YourDay, 6 * HOUR),
            (Family::NeverHeard, 7 * DAY),
            (Family::AroundArtist, 7 * DAY),
            (Family::Occasion(Occasion::WindDown), 7 * DAY),
            (Family::Occasion(Occasion::Party), 7 * DAY),
            (Family::Occasion(Occasion::Sport), 7 * DAY),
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
                    Outcome::Build(mut mix) => {
                        case.check(family, &mix, &editions, now);
                        let unheard = mix.clone();
                        mix.order_by_sound(&library, &HashMap::new());
                        assert_eq!(mix, unheard);
                        mix.order_by_sound(&library, &sounds);
                        case.check(family, &mix, &editions, now);
                        by_sound += usize::from(mix != unheard);
                        let picks = |mix: &Mix| {
                            let mut picks = mix.tracks.clone();
                            picks.sort_by_key(|pick| pick.track);
                            picks
                        };
                        assert_eq!(picks(&mix), picks(&unheard));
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
    assert!(by_sound > 600, "{by_sound}");
    for family in [
        Family::OnRepeat,
        Family::BackThen,
        Family::YourDay,
        Family::NeverHeard,
        Family::AroundArtist,
        Family::Occasion(Occasion::WindDown),
        Family::Occasion(Occasion::Party),
        Family::Occasion(Occasion::Sport),
    ] {
        assert!(built.get(&family).copied().unwrap_or(0) > 120, "{built:?}");
    }
}

/// All of "Your mixes" together, day after day: the rules of every mix, no
/// song in two of them, and at most a third of yesterday's again.
#[test]
fn your_mixes_keep_to_the_rules_and_to_their_corners() {
    let mut built = 0;
    let mut corners = 0;
    let mut fallbacks = 0;
    for seed in 0..60 {
        let case = case(seed);
        let library = case.world.library();
        let history = case.world.history(&library);
        let mut current: HashMap<Slot, Edition> = HashMap::new();
        for day in 0..6_u32 {
            let now = at(NOW) + i64::from(day) * DAY;
            let beside: Vec<Edition> = current.values().cloned().collect();
            let mut today: HashSet<i64> = HashSet::new();
            let mut next = current.clone();
            for slot in Slot::ALL {
                let family = Family::YourMix(slot);
                let editions = Editions {
                    current: current.get(&slot),
                    earlier: &[],
                    beside: &beside,
                    closed: &[],
                };
                match build(&history, family, editions, now, seed + u64::from(day)) {
                    Outcome::Build(mix) => {
                        let previous = current.get(&slot).map(|e| e.tracks.clone());
                        case.check(
                            family,
                            &mix,
                            previous
                                .as_slice()
                                .iter()
                                .map(|tracks| Edition {
                                    built_at: now - DAY,
                                    about: mix.about.clone(),
                                    tracks: tracks.clone(),
                                })
                                .collect::<Vec<_>>()
                                .as_slice(),
                            now,
                        );
                        if let Some(previous) = previous {
                            let again =
                                tracks(&mix).iter().filter(|t| previous.contains(t)).count();
                            // Or a corner too small for that: as short as a
                            // mix may be, and not the same songs again.
                            let songs: HashSet<i64> = tracks(&mix).into_iter().collect();
                            let before: HashSet<i64> = previous.iter().copied().collect();
                            let small = mix.tracks.len() == MIN_TRACKS && songs != before;
                            fallbacks += usize::from(again * 3 > mix.tracks.len());
                            assert!(again * 3 <= mix.tracks.len() || small, "{seed}: {again}");
                        }
                        for track in tracks(&mix) {
                            assert!(today.insert(track), "{seed}: a track in two corners");
                        }
                        assert!(
                            matches!(mix.about, About::YourMix { slot: s, .. } if s == slot.number())
                        );
                        next.insert(slot, edition(&mix, now));
                        built += 1;
                        corners += usize::from(day == 0);
                    }
                    Outcome::Leave(_) => assert!(current.contains_key(&slot)),
                    Outcome::Withdraw(_) => {
                        next.remove(&slot);
                    }
                }
            }
            current = next;
        }
    }
    // The rules were put to the test. Plays at random make one corner at
    // most; several are for `your_mixes.rs`.
    assert!(built > 200, "{built}");
    assert!(corners > 40, "{corners}");
    // Small corners came along too. That they repeat as little as they can
    // is for `your_mixes.rs`; here only that they change.
    assert!(fallbacks > 0, "{fallbacks} of {built}");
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
    let sounds: Vec<_> = (1..=50_000).map(|track| heard(track, dice)).collect();
    let library =
        starr_mix::Library::new(owned.iter().map(|(id, song)| (*id, song))).with_sounds(sounds);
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
