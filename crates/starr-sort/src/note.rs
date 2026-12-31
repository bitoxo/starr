//! What Starr put into an album's folder, and what went to the bin last: one
//! small file per album in the workshop. By it an admin can take back what
//! was decided ([`crate::swap`]).
//!
//! It only ever says what was seen to happen: a file that was changed
//! meanwhile, or never got to its place, is not in it. The disk counts more:
//! whoever acts on a note looks at every file first.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::child::{ChildError, Tagger};
use crate::disk::{self, Disk};
use crate::library::is_audio;
use crate::report::{MissingTrack, Problem, Sorted};
use crate::run::{BIN, Folders, MAX_COVER, STAGED, WORKSHOP, is_there};
use crate::tags::Tags;

/// In the workshop.
const NOTES: &str = "albums";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Note {
    /// Another one after every change of the folder.
    pub run: Uuid,
    /// Below the music folder.
    pub folder: String,
    pub placed: Vec<Placed>,
    /// Which edition they are; unknown for files from before Starr.
    pub edition: Option<There>,
    pub binned: Option<Binned>,
    /// The last correction that was carried out, until there is another.
    #[serde(default)]
    pub last: Option<Last>,
    #[serde(default)]
    pub aside: Aside,
}

/// More audio that came along with some files, but has no track in the
/// edition they are now. In another one it can have.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Aside {
    /// Was in the folder.
    pub spare: Vec<InBin>,
    /// Checksums of what a sort left over. Where it is by now, others know.
    pub left: Vec<String>,
}

/// A file in its place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Placed {
    /// Below the album's folder.
    pub name: String,
    pub stamp: String,
    /// A checksum without the tags; of a cover, of all of it.
    pub audio: Option<String>,
    /// It was there before Starr put something in its place: only an admin's
    /// word on this very file moves it.
    #[serde(default)]
    pub own: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub came: Option<Came>,
}

/// What a file said of itself when it was delivered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Came {
    /// Below the folder of its delivery.
    pub path: String,
    pub tags: Tags,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct There {
    pub release: Uuid,
    pub expected: usize,
    pub missing: Vec<MissingTrack>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Binned {
    pub files: Vec<InBin>,
    pub edition: Option<There>,
    /// An admin did not want them there: they come back only on another word.
    pub refused: bool,
    /// It is the audio that is in the folder too, as another edition.
    #[serde(default)]
    pub same: bool,
    /// What was in the bin before that: files an admin did not call wrong.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<Box<Binned>>,
    #[serde(default)]
    pub aside: Aside,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct InBin {
    /// Below Starr's folder in the bin.
    pub path: String,
    /// What it was; the stamp is the one it has in the bin.
    pub was: Placed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Last {
    pub task: Uuid,
    pub corrected: Corrected,
}

/// What came of a correction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Corrected {
    /// Below the music folder.
    pub folder: String,
    /// Files that went to the bin, and those that came back.
    pub binned: usize,
    pub returned: usize,
    /// Files that changed at the last moment and stay, and files whose place
    /// was taken: those are still in the bin.
    pub kept: Vec<String>,
    /// What is there now, if it is known.
    pub edition: Option<There>,
}

/// What an admin can take back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holds {
    pub run: Uuid,
    /// Below the music folder.
    pub folder: String,
    /// Files Starr put there.
    pub placed: usize,
    pub bin: Option<HeldBin>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldBin {
    /// Since when; of the first of them.
    pub day: Option<NaiveDate>,
    pub files: Vec<String>,
    /// The same audio as in the folder, as another edition.
    pub same: bool,
}

/// What is noted of this album; `None` without a note, or with one nobody
/// can read.
#[must_use]
pub fn holds(folders: &Folders, album: Uuid) -> Option<Holds> {
    let note = read(&folders.music, album).ok()??;
    let bin = note.binned.map(|bin| HeldBin {
        day: bin.files.iter().filter_map(|file| day_of(&file.path)).min(),
        same: bin.same,
        files: bin.files.into_iter().map(|file| file.was.name).collect(),
    });
    Some(Holds {
        run: note.run,
        folder: note.folder,
        placed: note.placed.iter().filter(|file| !file.own).count(),
        bin,
    })
}

fn path(music: &Path, album: Uuid) -> PathBuf {
    music
        .join(WORKSHOP)
        .join(NOTES)
        .join(format!("{album}.json"))
}

/// `None` as well for one that leads out of the folders: others can write
/// there.
pub(crate) fn read(music: &Path, album: Uuid) -> io::Result<Option<Note>> {
    let text = match fs::read(path(music, album)) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        text => text?,
    };
    Ok(serde_json::from_slice(&text).ok().filter(Note::is_sane))
}

/// Whether there is a note, also one that [`read`] cannot read.
pub(crate) fn has_note(music: &Path, album: Uuid) -> io::Result<bool> {
    match fs::symlink_metadata(path(music, album)) {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
        found => found.map(|_| true),
    }
}

pub(crate) fn write(disk: &Disk, music: &Path, album: Uuid, note: &Note) -> io::Result<()> {
    let workshop = music.join(WORKSHOP);
    disk.create_folder(&workshop, NOTES)?;
    let path = path(music, album);
    let part = path.with_extension("part");
    disk.step()?;
    let mut file = File::create(&part)?;
    file.write_all(&serde_json::to_vec(note)?)?;
    file.sync_all()?;
    disk.step()?;
    fs::rename(&part, &path)?;
    disk.sync_folder(&workshop.join(NOTES))
}

impl Note {
    fn is_sane(&self) -> bool {
        disk::is_below(&self.folder)
            && self.placed.iter().all(|file| disk::is_below(&file.name))
            && self
                .in_bin()
                .all(|file| disk::is_below(&file.path) && disk::is_below(&file.was.name))
    }

    /// Everything that can still return.
    pub fn in_bin(&self) -> impl Iterator<Item = &InBin> {
        let bin = self.binned.iter();
        let bins = bin.flat_map(|bin| [Some(bin), bin.under.as_deref()]);
        let binned = bins.flatten();
        let spare = self.aside.spare.iter();
        spare.chain(binned.flat_map(|bin| bin.files.iter().chain(&bin.aside.spare)))
    }

    /// After a sort: `new` came, and `gone` went to the bin for them.
    pub fn after(
        before: Option<Self>,
        run: Uuid,
        sorted: &Sorted,
        new: Vec<Placed>,
        gone: Vec<InBin>,
    ) -> Self {
        // One about another folder says nothing of this one.
        let (mut placed, edition, binned, last, mut aside) = match before {
            Some(note) if note.folder == sorted.folder => (
                note.placed,
                note.edition,
                note.binned,
                note.last,
                note.aside,
            ),
            Some(note) => (Vec::new(), None, None, note.last, Aside::default()),
            None => (Vec::new(), None, None, None, Aside::default()),
        };
        // What was left of the old files goes with them.
        let went = if gone.is_empty() {
            Aside::default()
        } else {
            std::mem::take(&mut aside)
        };
        let left = sorted.seen.iter().filter(|file| file.track.is_none());
        for sum in left.filter_map(|file| file.audio.as_ref()) {
            if !aside.left.contains(sum) {
                aside.left.push(sum.clone());
            }
        }
        let is_new = |file: &Placed| new.iter().any(|new| new.name == file.name);
        placed.retain(|file| !is_new(file) && !gone.iter().any(|old| old.was.name == file.name));
        placed.extend(new);
        Self {
            run,
            folder: sorted.folder.clone(),
            placed,
            edition: Some(There {
                release: sorted.release,
                expected: sorted.expected,
                missing: sorted.missing.clone(),
            }),
            binned: Binned::new(gone, edition, false, went).or(binned),
            last,
            aside,
        }
    }

    /// The file it put there under this name, if it still is that one.
    pub fn placed(&self, name: &str, stamp: &str) -> Option<&Placed> {
        self.placed
            .iter()
            .find(|file| file.name == name && disk::is_moved(stamp, &file.stamp))
    }
}

impl Binned {
    pub fn new(
        files: Vec<InBin>,
        edition: Option<There>,
        refused: bool,
        aside: Aside,
    ) -> Option<Self> {
        (!files.is_empty()).then_some(Self {
            files,
            edition,
            refused,
            same: false,
            under: None,
            aside,
        })
    }
    /// Itself, or what was there before the same files became another edition.
    pub fn not_same(&self) -> Option<&Self> {
        if self.same {
            self.under.as_deref()
        } else {
            Some(self)
        }
    }
}

/// Of all that was in the folder once, what is not in there now: `gone` went
/// last. Of the same audio, the older ones are left out.
pub(crate) fn spare(old: Vec<InBin>, gone: &[InBin], placed: &[Placed]) -> Vec<InBin> {
    let mut there: HashMap<&str, usize> = HashMap::new();
    for sum in placed.iter().filter_map(|file| file.audio.as_deref()) {
        *there.entry(sum).or_default() += 1;
    }
    let mut spare: Vec<InBin> = old.into_iter().chain(gone.iter().cloned()).collect();
    spare.retain(|file| {
        let Some(sum) = file.was.audio.as_deref() else {
            return false;
        };
        match there.get_mut(sum) {
            Some(count) if *count > 0 => {
                *count -= 1;
                false
            }
            _ => is_audio(&file.was.name),
        }
    });
    spare
}

pub(crate) fn day_of(path: &str) -> Option<NaiveDate> {
    path.split('/').next()?.parse().ok()
}

/// Whether there is no such file: also if there is a folder or a link of that
/// name, and none follows a link here.
pub(crate) fn is_absent(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::InvalidInput
    ) || err.raw_os_error() == Some(Errno::LOOP.raw_os_error())
}

/// The checksum of a cover.
pub(crate) fn sum(bytes: &[u8]) -> String {
    let sum = Sha256::digest(bytes);
    sum.iter()
        .fold(String::new(), |text, byte| format!("{text}{byte:02x}"))
}

/// The checksum of an open file, as in [`Placed::audio`]; `None` for one
/// nobody can read.
pub(crate) fn sum_of(tagger: &Tagger, name: &str, file: File) -> Result<Option<String>, Problem> {
    if !is_audio(name) {
        let mut bytes = Vec::new();
        file.take(MAX_COVER as u64 + 1).read_to_end(&mut bytes)?;
        return Ok((bytes.len() <= MAX_COVER).then(|| sum(&bytes)));
    }
    match tagger.sum(file) {
        Ok(sum) => Ok(Some(sum)),
        Err(ChildError::Failed(detail)) => Err(Problem::Tagger { detail }),
        Err(_) => Ok(None),
    }
}

/// Those of `files` that this run put into the album's folder and that are
/// still the same: a place can have been taken, or somebody was faster.
///
/// A network share can set a file's time after Starr looked at it. So where
/// only that differs, the audio decides; no other file is read. The stamp
/// stays as it was, since somebody may have changed the tags: without a
/// question, only a file whose stamp fits is replaced.
pub(crate) fn in_place(
    folders: &Folders,
    tagger: &Tagger,
    run: &Path,
    folder: &str,
    files: &[Placed],
) -> io::Result<Vec<Placed>> {
    let mut there = Vec::new();
    for file in files {
        // Something else has its place.
        if is_there(&run.join(STAGED).join(&file.name))? {
            continue;
        }
        let path = format!("{folder}/{}", file.name);
        let (open, stamp) = match disk::open_below(&folders.music, &path) {
            Ok(found) => found,
            Err(err) if is_absent(&err) => continue,
            Err(err) => return Err(err),
        };
        let is_same = disk::is_moved(&stamp, &file.stamp)
            || file.audio.is_some()
                && disk::is_as_large(&stamp, &file.stamp)
                && sum_of(tagger, &file.name, open).map_err(io::Error::other)? == file.audio;
        if is_same {
            there.push(file.clone());
        }
    }
    Ok(there)
}

/// Where a run put this file in the bin: it can have taken several days.
/// `None` if it is not there.
pub(crate) fn in_bin(
    folders: &Folders,
    run: &str,
    folder: &str,
    file: &str,
) -> io::Result<Option<InBin>> {
    let root = folders.bin.join(BIN);
    for day in fs::read_dir(&root)? {
        let day = day?;
        let Some(name) = day.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if day_of(&name).is_none() {
            continue;
        }
        let path = format!("{name}/{run}/{folder}/{file}");
        match disk::open_below(&root, &path) {
            Ok((_, stamp)) => {
                let was = Placed {
                    name: file.to_owned(),
                    stamp,
                    audio: None,
                    own: true,
                    came: None,
                };
                return Ok(Some(InBin { path, was }));
            }
            Err(err) if is_absent(&err) => {}
            Err(err) => return Err(err),
        }
    }
    Ok(None)
}
