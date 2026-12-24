//! Who the household's tracks are by, and how they are written.
//!
//! "A & B" can be two artists or one called that. For matching plays with
//! tracks it is always two, since most plays come without a list of single
//! artists. A mix goes by what the music server lists, for the whole
//! library: where some track lists "A & B" as one artist, the credits "A &
//! B" and "A & B feat. C" mean that one, however they are joined ("A, B").
//!
//! - A credit with a "feat." never is one artist.
//! - Where a track lists A and B one by one, they are two on that track.
//! - Not every server tells single artists apart: "X & Guest" in one string
//!   can be a song by X. So a name that begins with an artist the library
//!   also has on their own is one artist only if [`OWN_TRACKS`] list it.
//! - Whoever of "A & B" the library also has on their own is credited beside
//!   them, so that the limit of tracks by one artist holds for them too.

use std::collections::HashMap;

use starr_core::matching::{SongIdentity, credit_sides};
use starr_core::plays::Song;

/// So many tracks are more than a guest on a song or two: "X & Y" is an act of
/// its own, though X is one as well.
const OWN_TRACKS: usize = 5;

/// Where an artist's written name comes from, the best last.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Written {
    /// One of those the server listed.
    Listed,
    /// A track credited to them alone.
    Alone,
}

/// An artist's name as names are compared, in the parts a credit is split
/// into: more than one for "A & B".
pub(crate) type Parts = Vec<String>;

/// The artists of a library, by number.
pub(crate) struct Artists {
    /// Those a track names on their own, as written.
    known: HashMap<Parts, (Written, String)>,
    numbers: HashMap<Parts, u32>,
    names: Vec<String>,
    /// What each is told apart by.
    keys: Vec<Parts>,
}

impl Artists {
    /// Those `songs` name; they get their numbers from [`Self::credited`].
    pub(crate) fn of<'a>(songs: impl IntoIterator<Item = &'a Song>) -> Self {
        let mut known: HashMap<Parts, (Written, String)> = HashMap::new();
        // The names that can be several artists, with the tracks listing each.
        let mut joined: HashMap<Parts, usize> = HashMap::new();
        for song in songs {
            let listed = song.artist_names.iter().flatten();
            let listed = listed.map(|name| (Written::Listed, name));
            for (how, name) in listed.chain([(Written::Alone, &song.artist)]) {
                let mut sides = credit_sides(name);
                let (Some(parts), None) = (sides.pop(), sides.pop()) else {
                    continue;
                };
                // That "A & B" are one artist only the server's list says.
                if parts.len() > 1 {
                    if how != Written::Listed {
                        continue;
                    }
                    *joined.entry(parts.clone()).or_default() += 1;
                }
                let better = known.get(&parts).is_none_or(|(before, _)| how > *before);
                if better {
                    known.insert(parts, (how, name.trim().to_owned()));
                }
            }
        }
        // The shorter first: a longer name can begin with a duo.
        let mut joined: Vec<(Parts, usize)> = joined.into_iter().collect();
        joined.sort_by_key(|(parts, _)| parts.len());
        for (parts, tracks) in joined {
            let first = divided(&parts, parts.len() - 1, &known).next();
            let begins_known = first.is_some_and(|artist| known.contains_key(artist));
            if begins_known && tracks < OWN_TRACKS {
                known.remove(&parts);
            }
        }
        Self {
            known,
            numbers: HashMap::new(),
            names: Vec::new(),
            keys: Vec::new(),
        }
    }

    /// Every artist a song credits, once, guests included, the leading one
    /// first; none when it names nobody.
    pub(crate) fn credited(&mut self, song: &Song, identity: &SongIdentity) -> Vec<u32> {
        let listed = song.artist_names.iter().flatten();
        let mut sides: Vec<Parts> = listed.flat_map(|name| credit_sides(name)).collect();
        if sides.is_empty() {
            sides = credit_sides(&song.artist);
        }
        // "Various Artists" are nobody.
        sides.retain(|side| side.iter().all(|name| identity.artists.contains(name)));
        // The guests its title names.
        let guests = identity.artists.iter();
        let guests = guests.filter(|name| !sides.iter().flatten().any(|known| known == *name));
        let guests: Parts = guests.cloned().collect();
        sides.push(guests);

        let mut credited = Vec::new();
        for side in &sides {
            let artists: Vec<&[String]> = divided(side, side.len(), &self.known).collect();
            for artist in artists {
                self.credit(artist, &mut credited);
            }
        }
        credited
    }

    /// Add an artist, and those within the name who are known on their own.
    fn credit(&mut self, artist: &[String], credited: &mut Vec<u32>) {
        let number = if let Some(number) = self.numbers.get(artist) {
            *number
        } else {
            let number = u32::try_from(self.names.len()).unwrap_or(u32::MAX);
            let written = self.known.get(artist).map(|(_, name)| name.clone());
            self.names.push(written.unwrap_or_else(|| artist.concat()));
            self.numbers.insert(artist.to_vec(), number);
            self.keys.push(artist.to_vec());
            number
        };
        if !credited.contains(&number) {
            credited.push(number);
        }
        if artist.len() > 1 {
            let within: Vec<&[String]> = divided(artist, artist.len() - 1, &self.known)
                .filter(|part| self.known.contains_key(*part))
                .collect();
            for part in within {
                self.credit(part, credited);
            }
        }
    }

    /// Each artist's name by number, as the tracks write it, and what they
    /// are told apart by.
    pub(crate) fn into_names(self) -> (Vec<String>, Vec<Parts>) {
        (self.names, self.keys)
    }
}

/// The artists of one side of a credit: the longest known names of at most
/// `longest` parts, else each part on its own.
fn divided<'a, 'k>(
    side: &'a [String],
    longest: usize,
    known: &'k HashMap<Parts, (Written, String)>,
) -> impl Iterator<Item = &'a [String]> + use<'a, 'k> {
    let mut rest = side;
    std::iter::from_fn(move || {
        let is_known = |length: &usize| known.contains_key(&rest[..*length]);
        let length = (2..=rest.len().min(longest))
            .rev()
            .find(is_known)
            .unwrap_or(1);
        let (artist, after) = rest.split_at_checked(length)?;
        rest = after;
        Some(artist)
    })
}
