//! Every step of a delivery's way into the music folder, as a value: what is
//! decided here is only carried out afterwards.

use std::collections::{BTreeMap, HashSet};

use uuid::Uuid;

use crate::album::{Album, Credit, Edition, Track, credit_line};
use crate::choose::Fit;
use crate::clues::{AudioFile, Clues};
use crate::names::{self, Place, clean, key};
use crate::report::{BadFile, MissingTrack, Problem, Sorted};
use crate::tags::Tags;

/// The album's folder as it is now.
#[derive(Debug, Clone, Default)]
pub struct Shelf {
    /// Below the music folder.
    pub folder: String,
    pub exists: bool,
    /// Audio files of this album; paths below the folder.
    pub files: Vec<AudioFile>,
    /// Audio files that name no album at all, or whose format Starr does
    /// not read.
    pub unknown: Vec<String>,
    /// Audio files that may be good, but could not be read.
    pub unread: Vec<BadFile>,
    /// Files that are the folder's cover.
    pub covers: Vec<String>,
    /// Every name directly in the folder.
    pub names: Vec<String>,
}

impl Shelf {
    pub fn has_audio(&self) -> bool {
        !(self.files.is_empty() && self.unknown.is_empty() && self.unread.is_empty())
    }

    /// The edition all files of the album agree on.
    pub fn release(&self) -> Option<Uuid> {
        let mut releases = self.files.iter().map(|file| Clues::new(file).release);
        let first = releases.next()??;
        releases.all(|other| other == Some(first)).then_some(first)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The folder does not exist yet: it appears in one step, complete.
    pub whole: bool,
    pub files: Vec<PlannedFile>,
    /// Whether the cover becomes a file in the folder.
    pub cover_file: bool,
    /// Its `replaced` files go to the bin first.
    pub result: Sorted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFile {
    /// Its place in the list of delivered files.
    pub file: usize,
    pub name: String,
    pub tags: Tags,
    pub track: MissingTrack,
}

impl PlannedFile {
    fn new(
        album: &Album,
        edition: &Edition,
        file: usize,
        delivered: &AudioFile,
        (disc, track): (u32, &Track),
    ) -> Self {
        let on_disc = edition.tracks().filter(|(other, _)| *other == disc);
        let place = Place {
            disc,
            discs: u32::try_from(edition.discs.len()).unwrap_or(u32::MAX),
            position: track.position,
            tracks: on_disc.map(|(_, t)| t.position).max().unwrap_or(1),
        };
        let extension = delivered.facts.format.extension();
        Self {
            file,
            name: names::track_file(place, &track.title, extension),
            tags: tags(album, edition, place, track),
            track: MissingTrack {
                disc,
                position: track.position,
                title: track.title.clone(),
            },
        }
    }
}

/// Names a server takes for the cover of the folder.
const COVERS: &[&str] = &["cover", "folder", "front"];

/// `cover.jpg`, `CD1/Folder.png`.
pub fn is_cover(path: &str) -> bool {
    key(path.rsplit('/').next().unwrap_or(path))
        .rsplit_once('.')
        .is_some_and(|(stem, extension)| {
            COVERS.contains(&stem) && ["jpg", "jpeg", "png"].contains(&extension)
        })
}

/// Decides what happens to each file.
pub fn plan(
    album: &Album,
    edition: &Edition,
    fit: &Fit,
    files: &[AudioFile],
    shelf: &Shelf,
    replace: bool,
    cover: bool,
) -> Result<Plan, Problem> {
    let tracks: Vec<(u32, &Track)> = edition.tracks().collect();
    let delivered: HashSet<usize> = fit.tracks.iter().map(|&(_, track)| track).collect();

    // Which old file is which track. Nothing on the shelf if it all goes.
    let mut there: BTreeMap<usize, Vec<&str>> = BTreeMap::new();
    let mut bin: Vec<&str> = Vec::new();
    let same_edition = shelf.files.is_empty() || shelf.release() == Some(edition.id);
    if !shelf.unread.is_empty() {
        return Err(Problem::UnreadableThere {
            folder: shelf.folder.clone(),
            files: shelf.unread.clone(),
        });
    }
    // Files that are no track of the album are as unknown as those without
    // IDs.
    let mut unknown: Vec<&str> = shelf.unknown.iter().map(String::as_str).collect();
    if same_edition {
        for file in &shelf.files {
            match track_of(file, &tracks) {
                Some(track) => there.entry(track).or_default().push(&file.path),
                None => unknown.push(&file.path),
            }
        }
    }
    if !replace && !unknown.is_empty() {
        return Err(Problem::UnknownFiles {
            folder: shelf.folder.clone(),
        });
    }
    if !same_edition && !replace {
        return Err(Problem::OtherEdition {
            folder: shelf.folder.clone(),
            there: shelf.release(),
            delivered: edition.id,
        });
    }
    if replace {
        if !same_edition || !unknown.is_empty() {
            // Which track an old file is, is not known: all or nothing.
            if !fit.missing.is_empty() {
                return Err(Problem::Incomplete {
                    missing: missing(&tracks, &delivered),
                });
            }
            bin.extend(unknown);
        }
        if same_edition {
            for (_, track) in &fit.tracks {
                bin.extend(there.remove(track).into_iter().flatten());
            }
        } else {
            bin.extend(shelf.files.iter().map(|file| file.path.as_str()));
        }
    }
    let cover_file = cover && {
        if replace {
            bin.extend(shelf.covers.iter().map(String::as_str));
        }
        replace || shelf.covers.is_empty()
    };

    let new = fit.tracks.iter().filter(|(_, at)| !there.contains_key(at));
    let planned: Vec<PlannedFile> = new
        .map(|&(file, at)| PlannedFile::new(album, edition, file, &files[file], tracks[at]))
        .collect();
    let taken: HashSet<String> = shelf
        .names
        .iter()
        .filter(|name| !bin.contains(&name.as_str()))
        .map(|name| key(name))
        .collect();
    if let Some(file) = planned.iter().find(|f| taken.contains(&key(&f.name))) {
        return Err(Problem::NameTaken {
            path: format!("{}/{}", shelf.folder, file.name),
        });
    }

    let now: HashSet<usize> = there.keys().chain(&delivered).copied().collect();
    let result = Sorted {
        folder: shelf.folder.clone(),
        release: edition.id,
        sure: fit.sure,
        added: planned.len(),
        replaced: bin.iter().map(|&path| path.to_owned()).collect(),
        there: now.len(),
        expected: tracks.len(),
        missing: missing(&tracks, &now),
        left: Some(Vec::new()),
    };
    if planned.is_empty() {
        return Err(Problem::AlreadyThere {
            album: Box::new(result),
        });
    }
    Ok(Plan {
        whole: !shelf.exists,
        files: planned,
        cover_file,
        result,
    })
}

fn missing(tracks: &[(u32, &Track)], there: &HashSet<usize>) -> Vec<MissingTrack> {
    (0..)
        .zip(tracks)
        .filter(|(at, _)| !there.contains(at))
        .map(|(_, (disc, track))| MissingTrack {
            disc: *disc,
            position: track.position,
            title: track.title.clone(),
        })
        .collect()
}

fn track_of(file: &AudioFile, tracks: &[(u32, &Track)]) -> Option<usize> {
    let clues = Clues::new(file);
    tracks
        .iter()
        .position(|(_, track)| clues.track == Some(track.id))
        .or_else(|| {
            tracks.iter().position(|(disc, track)| {
                clues.number == Some(track.position) && clues.disc.unwrap_or(1) == *disc
            })
        })
}

/// What the album's state is when nothing was delivered.
pub fn on_shelf(shelf: &Shelf, edition: &Edition) -> Sorted {
    let tracks: Vec<(u32, &Track)> = edition.tracks().collect();
    let there: HashSet<usize> = shelf
        .files
        .iter()
        .filter_map(|file| track_of(file, &tracks))
        .collect();
    Sorted {
        folder: shelf.folder.clone(),
        release: edition.id,
        sure: crate::choose::Sure::Ids,
        added: 0,
        replaced: Vec::new(),
        there: there.len(),
        expected: tracks.len(),
        missing: missing(&tracks, &there),
        left: Some(Vec::new()),
    }
}

/// The tags of one track, as `MusicBrainz` Picard would write them.
fn tags(album: &Album, edition: &Edition, place: Place, track: &Track) -> Tags {
    let artists = if track.artists.is_empty() {
        &album.artists
    } else {
        &track.artists
    };
    let line = |credit: &[Credit]| text(&credit_line(credit));
    let names = |credit: &[Credit]| credit.iter().filter_map(|a| text(&a.name)).collect();
    let ids = |credit: &[Credit]| credit.iter().map(|a| a.id.to_string()).collect();
    Tags {
        title: text(&track.title),
        artist: line(artists),
        artists: names(artists),
        artist_ids: ids(artists),
        album: text(&album.title),
        album_artist: line(&album.artists),
        album_artists: names(&album.artists),
        album_artist_ids: ids(&album.artists),
        number: Some(place.position),
        total: Some(place.tracks),
        disc: Some(place.disc),
        discs: Some(place.discs),
        date: edition
            .date
            .or(album.first_release)
            .map(|date| date.to_string()),
        original_date: album.first_release.map(|date| date.to_string()),
        compilation: album.is_compilation(),
        types: album
            .types
            .iter()
            .filter_map(|kind| text(&kind.to_lowercase()))
            .collect(),
        release_group: Some(album.id.to_string()),
        release: Some(edition.id.to_string()),
        track: Some(track.id.to_string()),
        recording: Some(track.recording.to_string()),
    }
}

/// Clean text of a sane length, if anything is left of it.
fn text(raw: &str) -> Option<String> {
    let text: String = clean(raw).chars().take(500).collect();
    let text = text.trim_end();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
