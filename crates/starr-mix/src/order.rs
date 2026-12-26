//! The order of a mix: the ranking, but with an artist's tracks apart, and
//! then similar ones next to each other where that costs nothing else.

use std::cmp::Reverse;
use std::collections::HashMap;

/// Tracks of one artist are at least so many places apart if that is possible.
/// Less makes A-B-A patterns, more hardly removes any.
const GAP: usize = 4;

/// So many places at most is a track moved to stand by similar ones: what was
/// among the best stays near the beginning.
const REACH: usize = 10;

/// A swap that saves less is no better but for rounding.
const MIN_SAVING: f64 = 1e-9;

/// Sounds closer than this are the same: they are known to 16 bits only.
const SAME: f64 = 1e-6;

/// What ordering needs to know of a track.
pub(crate) struct Placed<'a> {
    pub(crate) artists: &'a [u32],
    pub(crate) familiar: bool,
}

/// The order in which to play `tracks`, given from the best to the least, as
/// indices. The less familiar ones are spread evenly, and the first and the
/// last track are familiar ones.
pub(crate) fn arrange(tracks: &[Placed<'_>]) -> Vec<usize> {
    let ranking = weave(tracks);
    let mut order = (2..=GAP)
        .rev()
        .find_map(|gap| spaced(tracks, &ranking, gap))
        .unwrap_or_else(|| spread(tracks, &ranking));
    familiar_ends(tracks, &mut order);
    order
}

/// Both kinds spread evenly over the whole length, each in its own order.
fn weave(tracks: &[Placed<'_>]) -> Vec<usize> {
    let (familiar, other): (Vec<usize>, Vec<usize>) =
        (0..tracks.len()).partition(|i| tracks[*i].familiar);
    let mut woven: Vec<(usize, usize)> = Vec::with_capacity(tracks.len());
    for kind in [&familiar, &other] {
        // The middle of each track's share of the length, over a common
        // denominator.
        let others = tracks.len() - kind.len();
        let share = if others == 0 { 1 } else { others };
        woven.extend(
            kind.iter()
                .enumerate()
                .map(|(n, i)| ((2 * n + 1) * share, *i)),
        );
    }
    woven.sort_by_key(|(place, i)| (*place, !tracks[*i].familiar));
    woven.into_iter().map(|(_, i)| i).collect()
}

/// An order in the making.
#[derive(Clone)]
struct Draft<'a> {
    tracks: &'a [Placed<'a>],
    order: Vec<usize>,
    /// The tracks still to place, in the order of the ranking.
    left: Vec<usize>,
    /// How many of them each artist has.
    waiting: HashMap<u32, usize>,
}

impl<'a> Draft<'a> {
    fn new(tracks: &'a [Placed<'a>], ranking: &[usize]) -> Self {
        let mut waiting = HashMap::new();
        for artist in tracks.iter().flat_map(|track| track.artists) {
            *waiting.entry(*artist).or_default() += 1;
        }
        Self {
            tracks,
            order: Vec::with_capacity(ranking.len()),
            left: ranking.to_vec(),
            waiting,
        }
    }

    /// Place the `n`-th of the tracks left.
    fn place(&mut self, n: usize) {
        let track = self.left.remove(n);
        for artist in self.tracks[track].artists {
            if let Some(waiting) = self.waiting.get_mut(artist) {
                *waiting -= 1;
            }
        }
        self.order.push(track);
    }

    /// Those of the tracks left that may come next.
    fn allowed(&self, gap: usize) -> impl Iterator<Item = usize> {
        (0..self.left.len()).filter(move |n| fits(self.tracks, &self.order, self.left[*n], gap))
    }

    /// The allowed track whose artist has the most tracks left, so that they
    /// do not pile up at the end; the first of equals.
    fn most_urgent(&self, gap: usize) -> Option<usize> {
        let waiting = |n: usize| {
            let artists = self.tracks[self.left[n]].artists.iter();
            artists.map(|artist| self.waiting[artist]).max()
        };
        self.allowed(gap).max_by_key(|n| (waiting(*n), Reverse(*n)))
    }

    /// Whether the tracks left can follow, the most urgent always first.
    /// Finds a way whenever there is one if each track has one artist.
    fn can_be_finished(mut self, gap: usize) -> bool {
        while !self.left.is_empty() {
            let Some(next) = self.most_urgent(gap) else {
                return false;
            };
            self.place(next);
        }
        true
    }
}

/// The order closest to `ranking` with at least `gap` places between an
/// artist's tracks: at each place the best track that leaves the rest
/// solvable. `None` if none is found.
fn spaced(tracks: &[Placed<'_>], ranking: &[usize], gap: usize) -> Option<Vec<usize>> {
    let mut draft = Draft::new(tracks, ranking);
    while !draft.left.is_empty() {
        // The most urgent track always leaves the rest solvable if the rest
        // is, so this fails at the first place or never.
        let next = draft.allowed(gap).find(|n| {
            let mut then = draft.clone();
            then.place(*n);
            then.can_be_finished(gap)
        })?;
        draft.place(next);
    }
    Some(draft.order)
}

/// When not even neighbours can be kept apart everywhere: as rarely as
/// possible side by side.
fn spread(tracks: &[Placed<'_>], ranking: &[usize]) -> Vec<usize> {
    let mut draft = Draft::new(tracks, ranking);
    while !draft.left.is_empty() {
        draft.place(draft.most_urgent(2).unwrap_or(0));
    }
    draft.order
}

/// Whether none of the last `gap - 1` tracks shares an artist with it.
fn fits(tracks: &[Placed<'_>], order: &[usize], track: usize, gap: usize) -> bool {
    let near = &order[order.len().saturating_sub(gap - 1)..];
    !near.iter().any(|other| share_artist(tracks, *other, track))
}

fn share_artist(tracks: &[Placed<'_>], a: usize, b: usize) -> bool {
    let artists = tracks[b].artists;
    tracks[a]
        .artists
        .iter()
        .any(|artist| artists.contains(artist))
}

/// Swap a familiar track to each end, the nearest one that brings no artist
/// closer together.
fn familiar_ends(tracks: &[Placed<'_>], order: &mut [usize]) {
    let Some(last) = order.len().checked_sub(1) else {
        return;
    };
    for (end, other_end) in [(0, last), (last, 0)] {
        if tracks[order[end]].familiar {
            continue;
        }
        let before = closeness(tracks, order);
        let mut nearest: Vec<usize> = (0..order.len())
            .filter(|n| *n != other_end && tracks[order[*n]].familiar)
            .collect();
        nearest.sort_by_key(|n| n.abs_diff(end));
        for n in nearest {
            order.swap(end, n);
            if closeness(tracks, order) <= before {
                break;
            }
            order.swap(end, n);
        }
    }
}

/// How many pairs by one artist are too close, by distance: the closest
/// weigh most.
fn closeness(tracks: &[Placed<'_>], order: &[usize]) -> [usize; GAP - 1] {
    let mut pairs = [0; GAP - 1];
    for (distance, pairs) in (1..).zip(&mut pairs) {
        *pairs = order
            .iter()
            .zip(order.iter().skip(distance))
            .filter(|(a, b)| share_artist(tracks, **a, **b))
            .count();
    }
    pairs
}

/// The order in which tracks that sound alike follow each other more often,
/// as indices: the best swap of two tracks, again and again, until none helps.
///
/// `tracks` are in the order of [`arrange`], and what that is for stays: only
/// tracks equally familiar change places, no artist's tracks come closer
/// together, and none goes further than [`REACH`]. `sounds` says how each track
/// sounds, if that is known; one without keeps its place.
pub(crate) fn by_sound(tracks: &[Placed<'_>], sounds: &[Option<&[f32]>]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..tracks.len()).collect();
    let directions = directions(sounds);
    let Some(costs) = costs(&directions) else {
        return order;
    };
    let may_swap = |order: &[usize], i: usize, j: usize| {
        let (a, b) = (order[i], order[j]);
        tracks[a].familiar == tracks[b].familiar
            && directions[a].is_some()
            && directions[b].is_some()
            && a.abs_diff(j) <= REACH
            && b.abs_diff(i) <= REACH
    };
    let spacing = closeness(tracks, &order);
    loop {
        let mut best = None;
        let mut most = MIN_SAVING;
        for i in 0..order.len() {
            for j in i + 1..order.len() {
                if !may_swap(&order, i, j) {
                    continue;
                }
                let before = cost_at(&costs, &order, i) + cost_at(&costs, &order, j);
                order.swap(i, j);
                let after = cost_at(&costs, &order, i) + cost_at(&costs, &order, j);
                // The first of equals.
                if before - after > most && closeness(tracks, &order) <= spacing {
                    most = before - after;
                    best = Some((i, j));
                }
                order.swap(i, j);
            }
        }
        let Some((i, j)) = best else {
            return order;
        };
        order.swap(i, j);
    }
}

/// Each sound scaled to length 1; `None` where there is none, or none that
/// can be compared with the others.
fn directions(sounds: &[Option<&[f32]>]) -> Vec<Option<Vec<f64>>> {
    let mut size = None;
    let direction = |sound: Option<&[f32]>| {
        let sound = sound?;
        let length = sound.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>();
        let length = length.sqrt();
        // Not a number is no more normal than zero is.
        (length.is_normal() && *size.get_or_insert(sound.len()) == sound.len())
            .then(|| sound.iter().map(|v| f64::from(*v) / length).collect())
    };
    sounds.iter().copied().map(direction).collect()
}

/// What it costs to play one track after another: how far apart they sound,
/// 1 being the usual distance in this mix, and 1 where it is not known. `None`
/// if there is no usual distance.
fn costs(directions: &[Option<Vec<f64>>]) -> Option<Vec<Vec<f64>>> {
    let mut costs = vec![vec![1.0; directions.len()]; directions.len()];
    let mut distances = Vec::new();
    for (a, x) in directions.iter().enumerate() {
        for (b, y) in directions.iter().enumerate().take(a) {
            if let (Some(x), Some(y)) = (x, y) {
                let distance = 1.0 - x.iter().zip(y).map(|(x, y)| x * y).sum::<f64>();
                distances.push((a, b, distance));
            }
        }
    }
    distances.sort_by(|(.., x), (.., y)| x.total_cmp(y));
    let (_, _, upper) = *distances.get(distances.len() / 2)?;
    let (_, _, lower) = distances[(distances.len() - 1) / 2];
    let usual = f64::midpoint(lower, upper);
    if usual < SAME {
        return None;
    }
    for (a, b, distance) in distances {
        costs[a][b] = distance / usual;
        costs[b][a] = costs[a][b];
    }
    Some(costs)
}

/// The cost of the track at that place after the one before it, and of the
/// next one after it.
fn cost_at(costs: &[Vec<f64>], order: &[usize], place: usize) -> f64 {
    let around = &order[place.saturating_sub(1)..order.len().min(place + 2)];
    around.windows(2).map(|pair| costs[pair[0]][pair[1]]).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seed::scramble;

    fn order_of(artists: &[Vec<u32>]) -> Vec<usize> {
        let tracks: Vec<Placed<'_>> = artists
            .iter()
            .map(|artists| Placed {
                artists,
                familiar: true,
            })
            .collect();
        arrange(&tracks)
    }

    /// The shortest distance between two tracks of one artist.
    fn smallest_gap(artists: &[Vec<u32>], order: &[usize]) -> usize {
        let mut smallest = usize::MAX;
        for (a, x) in order.iter().enumerate() {
            for (b, y) in order.iter().enumerate().skip(a + 1) {
                if artists[*x]
                    .iter()
                    .any(|artist| artists[*y].contains(artist))
                {
                    smallest = smallest.min(b - a);
                }
            }
        }
        smallest
    }

    #[test]
    fn the_ranking_stays_where_no_artist_is_in_the_way() {
        let artists: Vec<Vec<u32>> = (0..20).map(|n| vec![n % 5]).collect();
        assert_eq!(order_of(&artists), (0..20).collect::<Vec<_>>());
        let artists = [vec![1], vec![1], vec![2], vec![3], vec![4], vec![5]];
        assert_eq!(order_of(&artists), [0, 2, 3, 4, 1, 5]);
    }

    /// With one artist each, a distance of `gap` is possible exactly if the
    /// artists with the most tracks fit: n tracks need (n - 1) * gap + 1
    /// places, and one more for every further artist with as many.
    #[test]
    fn artists_are_as_far_apart_as_possible() {
        for seed in 0..1_000 {
            let length = 1 + scramble(seed, 0) % 40;
            let variety = 1 + scramble(seed, 1) % 15;
            let artists: Vec<Vec<u32>> = (0..length)
                .map(|n| {
                    // The first artists come up more often.
                    let a = scramble(seed, 2 * n + 2) % variety;
                    let b = scramble(seed, 2 * n + 3) % variety;
                    vec![u32::try_from(a.min(b)).unwrap()]
                })
                .collect();
            let mut counts = [0; 15];
            for artist in &artists {
                counts[artist[0] as usize] += 1;
            }
            let most: usize = *counts.iter().max().unwrap();
            let as_many = counts.iter().filter(|count| **count == most).count();
            let possible = (2..=GAP)
                .rev()
                .find(|gap| most == 1 || (most - 1) * gap + as_many <= artists.len());

            let order = order_of(&artists);
            let mut all = order.clone();
            all.sort_unstable();
            assert_eq!(all, (0..artists.len()).collect::<Vec<_>>());
            let gap = smallest_gap(&artists, &order);
            assert!(gap >= possible.unwrap_or(1), "{seed}: {gap}, {possible:?}");
            if possible.is_none() {
                // Every other track can be somebody else.
                let side_by_side = order.windows(2).filter(|w| artists[w[0]] == artists[w[1]]);
                let others = artists.len() - most;
                assert_eq!(side_by_side.count(), most - 1 - others, "{seed}");
            }
        }
    }

    #[test]
    fn a_shared_credit_keeps_both_artists_apart() {
        let mut artists = vec![vec![1], vec![1, 2], vec![2]];
        artists.extend((3..12).map(|n| vec![n]));
        let order = order_of(&artists);
        assert_eq!(order[0], 0);
        assert_eq!(smallest_gap(&artists, &order), GAP);
    }

    #[test]
    fn unfamiliar_tracks_are_spread_and_never_at_the_ends() {
        for other in 1..=20 {
            let artists: Vec<[u32; 1]> = (0..40).map(|n| [n]).collect();
            let tracks: Vec<Placed<'_>> = artists
                .iter()
                .enumerate()
                .map(|(n, artists)| Placed {
                    artists,
                    familiar: n < 40 - other,
                })
                .collect();
            let order = arrange(&tracks);
            let familiar: Vec<bool> = order.iter().map(|i| tracks[*i].familiar).collect();
            assert!(familiar[0] && familiar[39], "{other}");
            let longest = familiar.split(|f| *f).map(<[bool]>::len).max();
            assert!(longest <= Some(2), "{other}: {longest:?}");
        }
    }

    #[test]
    fn nothing_and_one_track_are_fine() {
        assert_eq!(arrange(&[]), Vec::<usize>::new());
        assert_eq!(order_of(&[vec![1]]), [0]);
    }

    /// A mix as [`arrange`] leaves it, with sounds.
    struct Case {
        artists: Vec<Vec<u32>>,
        familiar: Vec<bool>,
        sounds: Vec<Option<Vec<f32>>>,
    }

    impl Case {
        /// Tracks by an artist each, all familiar.
        fn of(sounds: &[Option<[f32; 2]>]) -> Self {
            Self {
                artists: (0..).take(sounds.len()).map(|n| vec![n]).collect(),
                familiar: vec![true; sounds.len()],
                sounds: sounds.iter().map(|s| s.map(|s| s.to_vec())).collect(),
            }
        }

        /// Any length, few or many artists, some with a guest, some tracks
        /// without a sound.
        fn random(seed: u64) -> Self {
            let mut n = 0;
            let mut roll = |sides: u64| {
                n += 1;
                scramble(seed, n) % sides
            };
            let small = |n: u64| u32::try_from(n).unwrap();
            let length = roll(41);
            let variety = 1 + roll(40);
            let unmeasured = roll(4);
            let drawn: Vec<(Vec<u32>, bool)> = (0..length)
                .map(|_| {
                    let mut artists = vec![small(roll(variety))];
                    if roll(5) == 0 {
                        artists.push(small(roll(variety)));
                    }
                    (artists, roll(3) > 0)
                })
                .collect();
            let sounds = drawn.iter().map(|_| {
                let sound = [(); 6].map(|()| f32::from(u16::try_from(roll(1_000)).unwrap()));
                (roll(10) >= unmeasured).then(|| sound.map(|v| v - 300.0).to_vec())
            });
            let sounds = sounds.collect();
            let placed: Vec<Placed<'_>> = drawn
                .iter()
                .map(|(artists, familiar)| Placed {
                    artists,
                    familiar: *familiar,
                })
                .collect();
            let (artists, familiar) = arrange(&placed)
                .into_iter()
                .map(|i| drawn[i].clone())
                .unzip();
            Self {
                artists,
                familiar,
                sounds,
            }
        }

        fn placed(&self) -> Vec<Placed<'_>> {
            let tracks = self.artists.iter().zip(&self.familiar);
            tracks
                .map(|(artists, familiar)| Placed {
                    artists,
                    familiar: *familiar,
                })
                .collect()
        }

        fn order(&self) -> Vec<usize> {
            let sounds: Vec<Option<&[f32]>> = self.sounds.iter().map(Option::as_deref).collect();
            by_sound(&self.placed(), &sounds)
        }

        /// The sum over all neighbours, worked out without the code under
        /// test: the angle's cosine over the median pair's, 1 if unknown.
        fn cost(&self, order: &[usize]) -> f64 {
            let distance = |a: usize, b: usize| {
                let (a, b) = (self.sounds[a].as_ref()?, self.sounds[b].as_ref()?);
                let dot = |a: &[f32], b: &[f32]| -> f64 {
                    a.iter()
                        .zip(b)
                        .map(|(a, b)| f64::from(*a) * f64::from(*b))
                        .sum()
                };
                Some(1.0 - dot(a, b) / (dot(a, a) * dot(b, b)).sqrt())
            };
            let mut all: Vec<f64> = (0..order.len())
                .flat_map(|a| (0..a).filter_map(move |b| distance(a, b)))
                .collect();
            all.sort_by(f64::total_cmp);
            let middle = all.len() / 2;
            let median = match all.len() {
                0 => 1.0,
                n if n % 2 == 1 => all[middle],
                _ => f64::midpoint(all[middle - 1], all[middle]),
            };
            let pairs = order.windows(2);
            pairs
                .map(|w| distance(w[0], w[1]).map_or(1.0, |d| d / median))
                .sum()
        }
    }

    const ROCK: Option<[f32; 2]> = Some([1.0, 0.1]);
    const FOLK: Option<[f32; 2]> = Some([0.1, 1.0]);

    #[test]
    fn similar_tracks_end_up_together() {
        let case = Case::of(&[ROCK, FOLK, ROCK, FOLK, ROCK, FOLK, ROCK, FOLK]);
        let order = case.order();
        let changes = order
            .windows(2)
            .filter(|w| case.sounds[w[0]] != case.sounds[w[1]]);
        assert_eq!(changes.count(), 1, "{order:?}");
    }

    #[test]
    fn ordering_by_sound_keeps_all_other_rules() {
        let (mut moved, mut cheaper) = (0, 0);
        for seed in 0..400 {
            let case = Case::random(seed);
            let tracks = case.placed();
            let start: Vec<usize> = (0..tracks.len()).collect();
            let order = case.order();
            assert_eq!(case.order(), order, "{seed}: the same again");

            let mut all = order.clone();
            all.sort_unstable();
            assert_eq!(all, start, "{seed}: the same tracks");
            for (place, track) in order.iter().enumerate() {
                assert!(place.abs_diff(*track) <= 10, "{seed}: {place} {track}");
                assert_eq!(case.familiar[place], case.familiar[*track], "{seed}");
                assert!(case.sounds[*track].is_some() || place == *track, "{seed}");
            }
            assert!(
                closeness(&tracks, &order) <= closeness(&tracks, &start),
                "{seed}"
            );
            let (before, after) = (case.cost(&start), case.cost(&order));
            assert!(after <= before + 1e-6, "{seed}: {before} {after}");
            moved += usize::from(order != start);
            cheaper += usize::from(after < before * 0.9);
        }
        // The rules were put to the test.
        assert!(moved > 300 && cheaper > 200, "{moved} {cheaper}");
    }

    #[test]
    fn no_swap_is_left_that_would_help() {
        for seed in 0..60 {
            let case = Case::random(seed);
            let tracks = case.placed();
            let start: Vec<usize> = (0..tracks.len()).collect();
            let mut order = case.order();
            let cost = case.cost(&order);
            for i in 0..order.len() {
                for j in 0..i {
                    order.swap(i, j);
                    let allowed = [i, j].iter().all(|place| {
                        let track = order[*place];
                        place.abs_diff(track) <= 10
                            && case.familiar[*place] == case.familiar[track]
                            && case.sounds[track].is_some()
                    }) && closeness(&tracks, &order) <= closeness(&tracks, &start);
                    assert!(!allowed || case.cost(&order) >= cost - 1e-6, "{seed}");
                    order.swap(i, j);
                }
            }
        }
    }

    #[test]
    fn without_sounds_the_order_stays() {
        for sounds in [
            vec![],
            vec![None],
            vec![None; 30],
            vec![ROCK],
            vec![None, ROCK, None],
        ] {
            let order = Case::of(&sounds).order();
            assert_eq!(order, (0..sounds.len()).collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_track_without_a_sound_keeps_its_place() {
        let case = Case::of(&[ROCK, FOLK, None, ROCK, FOLK, ROCK, FOLK]);
        let order = case.order();
        assert_eq!(order[2], 2);
        assert_ne!(order, (0..7).collect::<Vec<_>>());
    }

    /// As if they had not been measured.
    #[test]
    fn damaged_sounds_do_no_harm() {
        for spoilt in [
            vec![],
            vec![0.0, 0.0],
            vec![f32::NAN, 1.0],
            vec![1.0, f32::INFINITY],
            vec![1.0],
        ] {
            let mut case = Case::of(&[ROCK, FOLK, ROCK, FOLK, ROCK, FOLK]);
            case.sounds[1] = None;
            let without = case.order();
            assert_ne!(without, (0..6).collect::<Vec<_>>());
            case.sounds[1] = Some(spoilt);
            assert_eq!(case.order(), without, "{:?}", case.sounds[1]);
        }
    }

    /// The usual distance is none then, which nothing can be measured by.
    #[test]
    fn tracks_that_nearly_all_sound_the_same_stay() {
        let mut sounds = [ROCK; 20];
        assert_eq!(Case::of(&sounds).order(), (0..20).collect::<Vec<_>>());
        sounds[7] = FOLK;
        assert_eq!(Case::of(&sounds).order(), (0..20).collect::<Vec<_>>());
    }

    /// `cargo test --release -p starr-mix by_sound_speed -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn by_sound_speed() {
        let (mut total, mut slowest) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
        for seed in 0..200 {
            let value = |n: u64| f32::from(u16::try_from(scramble(seed, n) % 1_000).unwrap());
            let case = Case {
                artists: (0..40).map(|n| vec![n % 25]).collect(),
                familiar: (0..40).map(|n| n % 7 != 3).collect(),
                sounds: (0..40)
                    .map(|t| Some((0..200).map(|n| value(t * 200 + n)).collect()))
                    .collect(),
            };
            let start = std::time::Instant::now();
            case.order();
            total += start.elapsed();
            slowest = slowest.max(start.elapsed());
        }
        println!("mean {:?}, slowest {slowest:?}", total / 200);
    }
}
