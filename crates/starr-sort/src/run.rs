//! Carries a delivery into the music folder.
//!
//! Everything is prepared on copies in `.starr-sort/<run>/` inside the music
//! folder, so that the last step is a rename. A crash before the journal is
//! written leaves the old state, and the next run deletes the copies. A
//! crash after it leaves work the next run finishes: every step of
//! [`commit`] can be done twice, and the journal is the first thing to go
//! when all is done.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use chrono::{Days, NaiveDate};
use rustix::fs::{FlockOperation, flock};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::album::Album;
use crate::child::{ChildError, Tagger};
use crate::choose::{Choice, Fit, choose};
use crate::clues::AudioFile;
use crate::disk::{self, Disk, Entry, ListError, Listing};
use crate::library::{find, is_audio};
use crate::plan::{self, Plan, Shelf, is_cover, plan};
use crate::report::{BadFile, BadReason, MissingTrack, Problem, Sorted};

/// Below the music folder. The dot hides it from music servers.
const WORKSHOP: &str = ".starr-sort";
const JOURNAL: &str = "journal.json";
/// The album as it will be, below the run's folder.
const STAGED: &str = "album";
/// Exists once all old files are in the bin.
const BIN_DONE: &str = "bin-done";

const MAX_AUDIO_FILES: usize = 1_000;
const MAX_FILE: u64 = 4 * 1024 * 1024 * 1024;
/// These formats are held in memory while their tags are written.
const MAX_FILE_IN_MEMORY: u64 = 1024 * 1024 * 1024;
const MAX_DELIVERY: u64 = 100 * 1024 * 1024 * 1024;
const MAX_COVER: usize = 10 * 1024 * 1024;
/// Stays free: other programs use the disk too.
const KEEP_FREE: u64 = 1024 * 1024 * 1024;
/// Starr's own folder in the bin: all in it may be deleted.
const BIN: &str = "starr-bin";
/// How long replaced files stay in the bin.
const BIN_DAYS: u64 = 30;

/// One delivery and what is known about it.
#[derive(Debug, Clone)]
pub struct Order {
    pub id: Uuid,
    /// The delivered folder, directly in [`Folders::incoming`].
    pub folder: String,
    pub album: Album,
    /// The admin's answer to [`Problem::Unclear`].
    pub edition: Option<Uuid>,
    /// JPEG or PNG. Without it, one delivered as `cover.jpg` is taken.
    pub cover: Option<Vec<u8>>,
    /// The admin wants this version instead of the one that is there.
    pub replace: bool,
}

#[derive(Debug, Clone)]
pub struct Folders {
    /// Holds one folder per delivery.
    pub incoming: PathBuf,
    pub music: PathBuf,
    /// Must not be a folder the music servers read.
    pub bin: PathBuf,
}

/// Sorts one delivery into the music folder. `today` names the folder in the
/// bin.
///
/// A success is remembered, and asking again gives the same answer, until
/// [`confirm`] says that the caller has it: a crash in between must not sort
/// what the first run left over, or replace files twice.
pub fn sort(
    order: &Order,
    folders: &Folders,
    tagger: &Tagger,
    today: NaiveDate,
) -> Result<Sorted, Problem> {
    sort_on(&Disk::real(), order, folders, tagger, today)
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
/// many folders that were. Looks only at the folder that [`sort`] made there.
pub fn empty_bin(bin: &Path, today: NaiveDate) -> io::Result<usize> {
    let Some(oldest) = today.checked_sub_days(Days::new(BIN_DAYS)) else {
        return Ok(0);
    };
    let entries = match fs::read_dir(bin.join(BIN)) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(0),
        Err(err) => return Err(err),
    };
    let mut deleted = 0;
    for entry in entries {
        let entry = entry?;
        let date = entry
            .file_name()
            .to_str()
            .filter(|name| name.len() == 10)
            .and_then(|name| name.parse::<NaiveDate>().ok());
        if entry.file_type()?.is_dir() && date.is_some_and(|date| date < oldest) {
            fs::remove_dir_all(entry.path())?;
            deleted += 1;
        }
    }
    Ok(deleted)
}

fn sort_on(
    disk: &Disk,
    order: &Order,
    folders: &Folders,
    tagger: &Tagger,
    today: NaiveDate,
) -> Result<Sorted, Problem> {
    let workshop = folders.music.join(WORKSHOP);
    disk.create_folder(&folders.music, WORKSHOP)?;
    let _lock = lock(&workshop)?;
    let stuck = recover(disk, &workshop, folders)?;
    if let Some(done) = Done::of(&workshop, order.id)? {
        // An answer to another question does not count.
        if done.replace == order.replace {
            return Ok(done.result);
        }
        disk.remove_file(&done_file(&workshop, order.id))?;
    }
    if order.folder.contains('/') || !disk::is_below(&order.folder) {
        return Err(io::Error::from(ErrorKind::InvalidInput).into());
    }
    let delivered = folders.incoming.join(&order.folder);
    let listing = match disk::list(&delivered) {
        Ok(listing) => listing,
        Err(ListError::Io(err)) if err.kind() == ErrorKind::NotFound => Listing::default(),
        Err(ListError::Io(err)) => return Err(err.into()),
        Err(ListError::TooMuch) => return Err(Problem::TooMuch),
    };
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
    let files = read_all(&delivered, &audio, tagger)?;
    let shelf = find(&folders.music, tagger, &order.album)?;
    if let Some((_, detail)) = stuck.iter().find(|(f, _)| *f == shelf.folder) {
        return Err(Problem::Unfinished {
            folder: shelf.folder,
            detail: detail.clone(),
        });
    }

    let fit = match choose(&files, &order.album, shelf.release(), order.edition) {
        Choice::Fits(fit) => fit,
        Choice::Unclear { reason, candidates } => {
            return Err(Problem::Unclear { reason, candidates });
        }
        Choice::WrongAlbum {
            album,
            artist,
            release_group,
        } => {
            return Err(Problem::WrongAlbum {
                album,
                artist,
                release_group,
            });
        }
    };
    let cover = cover(order, &delivered, &listing);
    let plan = planned(order, &fit, &files, &shelf, cover.is_some())?;
    let run = Run {
        disk,
        order,
        folders,
        tagger,
        today,
        delivered,
        folder: folders
            .music
            .join(WORKSHOP)
            .join(Uuid::new_v4().to_string()),
    };
    match run.prepare(&plan, &files, &audio, cover.as_deref()) {
        Ok(journal) => commit(disk, folders, &run.folder, journal),
        Err(problem) => {
            // The journal may be there although writing it reported an error.
            let _ = clear_run(disk, &run.folder);
            Err(problem)
        }
    }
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
        });
    }
    let other = listing.files.iter().map(|file| file.path.clone());
    Ok(Problem::NoAudio {
        other: other.chain(listing.odd.iter().cloned()).collect(),
    })
}

fn planned(
    order: &Order,
    fit: &Fit,
    files: &[AudioFile],
    shelf: &Shelf,
    cover: bool,
) -> Result<Plan, Problem> {
    let edition = order.album.editions.iter().find(|e| e.id == fit.release);
    // Cannot happen: the choice was made among them.
    let edition = edition.ok_or_else(|| Problem::Disk {
        detail: "edition not found".to_owned(),
    })?;
    plan(
        &order.album,
        edition,
        fit,
        files,
        shelf,
        order.replace,
        cover,
    )
}

/// One run at a time in a music folder. The lock ends with the process.
fn lock(workshop: &Path) -> Result<File, Problem> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(workshop.join("lock"))?;
    match flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Err(Errno::WOULDBLOCK) => Err(Problem::Busy),
        // Not every network file system can lock.
        _ => Ok(file),
    }
}

fn read_all(root: &Path, audio: &[&Entry], tagger: &Tagger) -> Result<Vec<AudioFile>, Problem> {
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
        let file = open_unchanged(root, &entry.path, &entry.stamp)?;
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
            Err(ChildError::Failed(detail)) => {
                return Err(Problem::Tagging {
                    path: entry.path.clone(),
                    detail,
                });
            }
        }
    }
    if bad.is_empty() {
        Ok(files)
    } else {
        Err(Problem::Unreadable { files: bad })
    }
}

fn open_unchanged(root: &Path, path: &str, stamp: &str) -> Result<File, Problem> {
    let still_writing = || Problem::StillWriting {
        path: path.to_owned(),
    };
    match disk::open_below(root, path) {
        Ok((file, now)) if now == stamp => Ok(file),
        Ok(_) => Err(still_writing()),
        Err(err) if err.kind() == ErrorKind::NotFound => Err(still_writing()),
        Err(err) => Err(err.into()),
    }
}

/// The cover to use: the one of the order, else a delivered one.
fn cover(order: &Order, delivered: &Path, listing: &Listing) -> Option<Vec<u8>> {
    let usable = |bytes: &[u8]| bytes.len() <= MAX_COVER && cover_extension(bytes).is_some();
    if let Some(cover) = order.cover.as_ref().filter(|cover| usable(cover)) {
        return Some(cover.clone());
    }
    listing
        .files
        .iter()
        .filter(|file| is_cover(&file.path) && file.size <= MAX_COVER as u64)
        .find_map(|file| {
            let (file, _) = disk::open_below(delivered, &file.path).ok()?;
            let mut bytes = Vec::new();
            file.take(MAX_COVER as u64 + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            usable(&bytes).then_some(bytes)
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

/// What is left to do once every copy is ready.
#[derive(Debug, Serialize, Deserialize)]
struct Journal {
    order: Uuid,
    /// The album's folder appears as a whole.
    whole: bool,
    /// Old files: from below the music folder, to below the bin.
    bin: Vec<(String, String)>,
    files: Vec<StagedFile>,
    /// Below the incoming folder.
    delivered: String,
    replace: bool,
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
    replace: bool,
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
    today: NaiveDate,
    delivered: PathBuf,
    folder: PathBuf,
}

impl Run<'_> {
    /// Makes the finished files in the staging folder and writes the
    /// journal. Changes nothing outside of it.
    fn prepare(
        &self,
        plan: &Plan,
        files: &[AudioFile],
        audio: &[&Entry],
        cover: Option<&[u8]>,
    ) -> Result<Journal, Problem> {
        self.check_space(plan, audio, cover.map_or(0, <[u8]>::len))?;
        let staged = self.folder.join(STAGED);
        self.disk.step()?;
        fs::create_dir(&self.folder)?;
        fs::create_dir(&staged)?;

        let mut done = Vec::new();
        let picture = cover.map(|_| self.folder.join("cover"));
        if let (Some(bytes), Some(path)) = (cover, &picture) {
            self.write_file(path, bytes)?;
            if plan.cover_file {
                let name = format!("cover.{}", cover_extension(bytes).unwrap_or("jpg"));
                self.write_file(&staged.join(&name), bytes)?;
                done.push(StagedFile { name, source: None });
            }
        }
        for planned in &plan.files {
            let (source, entry) = (&files[planned.file], audio[planned.file]);
            let path = staged.join(&planned.name);
            self.copy(entry, &path)?;
            self.disk.step()?;
            let tagging = |detail: String| Problem::Tagging {
                path: source.path.clone(),
                detail,
            };
            let file = OpenOptions::new().read(true).write(true).open(&path)?;
            self.tagger
                .write(
                    file,
                    &planned.tags,
                    picture.as_deref(),
                    &self.folder.join("order.json"),
                )
                .map_err(|err| self.full_or(tagging(err.to_string())))?;
            let file = File::open(&path)?;
            file.sync_all()?;
            let now = self
                .tagger
                .read(file)
                .map_err(|err| tagging(err.to_string()))?;
            if now.tags != planned.tags
                || now.sound != source.facts.sound
                || cover.is_some_and(|bytes| now.cover != Some(bytes.len()))
            {
                return Err(tagging("read back differently".to_owned()));
            }
            done.push(StagedFile {
                name: planned.name.clone(),
                source: Some(Source {
                    path: entry.path.clone(),
                    stamp: entry.stamp.clone(),
                    track: planned.track.clone(),
                }),
            });
        }
        disk::sync_folder(&staged);

        let folder = &plan.result.folder;
        // A name of its own: the same album may be replaced twice a day.
        let run = Uuid::new_v4().simple().to_string();
        let bin = format!("{BIN}/{}/{}", self.today.format("%Y-%m-%d"), &run[..8]);
        let journal = Journal {
            order: self.order.id,
            whole: plan.whole,
            bin: plan
                .bin
                .iter()
                .map(|old| (format!("{folder}/{old}"), format!("{bin}/{folder}/{old}")))
                .collect(),
            files: done,
            delivered: self.order.folder.clone(),
            replace: self.order.replace,
            result: plan.result.clone(),
        };
        let text = serde_json::to_vec(&journal).map_err(|err| Problem::Disk {
            detail: err.to_string(),
        })?;
        let part = self.folder.join("journal.part");
        self.write_file(&part, &text)?;
        self.disk.rename_new(&part, &self.folder.join(JOURNAL))?;
        disk::sync_folder(&self.folder);
        Ok(journal)
    }

    fn check_space(&self, plan: &Plan, audio: &[&Entry], cover: usize) -> Result<(), Problem> {
        let enough = |folder: &Path, needed: u64| {
            let free = self.disk.free(folder)?;
            if free < needed.saturating_add(KEEP_FREE) {
                return Err(Problem::DiskFull { needed, free });
            }
            Ok(())
        };
        let copies: u64 = plan.files.iter().map(|f| audio[f.file].size).sum();
        let covers = cover as u64 * (plan.files.len() as u64 + 2);
        enough(&self.folders.music, copies + covers)?;
        // The last step is a rename: a folder on a disk of its own fails it.
        let device = |path: &Path| fs::metadata(path).map(|found| found.dev());
        let target = self.folders.music.join(&plan.result.folder);
        let nearest = target.ancestors().find(|path| path.exists());
        if let Some(nearest) = nearest
            && device(nearest)? != device(&self.folders.music)?
        {
            return Err(io::Error::from(ErrorKind::CrossesDevices).into());
        }
        if !plan.bin.is_empty() {
            fs::create_dir_all(&self.folders.bin)?;
            if device(&self.folders.bin)? != device(&target)? {
                let mut old = 0;
                for path in &plan.bin {
                    old += fs::symlink_metadata(target.join(path))?.len();
                }
                enough(&self.folders.bin, old)?;
            }
        }
        Ok(())
    }

    fn write_file(&self, path: &Path, bytes: &[u8]) -> Result<(), Problem> {
        self.disk.step()?;
        let mut file = File::create_new(path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    }

    fn copy(&self, entry: &Entry, to: &Path) -> Result<(), Problem> {
        self.disk.step()?;
        let mut from = open_unchanged(&self.delivered, &entry.path, &entry.stamp)?;
        io::copy(&mut from, &mut File::create_new(to)?)?;
        if disk::stamp_of(&from)? != entry.stamp {
            return Err(Problem::StillWriting {
                path: entry.path.clone(),
            });
        }
        Ok(())
    }

    /// The child cannot say that the disk is full; its message is only text.
    fn full_or(&self, problem: Problem) -> Problem {
        match self.disk.free(&self.folders.music) {
            Ok(free) if free < 1024 * 1024 => Problem::DiskFull { needed: 0, free },
            _ => problem,
        }
    }
}

/// Finishes or clears away what earlier runs left. Returns the folders in
/// which one cannot be finished, and why.
fn recover(
    disk: &Disk,
    workshop: &Path,
    folders: &Folders,
) -> Result<Vec<(String, String)>, Problem> {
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
        let journal = match fs::read(run.join(JOURNAL)) {
            Ok(text) => serde_json::from_slice::<Journal>(&text)
                .ok()
                .filter(Journal::is_sane),
            Err(err) if err.kind() == ErrorKind::NotFound => None,
            Err(err) => return Err(err.into()),
        };
        // Starr makes no links.
        let linked = fs::symlink_metadata(run.join(STAGED)).is_ok_and(|found| found.is_symlink());
        let Some(journal) = journal.filter(|_| !linked) else {
            clear_run(disk, &run)?;
            continue;
        };
        let folder = journal.result.folder.clone();
        match commit(disk, folders, &run, journal) {
            // `NameTaken`: given up, and the delivery is where it was.
            Ok(_) | Err(Problem::NameTaken { .. }) => {}
            Err(problem) => stuck.push((folder, problem.to_string())),
        }
    }
    Ok(stuck)
}

/// The journal goes first: without it, whatever is left is only rubbish. A
/// journal beside half of its files would say that the other half is sorted.
fn clear_run(disk: &Disk, run: &Path) -> io::Result<()> {
    if is_there(&run.join(JOURNAL))? {
        disk.remove_file(&run.join(JOURNAL))?;
        disk::sync_folder(run);
    }
    let _ = disk.remove_tree(run);
    Ok(())
}

/// Not `Path::exists`: a disk that does not answer is no missing file.
fn is_there(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

impl Journal {
    /// Only names below the folders: the file lies where others can write.
    fn is_sane(&self) -> bool {
        let album = format!("{}/", self.result.folder);
        disk::is_below(&self.result.folder)
            && disk::is_below(&self.delivered)
            && !self.delivered.contains('/')
            && self.bin.iter().all(|(from, to)| {
                from.starts_with(&album) && disk::is_below(from) && disk::is_below(to)
            })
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
/// whether it was done before.
fn commit(
    disk: &Disk,
    folders: &Folders,
    run: &Path,
    mut journal: Journal,
) -> Result<Sorted, Problem> {
    let folder = journal.result.folder.clone();
    let target = folders.music.join(&folder);
    let unfinished = |err: io::Error| Problem::Unfinished {
        folder: folder.clone(),
        detail: err.kind().to_string(),
    };

    // Afterwards, a new file may have the name of an old one: once is enough.
    let bin_done = run.join(BIN_DONE);
    if !journal.bin.is_empty() && !is_there(&bin_done).map_err(unfinished)? {
        to_bin(disk, folders, &journal.bin)
            .and_then(|()| disk.step())
            .and_then(|()| File::create(&bin_done)?.sync_all())
            .map_err(unfinished)?;
        disk::sync_folder(run);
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
    disk::sync_folder(&target);
    if let Some(folder) = target.parent() {
        disk::sync_folder(folder);
    }

    // The originals go only when their copies are seen in their places.
    for file in &mut journal.files {
        if !is_there(&target.join(&file.name)).map_err(unfinished)? {
            not_placed(&mut journal.result, file);
        }
    }
    journal.result.left = clear_delivery(disk, &folders.incoming, &journal);
    remember(disk, run, &journal).map_err(unfinished)?;
    clear_run(disk, run).map_err(unfinished)?;
    Ok(journal.result)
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

fn to_bin(disk: &Disk, folders: &Folders, files: &[(String, String)]) -> io::Result<()> {
    fs::create_dir_all(&folders.bin)?;
    for (from, to) in files {
        // Only a real file, and none behind a link.
        match disk::open_below(&folders.music, from) {
            Ok(_) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        }
        let folder = to.rsplit_once('/').map_or("", |(folder, _)| folder);
        disk.create_folder(&folders.bin, folder)?;
        let (from, to) = (folders.music.join(from), folders.bin.join(to));
        match disk.move_file(&from, &to) {
            // Copied to another disk; only the original was left to delete.
            Err(err) if err.kind() == ErrorKind::AlreadyExists && same_content(&from, &to)? => {
                disk.remove_file(&from)?;
            }
            result => result?,
        }
        disk::sync_folder(&folders.bin.join(folder));
    }
    Ok(())
}

fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    let (a, b) = (File::open(a)?, File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut a, mut b) = (BufReader::new(a), BufReader::new(b));
    loop {
        let (left, right) = (a.fill_buf()?, b.fill_buf()?);
        let length = left.len().min(right.len());
        if length == 0 {
            return Ok(left.is_empty() && right.is_empty());
        }
        if left[..length] != right[..length] {
            return Ok(false);
        }
        a.consume(length);
        b.consume(length);
    }
}

/// Writes down the success until the caller has it.
fn remember(disk: &Disk, run: &Path, journal: &Journal) -> io::Result<()> {
    let Some(workshop) = run.parent() else {
        return Ok(());
    };
    let done = Done {
        replace: journal.replace,
        result: journal.result.clone(),
    };
    let part = run.join("done.part");
    disk.step()?;
    let mut file = File::create(&part)?;
    file.write_all(&serde_json::to_vec(&done)?)?;
    file.sync_all()?;
    disk.step()?;
    fs::rename(&part, done_file(workshop, journal.order))?;
    disk::sync_folder(workshop);
    Ok(())
}

/// Deletes the delivered files that are sorted, and the folder once nothing
/// of worth is left in it. Returns what is left. Nothing here can fail the
/// order: the album is in its place.
fn clear_delivery(disk: &Disk, incoming: &Path, journal: &Journal) -> Vec<String> {
    let root = &incoming.join(&journal.delivered);
    for source in journal.files.iter().filter_map(|file| file.source.as_ref()) {
        if disk::open_below(root, &source.path).is_ok_and(|(_, now)| now == source.stamp) {
            let _ = disk.remove_below(root, &source.path, false);
        }
    }
    let Ok(listing) = disk::list(root) else {
        return Vec::new();
    };
    let (rubbish, mut left): (Vec<_>, Vec<_>) = listing
        .files
        .into_iter()
        .map(|file| file.path)
        .partition(|path| is_rubbish(path));
    left.extend(listing.odd);
    if left.is_empty() {
        for path in rubbish {
            let _ = disk.remove_below(root, &path, false);
        }
        for folder in listing.folders {
            let _ = disk.remove_below(root, &folder, true);
        }
        if disk.step().is_ok() {
            let _ = fs::remove_dir(root);
        }
    }
    left
}

/// What accompanies a download and has no use without it.
fn is_rubbish(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    is_cover(name)
        || name.starts_with("._")
        || [".ds_store", "thumbs.db", "desktop.ini"].contains(&lower.as_str())
        || lower.rsplit_once('.').is_some_and(|(_, extension)| {
            ["m3u", "m3u8", "cue", "log", "nfo", "sfv", "md5"].contains(&extension)
        })
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
