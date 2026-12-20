//! The household's tracks, arranged for mixes.

use std::collections::HashMap;

use starr_core::matching::SongIdentity;
use starr_core::plays::{MIN_HEARD_MS, Song};

/// Longer tracks are DJ sets, whole concerts and audio books: one of them
/// would be half a mix. Symphonic movements and long album tracks stay.
const MAX_TRACK_MS: u32 = 20 * 60_000;

/// The tracks a mix can be made of. A song the household has twice, on its
/// album and on a sampler, is one here.
pub struct Library {
    songs: Vec<OwnedSong>,
    /// Every track's song, as an index into `songs`.
    by_track: HashMap<i64, u32>,
    artists: usize,
}

pub(crate) struct OwnedSong {
    /// The copy that goes into a mix.
    pub(crate) track: i64,
    /// Every credited artist by number, the leading one first.
    pub(crate) artists: Vec<u32>,
    /// Neither a jingle nor a DJ set. An unknown length is fine.
    pub(crate) fits: bool,
}

/// Names no track: what a household owns stays out of logs.
impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Library({} tracks)", self.by_track.len())
    }
}

impl Library {
    /// `tracks` are those present on the server the mix is for, each with its
    /// row, in any order.
    pub fn new<'a>(tracks: impl IntoIterator<Item = (i64, &'a Song)>) -> Self {
        let mut tracks: Vec<(i64, &Song)> = tracks.into_iter().collect();
        tracks.sort_by_key(|(id, _)| *id);
        tracks.dedup_by_key(|(id, _)| *id);

        let mut songs: Vec<OwnedSong> = Vec::with_capacity(tracks.len());
        let mut by_track = HashMap::with_capacity(tracks.len());
        // Each song's first copy.
        let mut by_key: HashMap<String, Vec<(u32, SongIdentity)>> =
            HashMap::with_capacity(tracks.len());
        let mut numbers: HashMap<String, u32> = HashMap::new();
        for (track, song) in tracks {
            let identity = SongIdentity::of(song);
            let fits = song
                .duration_ms
                .is_none_or(|ms| (MIN_HEARD_MS..=MAX_TRACK_MS).contains(&ms));
            let next = number(songs.len());
            let same_name = by_key.entry(identity.key.clone()).or_default();
            let copy = same_name
                .iter_mut()
                .find(|(_, first)| first.similar_length(&identity));
            let index = copy.map_or(next, |(index, first)| {
                // The first known length counts from then on.
                first.duration_ms = first.duration_ms.or(identity.duration_ms);
                *index
            });
            by_track.insert(track, index);
            if index == next {
                same_name.push((index, identity.clone()));
                songs.push(OwnedSong {
                    track,
                    artists: Vec::new(),
                    fits,
                });
            }
            let owned = &mut songs[index as usize];
            // The first copy of a usable length stands for the song.
            if fits && !owned.fits {
                (owned.track, owned.fits) = (track, true);
            }
            // Whoever is credited on any copy counts.
            for artist in identity.artists {
                let next = number(numbers.len());
                let artist = *numbers.entry(artist).or_insert(next);
                if !owned.artists.contains(&artist) {
                    owned.artists.push(artist);
                }
            }
        }
        Self {
            songs,
            by_track,
            artists: numbers.len(),
        }
    }

    pub(crate) fn song_of(&self, track: i64) -> Option<u32> {
        self.by_track.get(&track).copied()
    }

    pub(crate) fn song(&self, song: u32) -> &OwnedSong {
        &self.songs[song as usize]
    }

    /// All songs with their index.
    pub(crate) fn songs(&self) -> impl Iterator<Item = (u32, &OwnedSong)> {
        (0..).zip(&self.songs)
    }

    pub(crate) fn song_count(&self) -> usize {
        self.songs.len()
    }

    pub(crate) fn artist_count(&self) -> usize {
        self.artists
    }
}

/// Numbers are 32 bit wide to keep plays small; no household has more tracks.
fn number(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}
