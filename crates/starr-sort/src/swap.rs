//! Takes back what was decided about an album: what Starr put into its
//! folder goes to the bin, and what went to the bin for it returns.
//!
//! As in a sort ([`crate::run`]), all is prepared on copies first, and a
//! journal says what is left to do from the first move on. What returns is
//! copied, and stays in the bin until it is old: so whatever happens here,
//! no file is ever without a place. The copies are of today, by which music
//! servers see that they are new.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::child::Tagger;
use crate::clues::{AudioFile, Clues};
use crate::disk::{self, Disk, ListError};
use crate::library::is_audio;
use crate::names::key;
use crate::note::{self, Aside, Binned, Corrected, InBin, Last, Note, Placed};
use crate::report::Problem;
use crate::run::{
    BIN, BIN_DONE, Folders, Leaving, Lock, STAGED, WORKSHOP, Workplace, check, clear_run, detail,
    has_begun, is_there, lock, note_kept, to_bin,
};

/// What an admin said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    /// The files are another album. What an admin did not want before, or
    /// what was there before Starr, is not touched.
    Wrong,
    /// Those from before shall be there again, whatever they are.
    PutBack,
}

/// An admin's word that is to be carried out.
#[derive(Debug, Clone, Copy)]
pub struct Correction {
    /// Its number: it is carried out once.
    pub task: Uuid,
    pub album: Uuid,
    /// The state of the folder the admin meant ([`note::Holds::run`]).
    pub run: Uuid,
    pub word: Word,
}

/// Why nothing was moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The folder is not as the admin saw it, or somebody changed a file.
    Changed,
    /// What should return is no longer in the bin, or there is nothing that
    /// could be moved.
    Gone,
    /// Another file has the name of one that should return.
    NameTaken,
    /// Audio is in the folder that Starr did not put there.
    OwnFiles,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Uncorrected {
    Refused(Refused),
    /// It can go well later.
    Problem(Problem),
}

impl From<Problem> for Uncorrected {
    fn from(problem: Problem) -> Self {
        Self::Problem(problem)
    }
}

impl From<io::Error> for Uncorrected {
    fn from(err: io::Error) -> Self {
        Self::Problem(err.into())
    }
}

/// The journal of a swap. An older sorter cannot read it and stops there,
/// with all files in the bin or in their places.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Swap {
    /// The name tells it from the journal of a run.
    #[serde(rename = "swap")]
    pub task: Task,
    album: Uuid,
    folder: String,
    /// The run's folder in the bin.
    bin: String,
    leaving: Vec<Placed>,
    /// Path and stamp of these when all was looked at.
    stamps: Vec<(String, String)>,
    /// With the stamps of the copies.
    pub returning: Vec<Placed>,
    /// The folder's next state, but for what these two bring.
    next: Note,
    /// Of what returns.
    #[serde(default)]
    pub edition: Option<note::There>,
    /// It is the audio of what leaves.
    #[serde(default)]
    pub same: bool,
    /// What goes into the bin along with what leaves.
    #[serde(default)]
    aside: Aside,
    /// For files of the same audio: what was in the bin before them.
    #[serde(default)]
    under: Option<Box<Binned>>,
}

/// Which word of an admin it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Task {
    /// The [`Correction::task`].
    Returns(Uuid),
    /// The [`crate::Chosen::task`]. A sorter that knows no other editions
    /// cannot read this, and what it would forget stays known.
    Relabels { relabels: Uuid },
}

impl Task {
    fn number(self) -> Uuid {
        match self {
            Self::Returns(task) | Self::Relabels { relabels: task } => task,
        }
    }
}

impl Swap {
    pub fn read(journal: &[u8]) -> Option<Self> {
        let read: Option<Self> = serde_json::from_slice(journal).ok();
        read.filter(Self::is_sane)
    }

    /// Only names below the folders: others can write there.
    fn is_sane(&self) -> bool {
        let files = self.leaving.iter().chain(&self.returning);
        disk::is_below(&self.folder)
            && !self.bin.is_empty()
            && self.bin.bytes().all(|byte| byte.is_ascii_alphanumeric())
            && files.into_iter().all(|file| disk::is_below(&file.name))
    }

    fn names(&self) -> Vec<String> {
        self.leaving.iter().map(|file| file.name.clone()).collect()
    }
}

/// Carries out an admin's word. Once it is, asking again gives the same
/// answer until there is another. `still` is asked right before the first
/// file is moved.
pub fn correct(
    correction: Correction,
    folders: &Folders,
    tagger: &Tagger,
    today: NaiveDate,
    still: &dyn Fn() -> bool,
) -> Result<Corrected, Uncorrected> {
    correct_on(&Disk::real(), correction, folders, tagger, today, still)
}

pub(crate) fn correct_on(
    disk: &Disk,
    correction: Correction,
    folders: &Folders,
    tagger: &Tagger,
    today: NaiveDate,
    still: &dyn Fn() -> bool,
) -> Result<Corrected, Uncorrected> {
    let Correction { album, run, .. } = correction;
    let (_lock, note) = match open(
        disk,
        folders,
        tagger,
        album,
        run,
        Some(correction.task),
        today,
    )? {
        Opened::Note(lock, note) => (lock, *note),
        Opened::Done(corrected) => return Ok(corrected),
    };
    Job::run(disk, folders, tagger, album, note, today, |job| {
        job.prepare(correction, still)
    })
}

/// An album whose files nobody else moves while the lock is held.
pub(crate) enum Opened {
    Note(Lock, Box<Note>),
    /// This was carried out before.
    Done(Corrected),
}

/// Finishes what earlier runs left, and sees whether the folder is as the
/// admin saw it.
pub(crate) fn open(
    disk: &Disk,
    folders: &Folders,
    tagger: &Tagger,
    album: Uuid,
    run: Uuid,
    task: Option<Uuid>,
    today: NaiveDate,
) -> Result<Opened, Uncorrected> {
    let workshop = folders.music.join(WORKSHOP);
    check(folders)?;
    let lock = lock(&workshop)?;
    let stuck = crate::run::recover(disk, &workshop, folders, tagger, today)?;
    if let Some((_, problem)) = stuck.into_iter().find(|(id, _)| *id == album) {
        return Err(problem.into());
    }
    let Some(note) = note::read(&folders.music, album)? else {
        return Err(Uncorrected::Refused(Refused::Changed));
    };
    if let Some(last) = &note.last
        && Some(last.task) == task
    {
        return Ok(Opened::Done(last.corrected.clone()));
    }
    if note.run != run {
        return Err(Uncorrected::Refused(Refused::Changed));
    }
    Ok(Opened::Note(lock, Box::new(note)))
}

pub(crate) struct Job<'a> {
    pub at: Workplace<'a>,
    pub tagger: &'a Tagger,
    pub album: Uuid,
    pub note: Note,
}

impl Job<'_> {
    /// Prepares a swap in a folder of its own and moves the files.
    pub fn run(
        disk: &Disk,
        folders: &Folders,
        tagger: &Tagger,
        album: Uuid,
        note: Note,
        today: NaiveDate,
        prepare: impl FnOnce(&Job) -> Result<Swap, Uncorrected>,
    ) -> Result<Corrected, Uncorrected> {
        let run = folders
            .music
            .join(WORKSHOP)
            .join(Uuid::new_v4().to_string());
        let job = Job {
            at: Workplace {
                disk,
                folders,
                run: &run,
            },
            tagger,
            album,
            note,
        };
        match prepare(&job) {
            Ok(swap) => finish(disk, folders, tagger, &run, &swap, today, false),
            Err(err) => {
                // The journal may be there although writing it reported an
                // error.
                let _ = clear_run(disk, &run);
                Err(err)
            }
        }
    }

    /// Looks at every file, copies those that return and writes the journal.
    /// Changes nothing outside of the run's folder.
    fn prepare(
        &self,
        Correction { task, word, .. }: Correction,
        still: &dyn Fn() -> bool,
    ) -> Result<Swap, Uncorrected> {
        let note = &self.note;
        let binned = note.binned.as_ref();
        // Only the audio went when it became another edition.
        let same = word == Word::PutBack && binned.is_some_and(|bin| bin.same);
        let (go, stay): (Vec<_>, Vec<_>) =
            (note.placed.iter().cloned()).partition(|file| match word {
                Word::PutBack => !same || is_audio(&file.name),
                Word::Wrong => !file.own,
            });
        let (mut leaving, mut stamps) = (Vec::new(), Vec::new());
        for file in go {
            if let Some(stamp) = self.is_there_still(&file)? {
                stamps.push((file.name.clone(), stamp));
                leaving.push(file);
            }
        }
        if leaving.len() + stay.len() < note.placed.len() && self.is_elsewhere()? {
            return Err(Uncorrected::Refused(Refused::Changed));
        }
        // The same files as another edition are as wrong.
        let binned = match word {
            Word::Wrong => binned.and_then(|bin| bin.not_same()),
            Word::PutBack => binned,
        };
        // Old files that are not all there any more keep no wrong ones in
        // place, and a part of them does not return.
        let binned = binned.filter(|bin| {
            word == Word::PutBack || !bin.refused && bin.files.iter().all(|f| self.is_in_bin(f))
        });
        if word == Word::PutBack && binned.is_none() || leaving.is_empty() && binned.is_none() {
            return Err(Uncorrected::Refused(Refused::Gone));
        }
        let back: &[InBin] = binned.map_or(&[], |bin| &bin.files);
        let size = self.look_at(back, &leaving)?;

        let names: Vec<String> = leaving.iter().map(|file| file.name.clone()).collect();
        self.at.check_target(&note.folder, &names, size)?;
        let mut returning = Vec::new();
        for file in back {
            returning.push(self.copy(file)?);
        }
        // All folders of the copies, up to the one that holds them all.
        let staged = self.at.run.join(STAGED);
        let paths: Vec<PathBuf> = returning.iter().map(|f| staged.join(&f.name)).collect();
        let above = paths.iter().flat_map(|path| path.ancestors().skip(1));
        let folders: HashSet<&Path> = above.filter(|path| path.starts_with(&staged)).collect();
        for folder in folders {
            self.at.disk.sync_folder(folder)?;
        }
        let mut swap = Swap {
            task: Task::Returns(task),
            returning,
            edition: binned.and_then(|bin| bin.edition.clone()),
            same,
            ..self.swap(leaving, stamps, stay)
        };
        if !same {
            // Each set of files has its own.
            let comes = binned.map_or_default(|bin| bin.aside.clone());
            swap.aside = std::mem::replace(&mut swap.next.aside, comes);
            swap.under = None;
        }
        self.begin(swap, still)
    }

    /// A swap in which these files leave and nothing returns yet.
    pub fn swap(
        &self,
        leaving: Vec<Placed>,
        stamps: Vec<(String, String)>,
        stay: Vec<Placed>,
    ) -> Swap {
        let note = &self.note;
        let number = Uuid::new_v4().simple().to_string();
        let under = note.binned.as_ref().and_then(Binned::not_same);
        Swap {
            task: Task::Returns(Uuid::nil()),
            album: self.album,
            folder: note.folder.clone(),
            bin: number[..8].to_owned(),
            leaving,
            stamps,
            returning: Vec::new(),
            next: Note {
                run: Uuid::new_v4(),
                folder: note.folder.clone(),
                placed: stay,
                // Of what is there now: it goes along into the bin.
                edition: note.edition.clone(),
                binned: None,
                last: None,
                aside: note.aside.clone(),
            },
            edition: None,
            same: false,
            aside: Aside::default(),
            under: under.cloned().map(Box::new),
        }
    }

    /// Writes the journal, if the admin and the files are still the same:
    /// making copies took its time.
    pub fn begin(&self, swap: Swap, still: &dyn Fn() -> bool) -> Result<Swap, Uncorrected> {
        if !still() {
            return Err(Problem::Withdrawn.into());
        }
        let (disk, music) = (self.at.disk, &self.at.folders.music);
        for (name, stamp) in &swap.stamps {
            match disk::open_below(music, &format!("{}/{name}", swap.folder)) {
                Ok((_, now)) if now == *stamp => {}
                Err(err) if !note::is_absent(&err) => return Err(err.into()),
                _ => return Err(Uncorrected::Refused(Refused::Changed)),
            }
        }
        let text = serde_json::to_vec(&swap).map_err(io::Error::other)?;
        self.at.begin(&text)?;
        disk.sync_folder(&music.join(WORKSHOP))?;
        Ok(swap)
    }

    fn is_in_bin(&self, file: &InBin) -> bool {
        let found = disk::open_below(&self.at.folders.bin.join(BIN), &file.path);
        !found.is_err_and(|err| note::is_absent(&err))
    }

    /// The stamp a file of the note has now, if it is there; refused if it is
    /// another one by now. Other tags make no other file.
    pub fn is_there_still(&self, file: &Placed) -> Result<Option<String>, Uncorrected> {
        let path = format!("{}/{}", self.note.folder, file.name);
        let (open, stamp) = match disk::open_below(&self.at.folders.music, &path) {
            Ok(found) => found,
            Err(err) if note::is_absent(&err) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        self.is_same(file, open, &stamp)?;
        Ok(Some(stamp))
    }

    pub fn is_same(&self, file: &Placed, open: File, stamp: &str) -> Result<(), Uncorrected> {
        if disk::is_moved(stamp, &file.stamp)
            || file.audio.is_some() && self.sum(&file.name, open)? == file.audio
        {
            return Ok(());
        }
        Err(Uncorrected::Refused(Refused::Changed))
    }

    /// `None` for a file nobody can read.
    pub fn sum(&self, name: &str, file: File) -> Result<Option<String>, Uncorrected> {
        Ok(note::sum_of(self.tagger, name, file)?)
    }

    /// Files of the note are gone. Nothing is lost by that; but if there is
    /// other music in the folder, or the album in another one, somebody gave
    /// them other names, and what returned would lie beside them.
    pub fn is_elsewhere(&self) -> Result<bool, Uncorrected> {
        let (music, folder) = (&self.at.folders.music, &self.note.folder);
        let known: HashSet<&str> = self.note.placed.iter().map(|f| f.name.as_str()).collect();
        let list = |folder: &str| match disk::list_below(music, folder) {
            Ok(listing) => Ok(Some(listing)),
            Err(ListError::Io(err)) if note::is_absent(&err) => Ok(None),
            // Nobody can say what is there.
            Err(ListError::TooMuch) => Err(Uncorrected::Refused(Refused::Changed)),
            Err(ListError::Io(err)) => Err(err.into()),
        };
        if let Some(found) = list(folder)? {
            let mut audio = found.files.iter().filter(|file| is_audio(&file.path));
            if audio.any(|file| !known.contains(file.path.as_str())) {
                return Ok(true);
            }
        }
        let Some((artist, own)) = folder.rsplit_once('/') else {
            return Ok(false);
        };
        let beside = match fs::read_dir(music.join(artist)) {
            Err(err) if note::is_absent(&err) => return Ok(false),
            beside => beside?,
        };
        for entry in beside {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name == own || !entry.file_type()?.is_dir() {
                continue;
            }
            let other = format!("{artist}/{name}");
            let Some(found) = list(&other)? else { continue };
            for file in found.files.iter().filter(|file| is_audio(&file.path)) {
                let (open, _) = disk::open_below(music, &format!("{other}/{}", file.path))?;
                if let Ok(facts) = self.tagger.read(open) {
                    let path = file.path.clone();
                    let clues = Clues::new(&AudioFile { path, facts });
                    if clues.release_group == Some(self.album) {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    /// Whether all that shall return is in the bin and has a place; returns
    /// its size.
    fn look_at(&self, back: &[InBin], leaving: &[Placed]) -> Result<u64, Uncorrected> {
        let folders = self.at.folders;
        // As a file system without case takes them.
        let free: HashSet<String> = leaving.iter().map(|f| key(&f.name)).collect();
        let mut size = 0;
        for file in back {
            let (open, stamp) = match disk::open_below(&folders.bin.join(BIN), &file.path) {
                Ok(found) => found,
                Err(err) if note::is_absent(&err) => {
                    return Err(Uncorrected::Refused(Refused::Gone));
                }
                Err(err) => return Err(err.into()),
            };
            size += open.metadata()?.len();
            self.is_same(&file.was, open, &stamp)?;
            let place = folders.music.join(&self.note.folder).join(&file.was.name);
            let taken = match is_there(&place) {
                // A file where a folder has to be.
                Err(err) if err.kind() == ErrorKind::NotADirectory => true,
                taken => taken?,
            };
            if taken && !free.contains(&key(&file.was.name)) {
                return Err(Uncorrected::Refused(Refused::NameTaken));
            }
        }
        Ok(size)
    }

    /// A copy of a file in the bin, ready to be put into its place.
    fn copy(&self, file: &InBin) -> Result<Placed, Uncorrected> {
        let (disk, name) = (self.at.disk, &file.was.name);
        let bin = self.at.folders.bin.join(BIN);
        disk.step()?;
        let staged = self.at.run.join(STAGED).join(name);
        if let Some(above) = staged.parent() {
            fs::create_dir_all(above)?;
        }
        disk.step()?;
        let (mut from, stamp) = disk::open_below(&bin, &file.path)?;
        let mut to = File::create_new(&staged)?;
        io::copy(&mut from, &mut to)?;
        to.sync_all()?;
        drop(to);
        if disk::stamp_of(&from)? != stamp {
            return Err(Uncorrected::Refused(Refused::Changed));
        }
        let audio = match &file.was.audio {
            Some(audio) => Some(audio.clone()),
            None => self.sum(name, File::open(&staged)?)?,
        };
        Ok(Placed {
            name: name.clone(),
            stamp: self.at.settle(&staged)?,
            audio,
            own: file.was.own,
            came: file.was.came.clone(),
        })
    }
}

/// Finishes a swap that an earlier run began; one that had not moved a file
/// yet is given up, and the admin's word is carried out anew. Returns the
/// album if neither can be done.
pub(crate) fn recover(
    disk: &Disk,
    folders: &Folders,
    tagger: &Tagger,
    run: &Path,
    swap: &Swap,
    today: NaiveDate,
) -> Result<Option<(Uuid, Problem)>, Problem> {
    let names = swap.names();
    // Where nothing goes, nothing tells whether something returned already.
    let begun = names.is_empty()
        || match has_begun(folders, run, &swap.leaving(&names)) {
            Ok(begun) => begun,
            Err(err) => {
                let detail = format!("the bin cannot be read: {}", err.kind());
                let folder = swap.folder.clone();
                return Ok(Some((swap.album, Problem::Unfinished { folder, detail })));
            }
        };
    if !begun {
        clear_run(disk, run)?;
        return Ok(None);
    }
    Ok(
        match finish(disk, folders, tagger, run, swap, today, true) {
            Err(Uncorrected::Problem(problem)) => Some((swap.album, problem)),
            _ => None,
        },
    )
}

impl Swap {
    fn leaving<'a>(&'a self, names: &'a [String]) -> Leaving<'a> {
        Leaving {
            folder: &self.folder,
            files: names,
            stamps: &self.stamps,
            bin: &self.bin,
        }
    }
}

/// Moves the files. Each step looks whether it was done before.
fn finish(
    disk: &Disk,
    folders: &Folders,
    tagger: &Tagger,
    run: &Path,
    swap: &Swap,
    today: NaiveDate,
    begun: bool,
) -> Result<Corrected, Uncorrected> {
    let unfinished = |err: io::Error| Problem::Unfinished {
        folder: swap.folder.clone(),
        detail: detail(&err),
    };
    let names = swap.names();
    let bin_done = run.join(BIN_DONE);
    let stayed = if names.is_empty() {
        Ok(Some(Vec::new()))
    } else if is_there(&bin_done).map_err(unfinished)? {
        fs::read(&bin_done).and_then(|text| Ok(Some(serde_json::from_slice(&text)?)))
    } else {
        let leaving = swap.leaving(&names);
        to_bin(disk, folders, run, &leaving, today, begun).and_then(|stayed| {
            if let Some(stayed) = &stayed {
                note_kept(disk, run, &bin_done, stayed)?;
            }
            Ok(stayed)
        })
    };
    let stayed: Option<Vec<String>> = stayed.map_err(unfinished)?;
    let Some(stayed) = stayed else {
        clear_run(disk, run).map_err(unfinished)?;
        return Err(Uncorrected::Refused(Refused::Changed));
    };
    place(disk, folders, run, swap).map_err(unfinished)?;
    let corrected = take_note(disk, folders, tagger, run, swap, stayed).map_err(unfinished)?;
    clear_run(disk, run).map_err(unfinished)?;
    Ok(corrected)
}

/// Puts what returns into its place, never over anything.
fn place(disk: &Disk, folders: &Folders, run: &Path, swap: &Swap) -> io::Result<()> {
    let mut changed: Vec<PathBuf> = Vec::new();
    for file in &swap.returning {
        let staged = run.join(STAGED).join(&file.name);
        let to = format!("{}/{}", swap.folder, file.name);
        let Some((above, _)) = to.rsplit_once('/') else {
            continue;
        };
        changed.push(folders.music.join(above));
        if !is_there(&staged)? {
            continue;
        }
        let placed = disk
            .create_folder(&folders.music, above)
            .and_then(|()| disk.rename_new(&staged, &folders.music.join(&to)));
        match placed {
            // It is still in the bin.
            Err(err)
                if matches!(
                    err.kind(),
                    ErrorKind::AlreadyExists | ErrorKind::NotADirectory
                ) => {}
            result => result?,
        }
    }
    changed.push(folders.music.join(&swap.folder));
    changed.sort();
    changed.dedup();
    for folder in changed {
        match disk.sync_folder(&folder) {
            Err(err) if note::is_absent(&err) => {}
            result => result?,
        }
    }
    Ok(())
}

/// Notes what is there now and what went, by what is seen on the disks.
fn take_note(
    disk: &Disk,
    folders: &Folders,
    tagger: &Tagger,
    run: &Path,
    swap: &Swap,
    mut kept: Vec<String>,
) -> io::Result<Corrected> {
    if let Some(note) = note::read(&folders.music, swap.album)?
        && note.run == swap.next.run
        && let Some(last) = note.last
    {
        return Ok(last.corrected);
    }
    let returned = note::in_place(folders, tagger, run, &swap.folder, &swap.returning)?;
    let mut gone = Vec::new();
    for file in swap.leaving.iter().filter(|f| !kept.contains(&f.name)) {
        if let Some(found) = note::in_bin(folders, &swap.bin, &swap.folder, &file.name)? {
            gone.push(InBin {
                was: Placed {
                    stamp: found.was.stamp,
                    ..file.clone()
                },
                ..found
            });
        }
    }
    for file in &swap.returning {
        let is_there = returned.iter().any(|there| there.name == file.name);
        if !is_there && !kept.contains(&file.name) {
            kept.push(file.name.clone());
        }
    }
    let corrected = Corrected {
        folder: swap.folder.clone(),
        binned: gone.len(),
        returned: returned.len(),
        edition: swap.edition.clone().filter(|_| kept.is_empty()),
        kept,
    };
    let mut note = swap.next.clone();
    let went = std::mem::replace(&mut note.edition, corrected.edition.clone());
    note.placed.extend(returned);
    if swap.same {
        let old = std::mem::take(&mut note.aside.spare);
        note.aside.spare = note::spare(old, &gone, &note.placed);
    }
    note.binned = Binned::new(gone, went, true, swap.aside.clone()).map(|bin| Binned {
        same: swap.same,
        under: swap.under.clone(),
        ..bin
    });
    note.last = Some(Last {
        task: swap.task.number(),
        corrected: corrected.clone(),
    });
    note::write(disk, &folders.music, swap.album, &note)?;
    Ok(corrected)
}
