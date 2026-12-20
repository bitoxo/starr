//! Which albums a member often played that the library does not have
//! ([`missing_albums`]). Pure logic.
//!
//! Names are compared as [`crate::matching`] compares them, so "Lorem
//! (Deluxe Edition)" and "Lorem" are one album, under its leading artist.
//!
//! What counts are the songs, not the albums: a history names singles,
//! compilations and editions, and whether a song is here is known for each.
//! - A song is missing when no server has it, not even in another version by
//!   the same artist: the member would see that one in the library.
//! - A song on several releases counts for one of them, the one with the most
//!   missing songs. So a single goes with its album if both were heard.
//! - An album is not missing if the library has at least as many songs of it
//!   as are missing of those heard. How long it is, nobody knows here.
//! - Nor is it if it was asked for already, or is on another server
//!   ([`Settled`]).
//! - Samplers are left out: those without an artist of their own, and those
//!   that show only by the many artists with one song each.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::matching::{Title, album_key, is_on_many_albums, leading_artist};

/// An album is worth naming from this many plays of its missing songs on ...
pub const MISSING_MIN_PLAYS: u64 = 20;

/// ... on this many different days: a habit, not one evening.
pub const MISSING_MIN_DAYS: u64 = 5;

/// The most albums named of one artist.
const PER_ARTIST: usize = 2;

/// From this many artists on, an album of which each has one song is a
/// sampler.
const SAMPLER_ARTISTS: usize = 3;

/// Whether a song is in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Here,
    Missing,
    /// Nobody looked yet.
    Unknown,
}

/// A song as it was described, with what was heard of it.
#[derive(Clone, Copy)]
pub struct HeardSong<'a> {
    pub id: i64,
    pub artist: &'a str,
    pub title: &'a str,
    pub album: Option<&'a str>,
    pub plays: u64,
    /// Unix seconds.
    pub last_played_at: i64,
    pub presence: Presence,
}

/// A track in the library.
#[derive(Clone, Copy)]
pub struct OwnedTrack<'a> {
    pub artist: &'a str,
    pub album_artist: Option<&'a str>,
    pub title: &'a str,
    pub album: Option<&'a str>,
}

/// Albums that are not to be named, whatever the tracks say. Only those that
/// are coming settle their songs as well. The others still count as releases,
/// so a song can go to one of them and its single is not named in its place;
/// the price is that an album with fewer missing songs is not either.
#[derive(Default)]
pub struct Settled {
    /// Artist and title of albums that are on their way. They bring their
    /// songs along, so these are not missing on other albums either.
    pub coming: Vec<(String, String)>,
    /// Artist and title of albums the member asked for in vain.
    pub refused: Vec<(String, String)>,
    /// Titles of albums on servers that do not list their tracks. Whose they
    /// are is not known.
    pub elsewhere: Vec<String>,
}

/// An album the library does not have.
#[derive(Clone, PartialEq, Eq)]
pub struct MissingAlbum {
    pub title: String,
    pub artist: String,
    /// The missing song of it that was played most.
    pub song: String,
    /// How many different songs of it are missing, of those heard.
    pub songs: usize,
    /// Plays of these songs.
    pub plays: u64,
    /// Unix seconds.
    pub last_played_at: i64,
    /// All descriptions of these songs.
    pub song_ids: Vec<i64>,
}

/// Names nothing: what a member listens to stays out of logs.
macro_rules! nameless_debug {
    ($($type:ty),+) => {$(
        impl std::fmt::Debug for $type {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($type), "(..)"))
            }
        }
    )+};
}
nameless_debug!(HeardSong<'_>, OwnedTrack<'_>, Settled, MissingAlbum);

/// Names by what they are compared as, each with a number. Histories repeat
/// the same names over and over, so each spelling is taken apart once.
struct Names<'a> {
    compared: fn(&str) -> Option<String>,
    numbers: HashMap<String, usize>,
    spellings: HashMap<&'a str, Option<usize>>,
}

impl<'a> Names<'a> {
    fn new(compared: fn(&str) -> Option<String>) -> Self {
        Self {
            compared,
            numbers: HashMap::new(),
            spellings: HashMap::new(),
        }
    }

    /// `None` for a name that names nobody.
    fn number(&mut self, name: &'a str) -> Option<usize> {
        let Self {
            compared,
            numbers,
            spellings,
        } = self;
        *spellings.entry(name).or_insert_with(|| {
            let next = numbers.len();
            Some(*numbers.entry(compared(name)?).or_insert(next))
        })
    }
}

/// What the library has of one artist.
#[derive(Default)]
struct Owned {
    /// Titles without notes about the version.
    titles: HashSet<String>,
    /// Tracks by album.
    albums: HashMap<usize, usize>,
}

/// The albums with at least [`MISSING_MIN_PLAYS`] plays of songs that are
/// missing, the most played first. On how many days they were played is left
/// to [`choose`].
#[must_use]
pub fn missing_albums<'a>(
    songs: &[HeardSong<'a>],
    library: &[OwnedTrack<'a>],
    settled: &'a Settled,
) -> Vec<MissingAlbum> {
    let mut artists = Names::new(leading_artist);
    let mut albums = Names::new(|album| Some(album_key(album)));

    // By artist, so that the costly part is done only for those with enough
    // plays.
    let mut heard: HashMap<usize, Vec<(usize, &HeardSong<'a>)>> = HashMap::new();
    let mut artists_of: HashMap<usize, HashSet<usize>> = HashMap::new();
    for song in songs {
        if let Some(name) = song.album
            && let Some(artist) = artists.number(song.artist)
            && let Some(album) = albums.number(name)
        {
            heard.entry(artist).or_default().push((album, song));
            artists_of.entry(album).or_default().insert(artist);
        }
    }
    heard.retain(|_, songs| {
        let missing = songs
            .iter()
            .filter(|(_, song)| song.presence == Presence::Missing);
        missing.map(|(_, song)| song.plays).sum::<u64>() >= MISSING_MIN_PLAYS
    });

    let mut owned: HashMap<usize, Owned> = HashMap::new();
    for track in library {
        let own = artists.number(track.artist);
        let of_album = track.album_artist.and_then(|name| artists.number(name));
        let either = [own, of_album.filter(|artist| Some(*artist) != own)];
        for artist in either.into_iter().flatten() {
            if !heard.contains_key(&artist) {
                continue;
            }
            let owned = owned.entry(artist).or_default();
            owned.titles.insert(Title::of(track.title).base);
            if let Some(album) = track.album.and_then(|name| albums.number(name)) {
                *owned.albums.entry(album).or_default() += 1;
            }
        }
    }
    let mut numbered = |named: &'a [(String, String)]| -> HashSet<(usize, usize)> {
        named
            .iter()
            .filter_map(|(artist, title)| Some((artists.number(artist)?, albums.number(title)?)))
            .collect()
    };
    let coming = numbered(&settled.coming);
    let refused = numbered(&settled.refused);
    let elsewhere: HashSet<usize> = settled
        .elsewhere
        .iter()
        .filter_map(|title| albums.number(title))
        .collect();

    let nothing = Owned::default();
    let mut missing: Vec<MissingAlbum> = Vec::new();
    for (artist, songs) in &heard {
        missing.extend(missing_of(
            songs,
            owned.get(artist).unwrap_or(&nothing),
            |album| coming.contains(&(*artist, album)),
            |album| elsewhere.contains(&album) || refused.contains(&(*artist, album)),
            |album| artists_of.get(&album).map_or(0, HashSet::len) >= SAMPLER_ARTISTS,
        ));
    }
    missing.sort_by(|a, b| {
        let rank = |album: &MissingAlbum| Reverse((album.plays, album.last_played_at));
        rank(a)
            .cmp(&rank(b))
            .then_with(|| (&a.title, &a.artist).cmp(&(&b.title, &b.artist)))
    });
    missing
}

/// The first `limit` of these albums that were played on enough days, not
/// more than two of one artist. `days` are in the order of `missing`.
#[must_use]
pub fn choose(missing: Vec<MissingAlbum>, days: &[u64], limit: usize) -> Vec<(MissingAlbum, u64)> {
    let mut of_artist: HashMap<Option<String>, usize> = HashMap::new();
    missing
        .into_iter()
        .zip(days.iter().copied())
        .filter(|(_, days)| *days >= MISSING_MIN_DAYS)
        .filter(|(album, _)| {
            let named = of_artist.entry(leading_artist(&album.artist)).or_default();
            *named += 1;
            *named <= PER_ARTIST
        })
        .take(limit)
        .collect()
}

/// The songs heard on one album, by what their titles are compared as.
#[derive(Default)]
struct Release<'s, 'a> {
    here: HashSet<String>,
    missing: BTreeMap<String, Vec<&'s HeardSong<'a>>>,
    unknown: bool,
    /// The missing songs that count for this album.
    kept: BTreeMap<String, Vec<&'s HeardSong<'a>>>,
    /// How its artist and title are spelled, with the plays of each.
    spellings: BTreeMap<(&'a str, &'a str), u64>,
}

impl Release<'_, '_> {
    /// Only one song of it was heard, and it is no single.
    fn is_one_of_many(&self) -> bool {
        let title = self.missing.keys().chain(&self.here).next();
        let is_single = |title: &String| {
            let mut albums = self.spellings.keys().map(|(_, album)| album);
            albums.any(|album| album_key(album) == *title)
        };
        self.missing.len() + self.here.len() == 1 && !title.is_some_and(is_single)
    }
}

/// One artist's missing albums. `songs` are theirs, each with the number of
/// its album.
fn missing_of(
    songs: &[(usize, &HeardSong<'_>)],
    owned: &Owned,
    is_coming: impl Fn(usize) -> bool,
    is_unnamed: impl Fn(usize) -> bool,
    may_be_sampler: impl Fn(usize) -> bool,
) -> Vec<MissingAlbum> {
    let mut releases: BTreeMap<usize, Release<'_, '_>> = BTreeMap::new();
    for (album, song) in songs {
        let release = releases.entry(*album).or_default();
        let title = Title::of(song.title);
        let other_version = !is_on_many_albums(&title.base) && owned.titles.contains(&title.base);
        match song.presence {
            Presence::Unknown => release.unknown = true,
            Presence::Missing if !other_version => {
                release.missing.entry(title.key).or_default().push(song);
            }
            Presence::Missing | Presence::Here => {
                release.here.insert(title.key);
            }
        }
        let spelling = (song.artist, song.album.unwrap_or_default());
        *release.spellings.entry(spelling).or_default() += song.plays;
    }
    releases.retain(|album, release| {
        let tracks = owned.albums.get(album).copied().unwrap_or(0);
        let is_here = release.here.len().max(tracks) >= release.missing.len();
        let is_sampler = may_be_sampler(*album) && release.is_one_of_many();
        is_coming(*album) || !(release.unknown || is_here || is_sampler)
    });

    // The first one keeps the songs that others have as well. What is on its
    // way brings its songs along, so they are not missing on another album.
    let mut releases: Vec<(usize, Release<'_, '_>)> = releases.into_iter().collect();
    releases.sort_by_cached_key(|(album, release)| {
        let plays: u64 = release.missing.values().flatten().map(|s| s.plays).sum();
        let songs = release.missing.len();
        let most = Reverse((songs, !is_unnamed(*album), plays));
        (!is_coming(*album), most, *album)
    });
    let mut kept_by: HashMap<String, usize> = HashMap::new();
    for place in 0..releases.len() {
        for (title, heard) in std::mem::take(&mut releases[place].1.missing) {
            let keeper = *kept_by.entry(title.clone()).or_insert(place);
            releases[keeper]
                .1
                .kept
                .entry(title)
                .or_default()
                .extend(heard);
        }
    }
    releases
        .iter()
        .filter(|(album, _)| !is_coming(*album) && !is_unnamed(*album))
        .filter_map(|(_, release)| named(release))
        .collect()
}

/// `None` with too few plays.
fn named(release: &Release<'_, '_>) -> Option<MissingAlbum> {
    let plays = |songs: &Vec<&HeardSong<'_>>| songs.iter().map(|song| song.plays).sum::<u64>();
    let all = || release.kept.values().flatten();
    let total: u64 = all().map(|song| song.plays).sum();
    if total < MISSING_MIN_PLAYS {
        return None;
    }
    let ((artist, title), _) = release.spellings.iter().max_by_key(|(_, plays)| **plays)?;
    let top = release.kept.values().max_by_key(|songs| plays(songs))?;
    let song = top.iter().max_by_key(|song| song.plays)?;
    Some(MissingAlbum {
        title: (*title).to_owned(),
        artist: (*artist).to_owned(),
        song: song.title.to_owned(),
        songs: release.kept.len(),
        plays: total,
        last_played_at: all().map(|song| song.last_played_at).max()?,
        song_ids: all().map(|song| song.id).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Presence::{Here, Missing, Unknown};

    const ARTIST: &str = "The Placeholders";

    fn heard<'a>(
        artist: &'a str,
        title: &'a str,
        album: &'a str,
        plays: u64,
        presence: Presence,
    ) -> HeardSong<'a> {
        HeardSong {
            id: 0,
            artist,
            title,
            album: Some(album),
            plays,
            last_played_at: 0,
            presence,
        }
    }

    fn missing<'a>(title: &'a str, album: &'a str, plays: u64) -> HeardSong<'a> {
        heard(ARTIST, title, album, plays, Missing)
    }

    fn owned<'a>(title: &'a str, album: &'a str) -> OwnedTrack<'a> {
        OwnedTrack {
            artist: ARTIST,
            album_artist: None,
            title,
            album: Some(album),
        }
    }

    /// Title, artist, missing songs and plays, whatever the order of the
    /// songs.
    fn find(
        songs: &[HeardSong<'_>],
        library: &[OwnedTrack<'_>],
        settled: &Settled,
    ) -> Vec<(String, String, usize, u64)> {
        let summed = |songs: &[HeardSong<'_>]| -> Vec<_> {
            missing_albums(songs, library, settled)
                .into_iter()
                .map(|a| (a.title, a.artist, a.songs, a.plays))
                .collect()
        };
        let found = summed(songs);
        let mut reversed = songs.to_vec();
        reversed.reverse();
        assert_eq!(found, summed(&reversed), "the order decides");
        found
    }

    fn titles(songs: &[HeardSong<'_>], library: &[OwnedTrack<'_>]) -> Vec<String> {
        let found = find(songs, library, &Settled::default());
        found.into_iter().map(|(title, ..)| title).collect()
    }

    #[test]
    fn missing_songs_add_up_to_albums_the_most_played_first() {
        let songs = [
            missing("One", "Lorem", 12),
            missing("Two", "Lorem", 9),
            heard("Sample Trio", "Solo", "Solo", 30, Missing),
            missing("Seldom", "Ipsum", 19),
            HeardSong {
                album: None,
                ..missing("No Album", "", 99)
            },
        ];
        assert_eq!(
            find(&songs, &[], &Settled::default()),
            [
                ("Solo".into(), "Sample Trio".into(), 1, 30),
                ("Lorem".into(), ARTIST.into(), 2, 21)
            ]
        );
    }

    #[test]
    fn editions_and_spellings_are_one_album_under_the_most_played_one() {
        let songs = [
            missing("One", "Lorem", 5),
            missing("One - Remastered 2011", "Lorem (Deluxe Edition)", 9),
            heard("the placeholders", "Two", "LOREM (Remastered)", 7, Missing),
        ];
        assert_eq!(
            find(&songs, &[], &Settled::default()),
            [("Lorem (Deluxe Edition)".into(), ARTIST.into(), 2, 21)]
        );
        // Another recording is another album.
        let live = [
            missing("One", "Lorem", 20),
            missing("One - Live", "Lorem (Live)", 20),
        ];
        assert_eq!(titles(&live, &[]), ["Lorem", "Lorem (Live)"]);
    }

    #[test]
    fn a_single_goes_with_its_album() {
        let songs = [
            missing("One", "One", 50),
            missing("One", "Lorem", 3),
            missing("Two", "Lorem", 1),
        ];
        assert_eq!(
            find(&songs, &[], &Settled::default()),
            [("Lorem".into(), ARTIST.into(), 2, 54)]
        );
        let found = missing_albums(&songs, &[], &Settled::default());
        assert_eq!(found[0].song, "One");
        assert_eq!(found[0].song_ids.len(), 3);
    }

    #[test]
    fn an_album_that_is_here_for_the_most_part_is_not_missing() {
        // Two of three songs heard are here.
        let songs = [
            missing("Bonus", "Lorem", 50),
            heard(ARTIST, "One", "Lorem", 1, Here),
        ];
        assert_eq!(titles(&songs, &[]), Vec::<String>::new());
        // Its tracks are here, whatever was heard of them.
        let library = [owned("A", "Lorem (Deluxe Edition)"), owned("B", "Lorem")];
        let two = [missing("One", "Lorem", 50), missing("Two", "Lorem", 50)];
        assert_eq!(titles(&two, &library), Vec::<String>::new());
        let of_album = OwnedTrack {
            artist: "Guest",
            album_artist: Some(ARTIST),
            ..library[0]
        };
        assert_eq!(titles(&two, &[of_album, of_album]), Vec::<String>::new());
        // One track of it is not most of it.
        assert_eq!(titles(&two, &library[..1]), ["Lorem"]);
        // Another artist's album of that name is not this one.
        let other = OwnedTrack {
            artist: "Guest",
            ..library[0]
        };
        assert_eq!(titles(&two, &[other, other]), ["Lorem"]);
    }

    #[test]
    fn a_song_that_is_here_in_another_version_is_not_missing() {
        let songs = [missing("One - Radio Edit", "One (Radio Edit)", 50)];
        assert_eq!(titles(&songs, &[]), ["One (Radio Edit)"]);
        let library = [owned("One (Live at Night)", "Ipsum")];
        assert_eq!(titles(&songs, &library), Vec::<String>::new());
        let cover = OwnedTrack {
            artist: "Guest",
            ..library[0]
        };
        assert_eq!(titles(&songs, &[cover]), ["One (Radio Edit)"]);
        // Every album has an intro.
        let intro = [missing("Intro", "Lorem", 50)];
        assert_eq!(titles(&intro, &[owned("Intro", "Ipsum")]), ["Lorem"]);
    }

    #[test]
    fn a_song_nobody_looked_at_yet_is_not_missing() {
        let new = heard(ARTIST, "One", "Lorem", 50, Unknown);
        assert_eq!(titles(&[new], &[]), Vec::<String>::new());
        // Nor is it clear how much of its album is.
        let songs = [new, missing("Two", "Lorem", 50), missing("X", "Ipsum", 20)];
        assert_eq!(titles(&songs, &[]), ["Ipsum"]);
    }

    #[test]
    fn samplers_are_left_out() {
        let mut songs = vec![heard(
            "Various Artists",
            "One",
            "Best of Blank",
            90,
            Missing,
        )];
        for artist in ["A", "B", "C"] {
            songs.push(heard(artist, "Blank", "Blank Hits", 50, Missing));
        }
        assert_eq!(titles(&songs, &[]), Vec::<String>::new());
        // Three artists can have a single, or an album, of the same name.
        songs.push(heard("D", "Blank Hits", "Blank Hits", 40, Missing));
        songs.push(heard("E", "One", "Blank Hits", 30, Missing));
        songs.push(heard("E", "Two", "Blank Hits", 30, Missing));
        let found = find(&songs, &[], &Settled::default());
        let artists: Vec<&str> = found.iter().map(|(_, artist, ..)| &**artist).collect();
        assert_eq!(artists, ["E", "D"]);
    }

    #[test]
    fn what_is_on_its_way_is_not_named_nor_are_its_songs() {
        let songs = [
            missing("One", "Lorem", 30),
            missing("One", "One", 30),
            missing("One", "Best Of", 1),
            missing("Other", "Best Of", 30),
            missing("Another", "Best Of", 1),
            missing("Else", "Ipsum", 30),
        ];
        let settled = Settled {
            coming: vec![
                ("placeholders".into(), "Lorem (Expanded Edition)".into()),
                ("Guest".into(), "Best Of".into()),
            ],
            elsewhere: vec!["IPSUM".into()],
            ..Settled::default()
        };
        assert_eq!(
            find(&songs, &[], &settled),
            [("Best Of".into(), ARTIST.into(), 2, 31)]
        );
    }

    #[test]
    fn an_album_that_is_not_named_does_not_hide_the_one_with_more_songs() {
        let songs = [
            missing("One", "Lorem", 50),
            missing("Two", "Lorem", 1),
            missing("One", "Best Of", 1),
        ];
        let best_of = || "Best Of".to_owned();
        let elsewhere = Settled {
            elsewhere: vec![best_of()],
            ..Settled::default()
        };
        let refused = Settled {
            refused: vec![(ARTIST.to_owned(), best_of())],
            ..Settled::default()
        };
        for settled in [elsewhere, refused] {
            let found = find(&songs, &[], &settled);
            assert_eq!(found, [("Lorem".into(), ARTIST.into(), 2, 52)]);
            // With as many songs on each, the one that can be named has them.
            let found = find(&[songs[0], songs[2]], &[], &settled);
            assert_eq!(found, [("Lorem".into(), ARTIST.into(), 1, 51)]);
        }
    }

    #[test]
    fn a_habit_takes_several_days_and_one_artist_does_not_fill_the_list() {
        let names = ["A", "B", "C", "D", "E"];
        let mut songs: Vec<_> = (50..)
            .zip(names)
            .map(|(plays, name)| missing(name, name, plays))
            .collect();
        songs.push(heard("Guest", "F", "F", 40, Missing));
        songs.push(heard("Sample Trio", "G", "G", 30, Missing));
        let all = missing_albums(&songs, &[], &Settled::default());
        assert_eq!(all.len(), 7);
        let days = [4, 5, 9, 9, 9, 9, 9];
        let chosen = |limit| -> Vec<(String, u64)> {
            choose(all.clone(), &days, limit)
                .into_iter()
                .map(|(album, days)| (album.title, days))
                .collect()
        };
        let expected = [("D", 5), ("C", 9), ("F", 9), ("G", 9)].map(|(t, d)| (t.to_owned(), d));
        assert_eq!(chosen(6), expected);
        assert_eq!(chosen(3), expected[..3]);
    }

    #[test]
    fn nothing_is_named_in_debug_output() {
        let song = missing("Secret", "Secret", 50);
        let found = missing_albums(&[song], &[], &Settled::default());
        let shown = format!("{song:?} {:?} {found:?}", owned("Secret", "Secret"));
        assert!(
            !shown.contains("Secret") && !shown.contains(ARTIST),
            "{shown}"
        );
    }
}
