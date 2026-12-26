//! "Already here, never heard": songs the household owns that the member has
//! never played, by those likely to please them.
//!
//! A song counts as heard when any copy of it was played, imported plays
//! included, and even if it was skipped at once. Of the others, a song is a
//! candidate when the member knows someone on it or plays its kind of music.
//! The member knows an artist once they played them twice:
//!
//! - by an artist the member plays: the more they play the artist, the
//!   better, but on a root so that the most played does not take over. The
//!   loved share of the mix is by the artists they play most, the neglected
//!   one by the others they play;
//! - by an artist they do not know yet, with a guest they do, or tagged
//!   with a genre they play much: the new share.
//!
//! The songs a member never played on an album they play are its fillers
//! for them, so these count for half: songs on albums they never played come
//! first. The limit per artist keeps any one artist to three songs, and
//! the first and the last track are by artists the member plays.

use crate::candidates::{Candidate, Offer};
use crate::corners;
use crate::history::History;
use crate::title::{About, Reason};

/// A song on an album the member plays, which they never played, counts for
/// so much of one on an album they did not play yet.
const FILLER: f64 = 0.5;

/// A genre counts once the member plays it at least so much as the one they
/// play most; below that, it is no taste yet.
const GENRE_FROM: f64 = 0.2;

/// What a genre alone says counts for so much of what an artist the member
/// plays says.
const GENRE_WEIGHT: f64 = 0.5;

/// An artist played less often is not known to the member yet.
const MIN_ARTIST_PLAYS: u32 = 2;

pub(crate) fn offer(history: &History<'_>, now: i64) -> Vec<Offer> {
    let (songs, candidates) = unheard(history, now);
    let plays = u32::try_from(history.until(now).len()).unwrap_or(u32::MAX);
    vec![Offer {
        about: About::NeverHeard { songs, plays },
        candidates,
        lead: None,
    }]
}

/// How many songs the member never played, and those among them that are
/// likely to please them. `familiar` are those by an artist they play.
pub(crate) fn unheard(history: &History<'_>, now: i64) -> (u32, Vec<Candidate>) {
    let library = history.library;
    let taste = history.taste(now);
    let played = |artist: u32| {
        let tally = taste.artists[artist as usize];
        (tally.plays >= MIN_ARTIST_PLAYS).then_some(tally)
    };

    let weights: Vec<f64> = (0..)
        .zip(&taste.artists)
        .filter_map(|(artist, _)| played(artist).map(|tally| tally.weight))
        .collect();
    // The most played artist's closeness is 1.
    let most = weights.iter().copied().fold(0.0, f64::max);
    let loved_from = corners::loved_from(weights);
    let closeness = |weight: f64| {
        if most > 0.0 {
            (weight / most).sqrt()
        } else {
            0.0
        }
    };

    // Albums the member played a song of, and the plays of each genre.
    let mut heard_albums = vec![false; library.album_count()];
    let mut genre_plays = vec![0_u32; library.genre_count()];
    let mut genre_weight = vec![0.0_f64; library.genre_count()];
    for (index, song) in library.songs() {
        let own = taste.songs[index as usize];
        // An album from a phase is not new either.
        if let Some(album) = song.album
            && (own.plays > 0 || history.has_set_aside(index))
        {
            heard_albums[album as usize] = true;
        }
        for genre in &song.genres {
            genre_plays[*genre as usize] += own.plays;
            genre_weight[*genre as usize] += own.weight;
        }
    }
    let top_genre = genre_weight.iter().copied().fold(0.0, f64::max);
    // Not even skipped: a song the member skipped is no news to them.
    let unheard = library
        .songs()
        .filter(|(index, song)| song.fits && !history.touched(*index, now));
    let mut songs = 0_u32;
    let candidates: Vec<Candidate> = unheard
        .filter_map(|(index, song)| {
            songs += 1;
            let filler = song.album.is_some_and(|album| heard_albums[album as usize]);
            let factor = if filler { FILLER } else { 1.0 };
            let leading = *song.artists.first()?;
            if let Some(tally) = played(leading) {
                return Some(Candidate {
                    song: index,
                    score: (closeness(tally.weight) * factor).max(f64::MIN_POSITIVE),
                    familiar: true,
                    neglected: tally.weight < loved_from,
                    reason: Reason::ArtistPlayed { plays: tally.plays },
                });
            }
            // Someone they play is a guest on it ...
            let guest = song.artists[1..]
                .iter()
                .filter_map(|artist| played(*artist))
                .max_by(|a, b| a.weight.total_cmp(&b.weight));
            let by_guest = guest.map(|tally| (closeness(tally.weight), tally.plays));
            // ... or it is of a kind they play.
            let genre = song
                .genres
                .iter()
                .map(|genre| (genre_weight[*genre as usize], genre_plays[*genre as usize]))
                .filter(|(weight, _)| top_genre > 0.0 && *weight >= GENRE_FROM * top_genre)
                .max_by(|a, b| a.0.total_cmp(&b.0));
            let by_genre = genre.map(|(weight, plays)| (GENRE_WEIGHT * weight / top_genre, plays));
            let (score, reason) = match (by_guest, by_genre) {
                (Some((guest, plays)), genre) if genre.is_none_or(|(g, _)| guest >= g) => {
                    (guest, Reason::GuestPlayed { plays })
                }
                (_, Some((genre, plays))) => (genre, Reason::GenrePlayed { plays }),
                _ => return None,
            };
            Some(Candidate {
                song: index,
                score: (score * factor).max(f64::MIN_POSITIVE),
                familiar: false,
                neglected: false,
                reason,
            })
        })
        .collect();
    (songs, candidates)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use starr_core::listening::TimeZone;
    use starr_core::plays::Song;

    use super::offer;
    use crate::candidates::Candidate;
    use crate::history::{History, Play};
    use crate::library::Library;

    const NOW: i64 = 1_800_000_000;
    const ARTISTS: i64 = 10;

    fn song(artist: i64, track: i64) -> Song {
        Song {
            artist: format!("Artist {artist}"),
            title: format!("Track {track}"),
            album: Some(if track % 10 <= 3 { "A" } else { "B" }.to_owned()),
            track_number: None,
            duration_ms: Some(200_000),
            recording_mbid: None,
            release_mbid: None,
            release_group_mbid: None,
            artist_names: Vec::new(),
            artist_mbids: Vec::new(),
        }
    }

    /// Each artist has the tracks `artist * 10 + 1..=6`, the first three on
    /// album A, the others on B. The member played the first of each, artist
    /// `n` `4 * (n + 1)` times, all about a day ago.
    fn candidates() -> (Library, Vec<Candidate>) {
        let songs: Vec<(i64, Song)> = (0..ARTISTS)
            .flat_map(|artist| (1..=6).map(move |n| artist * 10 + n))
            .map(|track| (track, song(track / 10, track)))
            .collect();
        let library = Library::new(songs.iter().map(|(id, song)| (*id, song)));
        let plays: Vec<Play> = (0..ARTISTS)
            .flat_map(|artist| {
                (0..4 * (artist + 1)).map(move |n| Play {
                    at: NOW - 86_400 - artist * 1_000 - n * 10,
                    track: artist * 10 + 1,
                    streamed_ms: None,
                })
            })
            .collect();
        let zone = TimeZone::parse("UTC").unwrap();
        let history = History::new(&library, &zone, plays);
        let mut offers = offer(&history, NOW);
        let candidates = offers.pop().unwrap().candidates;
        (library, candidates)
    }

    fn of<'a>(library: &Library, candidates: &'a [Candidate], track: i64) -> &'a Candidate {
        let song = library.song_of(track).unwrap();
        candidates.iter().find(|c| c.song == song).unwrap()
    }

    /// A song the member skipped on an album they play counts for half of
    /// one by the same artist on an album they never played.
    #[test]
    fn an_albums_filler_counts_for_half() {
        let (library, candidates) = candidates();
        for artist in 0..ARTISTS {
            let filler = of(&library, &candidates, artist * 10 + 2).score;
            let other = of(&library, &candidates, artist * 10 + 4).score;
            assert!((filler / other - 0.5).abs() < 1e-9, "{filler} {other}");
        }
    }

    /// An artist played a quarter as much scores half, not a quarter: the
    /// most played does not take over the mix.
    #[test]
    fn artists_count_on_a_root_of_their_plays() {
        let (library, candidates) = candidates();
        let most = of(&library, &candidates, (ARTISTS - 1) * 10 + 4).score;
        // Artist 9 has 40 plays, artist 1 has 8 and artist 3 has 16.
        for (artist, share) in [(1, 0.2_f64), (3, 0.4)] {
            let score = of(&library, &candidates, artist * 10 + 4).score;
            assert!((score / most - share.sqrt()).abs() < 1e-3, "{artist}");
        }
    }

    /// The artists played most give the loved share, the other seven
    /// tenths the neglected one.
    #[test]
    fn the_artists_played_most_are_the_loved_ones() {
        let (library, candidates) = candidates();
        let neglected: Vec<bool> = (0..ARTISTS)
            .map(|artist| of(&library, &candidates, artist * 10 + 4).neglected)
            .collect();
        let mut expected = vec![true; 7];
        expected.extend([false; 3]);
        assert_eq!(neglected, expected);
        assert!(candidates.iter().all(|c| c.familiar));
    }
}
