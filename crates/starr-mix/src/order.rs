//! The order of a mix: the ranking, but with an artist's tracks apart.

use std::cmp::Reverse;
use std::collections::HashMap;

/// Tracks of one artist are at least so many places apart if that is possible.
/// Less makes A-B-A patterns, more hardly removes any.
const GAP: usize = 4;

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
}
