//! Carries a delivery into the music folder.
//!
//! Everything is prepared on copies in `.starr-sort/<run>/` inside the music
//! folder, so that the last step is a rename. A crash before the journal is
//! written leaves the old state, and the next run deletes the copies. A
//! crash after it leaves work the next run finishes: every step of
//! [`commit`] can be done twice, and the journal is the first thing to go
//! when all is done.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use chrono::{Datelike, Days, NaiveDate};
use rustix::fs::{FlockOperation, flock};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::album::{Album, Edition};
use crate::child::{ChildError, Tagger};
use crate::choose::{Choice, Fit, Wishes, choose, is_worse};
use crate::clues::{AudioFile, Clues};
use crate::disk::{self, Disk, Entry, ListError, Listing};
use crate::library::{find, is_audio};
use crate::names::key;
use crate::note::{self, Came, Note, Placed};
use crate::old::{Kept, Old, WhyKept};
use crate::plan::{self, Plan, Shelf, is_cover, plan};
use crate::report::{
    BadFile, BadReason, MissingTrack, Problem, Replacement, Seen, SeenTrack, Sorted, show_seen,
};
use crate::swap::{self, Swap};
use crate::tags::Tags;

/// Below the music folder. The dot hides it from music servers.
pub(crate) const WORKSHOP: &str = ".starr-sort";
pub(crate) const JOURNAL: &str = "journal.json";
/// The album as it will be, below the run's folder.
pub(crate) const STAGED: &str = "album";
/// Exists once all old files are in the bin; lists those that are not.
pub(crate) const BIN_DONE: &str = "bin-done";
/// Exists as soon as the original of a copy in the bin may be deleted.
const DELETING: &str = "deleting";

const MAX_AUDIO_FILES: usize = 1_000;
const MAX_FILE: u64 = 4 * 1024 * 1024 * 1024;
/// These formats are held in memory while their tags are written.
const MAX_FILE_IN_MEMORY: u64 = 1024 * 1024 * 1024;
const MAX_DELIVERY: u64 = 100 * 1024 * 1024 * 1024;
pub(crate) const MAX_COVER: usize = 10 * 1024 * 1024;
/// Stays free: other programs use the disk too.
const KEEP_FREE: u64 = 1024 * 1024 * 1024;
/// Starr's own folder in the bin: all in it may be deleted.
pub(crate) const BIN: &str = "starr-bin";
/// Marks a delivery as finished; no part of it.
const MARK: &str = ".done";
/// How long replaced files stay in the bin.
const BIN_DAYS: u64 = 30;
/// An empty file that is moved to see whether the real ones can be; in the
/// bin a folder of them. The next run there clears up one that a crash left.
const PROBE: &str = ".starr-probe";
/// The folder in the incoming folder for what the admin puts there.
pub const OWN: &str = "own";
/// Before it, a clock is wrong: Starr is younger.
const FIRST_YEAR: i32 = 2025;

/// One delivery and what is known about it.
#[derive(Debug, Clone)]
pub struct Order {
    pub id: Uuid,
    /// The delivered folder: directly in [`Folders::incoming`], or in
    /// [`OWN`] there.
    pub folder: String,
    /// Tells this delivery from an earlier one in the same folder: what is
    /// remembered of that one is no answer for this one.
    pub delivery: String,
    pub album: Album,
    /// `chosen` is the admin's answer to [`Problem::Unclear`]: the release of
    /// one of its candidates.
    pub wishes: Wishes,
    /// JPEG or PNG, for a delivery without a `cover.jpg` of its own.
    pub cover: Option<Vec<u8>>,
    /// The [`Replacement::token`] the admin agreed to. Any other than the one
    /// that would be offered now is refused, with the new offer.
    pub replace: Option<String>,
    /// The [`Listing::look`] of the folder that all of this was decided for.
    /// Another one is [`Problem::StillWriting`].
    pub look: Option<u64>,
    /// Files that were not wanted for this album before.
    pub rejected: Vec<Rejected>,
    /// The checksums of the files the admin meant; any others are
    /// [`Problem::OtherFiles`].
    pub only: Option<Vec<String>>,
    /// The admin's word that files Starr put there may go for these.
    pub instead: Option<Instead>,
    /// Leave to decide about old files without a question: whether they go
    /// for these, or stay because they are the whole album. The kinds of all
    /// music servers that must not lose anything by it; without any, no old
    /// file goes. `None`: every old file is asked about.
    ///
    /// Only for files as a service brought them, with no word of an admin on
    /// them or the old ones.
    pub decide: Option<Vec<String>>,
}

/// Files known by what is heard of them ([`Seen::audio`]), whatever their
/// names and tags are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rejected {
    pub audio: Vec<String>,
    /// Already some of them are not wanted, unless they are a whole edition.
    /// Else it is all of them and no other.
    pub some: bool,
}

/// Leave to replace what [`crate::holds`] names, without another question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Instead {
    /// Of exactly this state of the folder.
    pub run: Uuid,
    /// Also by files of a lower quality. Without it, those that are not
    /// better are [`Problem::NotBetter`].
    pub worse: bool,
}

/// None of them may lie in another one.
#[derive(Debug, Clone)]
pub struct Folders {
    /// Holds one folder per delivery.
    pub incoming: PathBuf,
    pub music: PathBuf,
    /// Must not be a folder the music servers read.
    pub bin: PathBuf,
}

/// Prepares the music folder and the bin, which must exist. To be called when
/// the admin sets the folders, never before a [`sort`]: that one refuses to
/// work where this was not done, as a folder that is not mounted looks like
/// an empty one.
pub fn set_up(folders: &Folders) -> Result<(), Problem> {
    check_apart(folders)?;
    for folder in [folders.music.join(WORKSHOP), folders.bin.join(BIN)] {
        match fs::create_dir(&folder) {
            Err(err) if err.kind() == ErrorKind::AlreadyExists => check_set_up(&folder)?,
            Err(err) if err.kind() == ErrorKind::NotFound => return Err(Problem::NotSetUp),
            result => result?,
        }
    }
    Ok(())
}

/// Whether [`set_up`] was called for these folders and all are mounted: what
/// [`sort`] would refuse to work with, asked before there is anything to sort.
pub fn check(folders: &Folders) -> Result<(), Problem> {
    check_apart(folders)?;
    check_set_up(&folders.music.join(WORKSHOP))?;
    check_set_up(&folders.bin.join(BIN))
}

pub(crate) fn check_set_up(folder: &Path) -> Result<(), Problem> {
    match fs::symlink_metadata(folder) {
        Ok(found) if found.is_dir() => Ok(()),
        Err(err) if err.kind() != ErrorKind::NotFound => Err(err.into()),
        _ => Err(Problem::NotSetUp),
    }
}

/// By what they are, not by their paths: one folder can be mounted twice.
fn check_apart(folders: &Folders) -> Result<(), Problem> {
    let same = |a: &Path, b: &Path| {
        let of = |path| fs::metadata(path).map(|found| (found.dev(), found.ino()));
        a == b || matches!((of(a), of(b)), (Ok(a), Ok(b)) if a == b && a.1 != 0)
    };
    let all = [&folders.incoming, &folders.music, &folders.bin];
    for inner in all {
        let real = inner.canonicalize().unwrap_or_else(|_| inner.clone());
        for outer in all.into_iter().filter(|&outer| !std::ptr::eq(outer, inner)) {
            if real.ancestors().any(|above| same(above, outer)) {
                return Err(Problem::FoldersOverlap);
            }
        }
    }
    Ok(())
}

/// Sorts one delivery into the music folder. `today` names the folder in the
/// bin.
///
/// A success is remembered, and asking again gives the same answer, until
/// [`confirm`] says that the caller has it: a crash in between must not sort
/// what the first run left over, or replace files twice.
///
/// Before old files are replaced, `still` is asked whether the permission
/// holds. Once the first one is moved there is no way back: see [`resume`].
///
/// `seen` becomes the delivered files as they came, whatever the outcome, as
/// far as they could be read.
pub fn sort(
    order: &Order,
    folders: &Folders,
    tagger: &Tagger,
    today: NaiveDate,
    still: &dyn Fn() -> bool,
    seen: &mut Vec<Seen>,
) -> Result<Sorted, Problem> {
    let mut result = sort_on(&Disk::real(), order, folders, tagger, today, still, seen);
    if let Ok(sorted) = &mut result {
        *seen = std::mem::take(&mut sorted.seen);
    }
    show_seen(seen);
    result.map(Sorted::shown).map_err(Problem::shown)
}

/// Finishes what a crash or a full disk interrupted; a replacement that had
/// not moved a file yet is given up. Files can be missing
/// from the music folder until then, so it must not wait for the next
/// [`sort`]. Says why if something cannot be finished.
pub fn resume(folders: &Folders, tagger: &Tagger, today: NaiveDate) -> Result<(), Problem> {
    let workshop = folders.music.join(WORKSHOP);
    check(folders)?;
    let _lock = lock(&workshop)?;
    let stuck = recover(&Disk::real(), &workshop, folders, tagger, today)?;
    stuck
        .into_iter()
        .next()
        .map_or(Ok(()), |(_, problem)| Err(problem.shown()))
}

/// The caller has stored the success of this order; the next [`sort`] looks
/// at the delivered folder again.
pub fn confirm(folders: &Folders, order: Uuid) -> io::Result<()> {
    match fs::remove_file(done_file(&folders.music.join(WORKSHOP), order)) {
        Err(err) if err.kind() != ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

fn done_file(workshop: &Path, order: Uuid) -> PathBuf {
    workshop.join(format!("{order}.done"))
}

/// Deletes what has been in the bin for more than 30 days and returns how
/// many folders that were. Looks only at the folder that [`set_up`] made
/// there, and keeps what belongs to a job that is not finished.
///
/// `keep`: albums an admin's word is still to be carried out for. What went
/// to the bin for them last stays too.
pub fn empty_bin(folders: &Folders, today: NaiveDate, keep: &[Uuid]) -> io::Result<usize> {
    // A clock that was never set would not tell what is old.
    let oldest = today.checked_sub_days(Days::new(BIN_DAYS));
    let Some(oldest) = oldest.filter(|_| today.year() >= FIRST_YEAR) else {
        return Ok(0);
    };
    let mut open = Vec::new();
    for run in fs::read_dir(folders.music.join(WORKSHOP))? {
        match fs::read(run?.path().join(JOURNAL)) {
            Ok(text) => match serde_json::from_slice::<OfJournal>(&text) {
                Ok(journal) => open.push(journal.bin),
                // Nobody knows what it needs.
                Err(_) => return Ok(0),
            },
            Err(err) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
            Err(err) => return Err(err),
        }
    }
    let mut kept = Vec::new();
    for album in keep {
        if let Some(note) = note::read(&folders.music, *album)? {
            let days = note.in_bin().filter_map(|file| file.path.split('/').next());
            kept.extend(days.map(str::to_owned));
        }
    }
    let mut deleted = 0;
    for entry in fs::read_dir(folders.bin.join(BIN))? {
        let entry = entry?;
        let date = entry
            .file_name()
            .to_str()
            .filter(|name| name.len() == 10)
            .and_then(|name| name.parse::<NaiveDate>().ok());
        if entry.file_type()?.is_dir()
            // Nobody knows how long a file moved by a wrong clock is there.
            && date.is_some_and(|date| date < oldest && date.year() >= FIRST_YEAR)
            && !kept.iter().any(|day| entry.file_name() == day.as_str())
            && !open.iter().any(|run| entry.path().join(run).exists())
        {
            fs::remove_dir_all(entry.path())?;
            deleted += 1;
        }
    }
    Ok(deleted)
}

/// Whether these are the files an admin meant, and none that were rejected
/// before. Returns which rejected ones are among them: that is no good
/// either, unless they are a whole edition.
fn known_before(order: &Order, seen: &[Seen]) -> Result<Option<usize>, Problem> {
    if let Some(only) = &order.only
        && !are(seen, only)
    {
        return Err(Problem::OtherFiles);
    }
    let mut all = order.rejected.iter();
    if let Some(at) = all.position(|rejected| are(seen, &rejected.audio)) {
        return Err(Problem::RejectedBefore { at });
    }
    let mut all = order.rejected.iter();
    Ok(all.position(|rejected| rejected.some && are_some(seen, &rejected.audio)))
}

fn fitting(choice: Choice) -> Result<Fit, Problem> {
    match choice {
        Choice::Fits(fit) => Ok(fit),
        Choice::Unclear {
            reason,
            candidates,
            lengths,
        } => Err(Problem::Unclear {
            reason,
            candidates,
            lengths,
        }),
        Choice::WrongAlbum {
            album,
            artist,
            release_group,
            candidates,
        } => Err(Problem::WrongAlbum {
            album,
            artist,
            release_group,
            candidates,
        }),
    }
}

fn sort_on(
    disk: &Disk,
    order: &Order,
    folders: &Folders,
    tagger: &Tagger,
    today: NaiveDate,
    still: &dyn Fn() -> bool,
    seen: &mut Vec<Seen>,
) -> Result<Sorted, Problem> {
    let workshop = folders.music.join(WORKSHOP);
    check_set_up(&workshop)?;
    check_apart(folders)?;
    let _lock = lock(&workshop)?;
    let stuck = recover(disk, &workshop, folders, tagger, today)?;
    // By the album: half of its files moved, its folder may not be found.
    if let Some((_, problem)) = stuck.iter().find(|(id, _)| *id == order.album.id) {
        return Err(problem.clone());
    }
    if let Some(done) = Done::of(&workshop, order.id)? {
        // A permission that is no longer asked for was used: the files it was
        // for are sorted, and look different by now.
        let is_same = order.replace.is_none() || done.agreed == order.replace;
        if is_same && done.delivery == order.delivery {
            return Ok(done.result);
        }
        disk.remove_file(&done_file(&workshop, order.id))?;
    }
    let listing = delivered(order, folders)?;
    let audio: Vec<&Entry> = listing
        .files
        .iter()
        .filter(|file| is_audio(&file.path))
        .collect();
    if audio.is_empty() {
        return Err(nothing_new(order, folders, tagger, &listing)?);
    }
    if audio.len() > MAX_AUDIO_FILES || audio.iter().map(|f| f.size).sum::<u64>() > MAX_DELIVERY {
        return Err(Problem::TooMuch);
    }
    let (files, bad) = read_all(order, folders, &audio, tagger)?;
    *seen = files.iter().map(Seen::new).collect();
    if !bad.is_empty() {
        return Err(Problem::Unreadable { files: bad });
    }
    if order.only.is_some() || !order.rejected.is_empty() {
        sum(order, folders, tagger, &audio, seen);
    }
    let some = known_before(order, seen)?;
    let shelf = find(&folders.music, tagger, &order.album)?;
    // Another album of the same name: its folder may look empty now.
    let in_folder = |problem: &Problem| matches!(problem, Problem::Unfinished { folder, .. } if *folder == shelf.folder);
    if let Some((_, problem)) = stuck.into_iter().find(|(_, p)| in_folder(p)) {
        return Err(problem);
    }

    let choice = choose(&files, &order.album, shelf.release(), &order.wishes);
    if let Some(at) = some
        && !matches!(&choice, Choice::Fits(fit) if fit.missing.is_empty())
    {
        return Err(Problem::RejectedBefore { at });
    }
    let fit = match fitting(choice) {
        Ok(fit) => fit,
        Err(problem) => {
            sum(order, folders, tagger, &audio, seen);
            return Err(problem);
        }
    };
    name_tracks(seen, &fit, &order.album);
    let cover = cover(order, &folders.incoming, &listing);
    let delivery = Delivery {
        order,
        folders,
        fit: &fit,
        files: &files,
        audio: &audio,
        shelf: &shelf,
        cover: cover.is_some(),
    };
    let (plan, old) = match delivery.planned() {
        Err(problem @ Problem::OldKept { .. }) => {
            sum_all(order, folders, tagger, &audio, seen)?;
            return Err(problem);
        }
        planned => planned?,
    };
    sum(order, folders, tagger, &audio, seen);
    let run = Run {
        disk,
        order,
        folders,
        tagger,
        folder: folders
            .music
            .join(WORKSHOP)
            .join(Uuid::new_v4().to_string()),
    };
    let last_look = || delivery.last_look(&plan, &old, &listing, tagger, still);
    match run.prepare(&plan, old.clone(), &delivery, cover, seen, &last_look) {
        Ok(journal) => commit(disk, folders, tagger, &run.folder, journal, today, false),
        Err(problem) => {
            // The journal may be there although writing it reported an error.
            let _ = clear_run(disk, &run.folder);
            Err(problem)
        }
    }
}

/// The files are exactly those with these checksums.
fn are(files: &[Seen], audio: &[String]) -> bool {
    let known: HashSet<&String> = audio.iter().collect();
    let these: HashSet<&String> = files
        .iter()
        .filter_map(|file| file.audio.as_ref())
        .collect();
    are_some(files, audio) && these.len() == known.len()
}

/// Each of the files has one of these checksums.
fn are_some(files: &[Seen], audio: &[String]) -> bool {
    let mut files = files.iter();
    files.all(|file| file.audio.as_ref().is_some_and(|sum| audio.contains(sum)))
}

/// Another value whenever a file in this folder, which may be missing, changed.
fn look(root: &Path, below: &str) -> Result<u64, Problem> {
    match disk::list_below(root, below) {
        Ok(listing) => Ok(listing.look()),
        Err(ListError::Io(err)) if err.kind() == ErrorKind::NotFound => Ok(0),
        Err(ListError::Io(err)) => Err(err.into()),
        Err(ListError::TooMuch) => Err(Problem::TooMuch),
    }
}

/// What lies in the delivered folder: exactly what the caller looked at.
fn delivered(order: &Order, folders: &Folders) -> Result<Listing, Problem> {
    if !is_delivery(&order.folder) {
        return Err(io::Error::from(ErrorKind::InvalidInput).into());
    }
    let listing = match disk::list_below(&folders.incoming, &order.folder) {
        Ok(listing) => listing,
        Err(ListError::Io(err)) if err.kind() == ErrorKind::NotFound => Listing::default(),
        Err(ListError::Io(err)) => return Err(err.into()),
        Err(ListError::TooMuch) => return Err(Problem::TooMuch),
    };
    if order.look.is_some_and(|look| look != listing.look()) {
        return Err(Problem::StillWriting {
            path: order.folder.clone(),
        });
    }
    Ok(listing)
}

/// An empty or missing folder: an earlier run may have emptied it.
fn nothing_new(
    order: &Order,
    folders: &Folders,
    tagger: &Tagger,
    listing: &Listing,
) -> Result<Problem, Problem> {
    let shelf = find(&folders.music, tagger, &order.album)?;
    let release = shelf.release();
    let edition = order.album.editions.iter().find(|e| Some(e.id) == release);
    if let Some(edition) = edition {
        return Ok(Problem::AlreadyThere {
            album: Box::new(plan::on_shelf(&shelf, edition)),
            replacement: None,
        });
    }
    let other = listing.files.iter().map(|file| file.path.clone());
    let other = other.filter(|path| path != MARK);
    Ok(Problem::NoAudio {
        other: other.chain(listing.odd.iter().cloned()).collect(),
    })
}

/// What is known of a delivery before anything is written.
#[derive(Clone, Copy)]
struct Delivery<'a> {
    order: &'a Order,
    folders: &'a Folders,
    fit: &'a Fit,
    files: &'a [AudioFile],
    audio: &'a [&'a Entry],
    shelf: &'a Shelf,
    /// There is a new one.
    cover: bool,
}

impl Delivery<'_> {
    /// Whether old files may go, asked right before they do.
    ///
    /// Everything the admin was shown is looked up again: a file that came
    /// since is not on the list. Reading all of it takes a while, so Starr is
    /// asked (`still`) afterwards, and whether anything happened meanwhile is
    /// seen from the names and times.
    fn last_look(
        &self,
        plan: &Plan,
        old: &[(String, String)],
        listing: &Listing,
        tagger: &Tagger,
        still: &dyn Fn() -> bool,
    ) -> Result<(), Problem> {
        let changed = |path: &str| {
            let path = path.to_owned();
            Err(Problem::StillWriting { path })
        };
        let (order, folders, folder) = (self.order, self.folders, &plan.result.folder);
        let album = look(&folders.music, folder)?;
        let found = find(&folders.music, tagger, &order.album)?;
        match (Delivery {
            shelf: &found,
            ..*self
        }
        .planned())
        {
            Ok((now, stamps)) if now.result == plan.result && stamps == old => {}
            Err(Problem::OldKept { .. }) => return changed(folder),
            Err(problem) if !problem.has_offer() => return Err(problem),
            _ => return changed(folder),
        }
        if !still() {
            return Err(Problem::Withdrawn);
        }
        if delivered(order, folders)?.look() != listing.look() {
            return changed(&order.folder);
        }
        if look(&folders.music, folder)? != album {
            return changed(folder);
        }
        Ok(())
    }

    /// The plan, and the stamps of the old files it puts into the bin: none
    /// without the admin's word for exactly these.
    fn planned(&self) -> Result<(Plan, Vec<(String, String)>), Problem> {
        let mut problem = match self.plan(false, self.cover) {
            Err(problem) => problem,
            // To files that are not good enough, none are added.
            Ok(_)
                if self.order.instead.is_some_and(|instead| !instead.worse)
                    && self.shelf.has_audio() =>
            {
                Problem::OtherEdition {
                    folder: self.shelf.folder.clone(),
                    there: self.shelf.release(),
                    delivered: self.fit.release,
                    missing: self.missing(),
                    replacement: None,
                }
            }
            result => return result.map(|plan| (plan, Vec::new())),
        };
        let in_the_way = problem.replacement().is_some();
        let mut why = WhyKept::Incomplete;
        if let Some(instead) = self.order.instead.filter(|_| in_the_way)
            && !instead.worse
            && !self.is_better()?
        {
            return Err(Problem::NotBetter {
                release: self.fit.release,
                tracks: self.edition()?.tracks().count(),
                fit: self.fit.tracks.len(),
            });
        }
        // The album must not lose a track.
        if let Some(way_out) = problem
            .replacement()
            .filter(|_| self.fit.missing.is_empty())
        {
            why = WhyKept::Unsure;
            // Whether there is a new cover may differ from one time to the
            // next: the old one is always named.
            if let Ok(plan) = self.plan(true, true) {
                let (offer, old) = self.offer(plan.result.replaced)?;
                if self.order.replace.as_ref() == Some(&offer.token) || self.is_granted(&old)? {
                    return Ok((self.plan(true, self.cover)?, old));
                }
                *way_out = Some(Box::new(offer));
                match self.unasked(&problem, &old)? {
                    Ok(plan) => return Ok((plan, old)),
                    Err(but) => why = but,
                }
            }
        }
        let album = self.old(&problem).and_then(|old| old.whole());
        Err(match album {
            Some(album) => Problem::OldKept {
                album: Box::new(album),
                kept: Box::new(Kept {
                    release: self.fit.release,
                    tracks: self.edition()?.tracks().count(),
                    fit: self.fit.tracks.len(),
                    old: self.shelf.files.iter().map(|f| f.path.clone()).collect(),
                    why,
                }),
            },
            None => problem,
        })
    }

    /// What there is to decide without a question about the old files.
    fn old(&self, problem: &Problem) -> Option<Old<'_>> {
        let same_edition = match problem {
            Problem::AlreadyThere { .. } => true,
            Problem::OtherEdition { .. } => false,
            _ => return None,
        };
        Some(Old {
            servers: self.order.decide.as_deref()?,
            order: self.order,
            fit: self.fit,
            files: self.files,
            shelf: self.shelf,
            same_edition,
        })
    }

    /// The plan, if the old files (with their stamps) go without a question,
    /// or why they do not.
    fn unasked(
        &self,
        problem: &Problem,
        stamps: &[(String, String)],
    ) -> Result<Result<Plan, WhyKept>, Problem> {
        let Some(old) = self.old(problem) else {
            return Ok(Err(WhyKept::NotAllowed));
        };
        let mut plan = self.plan(true, self.cover)?;
        let (music, album) = (&self.folders.music, self.order.album.id);
        let note = note::read(music, album)?;
        if note.is_none() && note::has_note(music, album)? {
            return Ok(Err(WhyKept::Unsure));
        }
        if let Some(why) = old.why_not(&plan.files, note.as_ref(), stamps) {
            return Ok(Err(why));
        }
        plan.result.decisions.push(old.replaced());
        Ok(Ok(plan))
    }

    fn edition(&self) -> Result<&Edition, Problem> {
        let mut editions = self.order.album.editions.iter();
        // Cannot happen: the choice was made among them.
        let found = editions.find(|e| e.id == self.fit.release);
        found.ok_or_else(|| Problem::Disk {
            detail: "edition not found".to_owned(),
        })
    }

    /// The tracks the delivery lacks.
    fn missing(&self) -> Vec<MissingTrack> {
        let Ok(edition) = self.edition() else {
            return Vec::new();
        };
        let tracks: Vec<_> = edition.tracks().collect();
        let missing = self.fit.missing.iter().map(|&at| tracks[at]);
        missing
            .map(|(disc, track)| MissingTrack::new(edition, disc, track))
            .collect()
    }

    /// The admin gave leave for all of these old files: Starr put them there,
    /// and they are still the same.
    fn is_granted(&self, old: &[(String, String)]) -> Result<bool, Problem> {
        let Some(instead) = self.order.instead else {
            return Ok(false);
        };
        let note = note::read(&self.folders.music, self.order.album.id)?;
        let Some(note) =
            note.filter(|note| note.run == instead.run && note.folder == self.shelf.folder)
        else {
            return Ok(false);
        };
        let ours = |(name, stamp): &(String, String)| {
            note.placed(name, stamp).is_some_and(|file| !file.own)
        };
        Ok(old.iter().all(ours))
    }

    /// Whole, with every track of the old files, and of no lower quality.
    fn is_better(&self) -> Result<bool, Problem> {
        let edition = self.edition()?;
        let has = |old: &AudioFile| {
            let clues = Clues::new(old);
            let title = clues.title.as_deref().map(key);
            edition.tracks().any(|(_, track)| {
                clues.recording == Some(track.recording)
                    || title.as_ref() == Some(&key(&track.title))
            })
        };
        let new: Vec<&AudioFile> = (self.fit.tracks.iter())
            .map(|&(file, _)| &self.files[file])
            .collect();
        Ok(self.fit.missing.is_empty()
            && self.shelf.files.iter().all(has)
            && !is_worse(&new, &self.shelf.files, self.order.wishes.quality))
    }

    fn plan(&self, replace: bool, cover: bool) -> Result<Plan, Problem> {
        let album = &self.order.album;
        let edition = self.edition()?;
        plan(
            album, edition, self.fit, self.files, self.shelf, replace, cover,
        )
    }

    fn offer(
        &self,
        mut files: Vec<String>,
    ) -> Result<(Replacement, Vec<(String, String)>), Problem> {
        files.sort();
        let (order, folder) = (self.order, &self.shelf.folder);
        let old = stamps(self.folders, folder, files.iter())?;
        let new: Vec<(&str, &str)> = (self.audio.iter())
            .map(|file| (file.path.as_str(), file.stamp.as_str()))
            .collect();
        let release = self.fit.release;
        // As JSON, no two of these texts run into each other.
        let all = serde_json::to_vec(&(
            (order.id, order.album.id, release),
            (&order.folder, &order.delivery, new),
            (folder, &old),
        ));
        let all = all.map_err(|err| Problem::Disk {
            detail: err.to_string(),
        })?;
        let token = Sha256::digest(all)
            .iter()
            .fold(String::new(), |text, byte| format!("{text}{byte:02x}"));
        let offer = Replacement {
            token,
            release,
            folder: folder.clone(),
            files,
        };
        Ok((offer, old))
    }
}

/// Held while a run works in a music folder; ends with it, or with the
/// process.
pub(crate) struct Lock(File);

impl Drop for Lock {
    /// Closing the file would not do: a child that is being started for
    /// another run has a copy of it for a moment, and with it the lock.
    fn drop(&mut self) {
        let _ = flock(&self.0, FlockOperation::Unlock);
    }
}

/// One run at a time in a music folder.
pub(crate) fn lock(workshop: &Path) -> Result<Lock, Problem> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(workshop.join("lock"))?;
    match flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Err(Errno::WOULDBLOCK) => Err(Problem::Busy),
        // Not every network file system can lock.
        _ => Ok(Lock(file)),
    }
}

/// Whether it is the folder of one delivery, and not one that holds others.
fn is_delivery(folder: &str) -> bool {
    let name = match folder.split_once('/') {
        Some((OWN, name)) => name,
        Some(_) => return false,
        None if folder == OWN => return false,
        None => folder,
    };
    !name.contains('/') && disk::is_below(name)
}

fn read_all(
    order: &Order,
    folders: &Folders,
    audio: &[&Entry],
    tagger: &Tagger,
) -> Result<(Vec<AudioFile>, Vec<BadFile>), Problem> {
    let (mut files, mut bad) = (Vec::new(), Vec::new());
    for entry in audio {
        let mut refuse = |reason| {
            bad.push(BadFile {
                path: entry.path.clone(),
                reason,
            });
        };
        if entry.size > MAX_FILE {
            refuse(BadReason::TooLarge);
            continue;
        }
        let file = open_unchanged(order, folders, entry)?;
        match tagger.read(file) {
            Ok(facts) => {
                use crate::tags::Format::{Flac, Mp3};
                if entry.size > MAX_FILE_IN_MEMORY && !matches!(facts.format, Flac | Mp3) {
                    refuse(BadReason::TooLarge);
                    continue;
                }
                files.push(AudioFile {
                    path: entry.path.clone(),
                    facts,
                });
            }
            Err(ChildError::Refused(_)) => refuse(BadReason::Damaged),
            Err(ChildError::Crashed) => refuse(BadReason::Crashed),
            Err(ChildError::TooSlow) => refuse(BadReason::TooSlow),
            Err(ChildError::Failed(detail)) => return Err(Problem::Tagger { detail }),
        }
    }
    Ok((files, bad))
}

/// Of files that are not tagged, nobody else makes a checksum. One that cannot
/// be made is only missing.
fn sum(order: &Order, folders: &Folders, tagger: &Tagger, audio: &[&Entry], seen: &mut [Seen]) {
    for (file, entry) in seen.iter_mut().zip(audio) {
        if file.track.is_none() {
            let open = open_unchanged(order, folders, entry).ok();
            file.audio = open.and_then(|open| tagger.sum(open).ok());
        }
    }
}

/// All of them: only a delivery that is known file by file can be asked for
/// once it is set aside.
fn sum_all(
    order: &Order,
    folders: &Folders,
    tagger: &Tagger,
    audio: &[&Entry],
    seen: &mut [Seen],
) -> Result<(), Problem> {
    for (file, entry) in seen.iter_mut().zip(audio) {
        let sum = tagger.sum(open_unchanged(order, folders, entry)?);
        file.audio = Some(sum.map_err(|err| Problem::Tagger {
            detail: err.to_string(),
        })?);
    }
    Ok(())
}

/// Notes which track each file was taken for.
fn name_tracks(seen: &mut [Seen], fit: &Fit, album: &Album) {
    let mut editions = album.editions.iter();
    if let Some(edition) = editions.find(|edition| edition.id == fit.release) {
        let tracks: Vec<_> = edition.tracks().collect();
        for &(file, track) in &fit.tracks {
            let (disc, track) = tracks[track];
            seen[file].track = Some(SeenTrack::new(edition, disc, track));
        }
    }
}

fn open_unchanged(order: &Order, folders: &Folders, entry: &Entry) -> Result<File, Problem> {
    let still_writing = || Problem::StillWriting {
        path: entry.path.clone(),
    };
    let path = format!("{}/{}", order.folder, entry.path);
    match disk::open_below(&folders.incoming, &path) {
        Ok((file, now)) if now == entry.stamp => Ok(file),
        Ok(_) => Err(still_writing()),
        Err(err) if err.kind() == ErrorKind::NotFound => Err(still_writing()),
        Err(err) => Err(err.into()),
    }
}

struct Cover {
    bytes: Vec<u8>,
    /// Path and stamp of the delivered file it is.
    from: Option<(String, String)>,
}

/// The cover to use: a delivered one, as it belongs to these files, else the
/// one of the order.
fn cover(order: &Order, incoming: &Path, listing: &Listing) -> Option<Cover> {
    let usable = |bytes: &[u8]| bytes.len() <= MAX_COVER && cover_extension(bytes).is_some();
    let mut covers: Vec<&Entry> = listing
        .files
        .iter()
        .filter(|file| is_cover(&file.path) && file.size <= MAX_COVER as u64)
        .collect();
    // Rather that of the album than that of a disc.
    covers.sort_by_key(|file| file.path.matches('/').count());
    let delivered = covers.into_iter().find_map(|entry| {
        let path = format!("{}/{}", order.folder, entry.path);
        let (file, stamp) = disk::open_below(incoming, &path).ok()?;
        let mut bytes = Vec::new();
        file.take(MAX_COVER as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        usable(&bytes).then(|| Cover {
            bytes,
            from: Some((entry.path.clone(), stamp)),
        })
    });
    delivered.or_else(|| {
        let bytes = order.cover.clone().filter(|bytes| usable(bytes))?;
        Some(Cover { bytes, from: None })
    })
}

fn cover_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else {
        None
    }
}

/// What every journal says: its folder in the bin.
#[derive(Deserialize)]
struct OfJournal {
    bin: String,
}

/// What is left to do once every copy is ready.
#[derive(Debug, Serialize, Deserialize)]
struct Journal {
    order: Uuid,
    album: Uuid,
    /// The album's folder appears as a whole.
    whole: bool,
    /// The folder in the bin, below that of the day, for the files that
    /// `result` says are replaced.
    bin: String,
    /// The stamps those files had when the admin agreed. One that has
    /// changed since stays.
    #[serde(default)]
    old: Vec<(String, String)>,
    files: Vec<StagedFile>,
    /// Path and stamp of the delivered cover, if it was used.
    cover: Option<(String, String)>,
    /// Below the incoming folder.
    delivered: String,
    delivery: String,
    /// As in the [`Order`].
    #[serde(default)]
    agreed: Option<String>,
    /// For the album's [`Note`]: its number, and the new files as they were
    /// before they got into place.
    #[serde(default)]
    note: Option<(Uuid, Vec<Placed>)>,
    result: Sorted,
}

#[derive(Debug, Serialize, Deserialize)]
struct StagedFile {
    name: String,
    /// What it was made of; the cover has none.
    source: Option<Source>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Source {
    path: String,
    stamp: String,
    track: MissingTrack,
}

/// A success the caller has not confirmed yet.
#[derive(Debug, Serialize, Deserialize)]
struct Done {
    delivery: String,
    #[serde(default)]
    agreed: Option<String>,
    result: Sorted,
}

impl Done {
    fn of(workshop: &Path, order: Uuid) -> io::Result<Option<Self>> {
        match fs::read(done_file(workshop, order)) {
            Ok(text) => Ok(serde_json::from_slice(&text).ok()),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    }
}

struct Run<'a> {
    disk: &'a Disk,
    order: &'a Order,
    folders: &'a Folders,
    tagger: &'a Tagger,
    folder: PathBuf,
}

impl Run<'_> {
    fn at(&self) -> Workplace<'_> {
        Workplace {
            disk: self.disk,
            folders: self.folders,
            run: &self.folder,
        }
    }

    /// Makes the finished files in the staging folder and writes the
    /// journal. Changes nothing outside of it.
    fn prepare(
        &self,
        plan: &Plan,
        old: Vec<(String, String)>,
        &Delivery { files, audio, .. }: &Delivery,
        delivered_cover: Option<Cover>,
        seen: &mut [Seen],
        last_look: &dyn Fn() -> Result<(), Problem>,
    ) -> Result<Journal, Problem> {
        let cover = delivered_cover.as_ref().map(|cover| &cover.bytes[..]);
        let copies: u64 = plan.files.iter().map(|f| audio[f.file].size).sum();
        let covers = cover.map_or(0, <[u8]>::len) as u64 * (plan.files.len() as u64 + 2);
        let (folder, replaced) = (&plan.result.folder, &plan.result.replaced);
        self.at().check_target(folder, replaced, copies + covers)?;
        let staged = self.folder.join(STAGED);
        self.disk.step()?;
        fs::create_dir(&staged)?;

        let (mut done, mut noted) = (Vec::new(), Vec::new());
        let picture = cover.map(|_| self.folder.join("cover"));
        if let (Some(bytes), Some(path)) = (cover, &picture) {
            self.at().write_file(path, bytes)?;
            if plan.cover_file {
                let placed = self.stage_cover(bytes, &staged)?;
                done.push(StagedFile {
                    name: placed.name.clone(),
                    source: None,
                });
                noted.push(placed);
            }
        }
        for planned in &plan.files {
            let (source, entry) = (&files[planned.file], audio[planned.file]);
            let path = staged.join(&planned.name);
            self.copy(entry, &path)?;
            self.disk.step()?;
            let picture = picture.as_deref().zip(cover.map(<[u8]>::len));
            let (stamp, sum) =
                self.at()
                    .label(self.tagger, &path, source, &planned.tags, picture)?;
            seen[planned.file].audio = Some(sum.clone());
            noted.push(Placed {
                name: planned.name.clone(),
                stamp,
                audio: Some(sum),
                own: false,
                came: Some(Came {
                    path: entry.path.clone(),
                    tags: source.facts.tags.clone(),
                }),
            });
            done.push(StagedFile {
                name: planned.name.clone(),
                source: Some(Source {
                    path: entry.path.clone(),
                    stamp: entry.stamp.clone(),
                    track: planned.track.clone(),
                }),
            });
        }
        self.disk.sync_folder(&staged)?;

        // The copies took their time.
        if !old.is_empty() {
            last_look()?;
        }

        // A name of its own: the same album may be replaced twice a day.
        let run = Uuid::new_v4().simple().to_string();
        let journal = Journal {
            order: self.order.id,
            album: self.order.album.id,
            whole: plan.whole,
            bin: run[..8].to_owned(),
            old,
            files: done,
            // One that is not in the folder now stays where it was.
            cover: delivered_cover
                .filter(|_| plan.cover_file)
                .and_then(|cover| cover.from),
            delivered: self.order.folder.clone(),
            delivery: self.order.delivery.clone(),
            agreed: self.order.replace.clone(),
            note: Some((Uuid::new_v4(), noted)),
            result: Sorted {
                seen: seen.to_vec(),
                ..plan.result.clone()
            },
        };
        let text = serde_json::to_vec(&journal).map_err(|err| Problem::Disk {
            detail: err.to_string(),
        })?;
        self.at().begin(&text)?;
        Ok(journal)
    }

    fn stage_cover(&self, bytes: &[u8], staged: &Path) -> Result<Placed, Problem> {
        let name = format!("cover.{}", cover_extension(bytes).unwrap_or("jpg"));
        let path = staged.join(&name);
        self.at().write_file(&path, bytes)?;
        Ok(Placed {
            name,
            stamp: self.at().settle(&path)?,
            audio: Some(note::sum(bytes)),
            own: false,
            came: None,
        })
    }

    fn copy(&self, entry: &Entry, to: &Path) -> Result<(), Problem> {
        self.disk.step()?;
        let mut from = open_unchanged(self.order, self.folders, entry)?;
        io::copy(&mut from, &mut File::create_new(to)?)?;
        if disk::stamp_of(&from)? != entry.stamp {
            return Err(Problem::StillWriting {
                path: entry.path.clone(),
            });
        }
        Ok(())
    }
}

/// Where a run works: its own folder in the workshop.
#[derive(Clone, Copy)]
pub(crate) struct Workplace<'a> {
    pub disk: &'a Disk,
    pub folders: &'a Folders,
    pub run: &'a Path,
}

impl Workplace<'_> {
    /// Writes the journal: from now on the run is finished, whatever happens.
    pub fn begin(&self, journal: &[u8]) -> Result<(), Problem> {
        let part = self.run.join("journal.part");
        self.write_file(&part, journal)?;
        self.disk.rename_new(&part, &self.run.join(JOURNAL))?;
        self.disk.sync_folder(self.run)?;
        Ok(())
    }

    /// Writes tags, and maybe a cover, into a copy of `source`, reads it back
    /// and waits for the disk. Returns the stamp of the copy and the checksum
    /// of its audio.
    pub fn label(
        &self,
        tagger: &Tagger,
        copy: &Path,
        source: &AudioFile,
        tags: &Tags,
        cover: Option<(&Path, usize)>,
    ) -> Result<(String, String), Problem> {
        let tagging = |detail: String| Problem::Tagging {
            path: source.path.clone(),
            detail,
        };
        let failed = |err| match err {
            ChildError::Failed(detail) => Problem::Tagger { detail },
            err => tagging(err.to_string()),
        };
        let file = OpenOptions::new().read(true).write(true).open(copy)?;
        let (picture, order) = (cover.map(|(path, _)| path), self.run.join("order.json"));
        let sum = tagger
            .write(file, tags, picture, &order)
            .map_err(|err| self.full_or(failed(err)))?;
        File::open(copy)?.sync_all()?;
        let stamp = self.settle(copy)?;
        let now = tagger.read(File::open(copy)?).map_err(failed)?;
        if now.tags != *tags
            || now.sound != source.facts.sound
            || cover.is_some_and(|(_, size)| now.cover != Some(size))
        {
            return Err(tagging("read back differently".to_owned()));
        }
        Ok((stamp, sum))
    }

    /// The stamp of a file Starr has written and closed. The Linux client of
    /// an SMB share closes files up to a second later, and only then the
    /// server sets their time; a rename makes it do so at once.
    pub fn settle(&self, path: &Path) -> io::Result<String> {
        let aside = self.run.join("settling");
        self.disk.step()?;
        fs::rename(path, &aside)?;
        fs::rename(&aside, path)?;
        disk::stamp_of(&File::open(path)?)
    }

    /// Is there room, and can files be moved to where they belong? Better
    /// asked now than when the old ones are in the bin already. Creates the
    /// folder of this run.
    pub fn check_target(&self, album: &str, replaced: &[String], new: u64) -> Result<(), Problem> {
        let enough = |folder: &Path, needed: u64| {
            let free = self.disk.free(folder)?;
            if free < needed.saturating_add(KEEP_FREE) {
                return Err(Problem::DiskFull { needed, free });
            }
            Ok(())
        };
        enough(&self.folders.music, new)?;
        self.disk.step()?;
        fs::create_dir(self.run)
            .map_err(|err| Problem::from(err).at(&self.folders.music.join(WORKSHOP)))?;

        // The nearest folder that is there: the album, the artist, or all
        // music.
        let target = self.folders.music.join(album);
        let mut nearest = target.as_path();
        while !is_there(nearest).map_err(|err| Problem::from(err).at(nearest))? {
            nearest = nearest
                .parent()
                .ok_or_else(|| io::Error::from(ErrorKind::NotFound))?;
        }
        // Old files can lie in folders below, as `CD1`.
        let mut from: Vec<PathBuf> = replaced
            .iter()
            .filter_map(|old| target.join(old).parent().map(Path::to_owned))
            .chain([nearest.to_owned()])
            .collect();
        from.sort();
        from.dedup();
        let mut apart = false;
        for folder in from {
            let (here, there) = (self.run.join("probe"), folder.join(PROBE));
            self.write_file(&here, b"")?;
            self.remove_probe(&there)
                .and_then(|()| self.disk.rename_new(&here, &there))
                .map_err(|err| Problem::from(err).at(&folder))?;
            let result = if replaced.is_empty() {
                Ok(false)
            } else {
                let bin = self.folders.bin.join(BIN);
                let result = self.check_bin(&there, album, replaced);
                result.map_err(|problem| problem.at(&bin))
            };
            self.remove_probe(&there)?;
            apart |= result?;
        }
        if apart {
            let mut old = 0;
            for path in replaced {
                old += fs::symlink_metadata(target.join(path))?.len();
            }
            // Two mounts of one disk, or two volumes in one pool, share
            // their room; the latter show it only by how much there is.
            let (bin, music) = (&self.folders.bin, &self.folders.music);
            let device = |path: &Path| fs::metadata(path).map(|found| found.dev());
            let shared = device(bin)? == device(music)?
                || self.disk.free(bin)?.abs_diff(self.disk.free(music)?) < KEEP_FREE;
            enough(bin, if shared { old + new } else { old })?;
        }
        Ok(())
    }

    /// Whether files must be copied to get into the bin, and whether it can
    /// hold all of their names: some file systems refuse a few.
    fn check_bin(&self, probe: &Path, album: &str, replaced: &[String]) -> Result<bool, Problem> {
        let bin = self.folders.bin.join(BIN);
        check_set_up(&bin)?;
        let there = bin.join(PROBE);
        if is_there(&there)? {
            self.disk.remove_tree(&there)?;
        }
        self.disk.create_folder(&bin, PROBE)?;
        let result = (|| {
            let apart = match self.disk.rename_new(probe, &there.join(".probe")) {
                Err(err) if err.kind() == ErrorKind::CrossesDevices => true,
                result => {
                    result?;
                    false
                }
            };
            for old in replaced {
                let path = format!("{album}/{old}");
                let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
                self.disk.create_folder(&there, folder)?;
                self.write_file(&there.join(path), b"")?;
            }
            Ok(apart)
        })();
        self.disk.remove_tree(&there)?;
        result
    }

    fn remove_probe(&self, path: &Path) -> io::Result<()> {
        if is_there(path)? {
            self.disk.remove_file(path)?;
        }
        Ok(())
    }

    pub fn write_file(&self, path: &Path, bytes: &[u8]) -> Result<(), Problem> {
        self.disk.step()?;
        let mut file = File::create_new(path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    }

    /// The child cannot say that the disk is full; its message is only text.
    pub fn full_or(&self, problem: Problem) -> Problem {
        match self.disk.free(&self.folders.music) {
            Ok(free) if free < 1024 * 1024 => Problem::DiskFull { needed: 0, free },
            _ => problem,
        }
    }
}

/// Finishes or clears away what earlier runs left. Returns the albums of
/// which one cannot be finished, and why.
pub(crate) fn recover(
    disk: &Disk,
    workshop: &Path,
    folders: &Folders,
    tagger: &Tagger,
    today: NaiveDate,
) -> Result<Vec<(Uuid, Problem)>, Problem> {
    let mut stuck = Vec::new();
    for entry in fs::read_dir(workshop)? {
        let entry = entry?;
        let ours = entry
            .file_name()
            .to_str()
            .is_some_and(|name| Uuid::try_parse(name).is_ok());
        if !ours || !entry.file_type()?.is_dir() {
            continue;
        }
        let run = entry.path();
        let text = match fs::read(run.join(JOURNAL)) {
            Ok(text) => Some(text),
            Err(err) if err.kind() == ErrorKind::NotFound => None,
            Err(err) => return Err(err.into()),
        };
        let journal = text
            .as_ref()
            .and_then(|text| serde_json::from_slice::<Journal>(text).ok())
            .filter(Journal::is_sane);
        // Starr makes no links.
        let linked = fs::symlink_metadata(run.join(STAGED)).is_ok_and(|found| found.is_symlink());
        if let Some(swap) = text.as_deref().filter(|_| !linked).and_then(Swap::read) {
            stuck.extend(swap::recover(disk, folders, tagger, &run, &swap, today)?);
            continue;
        }
        let Some(journal) = journal.filter(|_| !linked) else {
            if is_there(&run.join(JOURNAL))? {
                // It may stand for files that are only in the bin now.
                return Err(Problem::Unfinished {
                    folder: format!("{WORKSHOP}/{}", entry.file_name().display()),
                    detail: "the journal cannot be read".to_owned(),
                });
            }
            clear_run(disk, &run)?;
            continue;
        };
        let album = journal.album;
        if !journal.old.is_empty() {
            match has_begun(folders, &run, &journal.leaving()) {
                Ok(true) => {}
                // Whether the admin still wants it is asked anew.
                Ok(false) => {
                    clear_run(disk, &run)?;
                    continue;
                }
                Err(err) => {
                    let folder = journal.result.folder;
                    let detail = format!("the bin cannot be read: {}", err.kind());
                    stuck.push((album, Problem::Unfinished { folder, detail }));
                    continue;
                }
            }
        }
        if let Err(problem) = commit(disk, folders, tagger, &run, journal, today, true)
            // Without the journal it was given up, and the delivery is where
            // it was.
            && is_there(&run.join(JOURNAL))?
        {
            stuck.push((album, problem));
        }
    }
    Ok(stuck)
}

/// Whether this run has moved an old file, so that it must be finished. Only
/// what is in its own folder in the bin says so: from the album's folder,
/// anybody may have taken a file.
pub(crate) fn has_begun(folders: &Folders, run: &Path, leaving: &Leaving) -> io::Result<bool> {
    if is_there(&run.join(BIN_DONE))? {
        return Ok(true);
    }
    let folder = leaving.folder;
    for day in fs::read_dir(folders.bin.join(BIN))? {
        let day = day?;
        // Whatever a file manager left there.
        if !day.file_type()?.is_dir() {
            continue;
        }
        let binned = day.path().join(leaving.bin);
        if !is_there(&binned)? {
            continue;
        }
        for (old, stamp) in leaving.stamps {
            let path = format!("{folder}/{old}");
            let found = match disk::open_below(&binned, &path) {
                Ok((_, found)) => found,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(err) => return Err(err),
            };
            // A copy on another disk has a time of its own, and is there
            // before the original goes.
            if disk::is_moved(&found, stamp)
                || is_there(&run.join(DELETING))? && !is_there(&folders.music.join(path))?
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// The kind of an error of the disk, whose message can name a path; what
/// another part of Starr said, in full.
pub(crate) fn detail(err: &io::Error) -> String {
    err.get_ref()
        .map_or_else(|| err.kind().to_string(), ToString::to_string)
}

/// The journal goes first: without it, whatever is left is only rubbish. A
/// journal beside half of its files would say that the other half is sorted.
pub(crate) fn clear_run(disk: &Disk, run: &Path) -> io::Result<()> {
    if is_there(&run.join(JOURNAL))? {
        disk.remove_file(&run.join(JOURNAL))?;
        disk.sync_folder(run)?;
    }
    let _ = disk.remove_tree(run);
    Ok(())
}

/// Not `Path::exists`: a disk that does not answer is no missing file.
pub(crate) fn is_there(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

/// Files that go from an album's folder into the bin.
pub(crate) struct Leaving<'a> {
    pub folder: &'a str,
    pub files: &'a [String],
    /// Path and stamp of those that may go: one that has changed stays.
    pub stamps: &'a [(String, String)],
    /// The run's own folder in the bin, below that of the day.
    pub bin: &'a str,
}

impl Journal {
    fn leaving(&self) -> Leaving<'_> {
        Leaving {
            folder: &self.result.folder,
            files: &self.result.replaced,
            stamps: &self.old,
            bin: &self.bin,
        }
    }

    /// Only names below the folders: the file lies where others can write.
    fn is_sane(&self) -> bool {
        disk::is_below(&self.result.folder)
            && is_delivery(&self.delivered)
            && !self.bin.is_empty()
            && self.bin.bytes().all(|byte| byte.is_ascii_alphanumeric())
            && self.result.replaced.iter().all(|old| disk::is_below(old))
            && self.cover.iter().all(|(path, _)| disk::is_below(path))
            && self.files.iter().all(|file| {
                disk::is_below(&file.name)
                    && !file.name.contains('/')
                    && file
                        .source
                        .as_ref()
                        .is_none_or(|source| disk::is_below(&source.path))
            })
    }
}

/// Puts the finished files into place, then clears up. Each step looks
/// whether it was done before. `begun`: old files are in the bin already.
fn commit(
    disk: &Disk,
    folders: &Folders,
    tagger: &Tagger,
    run: &Path,
    mut journal: Journal,
    today: NaiveDate,
    begun: bool,
) -> Result<Sorted, Problem> {
    let folder = journal.result.folder.clone();
    let target = folders.music.join(&folder);
    let unfinished = |err: io::Error| Problem::Unfinished {
        folder: folder.clone(),
        detail: detail(&err),
    };

    // Afterwards, a new file may have the name of an old one: once is enough.
    let bin_done = run.join(BIN_DONE);
    if !journal.result.replaced.is_empty() {
        let kept = if is_there(&bin_done).map_err(unfinished)? {
            fs::read(&bin_done).and_then(|text| Ok(Some(serde_json::from_slice(&text)?)))
        } else {
            to_bin(disk, folders, run, &journal.leaving(), today, begun).and_then(|kept| {
                if let Some(kept) = &kept {
                    note_kept(disk, run, &bin_done, kept)?;
                }
                Ok(kept)
            })
        };
        let kept: Option<Vec<String>> = kept.map_err(unfinished)?;
        let Some(kept) = kept else {
            clear_run(disk, run).map_err(unfinished)?;
            return Err(Problem::StillWriting { path: folder });
        };
        journal.result.replaced.retain(|old| !kept.contains(old));
        journal.result.kept = kept;
    }
    let placed = if journal.whole {
        place_folder(disk, folders, run, &folder)
    } else {
        place_files(disk, folders, run, &mut journal)
    };
    if !placed.map_err(unfinished)? {
        // Somebody made the folder meanwhile. Nothing has changed yet, so
        // the next run can look again.
        clear_run(disk, run).map_err(unfinished)?;
        return Err(Problem::NameTaken { path: folder });
    }

    // The originals go only when their copies are seen in their places, and
    // the disk says that they will stay there.
    for file in &mut journal.files {
        if !is_there(&target.join(&file.name)).map_err(unfinished)? {
            not_placed(&mut journal.result, file);
        }
    }
    if journal.files.iter().all(|file| file.source.is_none()) {
        if !journal.result.replaced.is_empty() {
            note_sorted(disk, folders, tagger, run, &journal).map_err(unfinished)?;
        }
        clear_run(disk, run).map_err(unfinished)?;
        let detail = if journal.result.replaced.is_empty() {
            "nothing was put into place"
        } else {
            "nothing was put into place, and the old files are in the bin"
        };
        return Err(Problem::Disk {
            detail: detail.to_owned(),
        });
    }
    for folder in target.ancestors().take(2) {
        disk.sync_folder(folder).map_err(unfinished)?;
    }
    note_sorted(disk, folders, tagger, run, &journal).map_err(unfinished)?;
    journal.result.left = clear_delivery(disk, &folders.incoming, &journal);
    remember(disk, run, &journal).map_err(unfinished)?;
    clear_run(disk, run).map_err(unfinished)?;
    Ok(journal.result)
}

/// Keeps what this run put into the folder and what went to the bin for it,
/// so that an admin can take it back.
fn note_sorted(
    disk: &Disk,
    folders: &Folders,
    tagger: &Tagger,
    run: &Path,
    journal: &Journal,
) -> io::Result<()> {
    let Some((number, files)) = &journal.note else {
        return Ok(());
    };
    let before = note::read(&folders.music, journal.album)?;
    if before.as_ref().is_some_and(|note| note.run == *number) {
        return Ok(());
    }
    let folder = &journal.result.folder;
    let new = note::in_place(folders, tagger, run, folder, files)?;
    let mut gone = Vec::new();
    for old in &journal.result.replaced {
        let Some(mut found) = note::in_bin(folders, &journal.bin, folder, old)? else {
            continue;
        };
        let stamp = journal.old.iter().find(|(path, _)| path == old);
        let known = before.as_ref().filter(|note| note.folder == *folder);
        if let Some(was) = known.zip(stamp).and_then(|(n, (_, s))| n.placed(old, s)) {
            (found.was.audio, found.was.own) = (was.audio.clone(), was.own);
            found.was.came.clone_from(&was.came);
        }
        gone.push(found);
    }
    let note = Note::after(before, *number, &journal.result, new, gone);
    note::write(disk, &folders.music, journal.album, &note)
}

/// The whole album in one step. `false` if something is in its place.
fn place_folder(disk: &Disk, folders: &Folders, run: &Path, folder: &str) -> io::Result<bool> {
    let staged = run.join(STAGED);
    if !is_there(&staged)? {
        return Ok(true);
    }
    let artist = folder.rsplit_once('/').map_or("", |(artist, _)| artist);
    disk.create_folder(&folders.music, artist)?;
    match disk.rename_new(&staged, &folders.music.join(folder)) {
        Err(err) if err.kind() == ErrorKind::AlreadyExists => Ok(false),
        result => result.map(|()| true),
    }
}

/// File by file into a folder that is there.
fn place_files(
    disk: &Disk,
    folders: &Folders,
    run: &Path,
    journal: &mut Journal,
) -> io::Result<bool> {
    disk.create_folder(&folders.music, &journal.result.folder)?;
    let target = folders.music.join(&journal.result.folder);
    for file in &mut journal.files {
        let from = run.join(STAGED).join(&file.name);
        if !is_there(&from)? {
            continue;
        }
        match disk.rename_new(&from, &target.join(&file.name)) {
            // Never overwritten; the delivered file stays then.
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                if file.source.is_none() {
                    // The cover.
                    journal.cover = None;
                }
                not_placed(&mut journal.result, file);
            }
            result => result?,
        }
    }
    Ok(true)
}

/// The delivered file stays, and the answer says so.
fn not_placed(result: &mut Sorted, file: &mut StagedFile) {
    if let Some(source) = file.source.take() {
        result.added = result.added.saturating_sub(1);
        result.there = result.there.saturating_sub(1);
        result.missing.push(source.track);
    }
}

/// Before any new file is in its place.
pub(crate) fn note_kept(
    disk: &Disk,
    run: &Path,
    bin_done: &Path,
    kept: &[String],
) -> io::Result<()> {
    let part = run.join("bin-done.part");
    disk.step()?;
    let mut file = File::create(&part)?;
    file.write_all(&serde_json::to_vec(kept)?)?;
    file.sync_all()?;
    disk.step()?;
    fs::rename(&part, bin_done)?;
    disk.sync_folder(run)
}

/// Path and stamp of these files in the album's folder.
fn stamps<'a>(
    folders: &Folders,
    folder: &str,
    files: impl Iterator<Item = &'a String>,
) -> Result<Vec<(String, String)>, Problem> {
    files
        .map(|file| {
            let path = format!("{folder}/{file}");
            match disk::open_below(&folders.music, &path) {
                Ok((_, stamp)) => Ok((file.clone(), stamp)),
                Err(err) if err.kind() == ErrorKind::NotFound => {
                    Err(Problem::StillWriting { path })
                }
                Err(err) => Err(Problem::from(err).at(&folders.music.join(&path))),
            }
        })
        .collect()
}

/// Moves the old files and returns those that are not the ones the admin
/// agreed to any more: they stay. `None`: that is so before any was moved, and
/// none is.
pub(crate) fn to_bin(
    disk: &Disk,
    folders: &Folders,
    run: &Path,
    leaving: &Leaving,
    today: NaiveDate,
    mut begun: bool,
) -> io::Result<Option<Vec<String>>> {
    let album = leaving.folder;
    let bin = folders.bin.join(BIN);
    // The day of the move, which can be a later one than that of the order.
    let below = format!("{}/{}/{album}", today.format("%Y-%m-%d"), leaving.bin);
    let mut kept = Vec::new();
    let deleting = || {
        if is_there(&run.join(DELETING))? {
            return Ok(());
        }
        disk.step()?;
        File::create(run.join(DELETING))?.sync_all()?;
        disk.sync_folder(run)
    };
    for old in leaving.files {
        let from = format!("{album}/{old}");
        // Only a real file, and none behind a link.
        let now = match disk::open_below(&folders.music, &from) {
            Ok((_, now)) => now,
            Err(err) if err.kind() == ErrorKind::NotFound && begun => continue,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err),
        };
        let Some((_, stamp)) = leaving.stamps.iter().find(|(path, _)| path == old) else {
            kept.push(old.clone());
            continue;
        };
        // Another owner or other rights make no other file, and half of the
        // album is gone already.
        let stamp = if begun && disk::is_moved(&now, stamp) {
            &now
        } else {
            stamp
        };
        let to = format!("{below}/{old}");
        let folder = to.rsplit_once('/').map_or("", |(folder, _)| folder);
        disk.create_folder(&bin, folder)?;
        let folder = bin.join(folder);
        let moved = disk.move_file(&folders.music, &from, stamp, &bin.join(to), &deleting);
        if moved.is_err() && !begun && is_there(&folders.music.join(&from))? {
            // It did not go. If somebody deletes it before the next try, that
            // must not look like this run's work.
            let _ = disk.remove_file(&run.join(DELETING));
        }
        if moved? {
            begun = true;
        } else if !begun {
            return Ok(None);
        } else if is_there(&folders.music.join(&from))? {
            kept.push(old.clone());
        }
        disk.sync_folder(&folder)?;
    }
    Ok(Some(kept))
}

/// Writes down the success until the caller has it.
fn remember(disk: &Disk, run: &Path, journal: &Journal) -> io::Result<()> {
    let Some(workshop) = run.parent() else {
        return Ok(());
    };
    let done = Done {
        delivery: journal.delivery.clone(),
        agreed: journal.agreed.clone(),
        result: journal.result.clone(),
    };
    let part = run.join("done.part");
    disk.step()?;
    let mut file = File::create(&part)?;
    file.write_all(&serde_json::to_vec(&done)?)?;
    file.sync_all()?;
    disk.step()?;
    fs::rename(&part, done_file(workshop, journal.order))?;
    disk.sync_folder(workshop)
}

/// Deletes the delivered files that are in the album now, and the folder
/// once nothing is left in it. Returns what is left. Nothing here can fail
/// the order: the album is in its place.
fn clear_delivery(disk: &Disk, incoming: &Path, journal: &Journal) -> Option<Vec<String>> {
    let at = |path: &str| format!("{}/{path}", journal.delivered);
    let sources = journal.files.iter().filter_map(|file| file.source.as_ref());
    let cover = journal.cover.iter().map(|(path, stamp)| (path, stamp));
    for (path, stamp) in sources.map(|s| (&s.path, &s.stamp)).chain(cover) {
        if disk::open_below(incoming, &at(path)).is_ok_and(|(_, now)| now == *stamp) {
            let _ = disk.remove_below(incoming, &at(path), false);
        }
    }
    let listing = match disk::list_below(incoming, &journal.delivered) {
        Ok(listing) => listing,
        Err(ListError::Io(err)) if err.kind() == ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let (rubbish, mut left): (Vec<_>, Vec<_>) = listing
        .files
        .into_iter()
        .map(|file| file.path)
        // Whoever made the mark takes it away, and the folder with it.
        .filter(|path| path != MARK)
        .partition(|path| is_rubbish(path));
    left.extend(listing.odd);
    if left.is_empty() {
        for path in rubbish {
            let _ = disk.remove_below(incoming, &at(&path), false);
        }
        for folder in listing.folders {
            let _ = disk.remove_below(incoming, &at(&folder), true);
        }
        let _ = disk.remove_below(incoming, &journal.delivered, true);
    }
    Some(left)
}

/// What file managers leave behind.
fn is_rubbish(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.starts_with("._")
        || [".ds_store", "thumbs.db", "desktop.ini"].contains(&name.to_ascii_lowercase().as_str())
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
