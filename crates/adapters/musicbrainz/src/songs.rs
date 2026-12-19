//! Song search over `MusicBrainz` recordings: the query, and how its
//! answer becomes songs.
//!
//! `MusicBrainz` knows no popularity, and its score says little: every
//! recording of a title scores the same, covers included, and a credit
//! with guests scores below one without. So a song is only looked for
//! where title and artist can both be matched, and the release it opens
//! on is chosen by the facts of its releases, not by the score (checked
//! live on 2026-12-19, see `docs/concept/capabilities.md`).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use starr_core::catalog::{
    AlbumFacts, CatalogEntry, CatalogRef, MediaKind, ReleaseType, SongHit, song_key,
};

use crate::wire::{self, RecordingWire};

/// Songs a song search answers at most.
pub const SONGS: usize = 10;

/// Releases kept of a song at most, best first.
const SONG_RELEASES: usize = 10;

/// Words a search may have at most: each place to split it adds two
/// clauses to the query.
const MAX_WORDS: usize = 10;

/// Bytes the query may have at most once encoded: below the 8 KB many
/// servers and proxies allow a request line. Letters outside ASCII take
/// six bytes and more.
const MAX_ENCODED: usize = 6_000;

/// The recording query for `text`, which names a title and an artist in
/// either order: `Artist - Title` at its dash, anything else at every
/// place between two words, all in one request. Only recordings on an
/// official album, EP or single. `None` where title and artist cannot be
/// told apart (a single word), and for more than [`MAX_WORDS`] or
/// [`MAX_ENCODED`]. Two words and more may still be a title alone: what
/// that finds is a title and an artist with exactly those words.
pub(crate) fn query(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let named = |w: &&str| w.chars().any(char::is_alphanumeric);
    let dash = words
        .iter()
        .position(|w| matches!(*w, "-" | "\u{2013}" | "\u{2014}"))
        .filter(|at| words.iter().take(*at).any(named) && words.iter().skip(at + 1).any(named));
    let splits: Vec<(String, String)> = if let Some(at) = dash {
        let (before, after) = words.split_at(at);
        vec![(
            before.join(" "),
            after.iter().skip(1).copied().collect::<Vec<_>>().join(" "),
        )]
    } else {
        let words: Vec<&str> = words.into_iter().filter(named).collect();
        if words.len() > MAX_WORDS {
            return None;
        }
        (1..words.len())
            .map(|at| {
                let (before, after) = words.split_at(at);
                (before.join(" "), after.join(" "))
            })
            .collect()
    };
    if splits.is_empty() {
        return None;
    }
    let clauses: Vec<String> = splits
        .iter()
        .flat_map(|(a, b)| [(a, b), (b, a)])
        .map(|(title, artist)| {
            format!(
                "(recording:\"{}\" AND artist:\"{}\")",
                crate::escape_query(title),
                crate::escape_query(artist)
            )
        })
        .collect();
    let query = format!(
        "({}) AND status:official AND primarytype:(album OR single OR ep)",
        clauses.join(" OR ")
    );
    (encoded_len(&query) <= MAX_ENCODED).then_some(query)
}

/// Bytes of `query` in a URL, at most: everything but letters and digits
/// counted as `%XX`.
fn encoded_len(query: &str) -> usize {
    query
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() { 1 } else { 3 })
        .sum()
}

/// A song as it is cached: an answer runs to a megabyte for a song on many
/// samplers, this to a few kilobytes.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Song {
    title: String,
    artist: String,
    releases: Vec<Release>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Release {
    /// Canonical MBIDs.
    group: String,
    title: String,
    artist: String,
    artist_id: Option<String>,
    primary_type: Option<String>,
    secondary_types: Vec<String>,
    tracks: Option<u32>,
}

/// How well a release stands for a song; less is better: the artist's own,
/// not a compilation, live album, remix or the like, an album before an EP
/// before a single, the earliest; then the recording with the plainest
/// name (an album's bonus remix is not what the song is called).
type Rank = (bool, bool, u8, String, usize);

/// A release with its rank, and how the song is called and credited on it.
struct Found {
    rank: Rank,
    title: String,
    artist: String,
    release: Release,
}

/// The songs among `recordings`, in the order of their first recording:
/// all recordings of one title ([`song_key`]) by the same first artist as
/// one song, with its official releases by [`Rank`], each release group
/// once. At most [`SONGS`]; a recording without an official release is
/// left out.
pub(crate) fn songs(recordings: Vec<RecordingWire>) -> Vec<Song> {
    let mut rows = HashMap::new();
    let mut songs: Vec<Vec<Found>> = Vec::new();
    for recording in recordings {
        let Some(by) = recording.artist_credit.first() else {
            continue;
        };
        let key = song_key(&recording.title, &by.artist.id);
        let found = on_releases(recording);
        if found.is_empty() {
            continue;
        }
        let row = *rows.entry(key).or_insert(songs.len());
        match songs.get_mut(row) {
            Some(song) => song.extend(found),
            None => songs.push(found),
        }
    }
    songs.into_iter().take(SONGS).filter_map(song).collect()
}

/// The official releases `recording` is on.
fn on_releases(recording: RecordingWire) -> Vec<Found> {
    let credit = wire::credit_text(&recording.artist_credit);
    let artist_of = |credits: &[wire::CreditWire]| {
        credits
            .first()
            .and_then(|c| wire::mbid(&c.artist.id))
            .map(wire::mbid_text)
    };
    let artist_id = artist_of(&recording.artist_credit);
    let title = recording.title;
    recording
        .releases
        .into_iter()
        .filter(|r| {
            r.status
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case("official"))
        })
        .filter_map(|r| {
            let group = r.release_group;
            let (by, by_id) = if r.artist_credit.is_empty() {
                (credit.clone(), artist_id.clone())
            } else {
                (
                    wire::credit_text(&r.artist_credit),
                    artist_of(&r.artist_credit),
                )
            };
            let size = match wire::release_type(group.primary_type.as_deref()) {
                Some(ReleaseType::Album) => 0,
                Some(ReleaseType::Ep) => 1,
                Some(ReleaseType::Single) => 2,
                _ => 3,
            };
            // Undated ones last; partial dates sort before full ones.
            let date = r.date.filter(|d| !d.is_empty());
            Some(Found {
                rank: (
                    by_id != artist_id,
                    !group.secondary_types.is_empty(),
                    size,
                    date.unwrap_or_else(|| "9999".to_owned()),
                    title.chars().count(),
                ),
                title: title.clone(),
                artist: credit.clone(),
                release: Release {
                    group: wire::mbid(&group.id).map(wire::mbid_text)?,
                    title: group.title,
                    artist: by,
                    artist_id: by_id,
                    primary_type: group.primary_type,
                    secondary_types: group.secondary_types,
                    tracks: r.track_count,
                },
            })
        })
        .collect()
}

/// One song out of everything found of it, called as on its best release.
fn song(mut found: Vec<Found>) -> Option<Song> {
    found.sort_by(|a, b| a.rank.cmp(&b.rank));
    let mut seen = HashSet::new();
    found.retain(|f| seen.insert(f.release.group.clone()));
    found.truncate(SONG_RELEASES);
    let first = found.first()?;
    Some(Song {
        title: first.title.clone(),
        artist: first.artist.clone(),
        releases: found.into_iter().map(|f| f.release).collect(),
    })
}

impl Song {
    pub(crate) fn into_hit(self) -> SongHit {
        SongHit {
            title: self.title,
            artist: self.artist,
            releases: self.releases.into_iter().map(Release::into_entry).collect(),
        }
    }
}

impl Release {
    /// The album entry. Without a date: the answer names those of the
    /// releases with this recording, not when the album first came out.
    fn into_entry(self) -> CatalogEntry {
        CatalogEntry {
            poster: Some(format!("caa:{}", self.group)),
            item: CatalogRef {
                kind: MediaKind::Album,
                id: self.group,
            },
            original_title: self.title.clone(),
            title: self.title,
            original_language: String::new(),
            overview: String::new(),
            release_date: None,
            backdrop: None,
            genre_ids: Vec::new(),
            rating: None,
            vote_count: 0,
            album: Some(AlbumFacts {
                artist_credit: self.artist,
                artist: self.artist_id.as_deref().and_then(wire::mbid),
                primary_type: wire::release_type(self.primary_type.as_deref()),
                secondary_types: self
                    .secondary_types
                    .iter()
                    .filter_map(|t| wire::secondary_type(t))
                    .collect(),
                track_count: self.tracks,
                ..AlbumFacts::default()
            }),
            scene: None,
            podcast: None,
            label: None,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const TAIL: &str = " AND status:official AND primarytype:(album OR single OR ep)";

    #[test]
    fn title_and_artist_are_tried_at_every_place_between_two_words() {
        assert_eq!(
            query("harbor lights placeholders").unwrap(),
            format!(
                "((recording:\"harbor\" AND artist:\"lights placeholders\") \
                 OR (recording:\"lights placeholders\" AND artist:\"harbor\") \
                 OR (recording:\"harbor lights\" AND artist:\"placeholders\") \
                 OR (recording:\"placeholders\" AND artist:\"harbor lights\")){TAIL}"
            )
        );
    }

    #[test]
    fn a_dash_says_where_the_title_ends() {
        for text in [
            "The Band - Harbor Lights",
            "The Band \u{2013} Harbor Lights",
        ] {
            assert_eq!(
                query(text).unwrap(),
                format!(
                    "((recording:\"The Band\" AND artist:\"Harbor Lights\") \
                     OR (recording:\"Harbor Lights\" AND artist:\"The Band\")){TAIL}"
                )
            );
        }
    }

    #[test]
    fn without_both_a_title_and_an_artist_nothing_is_asked() {
        for text in ["", "  ", "harbor", "harbor -", "- harbor", "? !"] {
            assert_eq!(query(text), None, "{text:?}");
        }
        let words = |n: usize| vec!["word"; n].join(" ");
        assert!(query(&words(MAX_WORDS)).is_some());
        assert_eq!(query(&words(MAX_WORDS + 1)), None);
    }

    #[test]
    fn a_query_too_long_for_a_url_is_not_asked() {
        let words =
            |n: usize| vec!["\u{43c}\u{43e}\u{440}\u{441}\u{43a}\u{43e}\u{439}"; n].join(" ");
        assert!(query(&words(4)).is_some());
        assert_eq!(query(&words(MAX_WORDS)), None);
        // At a dash there is one split only.
        assert!(query(&format!("{} - {}", words(5), words(5))).is_some());
    }

    #[test]
    fn query_syntax_is_searched_as_typed() {
        let query = query("say \"hi\" - A:B").unwrap();
        assert!(
            query.contains(r#"recording:"say \"hi\"" AND artist:"A\:B""#),
            "{query}"
        );
    }
}
