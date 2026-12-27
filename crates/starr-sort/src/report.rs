//! What became of a delivery: codes and facts, no sentences. Whoever shows
//! them has the words, in the reader's language.

use std::io;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::choose::{Candidate, Sure, Unclear};

/// The album as it now lies in the music folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sorted {
    /// Below the music folder: `Artist/Album (Year)`.
    pub folder: String,
    pub release: Uuid,
    pub sure: Sure,
    /// Tracks this delivery brought.
    pub added: usize,
    /// Files that went to the bin for them.
    pub replaced: usize,
    /// Tracks in the folder now, of how many.
    pub there: usize,
    pub expected: usize,
    pub missing: Vec<MissingTrack>,
    /// What stays in the delivered folder: files nobody understood, and
    /// tracks that were there already.
    pub left: Vec<String>,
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
/// music folder, except after [`Problem::Unfinished`].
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
