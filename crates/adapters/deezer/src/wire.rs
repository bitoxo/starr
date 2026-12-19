//! The Deezer API shapes Starr reads, and their mapping to catalog
//! entries. Fields Starr does not use are not read; the `upc` and the
//! contributors are read only to map an album to `MusicBrainz`. Missing
//! optional fields are `None`. Nothing read here is stored.

use chrono::NaiveDate;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use starr_core::catalog::{
    AlbumFacts, CatalogEntry, CatalogRef, MediaKind, ReleaseType, SecondaryType, Track,
};

use crate::images::{self, ImageKind};

/// A list whose entries are read one by one: an entry Starr cannot read is
/// left out instead of failing the whole answer.
fn lenient<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let raw = Vec::<serde_json::Value>::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .filter_map(|entry| serde_json::from_value(entry).ok())
        .collect())
}

/// The error object Deezer answers with HTTP 200 (`{"error": {...}}`).
#[derive(Debug, Deserialize)]
pub(crate) struct ErrorWire {
    #[serde(default)]
    pub(crate) code: Option<i64>,
    #[serde(default, rename = "type")]
    pub(crate) kind: Option<String>,
}

/// `GET /search/{artist|album}`, `GET /artist/{id}/albums` and
/// `GET /chart/0/albums`.
#[derive(Debug, Deserialize)]
pub(crate) struct ListWire<T: DeserializeOwned> {
    #[serde(default = "Vec::new", deserialize_with = "lenient")]
    pub(crate) data: Vec<T>,
    #[serde(default)]
    pub(crate) total: Option<u64>,
    /// Set when there is a next page.
    #[serde(default)]
    pub(crate) next: Option<String>,
}

/// An artist (search result, `GET /artist/{id}`, an album's artist).
#[derive(Debug, Deserialize)]
pub(crate) struct ArtistWire {
    /// 0 when missing: such an artist is no entry and no album's artist.
    #[serde(default)]
    pub(crate) id: u64,
    #[serde(default)]
    pub(crate) name: Option<String>,
    #[serde(default)]
    picture_xl: Option<String>,
    #[serde(default)]
    picture_big: Option<String>,
}

impl ArtistWire {
    /// The artist's name, trimmed; `None` when blank.
    pub(crate) fn name(&self) -> Option<String> {
        self.name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
    }

    /// The image reference of the artist's picture (`artist:<md5>`);
    /// `None` for an artist without one.
    pub(crate) fn picture_ref(&self) -> Option<String> {
        self.picture_xl
            .as_deref()
            .or(self.picture_big.as_deref())
            .and_then(images::url_ref)
    }

    /// The entry of an artist; `None` without an id or a name.
    pub(crate) fn into_entry(self) -> Option<CatalogEntry> {
        if self.id == 0 {
            return None;
        }
        let name = self.name()?;
        let poster = self.picture_ref().map(|r| images::poster(&r));
        Some(entry(
            CatalogRef {
                kind: MediaKind::Artist,
                id: crate::item_id(self.id),
            },
            name,
            None,
            poster,
            None,
        ))
    }
}

/// An album: a search result, an item of an artist's albums, or
/// `GET /album/{id}` (with tracks, label and genres).
#[derive(Debug, Deserialize)]
pub(crate) struct AlbumWire {
    pub(crate) id: u64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    md5_image: Option<String>,
    #[serde(default)]
    cover_xl: Option<String>,
    #[serde(default)]
    record_type: Option<String>,
    #[serde(default)]
    release_date: Option<String>,
    #[serde(default)]
    nb_tracks: Option<u32>,
    #[serde(default)]
    label: Option<String>,
    /// The main genre (`GET /album/{id}` only); -1 for none.
    #[serde(default)]
    genre_id: Option<i64>,
    #[serde(default)]
    genres: Option<ListWire<GenreWire>>,
    #[serde(default)]
    pub(crate) artist: Option<ArtistWire>,
    #[serde(default)]
    tracks: Option<ListWire<TrackWire>>,
    /// The barcode (`GET /album/{id}` only).
    #[serde(default)]
    pub(crate) upc: Option<String>,
    /// Who is credited, with their role (`GET /album/{id}` only).
    #[serde(default, deserialize_with = "lenient")]
    pub(crate) contributors: Vec<ContributorWire>,
}

/// An album's contributor: `Main` for the credited artists.
#[derive(Debug, Deserialize)]
pub(crate) struct ContributorWire {
    #[serde(default)]
    pub(crate) id: u64,
    #[serde(default)]
    pub(crate) role: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct GenreWire {
    #[serde(default)]
    id: Option<i64>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct TrackWire {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    duration: Option<u32>,
    #[serde(default)]
    track_position: Option<u32>,
    #[serde(default)]
    disk_number: Option<u32>,
    #[serde(default)]
    artist: Option<ArtistWire>,
}

/// `GET /search/track`: a song with the album it is on. The album carries
/// neither its artist nor its record type.
#[derive(Debug, Deserialize)]
pub(crate) struct SongWire {
    #[serde(default)]
    title: Option<String>,
    artist: ArtistWire,
    album: AlbumWire,
}

/// One search hit: the song as it is called on `album`.
#[derive(Debug)]
pub(crate) struct Song {
    pub(crate) title: String,
    pub(crate) artist: String,
    pub(crate) album: CatalogEntry,
}

impl SongWire {
    /// The hit; `None` without a title, an artist's name or an album.
    pub(crate) fn into_song(self) -> Option<Song> {
        let title = self.title.as_deref().map(str::trim)?;
        if title.is_empty() {
            return None;
        }
        Some(Song {
            title: title.to_owned(),
            artist: self.artist.name()?,
            album: self.album.into_entry()?,
        })
    }
}

impl AlbumWire {
    /// The album's genres (its main genre and its list, `GET /album/{id}`
    /// only): whether Deezer files it under any genre, and what they make
    /// it ([`genre_types`]).
    pub(crate) fn genres_of(&self) -> AlbumGenres {
        let listed = self
            .genres
            .iter()
            .flat_map(|g| g.data.iter().filter_map(|genre| genre.id));
        let ids: Vec<i64> = self.genre_id.into_iter().chain(listed).collect();
        AlbumGenres {
            // -1 is Deezer's "no genre", 0 its "All".
            has_genre: ids.iter().any(|id| *id > 0),
            kinds: genre_types(ids),
        }
    }

    /// The entry of an album; `None` without an id or a title. Its
    /// tracklist, label and genres are filled only where Deezer sent them
    /// (`GET /album/{id}`).
    pub(crate) fn into_entry(self) -> Option<CatalogEntry> {
        if self.id == 0 {
            return None;
        }
        let title = self
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())?
            .to_owned();
        let poster = self
            .md5_image
            .as_deref()
            .and_then(|md5| images::image_ref(ImageKind::Cover, md5))
            .or_else(|| self.cover_xl.as_deref().and_then(images::url_ref))
            .map(|r| images::poster(&r));
        let (primary_type, secondary_types) = record_type(self.record_type.as_deref());
        let credit = self.artist.as_ref().and_then(ArtistWire::name);
        let tracks: Vec<Track> = self
            .tracks
            .map_or_default(|t| t.data)
            .into_iter()
            .enumerate()
            .filter_map(|(index, track)| track.into_track(index, credit.as_deref()))
            .collect();
        let genres = self
            .genres
            .map_or_default(|g| g.data)
            .into_iter()
            .filter_map(|g| g.name.map(|n| n.trim().to_owned()))
            .filter(|n| !n.is_empty())
            .collect();
        let album = AlbumFacts {
            artist_credit: credit.unwrap_or_default(),
            artist: None,
            primary_type,
            secondary_types,
            track_count: self
                .nb_tracks
                .or_else(|| u32::try_from(tracks.len()).ok().filter(|n| *n > 0)),
            tracks,
            tracklist_release: None,
            label: self
                .label
                .map(|l| l.trim().to_owned())
                .filter(|l| !l.is_empty()),
            label_id: None,
            genres,
            listens: None,
            ..AlbumFacts::default()
        };
        Some(entry(
            CatalogRef {
                kind: MediaKind::Album,
                id: crate::item_id(self.id),
            },
            title,
            self.release_date.as_deref().and_then(date),
            poster,
            Some(album),
        ))
    }
}

impl TrackWire {
    /// Track `index` (0-based) of the list; the artist only where it
    /// differs from the album's.
    fn into_track(self, index: usize, album_artist: Option<&str>) -> Option<Track> {
        let title = self
            .title
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())?;
        let artist = self.artist.as_ref().and_then(ArtistWire::name);
        Some(Track {
            disc: self.disk_number.filter(|d| *d > 0).unwrap_or(1),
            disc_title: String::new(),
            position: self
                .track_position
                .filter(|p| *p > 0)
                .or_else(|| u32::try_from(index + 1).ok())?,
            title,
            length_seconds: self.duration.filter(|d| *d > 0),
            artist_credit: artist.filter(|a| Some(a.as_str()) != album_artist),
        })
    }
}

fn entry(
    item: CatalogRef,
    title: String,
    release_date: Option<NaiveDate>,
    poster: Option<String>,
    album: Option<AlbumFacts>,
) -> CatalogEntry {
    CatalogEntry {
        item,
        original_title: title.clone(),
        title,
        original_language: String::new(),
        overview: String::new(),
        release_date,
        poster,
        backdrop: None,
        genre_ids: Vec::new(),
        rating: None,
        vote_count: 0,
        album,
        scene: None,
        podcast: None,
        label: None,
    }
}

/// Deezer's `record_type` as a release type: `album`, `ep`, `single`, and
/// `compile` (a compilation album). Anything else is unknown.
fn record_type(raw: Option<&str>) -> (Option<ReleaseType>, Vec<SecondaryType>) {
    match raw {
        Some("album") => (Some(ReleaseType::Album), Vec::new()),
        Some("ep") => (Some(ReleaseType::Ep), Vec::new()),
        Some("single") => (Some(ReleaseType::Single), Vec::new()),
        Some("compile") => (Some(ReleaseType::Album), vec![SecondaryType::Compilation]),
        _ => (None, Vec::new()),
    }
}

/// Deezer's genres that say what kind of record an album is, as the
/// secondary type `MusicBrainz` would give it: Kids (95) with Nursery
/// Rhymes (96) and Stories (97), where Deezer files children's audio
/// dramas (it has no audio drama genre, so children's song albums count
/// as well); Films/Games (173) and its Film Scores, Musicals, Soundtracks,
/// TV Soundtracks, Bollywood and Game Scores (174-179); Comedy (210,
/// filed under Films/Games, which alone then does not count);
/// Audiobooks (457) and Audiobooks in German (462). Ids from Deezer's
/// public `GET /genre/{id}` (checked 2026-12-14).
const GENRE_TYPES: &[(i64, SecondaryType)] = &[
    (95, SecondaryType::AudioDrama),
    (96, SecondaryType::AudioDrama),
    (97, SecondaryType::AudioDrama),
    (173, SecondaryType::Soundtrack),
    (174, SecondaryType::Soundtrack),
    (175, SecondaryType::Soundtrack),
    (176, SecondaryType::Soundtrack),
    (177, SecondaryType::Soundtrack),
    (178, SecondaryType::Soundtrack),
    (179, SecondaryType::Soundtrack),
    (210, SecondaryType::Spokenword),
    (457, SecondaryType::Audiobook),
    (462, SecondaryType::Audiobook),
];

/// What Deezer's genres say about an album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumGenres {
    /// Deezer files the album under at least one genre (many audio dramas
    /// and audiobooks it files under none).
    pub has_genre: bool,
    /// The secondary types its genres stand for ([`genre_types`]).
    pub kinds: Vec<SecondaryType>,
}

const FILMS_GAMES: i64 = 173;
const COMEDY: i64 = 210;

/// The secondary types Deezer genres `ids` stand for ([`GENRE_TYPES`]),
/// sorted, each once; music genres stand for none.
pub(crate) fn genre_types(ids: impl IntoIterator<Item = i64>) -> Vec<SecondaryType> {
    let ids: Vec<i64> = ids.into_iter().collect();
    // Deezer files Comedy under Films/Games: the parent alone does not
    // make a comedy album a soundtrack.
    let comedy = ids.contains(&COMEDY);
    let mut types: Vec<SecondaryType> = ids
        .into_iter()
        .filter(|id| !(comedy && *id == FILMS_GAMES))
        .filter_map(|id| GENRE_TYPES.iter().find(|(g, _)| *g == id).map(|(_, t)| *t))
        .collect();
    types.sort_unstable();
    types.dedup();
    types
}

/// A Deezer date (`1997-05-21`); Deezer's `0000-00-00` and anything else
/// unreadable is none.
fn date(raw: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d").ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_types_map_to_release_types() {
        assert_eq!(
            record_type(Some("album")),
            (Some(ReleaseType::Album), vec![])
        );
        assert_eq!(record_type(Some("ep")), (Some(ReleaseType::Ep), vec![]));
        assert_eq!(
            record_type(Some("single")),
            (Some(ReleaseType::Single), vec![])
        );
        assert_eq!(
            record_type(Some("compile")),
            (Some(ReleaseType::Album), vec![SecondaryType::Compilation])
        );
        assert_eq!(record_type(Some("audiobook")), (None, vec![]));
        assert_eq!(record_type(None), (None, vec![]));
    }

    #[test]
    fn genres_for_kids_films_and_comedy_map_to_secondary_types() {
        use SecondaryType::{AudioDrama, Soundtrack, Spokenword};
        // Kids, Nursery Rhymes, Stories.
        assert_eq!(genre_types([95]), [AudioDrama]);
        assert_eq!(genre_types([95, 96, 97]), [AudioDrama]);
        // Films/Games and its sub-genres.
        for film in [173, 174, 175, 176, 177, 178, 179] {
            assert_eq!(genre_types([film]), [Soundtrack], "{film}");
        }
        // Comedy, which Deezer files under Films/Games: spoken word alone,
        // unless a soundtrack genre is named as well.
        assert_eq!(genre_types([173, 210]), [Spokenword]);
        assert_eq!(genre_types([173, 174, 210]), [Soundtrack, Spokenword]);
        // Music genres, "All" and Deezer's "no genre" (-1) say nothing.
        assert_eq!(genre_types([132, 152, 116, 85, 0, -1]), []);
        assert_eq!(genre_types([]), []);
    }

    #[test]
    fn an_albums_genres_read_its_main_genre_and_its_genres() {
        let genres = |raw: &str| serde_json::from_str::<AlbumWire>(raw).unwrap().genres_of();
        assert_eq!(
            genres(
                r#"{"id": 5, "title": "X", "genre_id": 95, "genres": {"data": [{"id": 132, "name": "Pop"}]}}"#
            ),
            AlbumGenres {
                has_genre: true,
                kinds: vec![SecondaryType::AudioDrama]
            }
        );
        assert_eq!(
            genres(
                r#"{"id": 5, "title": "X", "genre_id": 132, "genres": {"data": [{"id": 132}, {"id": 174, "name": "Film Scores"}]}}"#
            ),
            AlbumGenres {
                has_genre: true,
                kinds: vec![SecondaryType::Soundtrack]
            }
        );
        assert_eq!(
            genres(r#"{"id": 5, "title": "X", "genre_id": 152}"#),
            AlbumGenres {
                has_genre: true,
                kinds: vec![]
            }
        );
        // Deezer's "no genre": -1 and an empty list, or nothing at all.
        let none = AlbumGenres {
            has_genre: false,
            kinds: vec![],
        };
        assert_eq!(
            genres(r#"{"id": 5, "title": "X", "genre_id": -1, "genres": {"data": []}}"#),
            none
        );
        assert_eq!(genres(r#"{"id": 5, "title": "X"}"#), none);
        assert_eq!(
            genres(r#"{"id": 5, "title": "X", "genre_id": 0, "genres": {"data": [{"id": -1}]}}"#),
            none
        );
    }

    #[test]
    fn dates_without_a_day_are_none() {
        assert_eq!(date("1997-05-21"), NaiveDate::from_ymd_opt(1997, 5, 21));
        assert_eq!(date("0000-00-00"), None);
        assert_eq!(date(""), None);
    }

    #[test]
    fn an_entry_without_id_or_title_is_left_out() {
        let album: AlbumWire = serde_json::from_str(r#"{"id": 0, "title": "X"}"#).unwrap();
        assert!(album.into_entry().is_none());
        let album: AlbumWire = serde_json::from_str(r#"{"id": 5, "title": " "}"#).unwrap();
        assert!(album.into_entry().is_none());
        let artist: ArtistWire = serde_json::from_str(r#"{"id": 5}"#).unwrap();
        assert!(artist.into_entry().is_none());
    }
}
