//! The folder adapters deliver into: `<order>/`, finished by an empty file
//! `.done`. Others write here too, so no link is followed, and nothing is
//! deleted but the mark `.done` and what was set aside long ago.

use std::collections::hash_map::DefaultHasher;
use std::ffi::CStr;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::{self, ErrorKind};
use std::os::fd::OwnedFd;
use std::path::PathBuf;

use chrono::{Datelike, Days, NaiveDate};
use rustix::fs::{Access, AtFlags, Dir, FileType, Mode, OFlags, RenameFlags};
use rustix::io::Errno;
use starr_sort::ListError;
use uuid::Uuid;

/// An empty file in an order's folder: all files are there.
const DONE: &str = ".done";
/// Holds deliveries that went back to their adapter:
/// `pending-<order>-<code>` until Starr knows, then `<day>-<order>-<random>`.
/// Made when the folders are set up, so it also tells that the incoming
/// folder is mounted.
const ASIDE: &str = ".starr-returned";
const PENDING: &str = "pending-";
/// As long as replaced files stay in the bin.
const ASIDE_DAYS: u64 = 30;
/// Before it, a clock is wrong.
const FIRST_YEAR: i32 = 2025;
const FOLDER: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// `own-<order>` in there: the admin put the files of this order there, so
/// they are never set aside, let alone deleted.
const OWN: &str = "own-";
/// Deepest folder deleted in a returned delivery.
const MAX_DEPTH: u8 = 64;

#[derive(Debug, Clone)]
pub struct Incoming {
    root: PathBuf,
}

/// A delivery that was set aside while Starr was not told yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub order: i64,
    /// `wrong_album` or `incomplete`.
    pub code: &'static str,
}

impl Pending {
    fn name(&self) -> String {
        format!("{PENDING}{}-{}", self.order, self.code)
    }

    fn parse(name: &str) -> Option<Self> {
        let (order, code) = name.strip_prefix(PENDING)?.split_once('-')?;
        let code = ["wrong_album", "incomplete"]
            .into_iter()
            .find(|known| *known == code)?;
        Some(Self {
            order: order.parse().ok()?,
            code,
        })
    }
}

/// What lies there although the sorter has no order for it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Strangers {
    /// Not the number of an order.
    pub nameless: Vec<String>,
    /// Finished folders of orders the sorter does not have.
    pub finished: Vec<String>,
}

/// `None` for `NotFound`.
fn if_there<T>(result: rustix::io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Err(Errno::NOENT) => Ok(None),
        result => Ok(Some(result?)),
    }
}

impl Incoming {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn set_up(&self) -> io::Result<()> {
        match rustix::fs::mkdirat(self.open()?, ASIDE, Mode::from_raw_mode(0o777)) {
            Err(Errno::EXIST) => self.aside().map(drop),
            result => Ok(result?),
        }
    }

    /// Whether [`Self::set_up`] was called for this folder and it is mounted.
    pub fn is_set_up(&self) -> bool {
        self.aside().is_ok()
    }

    fn open(&self) -> io::Result<OwnedFd> {
        Ok(rustix::fs::open(&self.root, FOLDER, Mode::empty())?)
    }

    fn open_order(&self, order: i64) -> io::Result<Option<OwnedFd>> {
        let root = self.open()?;
        if_there(rustix::fs::openat(
            root,
            order.to_string(),
            FOLDER,
            Mode::empty(),
        ))
    }

    /// When the order was marked as finished; another value after it was
    /// marked again. `None` while it is not.
    pub fn done(&self, order: i64) -> io::Result<Option<String>> {
        let Some(folder) = self.open_order(order)? else {
            return Ok(None);
        };
        let mark = if_there(rustix::fs::statat(folder, DONE, AtFlags::SYMLINK_NOFOLLOW))?;
        Ok(mark
            .filter(|stat| FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile)
            .map(|s| format!("{}-{}.{}", s.st_ino, s.st_mtime, s.st_mtime_nsec)))
    }

    /// Another value whenever a file in the order's folder changed.
    pub fn look(&self, order: i64) -> io::Result<u64> {
        let mut hasher = DefaultHasher::new();
        match starr_sort::list(&self.root.join(order.to_string())) {
            Ok(listing) => {
                for file in &listing.files {
                    (&file.path, &file.stamp).hash(&mut hasher);
                }
                (&listing.folders, &listing.odd).hash(&mut hasher);
            }
            // What is too much stays so, and the sorter says it.
            Err(ListError::TooMuch) => {}
            Err(ListError::Io(err)) => return Err(err),
        }
        Ok(hasher.finish())
    }

    /// Whether files can be taken out of the order's folder and all in it.
    pub fn is_writable(&self, order: i64) -> io::Result<bool> {
        let root = self.root.join(order.to_string());
        let inside = match starr_sort::list(&root) {
            Ok(listing) => listing.folders,
            Err(ListError::TooMuch) => Vec::new(),
            Err(ListError::Io(err)) => return Err(err),
        };
        let access = Access::WRITE_OK | Access::EXEC_OK;
        let mut folders = vec![root.clone()];
        folders.extend(inside.iter().map(|folder| root.join(folder)));
        for folder in folders {
            match rustix::fs::access(folder, access) {
                Err(Errno::ACCESS | Errno::ROFS) => return Ok(false),
                result => result?,
            }
        }
        Ok(true)
    }

    /// The delivery with this mark is dealt with: takes the mark away, and
    /// the folder if nothing else is in it. Another delivery that came
    /// meanwhile is left alone. Returns whether something is left.
    pub fn close(&self, order: i64, mark: &str) -> io::Result<bool> {
        if self.done(order)?.is_some_and(|now| now != mark) {
            return Ok(true);
        }
        let Some(folder) = self.open_order(order)? else {
            return Ok(false);
        };
        if_there(rustix::fs::unlinkat(folder, DONE, AtFlags::empty()))?;
        match rustix::fs::unlinkat(self.open()?, order.to_string(), AtFlags::REMOVEDIR) {
            Err(Errno::NOTEMPTY | Errno::EXIST) => Ok(true),
            result => Ok(result.map(|()| false)?),
        }
    }

    fn aside(&self) -> io::Result<OwnedFd> {
        // Fails where a link stands in its place.
        Ok(rustix::fs::openat(
            self.open()?,
            ASIDE,
            FOLDER,
            Mode::empty(),
        )?)
    }

    /// Notes whether the admin brought the files of the order.
    pub fn set_own(&self, order: i64, own: bool) -> io::Result<()> {
        let (aside, name) = (self.aside()?, format!("{OWN}{order}"));
        if own {
            let flags = OFlags::CREATE | OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            let note = rustix::fs::openat(&aside, name, flags, Mode::from_raw_mode(0o666))?;
            rustix::fs::fsync(note)?;
            return Ok(rustix::fs::fsync(aside)?);
        }
        if_there(rustix::fs::unlinkat(aside, name, AtFlags::empty())).map(drop)
    }

    pub fn is_own(&self, order: i64) -> io::Result<bool> {
        let name = format!("{OWN}{order}");
        let found = rustix::fs::statat(self.aside()?, name, AtFlags::SYMLINK_NOFOLLOW);
        Ok(if_there(found)?.is_some())
    }

    /// Whether the order has a folder at all, finished or not.
    pub fn is_there(&self, order: i64) -> io::Result<bool> {
        Ok(self.open_order(order)?.is_some())
    }

    /// Moves the order's folder out of the adapter's way, before Starr
    /// hears that it goes back.
    pub fn set_aside(&self, pending: &Pending) -> io::Result<()> {
        let aside = self.aside()?;
        rename_new(
            &self.open()?,
            &pending.order.to_string(),
            &aside,
            &pending.name(),
        )
    }

    /// Starr knows: the files stay for [`ASIDE_DAYS`] more.
    pub fn settle(&self, pending: &Pending, today: NaiveDate) -> io::Result<()> {
        let aside = self.aside()?;
        let random = Uuid::new_v4().simple().to_string();
        let name = format!("{today}-{}-{}", pending.order, &random[..8]);
        rename_new(&aside, &pending.name(), &aside, &name)
    }

    /// Starr did not take it back: the folder returns, unless there is a new
    /// one already.
    pub fn undo(&self, pending: &Pending, today: NaiveDate) -> io::Result<()> {
        let aside = self.aside()?;
        match rename_new(
            &aside,
            &pending.name(),
            &self.open()?,
            &pending.order.to_string(),
        ) {
            Err(err) if err.kind() == ErrorKind::AlreadyExists => self.settle(pending, today),
            result => result,
        }
    }

    fn names_aside(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in Dir::read_from(self.aside()?)? {
            names.extend(entry?.file_name().to_str().ok().map(str::to_owned));
        }
        Ok(names)
    }

    pub fn pending(&self) -> io::Result<Vec<Pending>> {
        let names = self.names_aside()?;
        Ok(names
            .iter()
            .filter_map(|name| Pending::parse(name))
            .collect())
    }

    /// Deletes what was set aside more than 30 days ago.
    pub fn clean(&self, today: NaiveDate) -> io::Result<()> {
        let Some(oldest) = today.checked_sub_days(Days::new(ASIDE_DAYS)) else {
            return Ok(());
        };
        let aside = self.aside()?;
        let mut result = Ok(());
        for name in self.names_aside()? {
            if settled_on(&name).is_some_and(|day| day < oldest && day.year() >= FIRST_YEAR) {
                let name = std::ffi::CString::new(name)?;
                // One that cannot be deleted does not keep the others.
                result = remove(&aside, &name, 0).and(result);
            }
        }
        result
    }

    /// What lies there and belongs to no order that `known` has. Hidden
    /// names are nobody's business.
    pub fn strangers(&self, known: impl Fn(i64) -> bool) -> io::Result<Strangers> {
        let mut found = Strangers::default();
        for entry in fs::read_dir(&self.root)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            // `042` or `+42` is no number of Starr's.
            let order = name.parse::<i64>().ok().filter(|n| n.to_string() == name);
            match order {
                _ if name.starts_with('.') => {}
                None => found.nameless.push(name),
                Some(order) if known(order) => {}
                // What stands in the place of a folder has no mark.
                Some(order) => {
                    if self.done(order).is_ok_and(|mark| mark.is_some()) {
                        found.finished.push(name);
                    }
                }
            }
        }
        found.nameless.sort();
        found.finished.sort();
        Ok(found)
    }
}

/// Fails with `AlreadyExists` when something is at `to`.
fn rename_new(from: &OwnedFd, name: &str, to: &OwnedFd, new: &str) -> io::Result<()> {
    match rustix::fs::renameat_with(from, name, to, new, RenameFlags::NOREPLACE) {
        // Some network and union file systems do not know the flag.
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => {}
        result => return Ok(result?),
    }
    if if_there(rustix::fs::statat(to, new, AtFlags::SYMLINK_NOFOLLOW))?.is_some() {
        return Err(ErrorKind::AlreadyExists.into());
    }
    Ok(rustix::fs::renameat(from, name, to, new)?)
}

/// The day in a name that [`Incoming::settle`] gave.
fn settled_on(name: &str) -> Option<NaiveDate> {
    let (day, rest) = name.split_at_checked(10)?;
    let (order, random) = rest.strip_prefix('-')?.split_once('-')?;
    let ours = order.parse::<i64>().is_ok()
        && random.len() == 8
        && random.bytes().all(|b| b.is_ascii_hexdigit());
    ours.then(|| day.parse().ok())?
}

/// Deletes a file, or a folder with all in it. Goes from folder to folder by
/// what is open, never by a path: others could put a link into it meanwhile.
fn remove(parent: &OwnedFd, name: &CStr, depth: u8) -> io::Result<()> {
    let folder = match rustix::fs::openat(parent, name, FOLDER, Mode::empty()) {
        Ok(folder) => folder,
        Err(Errno::NOENT) => return Ok(()),
        // A file, or a link, which goes without what it leads to.
        Err(Errno::NOTDIR | Errno::LOOP) => {
            return Ok(rustix::fs::unlinkat(parent, name, AtFlags::empty())?);
        }
        Err(err) => return Err(err.into()),
    };
    if depth == MAX_DEPTH {
        return Err(io::Error::other("too many folders in each other"));
    }
    let mut inside = Vec::new();
    for entry in Dir::read_from(&folder)? {
        let entry = entry?;
        if ![c".", c".."].contains(&entry.file_name()) {
            inside.push(entry.file_name().to_owned());
        }
    }
    for name in inside {
        remove(&folder, &name, depth + 1)?;
    }
    Ok(rustix::fs::unlinkat(parent, name, AtFlags::REMOVEDIR)?)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::path::Path;

    use super::*;

    struct Bench(PathBuf, Incoming);

    impl Bench {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("starr-incoming-{}", Uuid::new_v4()));
            fs::create_dir_all(dir.join("in")).unwrap();
            let incoming = Incoming::new(dir.join("in"));
            assert!(!incoming.is_set_up());
            incoming.set_up().unwrap();
            incoming.set_up().unwrap();
            assert!(incoming.is_set_up());
            Self(dir, incoming)
        }

        fn put(&self, path: &str) {
            let path = self.path(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }

        fn path(&self, below: &str) -> PathBuf {
            self.0.join("in").join(below)
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        let mut names: Vec<_> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    const DAY: &str = "2026-12-27";

    #[test]
    fn a_delivery_is_finished_by_its_mark_and_by_no_link() {
        let bench = Bench::new();
        let incoming = &bench.1;
        assert_eq!(incoming.done(1).unwrap(), None);
        bench.put("1/a.flac");
        assert_eq!(incoming.done(1).unwrap(), None);
        bench.put("1/.done");
        assert!(incoming.done(1).unwrap().is_some());

        fs::create_dir(bench.path("2")).unwrap();
        symlink(bench.path("1/.done"), bench.path("2/.done")).unwrap();
        assert_eq!(incoming.done(2).unwrap(), None);
        // The folder of the order is a link to another one.
        symlink(bench.path("1"), bench.path("3")).unwrap();
        assert!(incoming.done(3).is_err());
        assert!(incoming.close(3, "").is_err());
        assert!(bench.path("1/.done").exists());
    }

    #[test]
    fn a_growing_file_looks_different() {
        let bench = Bench::new();
        bench.put("1/a.flac");
        let first = bench.1.look(1).unwrap();
        assert_eq!(bench.1.look(1).unwrap(), first);
        fs::write(bench.path("1/a.flac"), "more").unwrap();
        assert_ne!(bench.1.look(1).unwrap(), first);
    }

    #[test]
    fn closing_keeps_what_is_not_the_mark() {
        let bench = Bench::new();
        bench.put("1/.done");
        let mark = |order| bench.1.done(order).unwrap().unwrap();
        // Another delivery came meanwhile.
        assert!(bench.1.close(1, "older").unwrap());
        assert!(bench.path("1/.done").exists());
        let first = mark(1);
        assert!(!bench.1.close(1, &first).unwrap());
        assert!(!bench.path("1").exists());
        assert!(!bench.1.close(1, &first).unwrap());
        bench.put("2/.done");
        bench.put("2/booklet.pdf");
        assert!(bench.1.close(2, &mark(2)).unwrap());
        assert_eq!(names(&bench.path("2")), ["booklet.pdf"]);
    }

    #[test]
    fn what_goes_back_is_kept_for_a_month() {
        let bench = Bench::new();
        let incoming = &bench.1;
        let day = |text: &str| text.parse::<NaiveDate>().unwrap();
        let pending = Pending {
            order: 42,
            code: "wrong_album",
        };
        assert_eq!(incoming.pending().unwrap(), []);
        bench.put("42/CD1/a.flac");
        fs::create_dir(bench.0.join("music")).unwrap();
        fs::write(bench.0.join("music/mine"), "").unwrap();
        symlink(bench.0.join("music"), bench.path("42/link")).unwrap();
        incoming.set_aside(&pending).unwrap();
        assert!(!bench.path("42").exists());
        assert_eq!(incoming.pending().unwrap(), std::slice::from_ref(&pending));
        incoming.settle(&pending, day(DAY)).unwrap();
        assert_eq!(incoming.pending().unwrap(), []);
        incoming.clean(day("2027-01-26")).unwrap();
        assert_eq!(names(&bench.path(ASIDE)).len(), 1);
        // Not named by the sorter.
        fs::create_dir(bench.path(ASIDE).join("2026-01-01 Live")).unwrap();
        incoming.clean(day("2027-01-27")).unwrap();
        assert_eq!(names(&bench.path(ASIDE)), ["2026-01-01 Live"]);
        assert!(bench.0.join("music/mine").exists());
    }

    #[test]
    fn undoing_never_mixes_two_deliveries() {
        let bench = Bench::new();
        let today = DAY.parse().unwrap();
        let pending = Pending {
            order: 42,
            code: "incomplete",
        };
        bench.put("42/old.flac");
        bench.1.set_aside(&pending).unwrap();
        bench.1.undo(&pending, today).unwrap();
        assert_eq!(names(&bench.path("42")), ["old.flac"]);
        bench.1.set_aside(&pending).unwrap();
        bench.put("42/new.flac");
        bench.1.undo(&pending, today).unwrap();
        assert_eq!(names(&bench.path("42")), ["new.flac"]);
        assert_eq!(bench.1.pending().unwrap(), []);
    }

    #[test]
    fn a_link_in_the_place_of_the_folder_aside_leads_nowhere() {
        let bench = Bench::new();
        let outside = bench.0.join("music");
        fs::create_dir(&outside).unwrap();
        fs::remove_dir(bench.path(ASIDE)).unwrap();
        symlink(&outside, bench.path(ASIDE)).unwrap();
        assert!(!bench.1.is_set_up());
        bench.put("42/a.flac");
        let pending = Pending {
            order: 42,
            code: "incomplete",
        };
        assert!(bench.1.set_aside(&pending).is_err());
        assert!(bench.1.clean(DAY.parse().unwrap()).is_err());
        assert!(bench.path("42/a.flac").exists());
        assert_eq!(names(&outside), [""; 0]);
    }

    #[test]
    fn thousands_of_strange_folders_are_told_apart() {
        let bench = Bench::new();
        for at in 0..3_000 {
            fs::create_dir(bench.path(&format!("Album {at}"))).unwrap();
        }
        for path in [
            "042/.done",
            "-0/.done",
            "7/.done",
            "8/a.flac",
            "9/.done",
            ".x/.done",
        ] {
            bench.put(path);
        }
        let found = bench.1.strangers(|order| order == 7).unwrap();
        assert_eq!(found.nameless.len(), 3_002);
        assert_eq!(found.finished, ["9"]);
    }
}
