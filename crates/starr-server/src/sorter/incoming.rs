//! The folder albums are brought to: by adapters into `<order>/`, by the admin
//! into `own/<order>/`, each finished by an empty file `.done`. Others write
//! here too, so no link is followed, and nothing is deleted but the mark
//! `.done` and what was set aside long ago. Only what adapters brought is ever
//! set aside: what goes back to them, and what they left behind.

use std::ffi::CStr;
use std::fmt;
use std::io::{self, ErrorKind};
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::time::Duration;

use chrono::{Datelike, Days, NaiveDate};
use rustix::fs::{Access, AtFlags, Dir, FileType, Mode, OFlags, RenameFlags};
use rustix::io::Errno;
use starr_sort::{ListError, Listing, OWN};
use uuid::Uuid;

/// An empty file in an order's folder: all files are there.
const DONE: &str = ".done";
/// Holds deliveries that went back to their adapter:
/// `pending-<order>-<delivery>-<code>` until Starr knows, then
/// `<day>-<order>-<delivery>-<random>`. What an adapter left behind has the
/// second name at once, without a delivery.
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

/// Deepest folder deleted in a returned delivery.
const MAX_DEPTH: u8 = 64;

#[derive(Debug, Clone)]
pub struct Incoming {
    root: PathBuf,
}

/// Where the files of an order lie; who brought them follows from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub order: i64,
    /// The admin did.
    pub own: bool,
}

/// Its path in the incoming folder.
impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.own {
            write!(f, "{OWN}/")?;
        }
        write!(f, "{}", self.order)
    }
}

/// It did not go back: the old files are the whole album and stay.
pub const KEPT_OLD: &str = "kept_old";

/// A delivery that was set aside while Starr was not told yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub order: i64,
    /// Its number at Starr.
    pub delivery: Option<i64>,
    /// `wrong_album` or `incomplete`, or [`KEPT_OLD`].
    pub code: &'static str,
}

impl Pending {
    fn name(&self) -> String {
        let place = numbered(self.order, self.delivery);
        format!("{PENDING}{place}-{}", self.code)
    }

    fn parse(name: &str) -> Option<Self> {
        let (place, code) = name.strip_prefix(PENDING)?.rsplit_once('-')?;
        let (order, delivery) = numbers(place)?;
        let code = ["wrong_album", "incomplete", KEPT_OLD]
            .into_iter()
            .find(|known| *known == code)?;
        Some(Self {
            order,
            delivery,
            code,
        })
    }
}

/// What lies there.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Not named after the number of an order.
    pub nameless: Vec<String>,
    pub finished: Vec<Place>,
    /// Without the mark.
    pub unfinished: Vec<Place>,
    /// They cannot be opened, so nobody knows whether they are finished.
    pub closed: Vec<Place>,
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
        for name in [ASIDE, OWN] {
            match rustix::fs::mkdirat(self.open()?, name, Mode::from_raw_mode(0o777)) {
                Err(Errno::EXIST) => self.folder(name).map(drop)?,
                result => result?,
            }
        }
        Ok(())
    }

    /// Whether [`Self::set_up`] was called for this folder and it is mounted.
    pub fn is_set_up(&self) -> bool {
        self.aside().is_ok()
    }

    fn open(&self) -> io::Result<OwnedFd> {
        Ok(rustix::fs::open(&self.root, FOLDER, Mode::empty())?)
    }

    /// Fails where a link stands in its place.
    fn folder(&self, name: &str) -> io::Result<OwnedFd> {
        let root = self.open()?;
        Ok(rustix::fs::openat(root, name, FOLDER, Mode::empty())?)
    }

    /// The folder that holds the one of `place`.
    fn above(&self, place: Place) -> io::Result<OwnedFd> {
        if place.own {
            self.folder(OWN)
        } else {
            self.open()
        }
    }

    fn open_place(&self, place: Place) -> io::Result<Option<OwnedFd>> {
        let above = match self.above(place) {
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            above => above?,
        };
        let name = place.order.to_string();
        if_there(rustix::fs::openat(above, name, FOLDER, Mode::empty()))
    }

    /// The mark that all files are there: another value after it was made
    /// again, and in every place. `None` without one.
    pub fn done(&self, place: Place) -> io::Result<Option<String>> {
        let Some(folder) = self.open_place(place)? else {
            return Ok(None);
        };
        let mark = if_there(rustix::fs::statat(folder, DONE, AtFlags::SYMLINK_NOFOLLOW))?;
        Ok(mark
            .filter(|stat| FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile)
            // Without the number of the file, which some shares make up anew.
            .map(|s| {
                let changed = format!("{}.{}", s.st_ctime, s.st_ctime_nsec);
                format!("{place} {}.{} {changed}", s.st_mtime, s.st_mtime_nsec)
            }))
    }

    fn list(&self, place: Place) -> Result<Listing, ListError> {
        starr_sort::list_below(&self.root, &place.to_string())
    }

    /// Another value whenever a file in there changed.
    pub fn look(&self, place: Place) -> io::Result<u64> {
        match self.list(place) {
            Ok(listing) => Ok(listing.look()),
            // What is too much stays so, and the sorter says it.
            Err(ListError::TooMuch) => Ok(0),
            Err(ListError::Io(err)) => Err(err),
        }
    }

    /// What an adapter's folder looks like if nothing in it changed for
    /// `idle`; `None` if something did, or if there is too much to say.
    pub fn at_rest(&self, order: i64, idle: Duration) -> io::Result<Option<u64>> {
        let listing = match self.list(Place { order, own: false }) {
            Ok(listing) => listing,
            Err(ListError::TooMuch) => return Ok(None),
            Err(ListError::Io(err)) => return Err(err),
        };
        let since = self.disk_time()?.checked_sub(listing.changed);
        let since = since.and_then(|seconds| u64::try_from(seconds).ok());
        let rests = since.is_some_and(|since| since >= idle.as_secs());
        Ok(rests.then(|| listing.look()))
    }

    /// Now, by the clock that stamps the files: a network share has its own.
    fn disk_time(&self) -> io::Result<i64> {
        let aside = self.aside()?;
        let name = format!(".starr-probe-{}", Uuid::new_v4());
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC;
        let probe = rustix::fs::openat(&aside, &name, flags, Mode::from_raw_mode(0o600))?;
        let stat = rustix::fs::fstat(&probe);
        rustix::fs::unlinkat(&aside, &name, AtFlags::empty())?;
        Ok(stat?.st_mtime)
    }

    /// Whether files can be taken out of the folder and all in it.
    pub fn is_writable(&self, place: Place) -> io::Result<bool> {
        let root = self.root.join(place.to_string());
        let inside = match self.list(place) {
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
    /// the folder if nothing else is in it. Without this mark, another
    /// delivery came or is coming, and all is left alone. Returns whether
    /// something is left.
    pub fn close(&self, place: Place, mark: &str) -> io::Result<bool> {
        let Some(folder) = self.open_place(place)? else {
            return Ok(false);
        };
        if self.done(place)?.as_deref() != Some(mark) {
            return Ok(true);
        }
        if_there(rustix::fs::unlinkat(folder, DONE, AtFlags::empty()))?;
        match rustix::fs::unlinkat(
            self.above(place)?,
            place.order.to_string(),
            AtFlags::REMOVEDIR,
        ) {
            Err(Errno::NOTEMPTY | Errno::EXIST) => Ok(true),
            result => Ok(result.map(|()| false)?),
        }
    }

    /// Every folder in which files of `order` may still lie, below the
    /// incoming one: that of the adapter, the admin's, and what went back.
    pub fn all_of(&self, order: i64) -> io::Result<Vec<String>> {
        let places = [false, true].map(|own| Place { order, own }.to_string());
        let aside = self
            .names_aside()?
            .into_iter()
            .filter(|name| read_settled(name).is_some_and(|(_, settled, _)| settled == order));
        let aside = aside.map(|name| format!("{ASIDE}/{name}"));
        Ok(places.into_iter().chain(aside).collect())
    }

    fn aside(&self) -> io::Result<OwnedFd> {
        self.folder(ASIDE)
    }

    /// Whether there is a folder at all, finished or not.
    pub fn is_there(&self, place: Place) -> io::Result<bool> {
        Ok(self.open_place(place)?.is_some())
    }

    /// Moves the adapter's folder out of the adapter's way, before Starr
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
        rename_new(
            &aside,
            &pending.name(),
            &aside,
            &settled(pending.order, pending.delivery, today),
        )
    }

    /// Moves what an adapter left behind out of the way, to stay as long as
    /// what went back. `look`: how it looked at last. If somebody began to
    /// write there in this very moment, it returns to its place, and the
    /// answer is `false`.
    pub fn put_away(&self, order: i64, look: u64, today: NaiveDate) -> io::Result<bool> {
        let (root, aside) = (self.open()?, self.aside()?);
        let (place, name) = (order.to_string(), settled(order, None, today));
        rename_new(&root, &place, &aside, &name)?;
        let now = starr_sort::list_below(&self.root, &format!("{ASIDE}/{name}"));
        if now.is_ok_and(|listing| listing.look() == look) {
            return Ok(true);
        }
        match rename_new(&aside, &name, &root, &place) {
            // They made a new one: the old files stay aside.
            Err(err) if err.kind() == ErrorKind::AlreadyExists => Ok(true),
            result => result.map(|()| false),
        }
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

    /// Puts what went back as this delivery into its place once more. What a
    /// service left there since is set aside if nothing in it changed for
    /// `idle`; else somebody may be writing. Returns whether it is there now.
    pub fn bring_back(
        &self,
        order: i64,
        delivery: i64,
        idle: Duration,
        today: NaiveDate,
    ) -> io::Result<bool> {
        let names = self.names_aside()?;
        let is_it = |name: &&String| {
            read_settled(name)
                .is_some_and(|(_, of, number)| (of, number) == (order, Some(delivery)))
        };
        // The newest: numbers begin anew with a new Starr.
        let Some(name) = names.iter().filter(is_it).max() else {
            return Ok(false);
        };
        if self.is_there(Place { order, own: false })? {
            let Some(look) = self.at_rest(order, idle)? else {
                return Ok(false);
            };
            if !self.put_away(order, look, today)? {
                return Ok(false);
            }
        }
        rename_new(&self.aside()?, name, &self.open()?, &order.to_string())?;
        Ok(true)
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

    /// Deletes what was set aside more than 30 days ago. Too early if the
    /// clock was behind on the day in the name; the file system has the same
    /// clock, so nothing else tells better.
    pub fn clean(&self, today: NaiveDate) -> io::Result<()> {
        let Some(oldest) = today.checked_sub_days(Days::new(ASIDE_DAYS)) else {
            return Ok(());
        };
        let aside = self.aside()?;
        let mut result = Ok(());
        for name in self.names_aside()? {
            let day = read_settled(&name).map(|(day, ..)| day);
            if day.is_some_and(|day| day < oldest && day.year() >= FIRST_YEAR) {
                let name = std::ffi::CString::new(name)?;
                // One that cannot be deleted does not keep the others.
                result = remove(&aside, &name, 0).and(result);
            }
        }
        result
    }

    /// All that lies there. Hidden names are nobody's business.
    pub fn all(&self) -> io::Result<Found> {
        let mut found = Found::default();
        for own in [false, true] {
            let above = match self.above(Place { order: 0, own }) {
                Err(err) if own && err.kind() == ErrorKind::NotFound => continue,
                above => above?,
            };
            for entry in Dir::read_from(above)? {
                let name = entry?.file_name().to_string_lossy().into_owned();
                // `042` or `+42` is no number of Starr's.
                let order = name.parse::<i64>().ok().filter(|n| n.to_string() == name);
                match order {
                    _ if name.starts_with('.') || !own && name == OWN => {}
                    None if own => found.nameless.push(format!("{OWN}/{name}")),
                    None => found.nameless.push(name),
                    Some(order) => {
                        let place = Place { order, own };
                        match self.done(place) {
                            Ok(None) => found.unfinished.push(place),
                            Ok(Some(_)) => found.finished.push(place),
                            Err(_) => found.closed.push(place),
                        }
                    }
                }
            }
        }
        found.nameless.sort();
        found.finished.sort_by_key(|place| (place.own, place.order));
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

fn numbered(order: i64, delivery: Option<i64>) -> String {
    delivery.map_or_else(|| order.to_string(), |number| format!("{order}-{number}"))
}

/// What [`numbered`] was made of.
fn numbers(text: &str) -> Option<(i64, Option<i64>)> {
    Some(match text.split_once('-') {
        Some((order, delivery)) => (order.parse().ok()?, Some(delivery.parse().ok()?)),
        None => (text.parse().ok()?, None),
    })
}

/// The name of what was set aside on this day.
fn settled(order: i64, delivery: Option<i64>, day: NaiveDate) -> String {
    let random = Uuid::new_v4().simple().to_string();
    format!("{day}-{}-{}", numbered(order, delivery), &random[..8])
}

/// Day, order and delivery in a name that [`settled`] gave.
fn read_settled(name: &str) -> Option<(NaiveDate, i64, Option<i64>)> {
    let (day, rest) = name.split_at_checked(10)?;
    let (place, random) = rest.strip_prefix('-')?.rsplit_once('-')?;
    let (order, delivery) = numbers(place)?;
    let ours = random.len() == 8 && random.bytes().all(|b| b.is_ascii_hexdigit());
    Some((day.parse().ok().filter(|_| ours)?, order, delivery))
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
    use std::fs;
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

    const fn brought(order: i64) -> Place {
        Place { order, own: false }
    }

    const DAY: &str = "2026-12-27";

    #[test]
    fn a_delivery_is_finished_by_its_mark_and_by_no_link() {
        let bench = Bench::new();
        let incoming = &bench.1;
        assert_eq!(incoming.done(brought(1)).unwrap(), None);
        bench.put("1/a.flac");
        assert_eq!(incoming.done(brought(1)).unwrap(), None);
        bench.put("1/.done");
        assert!(incoming.done(brought(1)).unwrap().is_some());

        fs::create_dir(bench.path("2")).unwrap();
        symlink(bench.path("1/.done"), bench.path("2/.done")).unwrap();
        assert_eq!(incoming.done(brought(2)).unwrap(), None);
        // The folder of the order is a link to another one.
        symlink(bench.path("1"), bench.path("3")).unwrap();
        assert!(incoming.done(brought(3)).is_err());
        assert!(incoming.close(brought(3), "").is_err());
        assert!(bench.path("1/.done").exists());
    }

    #[test]
    fn a_growing_file_looks_different() {
        let bench = Bench::new();
        bench.put("1/a.flac");
        let first = bench.1.look(brought(1)).unwrap();
        assert_eq!(bench.1.look(brought(1)).unwrap(), first);
        fs::write(bench.path("1/a.flac"), "more").unwrap();
        assert_ne!(bench.1.look(brought(1)).unwrap(), first);
    }

    #[test]
    fn closing_keeps_what_is_not_the_mark() {
        let bench = Bench::new();
        bench.put("1/.done");
        let mark = |order| bench.1.done(brought(order)).unwrap().unwrap();
        // Another delivery came meanwhile.
        assert!(bench.1.close(brought(1), "older").unwrap());
        assert!(bench.path("1/.done").exists());
        let first = mark(1);
        assert!(!bench.1.close(brought(1), &first).unwrap());
        assert!(!bench.path("1").exists());
        assert!(!bench.1.close(brought(1), &first).unwrap());
        // An adapter begins again: the folder is its own.
        fs::create_dir(bench.path("1")).unwrap();
        assert!(bench.1.close(brought(1), &first).unwrap());
        assert!(bench.path("1").exists());
        bench.put("2/.done");
        bench.put("2/booklet.pdf");
        assert!(bench.1.close(brought(2), &mark(2)).unwrap());
        assert_eq!(names(&bench.path("2")), ["booklet.pdf"]);
    }

    #[test]
    fn what_goes_back_is_kept_for_a_month() {
        let bench = Bench::new();
        let incoming = &bench.1;
        let day = |text: &str| text.parse::<NaiveDate>().unwrap();
        let pending = Pending {
            order: 42,
            delivery: Some(1),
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
    fn what_went_back_can_return_by_its_number() {
        let bench = Bench::new();
        let (incoming, today) = (&bench.1, DAY.parse().unwrap());
        for (delivery, file) in [(Some(1), "first"), (Some(2), "second"), (None, "older")] {
            bench.put(&format!("42/{file}.flac"));
            let pending = Pending {
                order: 42,
                delivery,
                code: "wrong_album",
            };
            incoming.set_aside(&pending).unwrap();
            assert_eq!(incoming.pending().unwrap(), std::slice::from_ref(&pending));
            incoming.settle(&pending, today).unwrap();
        }
        // Neither another order's nor another number.
        assert!(!incoming.bring_back(4, 1, Duration::ZERO, today).unwrap());
        assert!(!incoming.bring_back(42, 3, Duration::ZERO, today).unwrap());
        assert!(incoming.bring_back(42, 1, Duration::ZERO, today).unwrap());
        assert_eq!(names(&bench.path("42")), ["first.flac"]);
        assert!(!incoming.bring_back(42, 1, Duration::ZERO, today).unwrap());
        // What lies in its place is kept, and left alone while it may grow.
        let day = Duration::from_hours(24);
        assert!(!incoming.bring_back(42, 2, day, today).unwrap());
        assert_eq!(names(&bench.path("42")), ["first.flac"]);
        assert!(incoming.bring_back(42, 2, Duration::ZERO, today).unwrap());
        assert_eq!(names(&bench.path("42")), ["second.flac"]);
        assert_eq!(names(&bench.path(ASIDE)).len(), 2);
    }

    #[test]
    fn undoing_never_mixes_two_deliveries() {
        let bench = Bench::new();
        let today = DAY.parse().unwrap();
        let pending = Pending {
            order: 42,
            delivery: Some(1),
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
    fn what_was_left_behind_returns_if_somebody_writes_there() {
        let bench = Bench::new();
        let (incoming, today) = (&bench.1, DAY.parse().unwrap());
        let day = Duration::from_hours(24);
        bench.put("42/a.flac");
        assert_eq!(incoming.at_rest(42, day).unwrap(), None);
        let look = incoming.at_rest(42, Duration::ZERO).unwrap().unwrap();
        // Written to after the last look: back to its place.
        bench.put("42/b.flac");
        assert!(!incoming.put_away(42, look, today).unwrap());
        assert_eq!(names(&bench.path("42")), ["a.flac", "b.flac"]);
        assert_eq!(names(&bench.path(ASIDE)), [""; 0]);

        let look = incoming.at_rest(42, Duration::ZERO).unwrap().unwrap();
        assert!(incoming.put_away(42, look, today).unwrap());
        assert!(!bench.path("42").exists());
        assert_eq!(incoming.pending().unwrap(), []);
        incoming.clean("2027-01-26".parse().unwrap()).unwrap();
        assert_eq!(names(&bench.path(ASIDE)).len(), 1);
        incoming.clean("2027-01-27".parse().unwrap()).unwrap();
        assert_eq!(names(&bench.path(ASIDE)), [""; 0]);
    }

    #[test]
    fn what_cannot_be_told_is_not_at_rest() {
        let bench = Bench::new();
        let rests = |order| bench.1.at_rest(order, Duration::ZERO);
        bench.put("1/a.flac");
        assert!(rests(1).unwrap().is_some());
        // From a clock that is ahead.
        let file = fs::File::options()
            .write(true)
            .open(bench.path("1/a.flac"))
            .unwrap();
        let later = std::time::SystemTime::now() + Duration::from_hours(1);
        file.set_modified(later).unwrap();
        assert_eq!(rests(1).unwrap(), None);
        bench.put("2/1/2/3/4/5/a.flac");
        assert_eq!(rests(2).unwrap(), None);
        assert!(rests(3).is_err());
        assert_eq!(names(&bench.path(ASIDE)), [""; 0]);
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
            delivery: Some(1),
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
            "own/7/.done",
            "own/8/a.flac",
            "own/Live/.done",
        ] {
            bench.put(path);
        }
        let found = bench.1.all().unwrap();
        assert_eq!(found.nameless.len(), 3_003);
        assert!(found.nameless.contains(&"own/Live".to_owned()));
        let own = Place {
            order: 7,
            own: true,
        };
        assert_eq!(found.finished, [brought(7), brought(9), own]);
        assert_eq!(found.unfinished.len(), 2);
    }
}
