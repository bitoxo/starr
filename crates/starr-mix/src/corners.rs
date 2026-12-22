//! "Your mixes": the corners of a member's taste.
//!
//! A corner is a group of artists the member plays in the same listening
//! sessions, and whose tracks share genres where the tracks name any. Each
//! artist leading at least two of their plays is a point: itself, the
//! artists played beside it (the [`NEIGHBOURS`] strongest) and its genres,
//! weighted by how
//! rare a genre is. Spherical k-means puts the points into at most
//! [`CORNERS`] groups. It begins at the most played artist and then at the
//! one of the most played that is furthest from those chosen, so the same
//! plays always give the same corners, without chance. A group too small to
//! fill a mix gives its artists back to the others.
//!
//! Corners are found afresh for every edition. One keeps its slot, and so
//! its playlist, as long as it holds most of what that slot's edition held:
//! the playlists stay, the tracks in them rotate.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use crate::candidates::{Candidate, Offer};
use crate::history::{Heard, History};
use crate::library::Library;
use crate::pipeline::{Edition, Editions, KEPT_SECONDS};
use crate::recipe::Slot;
use crate::title::{About, Names, Reason};

/// A member has at most so many of "Your mixes": more corners than that are
/// hardly corners any more.
pub(crate) const CORNERS: u8 = 5;

/// The shares of a mix of loved songs, neglected ones and new ones.
pub(crate) const SHARES: [f64; 3] = [0.60, 0.25, 0.15];

/// A pause longer than this begins a new listening session.
const SESSION_GAP_SECONDS: i64 = 30 * 60;

/// A session with more artists than this is a whole library on shuffle: it
/// says nothing about which belong together.
const CROWDED_SESSION: usize = 120;

/// An artist's point holds so many of the artists played beside it.
const NEIGHBOURS: usize = 30;

/// How much an artist's genres count beside the artists played with it.
const GENRE_WEIGHT: f64 = 0.6;

/// k-means stops after so many rounds even if a few artists still move.
const ROUNDS: usize = 25;

/// An artist played less often is no part of the member's taste yet.
const MIN_ARTIST_PLAYS: u32 = 2;

/// Corners begin at one of so many of the most played artists: the furthest
/// of all would be an artist played once in a while on their own.
const CENTRES_FROM: usize = 50;

/// A corner with fewer artists cannot fill a mix with three tracks of each.
const MIN_CORNER_ARTISTS: usize = 7;

/// A play a year ago counts half as much as one today.
const HALF_LIFE_SECONDS: f64 = 365.0 * 86_400.0;

/// Songs played at least twice whose weight is above this share of the
/// others are loved; the rest the member played are neglected.
const LOVED_ABOVE: f64 = 0.7;

/// The weight from which one of `weights` is among the loved ones: those
/// above [`LOVED_ABOVE`] of the others. Infinite if there are none.
pub(crate) fn loved_from(mut weights: Vec<f64>) -> f64 {
    weights.sort_by(f64::total_cmp);
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )] // a share of a count
    weights
        .get((weights.len() as f64 * LOVED_ABOVE) as usize)
        .copied()
        .unwrap_or(f64::INFINITY)
}

/// A corner is named after so many of its artists ...
const NAMED: usize = 2;

/// ... and keeps the names it has while each of them is played at least so
/// much as its most played artist, so that the title does not change with
/// every play.
const STILL_LEADS: f64 = 0.5;

/// What the member's plays say about their taste at one time.
#[derive(Clone)]
pub(crate) struct Taste {
    /// The most played first.
    corners: Vec<Corner>,
    /// The corner of each artist, by number.
    corner_of: Vec<Option<usize>>,
    pub(crate) songs: Vec<Tally>,
    /// Every credited artist's, guests too.
    pub(crate) artists: Vec<Tally>,
    /// The weight from which on a song is loved.
    pub(crate) loved_from: f64,
}

#[derive(Clone)]
struct Corner {
    /// The most played first.
    artists: Vec<u32>,
    /// Plays of songs led by them.
    plays: u32,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Tally {
    pub(crate) plays: u32,
    /// Plays, the older the less.
    pub(crate) weight: f64,
    /// The latest play, Unix seconds.
    pub(crate) last: i64,
}

/// The offer of the corner that belongs to `slot`; none if no corner does.
pub(crate) fn offer(
    history: &History<'_>,
    slot: Slot,
    editions: Editions<'_>,
    now: i64,
) -> Vec<Offer> {
    let library = history.library;
    let taste = history.taste(now);
    let Some(corner) = corner_for(&taste, library, slot, editions, now) else {
        return Vec::new();
    };
    let candidates = library
        .songs()
        .filter(|(_, song)| song.fits)
        .filter(|(_, song)| {
            let leading = song.artists.first();
            leading.is_some_and(|artist| taste.corner_of[*artist as usize] == Some(corner))
        })
        .filter_map(|(index, song)| {
            let own = taste.songs[index as usize];
            if own.plays > 0 {
                let neglected = own.weight < taste.loved_from;
                return Some(Candidate {
                    song: index,
                    // Of the neglected ones, those played most in all.
                    score: if neglected {
                        f64::from(own.plays)
                    } else {
                        own.weight
                    }
                    .max(f64::MIN_POSITIVE),
                    familiar: true,
                    neglected,
                    reason: Reason::PlayedLast {
                        plays: own.plays,
                        last: own.last,
                    },
                });
            }
            let artist = taste.artists[*song.artists.first()? as usize];
            Some(Candidate {
                song: index,
                score: artist.weight.max(f64::MIN_POSITIVE),
                familiar: false,
                neglected: false,
                reason: Reason::ArtistPlayed {
                    plays: artist.plays,
                },
            })
        })
        .collect();
    let corner = &taste.corners[corner];
    let earlier = editions.current.and_then(|current| match &current.about {
        About::YourMix { artists, .. } => Some(artists),
        _ => None,
    });
    let about = About::YourMix {
        slot: slot.number(),
        artists: names(library, &taste, corner, earlier),
        plays: corner.plays,
    };
    vec![Offer {
        about,
        candidates,
        lead: None,
    }]
}

impl Taste {
    /// The artists "Your mixes" would be named after now.
    pub(crate) fn named(&self) -> impl Iterator<Item = u32> + '_ {
        self.corners
            .iter()
            .flat_map(|corner| self.leading(corner).take(NAMED))
    }

    /// The corner's artists played nearly as much as its first.
    fn leading<'a>(&'a self, corner: &'a Corner) -> impl Iterator<Item = u32> + 'a {
        let weight = |artist: &u32| self.artists[*artist as usize].weight;
        let first = corner.artists.first().map_or(0.0, weight);
        corner
            .artists
            .iter()
            .copied()
            .filter(move |artist| weight(artist) >= first * STILL_LEADS)
    }
}

/// The corner's leading artists; those of the edition before while they
/// still lead.
fn names(library: &Library, taste: &Taste, corner: &Corner, earlier: Option<&Names>) -> Names {
    let leading: Vec<&str> = taste
        .leading(corner)
        .map(|artist| library.artist_name(artist))
        .collect();
    if let Some(earlier) = earlier
        && !earlier.0.is_empty()
        && earlier
            .0
            .iter()
            .all(|name| leading.contains(&name.as_str()))
    {
        return earlier.clone();
    }
    Names(leading.into_iter().take(NAMED).map(str::to_owned).collect())
}

/// Which corner belongs to `slot`. Each slot keeps the corner that holds
/// the largest share of its current edition, the closest pairs first; the
/// corners left go to the slots left, in order. A slot the member let go
/// takes none of them, nor does one whose corner is missing only for a few
/// days: its playlist waits. Every slot of the family works it out the same
/// way from the same editions, so no two take the same corner.
fn corner_for(
    taste: &Taste,
    library: &Library,
    slot: Slot,
    editions: Editions<'_>,
    now: i64,
) -> Option<usize> {
    let of_slot = |edition: &Edition| match edition.about {
        About::YourMix { slot, .. } => Slot::of(slot),
        _ => None,
    };
    let mut shown: Vec<(Slot, &Edition)> = editions
        .beside
        .iter()
        .filter_map(|edition| Some((of_slot(edition)?, edition)))
        .filter(|(other, _)| *other != slot)
        .chain(editions.current.map(|current| (slot, current)))
        .collect();
    shown.sort_by_key(|(slot, _)| *slot);
    shown.dedup_by_key(|(slot, _)| *slot);

    let mut pairs: Vec<(f64, Slot, usize)> = Vec::new();
    for (slot, edition) in &shown {
        let mut held = vec![0_u32; taste.corners.len()];
        let songs: HashSet<u32> = edition
            .tracks
            .iter()
            .filter_map(|track| library.song_of(*track))
            .collect();
        for song in &songs {
            let leading = library.song(*song).artists.first();
            if let Some(corner) = leading.and_then(|artist| taste.corner_of[*artist as usize]) {
                held[corner] += 1;
            }
        }
        #[allow(clippy::cast_precision_loss)] // a few dozen songs
        let size = songs.len().max(1) as f64;
        pairs.extend(
            (0..)
                .zip(held)
                .filter(|(_, held)| *held > 0)
                .map(|(corner, held)| (f64::from(held) / size, *slot, corner)),
        );
    }
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));

    let mut corner_of_slot: HashMap<Slot, usize> = HashMap::new();
    let mut taken = vec![false; taste.corners.len()];
    for (_, slot, corner) in pairs {
        if !taken[corner] && !corner_of_slot.contains_key(&slot) {
            taken[corner] = true;
            corner_of_slot.insert(slot, corner);
        }
    }
    let waiting = |slot: &Slot| {
        shown.iter().any(|(shown, edition)| {
            shown == slot && now.saturating_sub(edition.built_at) <= KEPT_SECONDS
        })
    };
    let free: Vec<Slot> = Slot::ALL
        .into_iter()
        .filter(|slot| !corner_of_slot.contains_key(slot))
        .filter(|slot| !editions.closed.contains(slot) && !waiting(slot))
        .collect();
    let mut free = free.into_iter();
    for corner in (0..taste.corners.len()).filter(|corner| !taken[*corner]) {
        let Some(slot) = free.next() else { break };
        corner_of_slot.insert(slot, corner);
    }
    corner_of_slot.get(&slot).copied()
}

impl History<'_> {
    /// The member's taste at `now`, worked out once for all of the family's
    /// mixes that are built together.
    pub(crate) fn taste(&self, now: i64) -> Cow<'_, Taste> {
        let (at, taste) = self
            .taste
            .get_or_init(|| (now, taste(self.library, self.until(now), now)));
        if *at == now {
            Cow::Borrowed(taste)
        } else {
            Cow::Owned(self::taste(self.library, self.until(now), now))
        }
    }
}

pub(crate) fn decay(now: i64, at: i64) -> f64 {
    // Whole seconds of a lifetime fit an f64.
    #[allow(clippy::cast_precision_loss)]
    let age = now.saturating_sub(at).max(0) as f64;
    (-age / HALF_LIFE_SECONDS).exp2()
}

fn taste(library: &Library, plays: &[Heard], now: i64) -> Taste {
    let mut songs = vec![Tally::default(); library.song_count()];
    let mut artists = vec![Tally::default(); library.artist_count()];
    for play in plays {
        let weight = decay(now, play.at);
        let count = |tally: &mut Tally| {
            tally.plays += 1;
            tally.weight += weight;
            tally.last = tally.last.max(play.at);
        };
        count(&mut songs[play.song as usize]);
        for artist in &library.song(play.song).artists {
            count(&mut artists[*artist as usize]);
        }
    }

    // The artists that make up the member's taste, and each one's place
    // among them. Songs go to corners by their leading artist, so guests
    // count only there.
    let mut leading = vec![0_u32; artists.len()];
    for play in plays {
        if let Some(artist) = library.song(play.song).artists.first() {
            leading[*artist as usize] += 1;
        }
    }
    let members: Vec<u32> = (0..)
        .zip(&leading)
        .filter(|(_, plays)| **plays >= MIN_ARTIST_PLAYS)
        .map(|(artist, _)| artist)
        .collect();
    let mut place = vec![None; artists.len()];
    for (n, artist) in members.iter().enumerate() {
        place[*artist as usize] = Some(n);
    }
    let points = points(library, plays, &members, &place, now);
    let weights: Vec<f64> = members
        .iter()
        .map(|artist| artists[*artist as usize].weight)
        .collect();
    let groups = cluster(&points, &weights, members.len() + library.genre_count());

    let mut corner_of = vec![None; artists.len()];
    let mut corners: Vec<Corner> = groups
        .into_iter()
        .map(|group| {
            let mut group: Vec<u32> = group.into_iter().map(|n| members[n]).collect();
            group.sort_by(|a, b| {
                let weight = |artist: &u32| artists[*artist as usize].weight;
                weight(b).total_cmp(&weight(a)).then(a.cmp(b))
            });
            Corner {
                artists: group,
                plays: 0,
            }
        })
        .collect();
    for (index, corner) in corners.iter().enumerate() {
        for artist in &corner.artists {
            corner_of[*artist as usize] = Some(index);
        }
    }
    for (index, song) in library.songs() {
        let leading = song.artists.first();
        if let Some(corner) = leading.and_then(|artist| corner_of[*artist as usize]) {
            corners[corner].plays += songs[index as usize].plays;
        }
    }

    let loved_from = loved_from(
        songs
            .iter()
            .filter(|tally| tally.plays >= 2)
            .map(|tally| tally.weight)
            .collect(),
    );
    Taste {
        corners,
        corner_of,
        songs,
        artists,
        loved_from,
    }
}

/// A listening session: plays without a pause longer than
/// [`SESSION_GAP_SECONDS`].
pub(crate) struct Session {
    /// The last play's time, Unix seconds.
    pub(crate) ended: i64,
    /// The leading artists of its songs, each once, the lowest first.
    pub(crate) artists: Vec<u32>,
}

impl Session {
    /// Whether it says which artists belong together: more than one, and not
    /// a whole library on shuffle.
    pub(crate) fn tells(&self) -> bool {
        (2..=CROWDED_SESSION).contains(&self.artists.len())
    }
}

/// The member's listening sessions, the earliest first.
pub(crate) fn sessions(library: &Library, plays: &[Heard]) -> Vec<Session> {
    let mut sessions = Vec::new();
    let mut artists: Vec<u32> = Vec::new();
    let mut close = |artists: &mut Vec<u32>, ended: i64| {
        artists.sort_unstable();
        artists.dedup();
        sessions.push(Session {
            ended,
            artists: std::mem::take(artists),
        });
    };
    let mut last: Option<i64> = None;
    for play in plays {
        if let Some(last) = last
            && play.at - last > SESSION_GAP_SECONDS
        {
            close(&mut artists, last);
        }
        artists.extend(library.song(play.song).artists.first());
        last = Some(play.at);
    }
    if let Some(last) = last {
        close(&mut artists, last);
    }
    sessions
}

/// A point with few of its coordinates set, by dimension, the lowest first.
type Point = Vec<(usize, f64)>;

/// Each member artist as a point of length 1: the artist itself, those
/// played in the same sessions, and genres. Dimensions are the member
/// artists by place, then the genres.
fn points(
    library: &Library,
    plays: &[Heard],
    members: &[u32],
    place: &[Option<usize>],
    now: i64,
) -> Vec<Point> {
    // Each pair once, the smaller place first.
    let mut pairs: HashMap<(usize, usize), f64> = HashMap::new();
    for session in sessions(library, plays) {
        let mut placed: Vec<usize> = session
            .artists
            .iter()
            .filter_map(|artist| place[*artist as usize])
            .collect();
        placed.sort_unstable();
        let k = placed.len();
        if (2..=CROWDED_SESSION).contains(&k) {
            #[allow(clippy::cast_precision_loss)] // at most 120
            let weight = decay(now, session.ended) / (k - 1) as f64;
            for (n, a) in placed.iter().enumerate() {
                for b in &placed[n + 1..] {
                    *pairs.entry((*a, *b)).or_default() += weight;
                }
            }
        }
    }
    let mut beside: Vec<Vec<(usize, f64)>> = vec![Vec::new(); members.len()];
    for ((a, b), weight) in pairs {
        beside[a].push((b, weight));
        beside[b].push((a, weight));
    }

    // Genres: how many of an artist's tagged songs have each, and how rare
    // each is among the artists.
    let mut genres: Vec<HashMap<u32, u32>> = vec![HashMap::new(); members.len()];
    let mut tagged = vec![0_u32; members.len()];
    for (_, song) in library.songs().filter(|(_, song)| !song.genres.is_empty()) {
        if let Some(n) = song
            .artists
            .first()
            .and_then(|artist| place[*artist as usize])
        {
            tagged[n] += 1;
            for genre in &song.genres {
                *genres[n].entry(*genre).or_default() += 1;
            }
        }
    }
    let mut artists_with: HashMap<u32, u32> = HashMap::new();
    for genre in genres.iter().flat_map(HashMap::keys) {
        *artists_with.entry(*genre).or_default() += 1;
    }
    #[allow(clippy::cast_precision_loss)] // artists of a household
    let rarity = |genre: &u32| {
        let with = artists_with.get(genre).copied().unwrap_or(1);
        (members.len() as f64 / f64::from(with)).ln()
    };
    let rarest = artists_with.keys().map(rarity).fold(0.0, f64::max);

    (0..members.len())
        .map(|n| {
            let mut point: Point = vec![(n, 1.0)];
            let near = &mut beside[n];
            near.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            near.truncate(NEIGHBOURS);
            if let Some(&(_, strongest)) = near.first() {
                point.extend(near.iter().map(|(b, w)| (*b, w / strongest)));
            }
            if rarest > 0.0 {
                point.extend(genres[n].iter().map(|(genre, count)| {
                    let share = f64::from(*count) / f64::from(tagged[n]);
                    let weight = GENRE_WEIGHT * rarity(genre) / rarest * share;
                    (members.len() + *genre as usize, weight)
                }));
            }
            point.retain(|(_, weight)| *weight > 0.0);
            point.sort_by_key(|(dimension, _)| *dimension);
            let length = point.iter().map(|(_, w)| w * w).sum::<f64>().sqrt();
            for (_, weight) in &mut point {
                *weight /= length;
            }
            point
        })
        .collect()
}

fn dot(point: &Point, centre: &[f64]) -> f64 {
    point
        .iter()
        .map(|(dimension, w)| w * centre[*dimension])
        .sum()
}

/// Spherical k-means over `points`, each weighted: at most [`CORNERS`]
/// groups of at least [`MIN_CORNER_ARTISTS`], as places in `points`, the
/// heaviest group first. A point close to no centre is in none.
fn cluster(points: &[Point], weights: &[f64], dimensions: usize) -> Vec<Vec<usize>> {
    let mut by_weight: Vec<usize> = (0..points.len()).collect();
    by_weight.sort_by(|a, b| weights[*b].total_cmp(&weights[*a]).then(a.cmp(b)));
    let starts = &by_weight[..by_weight.len().min(CENTRES_FROM)];

    // The most played, then each time the one furthest from all chosen.
    let mut chosen: Vec<usize> = Vec::new();
    while chosen.len() < usize::from(CORNERS) {
        let distance = |n: &usize| {
            chosen
                .iter()
                .map(|c| {
                    let centre = dense(&points[*c], dimensions);
                    1.0 - dot(&points[*n], &centre)
                })
                .fold(f64::INFINITY, f64::min)
        };
        let next = starts
            .iter()
            .filter(|n| !chosen.contains(n))
            .map(|n| (distance(n), *n))
            .filter(|(distance, _)| *distance > 1e-9)
            .fold(None, |best: Option<(f64, usize)>, (d, n)| match best {
                Some((best_d, _)) if best_d >= d => best,
                _ => Some((d, n)),
            });
        let Some((_, next)) = next else { break };
        chosen.push(next);
    }
    let mut centres: Vec<Vec<f64>> = chosen
        .iter()
        .map(|n| dense(&points[*n], dimensions))
        .collect();

    loop {
        let mut groups = Vec::new();
        let mut assigned: Vec<Option<usize>> = vec![None; points.len()];
        for _ in 0..ROUNDS {
            let now: Vec<Option<usize>> = points
                .iter()
                .map(|point| {
                    let mut best: Option<(f64, usize)> = None;
                    for (c, centre) in centres.iter().enumerate() {
                        let near = dot(point, centre);
                        if near > 1e-12 && best.is_none_or(|(b, _)| near > b) {
                            best = Some((near, c));
                        }
                    }
                    best.map(|(_, c)| c)
                })
                .collect();
            let settled = now == assigned;
            assigned = now;
            groups = vec![Vec::new(); centres.len()];
            for (n, group) in assigned.iter().enumerate() {
                if let Some(group) = group {
                    groups[*group].push(n);
                }
            }
            if settled {
                break;
            }
            centres = groups
                .iter()
                .map(|group| centre(group, points, weights, dimensions))
                .collect();
        }
        // The smallest group too small for a mix gives its artists back.
        let small = (0..groups.len())
            .filter(|g| groups[*g].len() < MIN_CORNER_ARTISTS)
            .min_by_key(|g| (groups[*g].len(), *g));
        let Some(small) = small else {
            let total = |group: &Vec<usize>| group.iter().map(|n| weights[*n]).sum::<f64>();
            groups.sort_by(|a, b| total(b).total_cmp(&total(a)).then(a.cmp(b)));
            return groups;
        };
        centres.remove(small);
        if centres.is_empty() {
            return Vec::new();
        }
    }
}

fn dense(point: &Point, dimensions: usize) -> Vec<f64> {
    let mut dense = vec![0.0; dimensions];
    for (dimension, weight) in point {
        dense[*dimension] = *weight;
    }
    dense
}

/// The weighted mean of the group's points, of length 1.
fn centre(group: &[usize], points: &[Point], weights: &[f64], dimensions: usize) -> Vec<f64> {
    let mut centre = vec![0.0; dimensions];
    for n in group {
        for (dimension, weight) in &points[*n] {
            centre[*dimension] += weights[*n] * weight;
        }
    }
    let length = centre.iter().map(|w| w * w).sum::<f64>().sqrt();
    if length > 0.0 {
        for weight in &mut centre {
            *weight /= length;
        }
    }
    centre
}
