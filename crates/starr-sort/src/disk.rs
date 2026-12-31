//! Files and folders: nothing here follows a link inside a delivery or
//! overwrites a file.

use std::collections::hash_map::DefaultHasher;
use std::ffi::{CStr, OsStr};
use std::fs::{self, File};
use std::hash::{Hash, Hasher};
use std::io::{self, BufRead, BufReader, ErrorKind};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path};

use rustix::fs::{AtFlags, CWD, Dir, FileType, Mode, OFlags, RenameFlags, Stat};
use rustix::io::Errno;

/// Limits of one folder: far above a large box set.
pub const MAX_ENTRIES: usize = 5_000;
pub const MAX_DEPTH: usize = 4;

/// The end of the name of a file that is not complete yet.
pub const PART: &str = ".starr-part";

const FOLDER: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// A regular file below a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// With `/` between folders.
    pub path: String,
    pub size: u64,
    /// Changes whenever the file does.
    pub stamp: String,
}

#[derive(Debug, Default)]
pub struct Listing {
    /// Sorted by path.
    pub files: Vec<Entry>,
    /// Folders below, the deepest first.
    pub folders: Vec<String>,
    /// Links, devices, names that are not Unicode: never touched.
    pub odd: Vec<String>,
    /// When the folder or anything in it last changed in any way, in seconds
    /// by the clock of its file system.
    pub changed: i64,
}

impl Listing {
    /// Another value whenever a file in there changed.
    #[must_use]
    pub fn look(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        for file in &self.files {
            (&file.path, &file.stamp).hash(&mut hasher);
        }
        (&self.folders, &self.odd).hash(&mut hasher);
        hasher.finish()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ListError {
    #[error("too many files or too many folders inside each other")]
    TooMuch,
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Every step that changes something on the disk goes through this, so that
/// a test can end the program at each of them.
pub struct Disk {
    #[cfg(test)]
    pub before: Box<dyn Fn() -> io::Result<()>>,
    #[cfg(test)]
    pub syncs: OnSync,
    #[cfg(test)]
    pub free: Option<u64>,
    /// As if this folder were a mount of its own.
    #[cfg(test)]
    pub mount: Option<std::path::PathBuf>,
}

#[cfg(test)]
type OnSync = Box<dyn Fn(&Path) -> io::Result<()>>;

impl Disk {
    #[cfg(not(test))]
    pub fn real() -> Self {
        Self {}
    }

    #[cfg(test)]
    pub fn real() -> Self {
        Self {
            before: Box::new(|| Ok(())),
            syncs: Box::new(|_| Ok(())),
            free: None,
            mount: None,
        }
    }

    #[cfg_attr(not(test), allow(clippy::unused_self, clippy::unnecessary_wraps))]
    pub fn step(&self) -> io::Result<()> {
        #[cfg(test)]
        (self.before)()?;
        Ok(())
    }

    /// Bytes an ordinary user may still write.
    #[cfg_attr(not(test), allow(clippy::unused_self))]
    pub fn free(&self, folder: &Path) -> io::Result<u64> {
        #[cfg(test)]
        if let Some(free) = self.free {
            return Ok(free);
        }
        let disk = rustix::fs::statvfs(folder)?;
        Ok(disk.f_bavail.saturating_mul(disk.f_frsize))
    }

    /// Creates the folder and those above it, up to `root`, which must
    /// exist. None of them may be a link.
    pub fn create_folder(&self, root: &Path, below: &str) -> io::Result<()> {
        let mut path = root.to_owned();
        for part in parts(below)? {
            path.push(part);
            match fs::symlink_metadata(&path) {
                Ok(found) if found.is_dir() => {}
                Ok(_) => return Err(ErrorKind::NotADirectory.into()),
                Err(err) if err.kind() == ErrorKind::NotFound => {
                    self.step()?;
                    fs::create_dir(&path)?;
                    if let Some(above) = path.parent() {
                        self.sync_folder(above)?;
                    }
                }
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    /// Moves a file or folder on one file system. Fails with
    /// `AlreadyExists` when something is there.
    pub fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step()?;
        #[cfg(test)]
        if let Some(mount) = &self.mount
            && from.starts_with(mount) != to.starts_with(mount)
        {
            return Err(ErrorKind::CrossesDevices.into());
        }
        match rustix::fs::renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
            // Some network and union file systems do not know the flag.
            // Starr is the only one that writes there, so looking first will
            // do.
            Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => {
                if fs::symlink_metadata(to).is_ok() {
                    return Err(ErrorKind::AlreadyExists.into());
                }
                fs::rename(from, to)
            }
            result => result.map_err(io::Error::from),
        }
    }

    /// Moves the file `below` `root`, to another file system too. The file is
    /// complete at one of the two places at any time. `false`: it is not, or
    /// no longer, the one with this stamp, and stays. `copied` is called right
    /// before the original of a copy is deleted.
    pub fn move_file(
        &self,
        root: &Path,
        below: &str,
        stamp: &str,
        to: &Path,
        copied: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<bool> {
        let from = root.join(below);
        let is_same = || match open_below(root, below) {
            Ok((_, now)) => Ok(now == stamp),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
            Err(err) => Err(err),
        };
        if !is_same()? {
            return Ok(false);
        }
        match self.rename_new(&from, to) {
            Err(err) if err.kind() == ErrorKind::CrossesDevices => {}
            result => return result.map(|()| true),
        }
        let folder = to.parent().ok_or(ErrorKind::InvalidInput)?;
        // Never the name of anything else, or of an earlier try.
        let part = folder.join(format!("{}{PART}", uuid::Uuid::new_v4()));
        let copy = (|| {
            self.step()?;
            let mut copy = File::create_new(&part)?;
            self.step()?;
            io::copy(&mut open_below(root, below)?.0, &mut copy)?;
            copy.sync_all()?;
            // While it is open, a network share may still set its time.
            drop(copy);
            self.rename_new(&part, to)
        })();
        if let Err(err) = copy {
            let _ = self.remove_file(&part);
            // An earlier try copied it; only the original was left to delete.
            if err.kind() != ErrorKind::AlreadyExists || !same_content(&from, to)? {
                return Err(err);
            }
        }
        self.sync_folder(folder)?;
        // Copying takes its time, and somebody may have saved or deleted the
        // file. `copied` says that it goes now: only if it does.
        if !is_same()? {
            self.remove_file(to)?;
            return Ok(false);
        }
        copied()?;
        if !is_same()? {
            self.remove_file(to)?;
            return Ok(false);
        }
        match self.remove_file(&from) {
            // Somebody was faster, or a network share lost its first answer.
            // The copy may be the only one, so it stays.
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
            result => result.map(|()| true),
        }
    }

    /// Makes a rename survive a power cut. A file system that cannot do it
    /// says so, which is no error; anything else is.
    pub fn sync_folder(&self, path: &Path) -> io::Result<()> {
        self.step()?;
        #[cfg(test)]
        (self.syncs)(path)?;
        match rustix::fs::fsync(File::open(path)?) {
            Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => Ok(()),
            result => result.map_err(io::Error::from),
        }
    }

    pub fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.step()?;
        fs::remove_file(path)
    }

    pub fn remove_tree(&self, path: &Path) -> io::Result<()> {
        // A crash can come between any two files.
        #[cfg(test)]
        for file in list(path).map_err(io::Error::other)?.files {
            self.step()?;
            fs::remove_file(path.join(file.path))?;
        }
        self.step()?;
        fs::remove_dir_all(path)
    }

    /// Deletes a file or an empty folder below `root` without following a
    /// link on the way.
    pub fn remove_below(&self, root: &Path, below: &str, folder: bool) -> io::Result<()> {
        let (above, name) = below.rsplit_once('/').unwrap_or(("", below));
        let above = open_folder(root, above)?;
        let flags = if folder {
            AtFlags::REMOVEDIR
        } else {
            AtFlags::empty()
        };
        self.step()?;
        rustix::fs::unlinkat(above, name, flags)?;
        Ok(())
    }
}

/// The parts of a relative path; anything that leaves the folder is an
/// error.
fn parts(below: &str) -> io::Result<Vec<&OsStr>> {
    Path::new(below)
        .components()
        .map(|part| match part {
            Component::Normal(name) => Ok(name),
            _ => Err(ErrorKind::InvalidInput.into()),
        })
        .collect()
}

/// `below`, if it stays below the folder it is meant for.
pub fn is_below(below: &str) -> bool {
    !below.is_empty() && parts(below).is_ok()
}

fn open_folder(root: &Path, below: &str) -> io::Result<OwnedFd> {
    open_from(&rustix::fs::open(root, FOLDER, Mode::empty())?, below)
}

fn open_from(root: &OwnedFd, below: &str) -> io::Result<OwnedFd> {
    let mut folder = rustix::fs::openat(root, ".", FOLDER, Mode::empty())?;
    for part in parts(below)? {
        folder = rustix::fs::openat(&folder, part, FOLDER, Mode::empty())?;
    }
    Ok(folder)
}

/// Opens a regular file below `root` for reading; also says its stamp.
pub fn open_below(root: &Path, below: &str) -> io::Result<(File, String)> {
    let (above, name) = below.rsplit_once('/').unwrap_or(("", below));
    let above = open_folder(root, above)?;
    // Without `NONBLOCK`, a pipe would wait for somebody to write to it.
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = rustix::fs::openat(above, name, flags, Mode::empty())?;
    let stat = rustix::fs::fstat(&file)?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return Err(ErrorKind::InvalidInput.into());
    }
    Ok((File::from(file), stamp(&stat)))
}

/// The stamp of an open file, to see whether it changed meanwhile.
pub fn stamp_of(file: &File) -> io::Result<String> {
    Ok(stamp(&rustix::fs::fstat(file)?))
}

/// With the time of the last change of any kind: programs can write new tags
/// without changing the size, and set the other time back.
fn stamp(stat: &Stat) -> String {
    format!(
        "{}-{}.{}-{}.{}",
        stat.st_size, stat.st_mtime, stat.st_mtime_nsec, stat.st_ctime, stat.st_ctime_nsec
    )
}

/// Downloads often keep the time of the original: then only the time of the
/// last change of any kind says when the file came.
fn last_change(stat: &Stat) -> i64 {
    stat.st_mtime.max(stat.st_ctime)
}

/// Whether a file with the stamp `now` is the one that had the stamp `then`,
/// under another name: a rename keeps all but the last time.
pub fn is_moved(now: &str, then: &str) -> bool {
    let kept = |stamp: &str| stamp.rsplit_once('-').map(|(kept, _)| kept.to_owned());
    kept(now) == kept(then)
}

/// Whether files with these stamps have the same size.
pub fn is_as_large(now: &str, then: &str) -> bool {
    let size = |stamp: &str| stamp.split_once('-').map(|(size, _)| size.to_owned());
    size(now) == size(then)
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

/// All files below `root`, which itself must be no link.
pub fn list(root: &Path) -> Result<Listing, ListError> {
    list_below(root, "")
}

/// All files in the folder `below`, by their paths in there. No part of
/// `below` may be a link.
pub fn list_below(root: &Path, below: &str) -> Result<Listing, ListError> {
    let root = open_folder(root, below)?;
    let mut listing = Listing {
        changed: last_change(&rustix::fs::fstat(&root).map_err(io::Error::from)?),
        ..Listing::default()
    };
    let mut open = vec![(String::new(), 0)];
    let mut seen = 0;
    while let Some((folder, depth)) = open.pop() {
        let fd = open_from(&root, &folder)?;
        for entry in Dir::read_from(&fd).map_err(io::Error::from)? {
            let entry = entry.map_err(io::Error::from)?;
            let name: &CStr = entry.file_name();
            if name == c"." || name == c".." {
                continue;
            }
            seen += 1;
            if seen > MAX_ENTRIES {
                return Err(ListError::TooMuch);
            }
            let full = |name: &str| {
                if folder.is_empty() {
                    name.to_owned()
                } else {
                    format!("{folder}/{name}")
                }
            };
            let stat = rustix::fs::statat(&fd, name, AtFlags::SYMLINK_NOFOLLOW)
                .map_err(io::Error::from)?;
            listing.changed = listing.changed.max(last_change(&stat));
            let Ok(text) = name.to_str() else {
                let lossy = OsStr::from_bytes(name.to_bytes()).to_string_lossy();
                listing.odd.push(full(&lossy));
                continue;
            };
            match FileType::from_raw_mode(stat.st_mode) {
                FileType::RegularFile => listing.files.push(Entry {
                    path: full(text),
                    size: u64::try_from(stat.st_size).unwrap_or(0),
                    stamp: stamp(&stat),
                }),
                FileType::Directory if depth + 1 > MAX_DEPTH => return Err(ListError::TooMuch),
                FileType::Directory => {
                    listing.folders.push(full(text));
                    open.push((full(text), depth + 1));
                }
                _ => listing.odd.push(full(text)),
            }
        }
    }
    listing.files.sort_by(|a, b| a.path.cmp(&b.path));
    listing.odd.sort();
    // A folder is longer than the one it lies in.
    listing.folders.sort_by_key(|f| std::cmp::Reverse(f.len()));
    Ok(listing)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::testing::TempDir;

    #[test]
    fn links_and_pipes_are_seen_but_never_opened() {
        let dir = TempDir::new();
        let (root, outside) = (dir.path().join("in"), dir.path().join("out"));
        fs::create_dir_all(root.join("CD1")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.flac"), "secret").unwrap();
        fs::write(root.join("CD1/a.flac"), "a").unwrap();
        symlink(outside.join("secret.flac"), root.join("b.flac")).unwrap();
        symlink(&outside, root.join("CD2")).unwrap();
        rustix::fs::mknodat(
            CWD,
            root.join("pipe.flac"),
            FileType::Fifo,
            Mode::RUSR | Mode::WUSR,
            0,
        )
        .ok();

        let listing = list(&root).unwrap();
        let files: Vec<_> = listing.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(files, ["CD1/a.flac"]);
        assert!(listing.odd.contains(&"b.flac".to_owned()));
        assert!(listing.odd.contains(&"CD2".to_owned()));

        assert!(open_below(&root, "CD1/a.flac").is_ok());
        for path in [
            "b.flac",
            "CD2/secret.flac",
            "../out/secret.flac",
            "/etc/hosts",
            "CD1",
        ] {
            assert!(open_below(&root, path).is_err(), "{path}");
        }
        let disk = Disk::real();
        assert!(disk.remove_below(&root, "CD2/secret.flac", false).is_err());
        assert!(
            disk.remove_below(&root, "../out/secret.flac", false)
                .is_err()
        );
        assert!(outside.join("secret.flac").exists());
        // The delivery itself being a link is no better.
        symlink(&outside, dir.path().join("order")).unwrap();
        assert!(list(&dir.path().join("order")).is_err());
        // Nor is a link where a folder should be made.
        assert!(disk.create_folder(&root, "CD2/new").is_err());
        assert!(!outside.join("new").exists());
    }

    #[test]
    fn too_much_is_refused() {
        let dir = TempDir::new();
        fs::create_dir_all(dir.path().join("1/2/3/4")).unwrap();
        assert!(list(dir.path()).is_ok());
        fs::create_dir_all(dir.path().join("1/2/3/4/5")).unwrap();
        assert!(matches!(list(dir.path()), Err(ListError::TooMuch)));
    }

    #[test]
    fn a_move_never_overwrites() {
        let dir = TempDir::new();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        fs::write(&a, "new").unwrap();
        fs::write(&b, "old").unwrap();
        let (_, stamp) = open_below(dir.path(), "a").unwrap();
        let error = Disk::real().move_file(dir.path(), "a", &stamp, &b, &|| Ok(()));
        let error = error.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&b).unwrap(), b"old");
        assert_eq!(fs::read(&a).unwrap(), b"new");
    }

    /// Somebody saves the file at any moment of a move to another disk: what
    /// they saved is at one of the two places.
    #[test]
    fn a_file_that_is_saved_during_a_move_is_never_lost() {
        let mut stayed = 0;
        for at in 0.. {
            let dir = TempDir::new();
            let mount = dir.path().join("mount");
            fs::create_dir(&mount).unwrap();
            let (from, to) = (dir.path().join("a"), mount.join("a"));
            fs::write(&from, "old").unwrap();
            let (_, stamp) = open_below(dir.path(), "a").unwrap();
            let steps = std::rc::Rc::new(std::cell::Cell::new(0));
            let (count, path) = (steps.clone(), from.clone());
            let disk = Disk {
                before: Box::new(move || {
                    if count.replace(count.get() + 1) == at && path.exists() {
                        fs::write(&path, "saved")?;
                    }
                    Ok(())
                }),
                mount: Some(mount),
                ..Disk::real()
            };
            let moved = disk
                .move_file(dir.path(), "a", &stamp, &to, &|| Ok(()))
                .unwrap();
            // The very last step is the deletion itself: nothing can look
            // again after it.
            if steps.get() <= at + 1 {
                break;
            }
            assert!(!moved, "step {at}");
            assert_eq!(fs::read(&from).unwrap(), b"saved", "step {at}");
            assert!(!to.exists(), "step {at}");
            stayed += 1;
        }
        assert!(stayed > 3, "{stayed}");
    }

    /// On a network share, a deletion can be carried out and still be
    /// answered "not there": the copy may be the only one left.
    #[test]
    fn a_deletion_whose_answer_was_lost_leaves_the_copy() {
        let dir = TempDir::new();
        let mount = dir.path().join("mount");
        fs::create_dir(&mount).unwrap();
        let (from, to) = (dir.path().join("a"), mount.join("a"));
        fs::write(&from, "old").unwrap();
        let (_, stamp) = open_below(dir.path(), "a").unwrap();
        let copied = std::rc::Rc::new(std::cell::Cell::new(false));
        let (path, now) = (from.clone(), copied.clone());
        let disk = Disk {
            before: Box::new(move || {
                if now.get() {
                    fs::remove_file(&path)?;
                }
                Ok(())
            }),
            mount: Some(mount),
            ..Disk::real()
        };
        let note = || {
            copied.set(true);
            Ok(())
        };
        let moved = disk.move_file(dir.path(), "a", &stamp, &to, &note);
        assert!(!moved.unwrap());
        assert_eq!(fs::read(&to).unwrap(), b"old");
    }

    /// As a tag editor does that keeps the time of a file.
    #[test]
    fn a_stamp_sees_what_keeps_size_and_time() {
        let dir = TempDir::new();
        let path = dir.path().join("a");
        fs::write(&path, "old").unwrap();
        let (file, before) = open_below(dir.path(), "a").unwrap();
        let time = file.metadata().unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&path, "new").unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(time).unwrap();
        assert_ne!(open_below(dir.path(), "a").unwrap().1, before);
    }
}
