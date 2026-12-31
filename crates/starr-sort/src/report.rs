//! What became of a delivery: codes and facts, no sentences. Whoever shows
//! them has the words, in the reader's language.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::album::{Edition, Track};
use crate::choose::{Candidate, Decision, OtherLength, Sure, Unclear};
use crate::clues::AudioFile;
use crate::names::shown;
use crate::old::Kept;
use crate::tags::Format;

/// The album as it now lies in the music folder. Names of files are made
/// safe to show: no control characters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sorted {
    /// Below the music folder: `Artist/Album (Year)`. The real path, not made
    /// safe: another program may have named it.
    pub folder: String,
    pub release: Uuid,
    pub sure: Sure,
    /// Tracks this delivery brought.
    pub added: usize,
    /// Files that went to the bin for them, an old cover too; paths below
    /// `folder`.
    pub replaced: Vec<String>,
    /// Files that should have gone, but were changed at the last moment.
    pub kept: Vec<String>,
    /// Tracks in the folder now, of how many.
    pub there: usize,
    pub expected: usize,
    pub missing: Vec<MissingTrack>,
    /// What stays in the delivered folder: everything that is not in the
    /// album now. `None`: it could not be looked at.
    pub left: Option<Vec<String>>,
    /// What was not clear from the files alone.
    #[serde(default)]
    pub decisions: Vec<Decision>,
    /// The delivered files before they were tagged. [`crate::sort`] hands
    /// them over apart.
    #[serde(default)]
    pub seen: Vec<Seen>,
}

/// A delivered audio file as it came: afterwards it carries the tags of the
/// album, right or wrong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    pub path: String,
    pub format: Format,
    pub length_ms: u32,
    pub bitrate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub sample_rate: Option<u32>,
    /// It is known to have its end.
    pub whole: bool,
    /// Its tags, exactly as read.
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub disc: Option<u32>,
    pub number: Option<u32>,
    /// A checksum of everything but the tags, if it was made.
    pub audio: Option<String>,
    /// The track it was taken for.
    pub track: Option<SeenTrack>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenTrack {
    /// `None` if the edition has only one.
    pub disc: Option<u32>,
    pub position: u32,
    pub title: String,
    pub length_ms: Option<u32>,
}

impl Seen {
    pub(crate) fn new(file: &AudioFile) -> Self {
        let (sound, tags) = (&file.facts.sound, &file.facts.tags);
        Self {
            path: file.path.clone(),
            format: file.facts.format,
            length_ms: sound.length_ms,
            bitrate: file.facts.bitrate,
            bit_depth: sound.bit_depth,
            sample_rate: sound.sample_rate,
            whole: file.facts.whole,
            title: tags.title.clone(),
            artist: tags.artist.clone(),
            album: tags.album.clone(),
            album_artist: tags.album_artist.clone(),
            disc: tags.disc,
            number: tags.number,
            audio: None,
            track: None,
        }
    }
}

impl SeenTrack {
    pub(crate) fn new(edition: &Edition, disc: u32, track: &Track) -> Self {
        Self {
            disc: (edition.discs.len() > 1).then_some(disc),
            position: track.position,
            title: track.title.clone(),
            length_ms: track.length_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingTrack {
    /// `None` if the edition has only one.
    pub disc: Option<u32>,
    pub position: u32,
    pub title: String,
}

impl MissingTrack {
    pub(crate) fn new(edition: &Edition, disc: u32, track: &Track) -> Self {
        Self {
            disc: (edition.discs.len() > 1).then_some(disc),
            position: track.position,
            title: track.title.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BadFile {
    pub path: String,
    pub reason: BadReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BadReason {
    /// Damaged, or another format than its name says.
    Damaged,
    /// Its content crashed the program that reads it.
    Crashed,
    TooSlow,
    TooLarge,
}

/// Old files that would go to the bin for the delivered ones, and the
/// permission to do so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replacement {
    /// Stands for this delivery, this edition and these old files as they are
    /// now, and for nothing else. Handed back in [`crate::Order::replace`].
    pub token: String,
    pub release: Uuid,
    /// Below the music folder.
    pub folder: String,
    /// All of them, by their paths below `folder`. An old cover stays if
    /// there turns out to be no new one.
    pub files: Vec<String>,
}

/// Why nothing was sorted. The delivered folder is as it was, and so is the
/// music folder, except after [`Problem::Unfinished`] and a
/// [`Problem::Disk`] that says otherwise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Problem {
    /// No audio file of a format Starr sorts; `other` is what lies there.
    #[error("no audio files")]
    NoAudio { other: Vec<String> },
    #[error("too many files, too deep folders or too many bytes")]
    TooMuch,
    #[error("unreadable files")]
    Unreadable { files: Vec<BadFile> },
    /// The admin has to choose, or to look into the folder.
    #[error("unclear which edition this is")]
    Unclear {
        reason: Unclear,
        candidates: Vec<Candidate>,
        /// Files that are a track but for their length.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        lengths: Vec<OtherLength>,
    },
    #[error("another album")]
    WrongAlbum {
        album: Option<String>,
        artist: Option<String>,
        release_group: Option<Uuid>,
        candidates: Vec<Candidate>,
    },
    /// Nothing new. The files stay where they are.
    #[error("all of it is there already")]
    AlreadyThere {
        album: Box<Sorted>,
        replacement: Option<Box<Replacement>>,
    },
    /// The music folder holds another edition; `there` is unknown when its
    /// files name none or several. Without a `replacement` if the delivery
    /// itself lacks tracks: the album would lose some.
    #[error("another edition is there")]
    OtherEdition {
        folder: String,
        there: Option<Uuid>,
        delivered: Uuid,
        /// What the delivery lacks.
        missing: Vec<MissingTrack>,
        replacement: Option<Box<Replacement>>,
    },
    /// Audio without IDs lies where the album belongs. As for another
    /// edition.
    #[error("unknown audio files are in the way")]
    UnknownFiles {
        folder: String,
        missing: Vec<MissingTrack>,
        replacement: Option<Box<Replacement>>,
    },
    /// Files in the music folder could not be read. They may be good: they
    /// are never replaced.
    #[error("files in the music folder cannot be read")]
    UnreadableThere { folder: String, files: Vec<BadFile> },
    #[error("a file or folder of that name is there")]
    NameTaken { path: String },
    /// The delivery was changed while it was read.
    #[error("the delivery is still being written")]
    StillWriting { path: String },
    /// The same files were not wanted before: those of the order's
    /// [`rejected`](crate::Order::rejected) at this place.
    #[error("the same files were rejected before")]
    RejectedBefore { at: usize },
    /// Better files are wanted, and these are not, or lack tracks. The old
    /// ones stay.
    #[error("no better than what is there")]
    NotBetter {
        /// The edition they are.
        release: Uuid,
        tracks: usize,
        fit: usize,
    },
    /// The old files are the whole album, and may not go for these without a
    /// question: they stay, and are what was wanted.
    #[error("the old files stay")]
    OldKept {
        /// What is there.
        album: Box<Sorted>,
        kept: Box<Kept>,
    },
    /// Not the files the admin meant.
    #[error("other files than those that were meant")]
    OtherFiles,
    /// The permission to replace files was taken back; none was.
    #[error("the old files may no longer be replaced")]
    Withdrawn,
    #[error("not enough disk space")]
    DiskFull { needed: u64, free: u64 },
    /// The tags could not be written, or did not read back as written.
    #[error("tagging failed: {detail}")]
    Tagging { path: String, detail: String },
    /// The program that reads and writes tags could not work. No file is at
    /// fault.
    #[error("the program for tags failed: {detail}")]
    Tagger { detail: String },
    /// [`crate::set_up`] was never called for these folders, or one of them
    /// is not mounted.
    #[error("the folders are not set up")]
    NotSetUp,
    /// One of the three folders lies in another one.
    #[error("the folders lie inside each other")]
    FoldersOverlap,
    /// Another sorter works in this music folder.
    #[error("another sorter is running")]
    Busy,
    /// An earlier run ended half way in this folder and cannot be finished
    /// yet. Every run tries again.
    #[error("an earlier run is unfinished: {detail}")]
    Unfinished { folder: String, detail: String },
    #[error("disk error: {detail}")]
    Disk { detail: String },
    /// The same, of a folder or file outside of the delivery.
    #[error("disk error at {path}: {detail}")]
    DiskAt { path: String, detail: String },
}

impl From<io::Error> for Problem {
    fn from(err: io::Error) -> Self {
        match err.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                Self::DiskFull { needed: 0, free: 0 }
            }
            // The kind only: the message can name a path.
            kind => Self::Disk {
                detail: kind.to_string(),
            },
        }
    }
}

fn show(texts: &mut [String]) {
    for text in texts {
        *text = shown(text);
    }
}

fn show_files(files: &mut [BadFile]) {
    for file in files {
        file.path = shown(&file.path);
    }
}

fn show_lengths(lengths: &mut [OtherLength]) {
    for file in lengths {
        file.path = shown(&file.path);
    }
}

pub(crate) fn show_seen(files: &mut [Seen]) {
    for file in files {
        file.path = shown(&file.path);
        for text in [
            &mut file.title,
            &mut file.artist,
            &mut file.album,
            &mut file.album_artist,
        ] {
            show(text.as_mut_slice());
        }
    }
}

fn show_decision(decision: &mut Decision) {
    match decision {
        Decision::FilesLeft { left } => show(left),
        Decision::SameTrack { tracks } => {
            for track in tracks {
                track.taken = shown(&track.taken);
                show(&mut track.left);
            }
        }
        Decision::LengthsBelieved { lengths } => show_lengths(lengths),
        Decision::ReplacedOld { old, .. } => show(old),
        Decision::Edition { .. } | Decision::AsChosen | Decision::ByNumber => {}
    }
}

fn show_candidates(candidates: &mut [Candidate]) {
    for candidate in candidates {
        show(&mut candidate.left);
    }
}

impl Sorted {
    pub(crate) fn shown(mut self) -> Self {
        show(&mut self.replaced);
        show(&mut self.kept);
        show(self.left.as_deref_mut().unwrap_or_default());
        self.decisions.iter_mut().for_each(show_decision);
        self
    }
}

impl Problem {
    /// Says where the disk failed.
    pub(crate) fn at(self, path: &Path) -> Self {
        match self {
            Self::Disk { detail } => Self::DiskAt {
                path: path.display().to_string(),
                detail,
            },
            other => other,
        }
    }

    /// Where the way out goes, if replacing the old files is one.
    pub(crate) fn replacement(&mut self) -> Option<&mut Option<Box<Replacement>>> {
        match self {
            Self::AlreadyThere { replacement, .. }
            | Self::OtherEdition { replacement, .. }
            | Self::UnknownFiles { replacement, .. } => Some(replacement),
            _ => None,
        }
    }

    /// Old files could go, if the admin agreed.
    pub(crate) fn has_offer(&self) -> bool {
        matches!(
            self,
            Self::AlreadyThere {
                replacement: Some(_),
                ..
            } | Self::OtherEdition {
                replacement: Some(_),
                ..
            } | Self::UnknownFiles {
                replacement: Some(_),
                ..
            }
        )
    }

    pub(crate) fn shown(mut self) -> Self {
        if let Some(Some(replacement)) = self.replacement() {
            show(&mut replacement.files);
            replacement.folder = shown(&replacement.folder);
        }
        match &mut self {
            Self::NoAudio { other } => show(other),
            Self::Unreadable { files } => show_files(files),
            Self::UnreadableThere { folder, files } => {
                *folder = shown(folder);
                show_files(files);
            }
            Self::UnknownFiles { folder, .. }
            | Self::OtherEdition { folder, .. }
            | Self::Unfinished { folder, .. } => *folder = shown(folder),
            Self::Unclear {
                candidates,
                lengths,
                ..
            } => {
                show_candidates(candidates);
                show_lengths(lengths);
            }
            Self::WrongAlbum {
                album,
                artist,
                candidates,
                ..
            } => {
                show_candidates(candidates);
                show(album.as_mut_slice());
                show(artist.as_mut_slice());
            }
            Self::AlreadyThere { album, .. } => **album = album.clone().shown(),
            Self::OldKept { album, kept } => {
                **album = album.clone().shown();
                show(&mut kept.old);
            }
            Self::StillWriting { path } | Self::NameTaken { path } | Self::DiskAt { path, .. } => {
                *path = shown(path);
            }
            Self::Tagging { path, detail } => {
                (*path, *detail) = (shown(path), shown(detail));
            }
            _ => {}
        }
        self
    }
}
