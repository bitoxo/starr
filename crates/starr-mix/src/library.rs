//! The household's tracks, arranged for mixes.

use std::collections::HashMap;

use starr_core::matching::{SongIdentity, names_only};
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
    /// Each artist's name as written, by number, and how sure it is.
    names: Vec<(Written, String)>,
    /// How many genres the songs have between them.
    genres: usize,
    /// How many albums.
    albums: usize,
}

/// Where an artist's written name comes from, the best last.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Written {
    /// As names are compared, not as they are written.
    Compared,
    /// One of several the server listed.
    Listed,
    /// A track credited to them alone.
    Alone,
}

pub(crate) struct OwnedSong {
    /// The copy that goes into a mix.
    pub(crate) track: i64,
    /// Every credited artist by number, the leading one first.
    pub(crate) artists: Vec<u32>,
    /// Neither a jingle nor a DJ set. An unknown length is fine.
    pub(crate) fits: bool,
    /// Its genres by number, as any copy is tagged; often none.
    pub(crate) genres: Vec<u32>,
    /// The album of its first copy by number, with its leading artist: a
    /// sampler of many artists is one album for each. `None` without one.
    pub(crate) album: Option<u32>,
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
        let mut names: Vec<(Written, String)> = Vec::new();
        let mut albums: HashMap<String, u32> = HashMap::new();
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
                let album = song
                    .album
                    .as_deref()
                    .map(str::trim)
                    .filter(|a| !a.is_empty());
                let album = album.zip(identity.artists.first()).map(|(album, leading)| {
                    let next = number(albums.len());
                    let key = format!("{leading}\n{}", album.to_lowercase());
                    *albums.entry(key).or_insert(next)
                });
                songs.push(OwnedSong {
                    track,
                    artists: Vec::new(),
                    fits,
                    genres: Vec::new(),
                    album,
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
                // As written where the track names this artist and no other.
                let written = if names_only(&song.artist, &artist) {
                    Some((Written::Alone, song.artist.trim()))
                } else {
                    let listed = song.artist_names.iter().flatten();
                    let mut listed = listed.filter(|name| names_only(name, &artist));
                    listed.next().map(|name| (Written::Listed, name.trim()))
                };
                let number = *numbers.entry(artist.clone()).or_insert_with(|| {
                    names.push((Written::Compared, artist));
                    next
                });
                let known = &mut names[number as usize];
                if let Some((how, name)) =
                    written.filter(|(how, name)| *how > known.0 && !name.is_empty())
                {
                    *known = (how, name.to_owned());
                }
                if !owned.artists.contains(&number) {
                    owned.artists.push(number);
                }
            }
        }
        Self {
            songs,
            by_track,
            names,
            genres: 0,
            albums: albums.len(),
        }
    }

    /// The genres the tracks are tagged with, where any are: as `(track,
    /// genres)`, in any order. Those of tracks it does not have are left out.
    #[must_use]
    pub fn with_genres<'a>(
        mut self,
        tagged: impl IntoIterator<Item = (i64, &'a [String])>,
    ) -> Self {
        let mut numbers: HashMap<String, u32> = HashMap::new();
        for (track, genres) in tagged {
            let Some(song) = self.song_of(track) else {
                continue;
            };
            for genre in genres {
                let genre = genre.trim().to_lowercase();
                if genre.is_empty() {
                    continue;
                }
                let next = number(numbers.len());
                let genre = *numbers.entry(genre).or_insert(next);
                let owned = &mut self.songs[song as usize];
                if !owned.genres.contains(&genre) {
                    owned.genres.push(genre);
                }
            }
        }
        self.genres = numbers.len();
        self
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
        self.names.len()
    }

    pub(crate) fn genre_count(&self) -> usize {
        self.genres
    }

    pub(crate) fn album_count(&self) -> usize {
        self.albums
    }

    /// An artist's name as the household's tracks write it.
    pub(crate) fn artist_name(&self, artist: u32) -> &str {
        self.names
            .get(artist as usize)
            .map_or("", |(_, name)| name.as_str())
    }
}

/// Numbers are 32 bit wide to keep plays small; no household has more tracks.
fn number(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use starr_core::plays::Song;

    use super::Library;

    fn song(artist: &str, title: &str, names: &[&str]) -> Song {
        Song {
            artist: artist.into(),
            title: title.into(),
            album: None,
            track_number: None,
            duration_ms: Some(200_000),
            recording_mbid: None,
            release_mbid: None,
            release_group_mbid: None,
            artist_names: names.iter().map(|name| Some((*name).to_owned())).collect(),
            artist_mbids: Vec::new(),
        }
    }

    fn named(library: &Library, track: i64) -> Vec<&str> {
        let song = library.song_of(track).unwrap();
        let artists = &library.song(song).artists;
        artists.iter().map(|a| library.artist_name(*a)).collect()
    }

    /// A name comes from where the track writes that artist, never from the
    /// place of another one or from a whole credit.
    #[test]
    fn an_artist_is_named_as_written_for_them_alone() {
        let tracks = [
            // Seen first: a sampler with a guest in the title.
            song("Various Artists", "Song (feat. Bänd B)", &[]),
            // Two artists in the first of the names listed.
            song("Bänd A & Bänd B", "Other", &["Bänd A & Bänd B", "Bänd C"]),
            song("Bänd A feat. Bänd C", "Third", &[]),
            song("Bänd B", "Fourth", &[]),
            song("Bänd C", "Fifth", &[]),
            song("Bänd A", "Sixth", &[]),
        ];
        let library = Library::new((1..).zip(&tracks));
        assert_eq!(named(&library, 2), ["Bänd A", "Bänd B", "Bänd C"]);
        assert_eq!(named(&library, 1), ["Bänd B"]);
    }
}
