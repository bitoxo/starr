//! Makes another edition of an album that has its place already.
//!
//! The same audio gets other names and tags: a swap ([`crate::swap`]) whose
//! new files are copies of the old ones. Files without a track in the other
//! edition go to the bin with the old copies, and count again when it is yet
//! another edition. The same goes for what a sort left over, as long as
//! somebody has it: those files are read and stay where they are.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::album::{Album, Edition, Track};
use crate::child::{ChildError, Tagger};
use crate::choose::{Choice, Fit, Quality, Sure, Wishes, choose, editions};
use crate::clues::AudioFile;
use crate::disk::{self, Disk, ListError};
use crate::library::is_audio;
use crate::names::key;
use crate::note::{self, Came, Corrected, Placed, There};
use crate::plan::PlannedFile;
use crate::report::{MissingTrack, Problem};
use crate::run::{BIN, Folders, STAGED, Workplace, is_there};
use crate::swap::{Job, Opened, Refused, Swap, Task, Uncorrected, open};
use crate::tags::Tags;

/// An album that may be another edition.
#[derive(Debug, Clone, Copy)]
pub struct Shelved<'a> {
    pub album: &'a Album,
    /// The state of the folder the admin meant ([`note::Holds::run`]).
    pub run: Uuid,
    /// Which of several files of one track is taken.
    pub quality: Quality,
    /// Folders below the incoming one in which files of this album may still
    /// lie.
    pub aside: &'a [String],
}

/// What the album can be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offers {
    /// What it is now.
    pub there: Option<Uuid>,
    /// Since when the oldest file is in the bin that could return.
    pub day: Option<NaiveDate>,
    /// The likeliest first.
    pub editions: Vec<Offer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub release: Uuid,
    /// Tracks it has, and how many of them there is a file for.
    pub tracks: usize,
    pub fit: usize,
    pub missing: Vec<MissingTrack>,
    /// Names of the files in the folder that would go.
    pub left: Vec<String>,
    /// Files that would come into the folder.
    pub added: usize,
    /// Files that stay the same track with another name, or with another
    /// title or number: by these, music servers know them.
    pub renamed: usize,
    pub retitled: usize,
    /// Everything that would happen. Only this very plan is carried out.
    pub plan: String,
}

/// The admin's word that it is this edition.
#[derive(Debug, Clone, Copy)]
pub struct Chosen<'a> {
    /// Its number: it is carried out once.
    pub task: Uuid,
    pub release: Uuid,
    /// The [`Offer::plan`] the admin saw.
    pub plan: &'a str,
}

/// Looks at the files and says what they can be. Changes nothing.
pub fn offers(
    shelved: Shelved,
    folders: &Folders,
    tagger: &Tagger,
    today: NaiveDate,
) -> Result<Offers, Uncorrected> {
    let disk = Disk::real();
    let run = shelved.run;
    let (_lock, note) = match open(&disk, folders, tagger, shelved.album.id, run, None, today)? {
        Opened::Note(lock, note) => (lock, *note),
        Opened::Done(_) => return Err(Uncorrected::Refused(Refused::Changed)),
    };
    let job = Job {
        at: Workplace {
            disk: &disk,
            folders,
            run: Path::new(""),
        },
        tagger,
        album: shelved.album.id,
        note,
    };
    let sources = job.sources(shelved.aside)?;
    let files: Vec<AudioFile> = sources.iter().map(|source| source.file.clone()).collect();
    let wishes = Wishes {
        quality: shelved.quality,
        ..Wishes::default()
    };
    let plans = editions(&files, shelved.album, &wishes);
    let offers = plans
        .iter()
        .filter_map(|fit| Labels::new(shelved, fit, &sources));
    Ok(Offers {
        there: job.note.edition.as_ref().map(|there| there.release),
        day: sources.iter().filter_map(Source::day).min(),
        editions: offers.map(|labels| labels.offer(&sources)).collect(),
    })
}

/// Carries it out. Once it is, asking again gives the same answer until there
/// is another word. `still` is asked right before the first file is moved.
pub fn relabel(
    shelved: Shelved,
    chosen: Chosen,
    folders: &Folders,
    tagger: &Tagger,
    today: NaiveDate,
    still: &dyn Fn() -> bool,
) -> Result<Corrected, Uncorrected> {
    relabel_on(
        &Disk::real(),
        shelved,
        chosen,
        folders,
        tagger,
        today,
        still,
    )
}

pub(crate) fn relabel_on(
    disk: &Disk,
    shelved: Shelved,
    chosen: Chosen,
    folders: &Folders,
    tagger: &Tagger,
    today: NaiveDate,
    still: &dyn Fn() -> bool,
) -> Result<Corrected, Uncorrected> {
    let (album, task) = (shelved.album.id, Some(chosen.task));
    let (_lock, note) = match open(disk, folders, tagger, album, shelved.run, task, today)? {
        Opened::Note(lock, note) => (lock, *note),
        Opened::Done(corrected) => return Ok(corrected),
    };
    Job::run(disk, folders, tagger, album, note, today, |job| {
        job.relabelled(shelved, chosen, still)
    })
}

/// A file that can be a track, wherever it is.
struct Source {
    /// Path and tags as it was delivered: those Starr wrote say only what
    /// was taken for right.
    file: AudioFile,
    /// The tags it has now.
    now: Tags,
    sum: String,
    size: u64,
    /// As it was when this was found out.
    stamp: String,
    from: From,
}

impl Source {
    /// Since when it is in the bin.
    fn day(&self) -> Option<NaiveDate> {
        match &self.from {
            From::Bin(path) => note::day_of(path),
            From::Album(_) | From::Aside(_) => None,
        }
    }
}

enum From {
    Album(Box<Placed>),
    /// Below Starr's folder in the bin.
    Bin(String),
    /// Below the incoming folder.
    Aside(String),
}

/// Every file of an edition with its new name and tags.
struct Labels<'a> {
    edition: &'a Edition,
    files: Vec<PlannedFile>,
    missing: Vec<MissingTrack>,
    plan: String,
}

impl<'a> Labels<'a> {
    /// `None` for an edition the album does not have.
    fn new(shelved: Shelved<'a>, fit: &Fit, sources: &[Source]) -> Option<Self> {
        let album = shelved.album;
        let mut editions = album.editions.iter();
        let edition = editions.find(|edition| edition.id == fit.release)?;
        let tracks: Vec<(u32, &Track)> = edition.tracks().collect();
        let labelled = |&(at, track): &(usize, usize)| {
            PlannedFile::new(album, edition, at, &sources[at].file, tracks[track])
        };
        let files: Vec<PlannedFile> = fit.tracks.iter().map(labelled).collect();
        let missing = fit.missing.iter();
        let missing = missing.map(|&at| MissingTrack::new(edition, tracks[at].0, tracks[at].1));
        let mut plan = Sha256::new();
        plan.update(shelved.run);
        plan.update(edition.id);
        for source in sources {
            plan.update(&source.sum);
            if let From::Album(placed) = &source.from {
                plan.update(&placed.name);
            }
            plan.update([0]);
        }
        for file in &files {
            // `Debug` names every field.
            plan.update(format!("{} {} {:?}", file.file, file.name, file.tags));
        }
        let plan = plan
            .finalize()
            .iter()
            .fold(String::new(), |text, byte| format!("{text}{byte:02x}"));
        Some(Self {
            edition,
            files,
            missing: missing.collect(),
            plan,
        })
    }

    fn offer(&self, sources: &[Source]) -> Offer {
        let (mut added, mut renamed, mut retitled) = (0, 0, 0);
        for file in &self.files {
            let source = &sources[file.file];
            let From::Album(placed) = &source.from else {
                added += 1;
                continue;
            };
            let names = |tags: &Tags| {
                (
                    tags.album_artist.clone(),
                    tags.album.clone(),
                    tags.disc,
                    tags.number,
                    tags.title.clone(),
                )
            };
            renamed += usize::from(placed.name != file.name);
            retitled += usize::from(names(&source.now) != names(&file.tags));
        }
        let stays: HashSet<usize> = self.files.iter().map(|file| file.file).collect();
        let goes = (0..).zip(sources).filter(|(at, _)| !stays.contains(at));
        let left = goes.filter_map(|(_, source)| match &source.from {
            From::Album(placed) => Some(placed.name.clone()),
            _ => None,
        });
        Offer {
            release: self.edition.id,
            tracks: self.edition.tracks().count(),
            fit: self.files.len(),
            missing: self.missing.clone(),
            left: left.collect(),
            added,
            renamed,
            retitled,
            plan: self.plan.clone(),
        }
    }
}

impl Job<'_> {
    /// Copies every file of the edition with its new tags and writes the
    /// journal. Changes nothing outside of the run's folder.
    fn relabelled(
        &self,
        shelved: Shelved,
        chosen: Chosen,
        still: &dyn Fn() -> bool,
    ) -> Result<Swap, Uncorrected> {
        let changed = || Uncorrected::Refused(Refused::Changed);
        let sources = self.sources(shelved.aside)?;
        let files: Vec<AudioFile> = sources.iter().map(|source| source.file.clone()).collect();
        let wishes = Wishes {
            chosen: Some(chosen.release),
            quality: shelved.quality,
            ..Wishes::default()
        };
        let fit = match choose(&files, shelved.album, None, &wishes) {
            // An edition nobody knows any more is no word at all to it.
            Choice::Fits(fit) if fit.sure == Sure::Chosen && fit.release == chosen.release => fit,
            _ => return Err(changed()),
        };
        let labels = Labels::new(shelved, &fit, &sources)
            .filter(|labels| labels.plan == chosen.plan)
            .ok_or_else(changed)?;

        let (mut leaving, mut stamps) = (Vec::new(), Vec::new());
        for source in &sources {
            if let From::Album(placed) = &source.from {
                stamps.push((placed.name.clone(), source.stamp.clone()));
                leaving.push(Placed::clone(placed));
            }
        }
        let folder = &self.note.folder;
        let free: HashSet<String> = leaving.iter().map(|file| key(&file.name)).collect();
        for file in &labels.files {
            let place = self.at.folders.music.join(folder).join(&file.name);
            if !free.contains(&key(&file.name)) && is_there(&place)? {
                return Err(Uncorrected::Refused(Refused::NameTaken));
            }
        }
        let names: Vec<String> = leaving.iter().map(|file| file.name.clone()).collect();
        let size = labels.files.iter().map(|f| sources[f.file].size).sum();
        self.at.check_target(folder, &names, size)?;
        let staged = self.at.run.join(STAGED);
        self.at.disk.step()?;
        fs::create_dir(&staged)?;
        let mut returning = Vec::new();
        for file in &labels.files {
            returning.push(self.label(file, &sources[file.file], &staged)?);
        }
        self.at.disk.sync_folder(&staged)?;

        let stay = self.note.placed.iter().filter(|f| !is_audio(&f.name));
        let there = There {
            release: labels.edition.id,
            expected: labels.edition.tracks().count(),
            missing: labels.missing,
        };
        let mut swap = self.swap(leaving, stamps, stay.cloned().collect());
        let relabels = chosen.task;
        swap.task = Task::Relabels { relabels };
        (swap.returning, swap.edition, swap.same) = (returning, Some(there), true);
        self.begin(swap, still)
    }

    /// A copy with the new tags, ready to be put into its place.
    fn label(
        &self,
        file: &PlannedFile,
        source: &Source,
        staged: &Path,
    ) -> Result<Placed, Uncorrected> {
        let (root, below) = self.path(&source.from);
        let path = staged.join(&file.name);
        self.at.disk.step()?;
        let (mut from, stamp) = disk::open_below(&root, &below)?;
        io::copy(&mut from, &mut File::create_new(&path)?)?;
        if stamp != source.stamp || disk::stamp_of(&from)? != stamp {
            return Err(Uncorrected::Refused(Refused::Changed));
        }
        self.at.disk.step()?;
        let (stamp, sum) = self
            .at
            .label(self.tagger, &path, &source.file, &file.tags, None)?;
        if sum != source.sum {
            return Err(Uncorrected::Refused(Refused::Changed));
        }
        Ok(Placed {
            name: file.name.clone(),
            stamp,
            audio: Some(sum),
            own: false,
            came: Some(Came {
                path: source.file.path.clone(),
                tags: source.file.facts.tags.clone(),
            }),
        })
    }

    fn path(&self, from: &From) -> (PathBuf, String) {
        let folders = self.at.folders;
        match from {
            From::Album(placed) => (
                folders.music.clone(),
                format!("{}/{}", self.note.folder, placed.name),
            ),
            From::Bin(path) => (folders.bin.join(BIN), path.clone()),
            From::Aside(path) => (folders.incoming.clone(), path.clone()),
        }
    }

    /// Everything that can be a track. Refused if there is audio in the
    /// folder that Starr did not put there: nobody knows what it is.
    fn sources(&self, aside: &[String]) -> Result<Vec<Source>, Uncorrected> {
        let refused = |why| Err(Uncorrected::Refused(why));
        let audio = || self.note.placed.iter().filter(|f| is_audio(&f.name));
        let mut sources = Vec::new();
        for file in audio() {
            let Some(stamp) = self.is_there_still(file)? else {
                continue;
            };
            let sum = file.audio.clone();
            match self.source(From::Album(Box::new(file.clone())), file.came.as_ref(), sum)? {
                Some(source) if source.stamp == stamp => sources.push(source),
                _ => return refused(Refused::Changed),
            }
        }
        let is_whole = sources.len() == audio().count();
        if !is_whole && self.is_elsewhere()? {
            return refused(Refused::Changed);
        }
        if sources.is_empty() {
            return refused(Refused::Gone);
        }
        let known: HashSet<String> = audio().map(|file| key(&file.name)).collect();
        let listing = match disk::list_below(&self.at.folders.music, &self.note.folder) {
            Ok(listing) => listing,
            Err(ListError::Io(err)) => return Err(err.into()),
            Err(ListError::TooMuch) => return refused(Refused::Changed),
        };
        let mut there = listing.files.iter().filter(|file| is_audio(&file.path));
        if audio().any(|file| file.own) || there.any(|file| !known.contains(&key(&file.path))) {
            return refused(Refused::OwnFiles);
        }

        for file in &self.note.aside.spare {
            let Ok((open, stamp)) = disk::open_below(&self.at.folders.bin.join(BIN), &file.path)
            else {
                continue;
            };
            match self.is_same(&file.was, open, &stamp) {
                Err(Uncorrected::Refused(_)) => continue,
                result => result?,
            }
            let from = From::Bin(file.path.clone());
            let source = self.source(from, file.was.came.as_ref(), file.was.audio.clone())?;
            sources.extend(source);
        }
        self.add_aside(aside, &mut sources)?;
        Ok(sources)
    }

    /// Files a sort left over, known by their audio, if it is not among the
    /// others already.
    fn add_aside(&self, aside: &[String], sources: &mut Vec<Source>) -> Result<(), Uncorrected> {
        let mut wanted: HashSet<&str> = self.note.aside.left.iter().map(String::as_str).collect();
        for source in sources.iter() {
            wanted.remove(source.sum.as_str());
        }
        let incoming = &self.at.folders.incoming;
        for folder in aside {
            if wanted.is_empty() {
                break;
            }
            let listing = match disk::list_below(incoming, folder) {
                Ok(listing) => listing,
                Err(ListError::Io(err)) if !note::is_absent(&err) => return Err(err.into()),
                Err(_) => continue,
            };
            for entry in listing.files.iter().filter(|file| is_audio(&file.path)) {
                let path = format!("{folder}/{}", entry.path);
                let Ok((open, _)) = disk::open_below(incoming, &path) else {
                    continue;
                };
                let Some(sum) = self.sum(&entry.path, open)? else {
                    continue;
                };
                if !wanted.contains(sum.as_str()) {
                    continue;
                }
                if let Some(mut source) = self.source(From::Aside(path), None, Some(sum))? {
                    source.file.path.clone_from(&entry.path);
                    wanted.remove(source.sum.as_str());
                    sources.push(source);
                }
            }
        }
        Ok(())
    }

    /// `None` if nobody can read the file, or if it is not there.
    fn source(
        &self,
        from: From,
        came: Option<&Came>,
        sum: Option<String>,
    ) -> Result<Option<Source>, Uncorrected> {
        let (root, below) = self.path(&from);
        let (open, stamp) = match disk::open_below(&root, &below) {
            Ok(found) => found,
            Err(err) if note::is_absent(&err) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let size = open.metadata()?.len();
        let sum = match sum {
            Some(sum) => Some(sum),
            None => self.sum(&below, open.try_clone()?)?,
        };
        let facts = match self.tagger.read(disk::open_below(&root, &below)?.0) {
            Ok(facts) => facts,
            Err(ChildError::Failed(detail)) => return Err(Problem::Tagger { detail }.into()),
            Err(_) => return Ok(None),
        };
        let Some(sum) = sum else { return Ok(None) };
        let now = facts.tags.clone();
        let mut file = AudioFile {
            path: match &from {
                From::Album(placed) => placed.name.clone(),
                From::Bin(path) | From::Aside(path) => path.clone(),
            },
            facts,
        };
        if let Some(came) = came {
            file.path.clone_from(&came.path);
            file.facts.tags = came.tags.clone();
        }
        Ok(Some(Source {
            file,
            now,
            sum,
            size,
            stamp,
            from,
        }))
    }
}
