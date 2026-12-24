//! The order of an artist's similar artists.
//!
//! `ListenBrainz` scores how often two artists are played in one session.
//! Artists everybody plays score high beside anyone, so the score is
//! divided by the square root of the artist's listeners: that lifts the
//! close neighbours above the same few famous names. Everybody with
//! a count has at least [`LISTENERS_FLOOR`] listeners here, or guests
//! hardly anybody knows would come first.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use starr_core::catalog::{CatalogEntry, CatalogRef, MediaKind, VARIOUS_ARTISTS};
use uuid::Uuid;

use crate::wire::{SimilarArtistWire, mbid, mbid_text};

/// Similar artists kept and answered at most.
pub const SIMILAR_ARTISTS: usize = 12;

/// Listeners every counted artist has at least in the order. Dividing by a
/// few hundred would lift a guest on one track above the known neighbours.
const LISTENERS_FLOOR: u32 = 20_000;

/// `MusicBrainz`'s special-purpose artists besides Various Artists
/// (names in lower case). By name, not by their brackets alone: real
/// artists have bracketed names too.
const SPECIAL_PURPOSE: [&str; 6] = [
    "[anonymous]",
    "[data]",
    "[dialogue]",
    "[no artist]",
    "[traditional]",
    "[unknown]",
];

/// A similar artist, as cached in the finished order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Similar {
    /// Canonical artist MBID.
    pub id: String,
    pub name: String,
    pub comment: String,
}

impl From<Candidate> for Similar {
    fn from(artist: Candidate) -> Self {
        Self {
            id: mbid_text(artist.id),
            name: artist.name,
            comment: artist.comment,
        }
    }
}

impl Similar {
    pub(crate) fn into_entry(self) -> CatalogEntry {
        CatalogEntry {
            item: CatalogRef {
                kind: MediaKind::Artist,
                id: self.id,
            },
            original_title: self.name.clone(),
            title: self.name,
            original_language: String::new(),
            overview: self.comment,
            release_date: None,
            poster: None,
            backdrop: None,
            genre_ids: Vec::new(),
            rating: None,
            vote_count: 0,
            album: None,
            scene: None,
            podcast: None,
            label: None,
        }
    }
}

/// An artist of the answer who may be shown, with the raw score.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Candidate {
    pub id: Uuid,
    pub name: String,
    pub comment: String,
    pub score: f64,
}

/// The artists of `found` who may be shown on the page of artist `of`:
/// not `of` itself, no special-purpose artist, each once.
pub(crate) fn candidates(of: Uuid, found: Vec<SimilarArtistWire>) -> Vec<Candidate> {
    let mut seen = HashSet::from([of, VARIOUS_ARTISTS]);
    found
        .into_iter()
        .filter_map(|artist| {
            let name = artist.name.trim();
            let special = SPECIAL_PURPOSE.contains(&name.to_lowercase().as_str());
            let id = mbid(&artist.artist_mbid)?;
            (!name.is_empty() && !special && seen.insert(id)).then(|| Candidate {
                id,
                name: name.to_owned(),
                comment: artist.comment.unwrap_or_default(),
                score: artist.score,
            })
        })
        .collect()
}

/// `artists` by score divided by the square root of their `listeners` (at
/// least [`LISTENERS_FLOOR`]), highest first. Artists without a count
/// (missing or 0) come last, by raw score: dividing by nothing would put
/// exactly the unknown ones on top. Ties keep the higher raw score, then
/// the order given.
pub(crate) fn order(mut artists: Vec<Candidate>, listeners: &HashMap<Uuid, u32>) -> Vec<Candidate> {
    let corrected = |artist: &Candidate| {
        listeners
            .get(&artist.id)
            .filter(|count| **count > 0)
            .map(|count| artist.score / f64::from((*count).max(LISTENERS_FLOOR)).sqrt())
    };
    artists.sort_by(|a, b| {
        let (left, right) = (corrected(a), corrected(b));
        right
            .is_some()
            .cmp(&left.is_some())
            .then_with(|| {
                right
                    .unwrap_or_default()
                    .total_cmp(&left.unwrap_or_default())
            })
            .then_with(|| b.score.total_cmp(&a.score))
    });
    artists
}

#[cfg(test)]
mod tests {
    use super::*;

    fn artist(id: u128, score: f64) -> Candidate {
        Candidate {
            id: Uuid::from_u128(id),
            name: format!("Artist {id}"),
            comment: String::new(),
            score,
        }
    }

    fn ids(artists: &[Candidate]) -> Vec<u128> {
        artists.iter().map(|a| a.id.as_u128()).collect()
    }

    fn wire(id: Uuid, name: &str) -> SimilarArtistWire {
        SimilarArtistWire {
            artist_mbid: id.to_string(),
            name: name.to_owned(),
            comment: None,
            score: 1.0,
        }
    }

    #[test]
    fn a_close_neighbour_comes_before_a_famous_name() {
        // 9000/600 = 15, 5000/200 = 25, 3000/150 = 20.
        let listeners = HashMap::from([
            (Uuid::from_u128(1), 360_000),
            (Uuid::from_u128(2), 40_000),
            (Uuid::from_u128(3), 22_500),
        ]);
        let ordered = order(
            vec![artist(1, 9000.0), artist(2, 5000.0), artist(3, 3000.0)],
            &listeners,
        );
        assert_eq!(ids(&ordered), [2, 3, 1]);
    }

    #[test]
    fn a_guest_with_few_listeners_does_not_come_before_a_known_neighbour() {
        // By their own counts 500/20 = 25 would beat 3000/300 = 10.
        let listeners = HashMap::from([(Uuid::from_u128(1), 400), (Uuid::from_u128(2), 90_000)]);
        let ordered = order(vec![artist(1, 500.0), artist(2, 3000.0)], &listeners);
        assert_eq!(ids(&ordered), [2, 1]);
    }

    #[test]
    fn below_the_floor_only_the_score_counts() {
        let listeners = HashMap::from([
            (Uuid::from_u128(1), 20_000),
            (Uuid::from_u128(2), 19_999),
            (Uuid::from_u128(3), 1),
        ]);
        let ordered = order(
            vec![artist(3, 100.0), artist(1, 300.0), artist(2, 200.0)],
            &listeners,
        );
        assert_eq!(ids(&ordered), [1, 2, 3]);
    }

    #[test]
    fn artists_without_a_count_come_last_by_raw_score() {
        let listeners = HashMap::from([(Uuid::from_u128(4), 1_000_000), (Uuid::from_u128(2), 0)]);
        let ordered = order(
            vec![artist(1, 100.0), artist(2, 200.0), artist(4, 1.0)],
            &listeners,
        );
        assert_eq!(ids(&ordered), [4, 2, 1]);
    }

    #[test]
    fn ties_keep_the_higher_score_then_the_given_order() {
        // 100/200 = 200/400 = 0.5.
        let listeners = HashMap::from([
            (Uuid::from_u128(1), 40_000),
            (Uuid::from_u128(2), 160_000),
            (Uuid::from_u128(3), 40_000),
        ]);
        let ordered = order(
            vec![artist(3, 100.0), artist(1, 100.0), artist(2, 200.0)],
            &listeners,
        );
        assert_eq!(ids(&ordered), [2, 3, 1]);
    }

    #[test]
    fn the_artist_itself_and_special_purpose_artists_are_left_out() {
        let of = Uuid::from_u128(1);
        let found = vec![
            wire(of, "Itself"),
            wire(VARIOUS_ARTISTS, "Various Artists"),
            wire(Uuid::from_u128(2), "[Unknown]"),
            wire(Uuid::from_u128(3), "[re:lorem]"),
            wire(Uuid::from_u128(3), "[re:lorem]"),
            wire(Uuid::from_u128(4), " "),
        ];
        assert_eq!(ids(&candidates(of, found)), [3]);
    }
}
