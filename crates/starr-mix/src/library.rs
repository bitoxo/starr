//! The household's tracks, arranged for mixes.

use std::collections::HashMap;

use starr_core::matching::{SongIdentity, credit_sides};
use starr_core::plays::{MIN_HEARD_MS, Song};

use crate::artists::{Artists, Parts};
use crate::occasions::{Measured, Occasions, TooLittleMeasured};
use crate::statements::{Artist, ArtistKey};

/// Longer tracks are DJ sets, whole concerts and audio books: one of them
/// would be half a mix. Symphonic movements and long album tracks stay.
const MAX_TRACK_MS: u32 = 20 * 60_000;

/// The tracks a mix can be made of. A song the household has twice, on its
/// album and on a sampler, is one here.
pub struct Library {
    songs: Vec<OwnedSong>,
    /// Every track's song, as an index into `songs`.
    by_track: HashMap<i64, u32>,
    /// Each artist's name as written, by number.
    names: Vec<String>,
    /// What each artist is told apart by, by number.
    keys: Vec<Parts>,
    /// Those the member wants in no mix.
    unwanted: Vec<ArtistKey>,
    /// How many genres the songs have between them.
    genres: usize,
    /// How many albums.
    albums: usize,
    /// Which songs go with an occasion, if enough of them are measured.
    pub(crate) occasions: Result<Occasions, TooLittleMeasured>,
}

pub(crate) struct OwnedSong {
    /// The copy that goes into a mix.
    pub(crate) track: i64,
    /// How long that copy is, or another one if the server does not say.
    pub(crate) duration_ms: Option<u32>,
    /// Every credited artist by number, the leading one first.
    pub(crate) artists: Vec<u32>,
    /// It can be in a mix: neither a jingle nor a DJ set (an unknown length
    /// is fine), nor by an artist the member wants in none.
    pub(crate) fits: bool,
    /// By an artist the member wants in no mix.
    pub(crate) unwanted: bool,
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
        let mut artists = Artists::of(tracks.iter().map(|(_, song)| *song));
        let mut albums: HashMap<(u32, String), u32> = HashMap::new();
        for (track, song) in tracks {
            let identity = SongIdentity::of(song);
            let credited = artists.credited(song, &identity);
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
                let album = album.zip(credited.first()).map(|(album, leading)| {
                    let next = number(albums.len());
                    let key = (*leading, album.to_lowercase());
                    *albums.entry(key).or_insert(next)
                });
                songs.push(OwnedSong {
                    track,
                    duration_ms: song.duration_ms,
                    artists: Vec::new(),
                    fits,
                    unwanted: false,
                    genres: Vec::new(),
                    album,
                });
            }
            let owned = &mut songs[index as usize];
            // The first copy of a usable length stands for the song.
            if fits && !owned.fits {
                (owned.track, owned.fits) = (track, true);
                owned.duration_ms = song.duration_ms;
            }
            owned.duration_ms = owned.duration_ms.or(song.duration_ms);
            // Whoever is credited on any copy counts.
            for artist in credited {
                if !owned.artists.contains(&artist) {
                    owned.artists.push(artist);
                }
            }
        }
        let (names, keys) = artists.into_names();
        Self {
            occasions: Err(TooLittleMeasured {
                measured: 0,
                songs: songs.len(),
            }),
            songs,
            by_track,
            unwanted: Vec::new(),
            names,
            keys,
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

    /// Without the songs of these artists, whoever else is credited on them:
    /// none is in a mix, and their plays say nothing about the member's
    /// taste.
    #[must_use]
    pub fn without<'a>(mut self, artists: impl IntoIterator<Item = &'a ArtistKey>) -> Self {
        for artist in artists {
            for (song, is_theirs) in self.by(artist).into_iter().enumerate() {
                let song = &mut self.songs[song];
                song.unwanted |= is_theirs;
                song.fits &= !is_theirs;
            }
            self.unwanted.push(artist.clone());
        }
        self
    }

    /// How its tracks sound, in any order: what the mixes for an occasion are
    /// made by. The others do without.
    #[must_use]
    pub fn with_sounds(mut self, measured: impl IntoIterator<Item = Measured>) -> Self {
        self.occasions = Occasions::of(&self, measured);
        self
    }

    /// Of each artist by number, whether they are this one, or an act with
    /// this one's name in its own.
    fn known_as(&self, artist: &ArtistKey) -> Vec<bool> {
        self.keys.iter().map(|key| is_within(artist, key)).collect()
    }

    /// Of each song by index, whether this artist is credited on it. An act
    /// of several that no track lists as one any more is on the songs that
    /// credit all of them.
    pub(crate) fn by(&self, artist: &ArtistKey) -> Vec<bool> {
        let known = self.known_as(artist);
        if known.contains(&true) || artist.0.len() < 2 {
            let is_theirs =
                |song: &OwnedSong| song.artists.iter().any(|artist| known[*artist as usize]);
            return self.songs.iter().map(is_theirs).collect();
        }
        let is_on = |song: &OwnedSong, name: &String| {
            let mut artists = song.artists.iter();
            artists.any(|artist| self.keys[*artist as usize].contains(name))
        };
        let by_all = |song| artist.0.iter().all(|name| is_on(song, name));
        self.songs.iter().map(by_all).collect()
    }

    /// Whether the member wants an artist of this name in no mix. The name
    /// can be from an earlier library that wrote it in another way.
    pub(crate) fn is_unwanted(&self, name: &str) -> bool {
        let key = credit_sides(name).concat();
        self.unwanted.iter().any(|artist| is_within(artist, &key))
    }

    /// Everyone credited on a track, the leading one first; none if the
    /// library does not have it, or its credit names nobody.
    #[must_use]
    pub fn credited(&self, track: i64) -> Vec<Artist> {
        let song = self.song_of(track).map(|song| self.song(song));
        let artists = song.into_iter().flat_map(|song| &song.artists);
        artists
            .map(|artist| Artist {
                key: ArtistKey(self.keys[*artist as usize].clone()),
                name: self.artist_name(*artist).to_owned(),
            })
            .collect()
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
        self.names.get(artist as usize).map_or("", String::as_str)
    }
}

/// Numbers are 32 bit wide to keep plays small; no household has more tracks.
/// Whether the artist told apart by `key` is this one, or an act with this
/// one's name in its own.
fn is_within(artist: &ArtistKey, key: &[String]) -> bool {
    let wanted = artist.0.as_slice();
    !wanted.is_empty() && key.windows(wanted.len()).any(|part| part == wanted)
}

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

    /// "Lorem & Ipsum" is one artist, also on the tracks that do not list
    /// them, or list them in one string with a guest.
    #[test]
    fn a_duo_the_server_lists_as_one_artist_is_one() {
        let tracks = [
            song("Lorem & Ipsum feat. Dolor", "One", &[]),
            song(
                "Lorem & Ipsum featuring Dolor",
                "Two",
                &["Lorem & Ipsum featuring Dolor"],
            ),
            song("Dolor, Lorem & Ipsum", "Three", &["Dolor", "Lorem & Ipsum"]),
            song("Sit", "Four (feat. Lorem & Ipsum)", &["Sit"]),
            song("lorem and ipsum", "Five", &[]),
            // Two on this track, says the server.
            song("Lorem & Ipsum", "Six", &["Lorem", "Ipsum"]),
        ];
        let library = Library::new((1..).zip(&tracks[..5]));
        assert_eq!(named(&library, 1), ["Lorem & Ipsum", "Dolor"]);
        assert_eq!(named(&library, 2), ["Lorem & Ipsum", "Dolor"]);
        assert_eq!(named(&library, 3), ["Dolor", "Lorem & Ipsum"]);
        assert_eq!(named(&library, 4), ["Sit", "Lorem & Ipsum"]);
        assert_eq!(named(&library, 5), ["Lorem & Ipsum"]);
        assert_eq!(library.artist_count(), 3);

        // And with so few tracks as one, on the others too.
        let library = Library::new((1..).zip(&tracks));
        assert_eq!(named(&library, 5), ["Lorem", "Ipsum"]);
    }

    /// Any joiner can be part of a name, and several.
    #[test]
    fn a_band_with_joiners_in_its_name_is_one() {
        for name in [
            "Lorem and the Ipsums",
            "Lorem / Ipsum",
            "Lorem, Ipsum & Dolor",
            "Lorem, the Ipsum",
        ] {
            let tracks = [song(name, "One", &[name]), song(name, "Two", &[])];
            let library = Library::new((1..).zip(&tracks));
            assert_eq!(named(&library, 1), [name]);
            assert_eq!(named(&library, 2), [name]);
        }
    }

    /// Not every server tells single artists apart: a song or two in one
    /// string with a guest are by the artist known on their own, or the duo.
    #[test]
    fn a_known_artist_with_a_guest_in_one_string_leads() {
        let tracks = [
            song("Lorem & Ipsum", "One", &["Lorem & Ipsum"]),
            song("Lorem", "Two", &["Lorem"]),
            song("Ipsum", "Three", &[]),
            song("Dolor & Sit", "Four", &["Dolor & Sit"]),
            song("Dolor & Sit & Lorem", "Five", &["Dolor & Sit & Lorem"]),
        ];
        let library = Library::new((1..).zip(&tracks));
        assert_eq!(named(&library, 1), ["Lorem", "Ipsum"]);
        assert_eq!(named(&library, 5), ["Dolor & Sit", "Lorem"]);
    }

    /// With tracks enough it is an act of its own, whoever of it also plays
    /// alone. They are credited too, for the limit per artist.
    #[test]
    fn a_duo_with_many_tracks_is_one_beside_its_members() {
        let title = |n: i64| format!("Song {n}");
        let duo = "Lorem & The Ipsums";
        let trio = "Lorem & The Ipsums & Dolor";
        let mut tracks: Vec<Song> = (0..5).map(|n| song(duo, &title(n), &[duo])).collect();
        tracks.extend((5..10).map(|n| song(trio, &title(n), &[trio])));
        tracks.push(song("Lorem", "Alone", &["Lorem"]));
        tracks.push(song(duo, "One by one", &["Lorem", "The Ipsums"]));
        let library = Library::new((1..).zip(&tracks));
        assert_eq!(named(&library, 1), [duo, "Lorem", "The Ipsums"]);
        assert_eq!(named(&library, 6), [trio, duo, "Lorem", "The Ipsums"]);
        assert_eq!(named(&library, 12), ["Lorem", "The Ipsums"]);
        // One track fewer is not enough.
        let library = Library::new((1..).zip(tracks[1..5].iter().chain(&tracks[10..])));
        assert_eq!(named(&library, 1), ["Lorem", "The Ipsums"]);
    }

    /// Who comes second leads nothing, so one track is enough.
    #[test]
    fn a_duo_whose_second_is_known_alone_is_one() {
        let tracks = [
            song("Lorem & Ipsum", "One", &["Lorem & Ipsum"]),
            song("Ipsum", "Two", &["Ipsum"]),
            // Nobody, whatever is listed.
            song("Various Artists", "Three", &["Lorem & Ipsum"]),
        ];
        let library = Library::new((1..).zip(&tracks));
        assert_eq!(named(&library, 1), ["Lorem & Ipsum", "Ipsum"]);
        assert_eq!(named(&library, 3), [] as [&str; 0]);
    }

    /// An album belongs to the whole duo, not to its first half.
    #[test]
    fn albums_of_the_same_name_stay_apart() {
        let on = |artist: &str, title: &str| Song {
            album: Some("Best".into()),
            ..song(artist, title, &[artist])
        };
        let duo = ["One", "Two", "Three", "Four", "Five"].map(|title| on("Lorem & Ipsum", title));
        let solo = [on("Lorem", "Six")];
        let tracks = duo.iter().chain(&solo);
        let library = Library::new((1..).zip(tracks));
        let album = |track| library.song(library.song_of(track).unwrap()).album;
        assert_eq!(library.album_count(), 2);
        assert_eq!(album(1), album(5));
        assert_ne!(album(1), album(6));
    }
}
