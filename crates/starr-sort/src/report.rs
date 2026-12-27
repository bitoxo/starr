//! What became of a delivery: codes and facts, no sentences. Whoever shows
//! them has the words, in the reader's language.

use std::io;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::choose::{Candidate, Sure, Unclear};
use crate::names::shown;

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
    /// Tracks in the folder now, of how many.
    pub there: usize,
    pub expected: usize,
    pub missing: Vec<MissingTrack>,
    /// What stays in the delivered folder: everything that is not in the
    /// album now. `None`: it could not be looked at.
    pub left: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingTrack {
    pub disc: u32,
    pub position: u32,
    pub title: String,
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
    },
    #[error("another album")]
    WrongAlbum {
        album: Option<String>,
        artist: Option<String>,
        release_group: Option<Uuid>,
    },
    /// Nothing new. Without a replace order, the files stay where they are.
    #[error("all of it is there already")]
    AlreadyThere { album: Box<Sorted> },
    /// The music folder holds another edition; `there` is unknown when its
    /// files name none or several. A replace order solves it.
    #[error("another edition is there")]
    OtherEdition {
        folder: String,
        there: Option<Uuid>,
        delivered: Uuid,
    },
    /// Replacing would leave the album with fewer tracks than it needs.
    #[error("the new version is incomplete")]
    Incomplete { missing: Vec<MissingTrack> },
    /// Audio without IDs lies where the album belongs. A replace order
    /// solves it.
    #[error("unknown audio files are in the way")]
    UnknownFiles { folder: String },
    /// Files in the music folder could not be read. They may be good: they
    /// are never replaced.
    #[error("files in the music folder cannot be read")]
    UnreadableThere { folder: String, files: Vec<BadFile> },
    #[error("a file or folder of that name is there")]
    NameTaken { path: String },
    /// The delivery was changed while it was read.
    #[error("the delivery is still being written")]
    StillWriting { path: String },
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

impl Sorted {
    pub(crate) fn shown(mut self) -> Self {
        show(&mut self.replaced);
        show(self.left.as_deref_mut().unwrap_or_default());
        self
    }
}

impl Problem {
    pub(crate) fn shown(mut self) -> Self {
        match &mut self {
            Self::NoAudio { other } => show(other),
            Self::Unreadable { files } => show_files(files),
            Self::UnreadableThere { folder, files } => {
                *folder = shown(folder);
                show_files(files);
            }
            Self::UnknownFiles { folder }
            | Self::OtherEdition { folder, .. }
            | Self::Unfinished { folder, .. } => *folder = shown(folder),
            Self::Unclear { candidates, .. } => {
                for candidate in candidates {
                    show(&mut candidate.without_track);
                }
            }
            Self::WrongAlbum { album, artist, .. } => {
                show(album.as_mut_slice());
                show(artist.as_mut_slice());
            }
            Self::AlreadyThere { album } => **album = album.clone().shown(),
            Self::StillWriting { path } | Self::NameTaken { path } => *path = shown(path),
            Self::Tagging { path, detail } => {
                (*path, *detail) = (shown(path), shown(detail));
            }
            _ => {}
        }
        self
    }
}
