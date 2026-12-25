//! The music tracks a household's server holds: what Starr keeps of one
//! ([`Track`]), the contract of a server that lists them
//! ([`TrackInventory`]), and how a track is found again when the server gave
//! it a new ID ([`find_again`]).

use std::collections::HashMap;
use std::future::Future;

use crate::adapters::AdapterError;
use crate::plays::Song;

/// One track on a music server.
#[derive(Clone, PartialEq, Eq)]
pub struct Track {
    /// The server's ID. Only a cache: servers give out new ones.
    pub remote_id: String,
    /// The server's library it lies in.
    pub library_id: String,
    /// Path of the file, relative to the library or not, as the server says.
    pub path: String,
    /// Its description, cleaned like that of a heard song.
    pub song: Song,
    pub disc_number: Option<u32>,
    pub album_artist: Option<String>,
    pub year: Option<u32>,
    pub genres: Vec<String>,
    /// It lies on a compilation of several artists.
    pub compilation: bool,
    /// Something that is different once the file is: only to be compared.
    /// `None` if the server says nothing about it.
    pub file: Option<String>,
}

/// Names no track: what a household owns stays out of logs.
impl std::fmt::Debug for Track {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Track(..)")
    }
}

/// Lists all tracks of a music server. Reads only.
pub trait TrackInventory: Send + Sync {
    /// The page of tracks that begins at position `from`, in an order that
    /// does not change from page to page. The first page (`from` 0) makes
    /// sure that the server is new enough.
    fn tracks(&self, from: u64) -> impl Future<Output = Result<TrackPage, AdapterError>> + Send;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackPage {
    /// The IDs of all entries on this page, also those without a track in
    /// `tracks`.
    pub listed: Vec<String>,
    /// The entries whose file is there and that have an artist and a title.
    pub tracks: Vec<Track>,
    /// How many entries the server has; `None` if it does not say.
    pub total: Option<u64>,
    /// `None` on the last page.
    pub next: Option<u64>,
}

/// For each of `new`, the index in `lost` of the same track under its old
/// ID. `lost` are the known tracks this listing did not contain, `new` those
/// with an ID Starr does not know.
///
/// The same file in the same library is the same track. After a `complete`
/// listing so is a track with the same description, if there is only one
/// such on both sides: it was moved as well.
#[must_use]
pub fn find_again(lost: &[Track], new: &[Track], complete: bool) -> Vec<Option<usize>> {
    let mut files: HashMap<(&str, &str), usize> = HashMap::new();
    for (i, track) in lost.iter().enumerate() {
        files.entry((&track.library_id, &track.path)).or_insert(i);
    }
    let mut found: Vec<Option<usize>> = new
        .iter()
        .map(|track| files.remove(&(&*track.library_id, &*track.path)))
        .collect();
    if !complete {
        return found;
    }
    // `None` for a description that is there twice.
    let mut described: HashMap<(&Song, Option<u32>), Option<usize>> = HashMap::new();
    let left = |i: usize| !found.contains(&Some(i));
    for (i, track) in lost.iter().enumerate().filter(|(i, _)| left(*i)) {
        described
            .entry((&track.song, track.disc_number))
            .and_modify(|one| *one = None)
            .or_insert(Some(i));
    }
    let mut copies: HashMap<(&Song, Option<u32>), u32> = HashMap::new();
    for (track, _) in new.iter().zip(&found).filter(|(_, found)| found.is_none()) {
        *copies.entry((&track.song, track.disc_number)).or_default() += 1;
    }
    for (track, found) in new.iter().zip(&mut found) {
        let key = (&track.song, track.disc_number);
        if found.is_none() && copies.get(&key) == Some(&1) {
            *found = described.get(&key).copied().flatten();
        }
    }
    found
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn track(id: &str, path: &str, title: &str) -> Track {
        Track {
            remote_id: id.into(),
            library_id: "1".into(),
            path: path.into(),
            song: Song {
                artist: "The Placeholders".into(),
                title: title.into(),
                album: Some("Lorem".into()),
                track_number: Some(1),
                duration_ms: Some(200_000),
                recording_mbid: None,
                release_mbid: None,
                release_group_mbid: None,
                artist_names: vec![Some("The Placeholders".into())],
                artist_mbids: Vec::new(),
            },
            disc_number: Some(1),
            album_artist: Some("The Placeholders".into()),
            year: None,
            genres: Vec::new(),
            compilation: false,
            file: None,
        }
    }

    #[test]
    fn a_track_with_a_new_id_is_found_by_its_file() {
        let lost = [track("a", "1.flac", "One"), track("b", "2.flac", "Two")];
        let mut retagged = track("y", "2.flac", "Two (Remastered)");
        retagged.song.album = None;
        let elsewhere = Track {
            library_id: "2".into(),
            ..track("z", "1.flac", "Other")
        };
        let new = [retagged, elsewhere, track("x", "1.flac", "One")];
        for complete in [true, false] {
            assert_eq!(find_again(&lost, &new, complete), [Some(1), None, Some(0)]);
        }
    }

    #[test]
    fn a_moved_track_is_found_by_its_description_after_a_complete_listing() {
        let lost = [track("a", "1.flac", "One")];
        let new = [track("x", "new/1.flac", "One")];
        assert_eq!(find_again(&lost, &new, true), [Some(0)]);
        assert_eq!(find_again(&lost, &new, false), [None], "it may be a copy");
        let mut longer = new[0].clone();
        longer.song.duration_ms = Some(201_000);
        assert_eq!(find_again(&lost, &[longer], true), [None]);
    }

    #[test]
    fn a_description_that_fits_twice_finds_nothing() {
        let (a, b) = (track("a", "1.flac", "One"), track("b", "2.flac", "One"));
        let x = track("x", "new/1.flac", "One");
        let y = track("y", "new/2.flac", "One");
        assert_eq!(
            find_again(&[a.clone(), b.clone()], std::slice::from_ref(&x), true),
            [None]
        );
        assert_eq!(
            find_again(std::slice::from_ref(&a), &[x.clone(), y], true),
            [None, None]
        );
        // The file decides first, and nothing is found twice.
        let same_file = track("z", "1.flac", "One");
        assert_eq!(find_again(&[a], &[x, same_file], true), [None, Some(0)]);
    }

    #[test]
    fn a_track_and_its_page_name_nothing_in_debug_output() {
        let page = TrackPage {
            listed: vec!["a".into()],
            tracks: vec![track("a", "Secret/1.flac", "Secret")],
            total: Some(1),
            next: None,
        };
        let shown = format!("{page:?}");
        assert!(
            !shown.contains("Secret") && !shown.contains("Placeholders"),
            "{shown}"
        );
    }
}
