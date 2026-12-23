//! "Around an artist": one artist the member plays a lot, and the artists
//! they play beside them.
//!
//! The artist is one of the [`POOL`] the member plays most, among those with
//! enough songs in the library. Every week brings another: first those the
//! mix was never around, then the one it was around longest ago, so none
//! comes again before the others had their turn. Of those never shown,
//! artists "Your mixes" are named after now come last, or the first weeks
//! would bring those again; after that, the turn alone counts.
//!
//! Beside them are the artists played in the same listening sessions as in
//! "Your mixes", the [`NEIGHBOURS`] played there most, on a root of how much
//! so that the closest does not take over. Genres only help: a song of
//! another artist that shares none of the artist's genres counts for less.
//!
//! The artist has a fifth of the mix ([`CENTRE_IN`]): every fifth track or
//! so is theirs, enough to lead it and few enough not to make it a best-of,
//! and their tracks can still be four apart. The others keep to the usual
//! limit per artist.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::candidates::{Candidate, Offer};
use crate::corners::{Session, Taste, decay, sessions};
use crate::history::History;
use crate::library::Library;
use crate::pipeline::Editions;
use crate::title::{About, Name, Reason};

/// One in so many tracks is by the artist the mix is around.
pub(crate) const CENTRE_IN: usize = 5;

/// The mix is around one of so many of the artists the member plays most.
const POOL: usize = 20;

/// An artist played less often is not one the member plays a lot.
pub const MIN_CENTRE_PLAYS: u32 = 10;

/// An artist with fewer songs in the library could not lead a mix.
pub const MIN_CENTRE_SONGS: usize = 8;

/// The mix holds the artists played beside the one it is around in so many
/// sessions at least ...
pub const MIN_TOGETHER: u32 = 2;

/// ... the closest of them, at most so many.
const NEIGHBOURS: usize = 12;

/// A song of another artist with none of the genres of the artist the mix
/// is around counts for so much of one with them.
const GENRE_APART: f64 = 0.6;

/// Why no artist can lead the mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoLead {
    /// None has both [`MIN_CENTRE_PLAYS`] and [`MIN_CENTRE_SONGS`].
    TooSmall,
    /// Some have, but none of those the member plays most has another artist
    /// beside them in [`MIN_TOGETHER`] sessions.
    Alone,
}

/// Which it is when there are no [`offers`].
pub(crate) fn no_lead(history: &History<'_>, now: i64) -> NoLead {
    let songs_of = songs_of(history.library);
    if pool(&history.taste(now), &songs_of).is_empty() {
        NoLead::TooSmall
    } else {
        NoLead::Alone
    }
}

/// The songs that fit a mix, by their leading artist.
fn songs_of(library: &Library) -> Vec<Vec<u32>> {
    let mut songs_of: Vec<Vec<u32>> = vec![Vec::new(); library.artist_count()];
    for (index, song) in library.songs().filter(|(_, song)| song.fits) {
        if let Some(leading) = song.artists.first() {
            songs_of[*leading as usize].push(index);
        }
    }
    songs_of
}

/// The artists the mix could be around, the most played first.
fn pool(taste: &Taste, songs_of: &[Vec<u32>]) -> Vec<u32> {
    let mut pool: Vec<u32> = (0..)
        .zip(&taste.artists)
        .filter(|(artist, tally)| {
            tally.plays >= MIN_CENTRE_PLAYS && songs_of[*artist as usize].len() >= MIN_CENTRE_SONGS
        })
        .map(|(artist, _)| artist)
        .collect();
    let weight = |artist: &u32| taste.artists[*artist as usize].weight;
    pool.sort_by(|a, b| weight(b).total_cmp(&weight(a)).then(a.cmp(b)));
    pool.truncate(POOL);
    pool
}

/// One offer for each artist the mix could be around, the preferred first.
pub(crate) fn offers(history: &History<'_>, editions: Editions<'_>, now: i64) -> Vec<Offer> {
    let library = history.library;
    let taste = history.taste(now);
    let songs_of = songs_of(library);
    let mut pool = pool(&taste, &songs_of);

    let mut last_shown: HashMap<&str, i64> = HashMap::new();
    for edition in editions.all() {
        if let About::AroundArtist { artist, .. } = &edition.about {
            let last = last_shown
                .entry(artist.0.as_str())
                .or_insert(edition.built_at);
            *last = edition.built_at.max(*last);
        }
    }
    let named: HashSet<u32> = taste.named().collect();
    // `None` comes before every time; the order by weight stays among equals.
    pool.sort_by_key(|artist| {
        let shown = last_shown.get(library.artist_name(*artist)).copied();
        (shown, named.contains(artist))
    });

    let sessions: Vec<_> = sessions(library, history.until(now))
        .into_iter()
        .filter(Session::tells)
        .collect();
    pool.into_iter()
        .filter_map(|centre| {
            let mut beside: HashMap<u32, (f64, u32)> = HashMap::new();
            for session in &sessions {
                if session.artists.binary_search(&centre).is_err() {
                    continue;
                }
                // At most `CROWDED_SESSION` artists: sessions that tell.
                #[allow(clippy::cast_precision_loss)]
                let weight = decay(now, session.ended) / (session.artists.len() - 1) as f64;
                for artist in session.artists.iter().filter(|artist| **artist != centre) {
                    let together = beside.entry(*artist).or_default();
                    together.0 += weight;
                    together.1 += 1;
                }
            }
            offer(library, &taste, &songs_of, centre, beside)
        })
        .collect()
}

/// The offer around `centre`, with the artists played `beside` them and by
/// how much, in how many sessions; `None` without any.
fn offer(
    library: &Library,
    taste: &Taste,
    songs_of: &[Vec<u32>],
    centre: u32,
    beside: HashMap<u32, (f64, u32)>,
) -> Option<Offer> {
    let mut near: Vec<(u32, f64, u32)> = beside
        .into_iter()
        .filter(|(_, (_, sessions))| *sessions >= MIN_TOGETHER)
        .map(|(artist, (weight, sessions))| (artist, weight, sessions))
        .collect();
    near.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    near.truncate(NEIGHBOURS);
    let strongest = near.first()?.1;

    let genres: HashSet<u32> = songs_of[centre as usize]
        .iter()
        .flat_map(|song| library.song(*song).genres.iter().copied())
        .collect();
    let plays = taste.artists[centre as usize].plays;
    let candidate = |song: u32, factor: f64, beside: Option<u32>| {
        let own = taste.songs[song as usize];
        let tags = &library.song(song).genres;
        let apart = beside.is_some()
            && !genres.is_empty()
            && !tags.is_empty()
            && !tags.iter().any(|genre| genres.contains(genre));
        let factor = if apart { factor * GENRE_APART } else { factor };
        let neglected = own.plays > 0 && own.weight < taste.loved_from;
        let score = if own.plays == 0 {
            factor
        } else if neglected {
            f64::from(own.plays) * factor
        } else {
            own.weight * factor
        };
        let reason = match beside {
            Some(sessions) => Reason::Beside {
                sessions,
                plays: own.plays,
            },
            None if own.plays > 0 => Reason::PlayedLast {
                plays: own.plays,
                last: own.last,
            },
            None => Reason::ArtistPlayed { plays },
        };
        Candidate {
            song,
            score: score.max(f64::MIN_POSITIVE),
            familiar: own.plays > 0,
            neglected,
            reason,
        }
    };
    let mut candidates: Vec<Candidate> = songs_of[centre as usize]
        .iter()
        .map(|song| candidate(*song, 1.0, None))
        .collect();
    for (artist, weight, sessions) in &near {
        let closeness = (weight / strongest).sqrt();
        candidates.extend(
            songs_of[*artist as usize]
                .iter()
                .map(|song| candidate(*song, closeness, Some(*sessions))),
        );
    }
    Some(Offer {
        about: About::AroundArtist {
            artist: Name(library.artist_name(centre).to_owned()),
            plays,
            beside: u32::try_from(near.len()).unwrap_or(u32::MAX),
        },
        candidates,
        lead: Some(centre),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use starr_core::listening::TimeZone;
    use starr_core::plays::Song;

    use starr_core::language::Language;

    use super::{GENRE_APART, offers};
    use crate::candidates::Offer;
    use crate::history::{History, Play};
    use crate::library::Library;
    use crate::pipeline::Editions;
    use crate::title::Reason;

    const NOW: i64 = 1_800_000_000;

    fn song(artist: &str, track: i64) -> Song {
        Song {
            artist: artist.to_owned(),
            title: format!("Track {track}"),
            album: None,
            track_number: None,
            duration_ms: Some(200_000),
            recording_mbid: None,
            release_mbid: None,
            release_group_mbid: None,
            artist_names: Vec::new(),
            artist_mbids: Vec::new(),
        }
    }

    /// Of an artist played beside the one the mix is around, a song with
    /// none of that one's genres counts for less; one without genres does
    /// not.
    #[test]
    fn genres_only_help() {
        // "Bänd A" has tracks 1 to 10, all rock; "Bänd B" 11 to 20: 11 and 12
        // rock, 13 and 14 jazz, the rest untagged.
        let songs: Vec<(i64, Song)> = (1..=20)
            .map(|track| {
                (
                    track,
                    song(if track <= 10 { "Bänd A" } else { "Bänd B" }, track),
                )
            })
            .collect();
        let rock = vec!["Rock".to_owned()];
        let jazz = vec!["Jazz".to_owned()];
        let tags: Vec<(i64, &[String])> = (1..=12)
            .map(|track| (track, rock.as_slice()))
            .chain((13..=14).map(|track| (track, jazz.as_slice())))
            .collect();
        let library = Library::new(songs.iter().map(|(id, song)| (*id, song))).with_genres(tags);
        // Thirty evenings of A's track 1 and B's track 15 together.
        let plays: Vec<Play> = (0..30)
            .flat_map(|day| {
                let at = NOW - (day + 1) * 86_400;
                [(at, 1), (at + 240, 15)]
            })
            .map(|(at, track)| Play {
                at,
                track,
                streamed_ms: None,
            })
            .collect();
        let zone = TimeZone::parse("UTC").unwrap();
        let history = History::new(&library, &zone, plays);
        let around_a = |offer: &Offer| offer.about.title(Language::English) == "Around Bänd A";
        let offer = offers(&history, Editions::default(), NOW)
            .into_iter()
            .find(around_a)
            .unwrap();
        let score = |track: i64| {
            let song = library.song_of(track).unwrap();
            let candidate = offer.candidates.iter().find(|c| c.song == song).unwrap();
            assert!(matches!(
                candidate.reason,
                Reason::Beside {
                    sessions: 30,
                    plays: 0
                }
            ));
            candidate.score
        };
        assert!((score(13) / score(11) - GENRE_APART).abs() < 1e-9);
        assert!((score(16) - score(11)).abs() < 1e-9);
    }
}
