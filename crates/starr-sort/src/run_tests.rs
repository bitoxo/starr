use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs::Permissions;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::rc::Rc;

use super::*;
use crate::album::{Edition, VARIOUS_ARTISTS};
use crate::audio;
use crate::choose::{Sure, Unclear};
use crate::tags::{self, FileFacts};
use crate::testing::{
    SIX, TempDir, album, artist, cover, edition, fixture, flac, flac_of, id, length,
};

struct Bench {
    dir: TempDir,
    /// Holds the deliveries and the bin, if they lie on another disk.
    elsewhere: Option<TempDir>,
    order: Order,
    /// What [`Bench::deliver`] brings: another number is another recording.
    recording: u8,
}

impl Bench {
    fn new(editions: Vec<Edition>) -> Self {
        Self::on(editions, None)
    }

    fn on(editions: Vec<Edition>, elsewhere: Option<TempDir>) -> Self {
        let order = Order {
            id: id(500),
            folder: "500".to_owned(),
            delivery: "first".to_owned(),
            album: album(editions),
            wishes: Wishes::default(),
            cover: Some(cover()),
            replace: None,
            look: None,
            rejected: Vec::new(),
            only: None,
            instead: None,
            decide: None,
        };
        let bench = Self {
            dir: TempDir::new(),
            elsewhere,
            order,
            recording: 0,
        };
        for folder in ["music", "incoming", "bin"] {
            fs::create_dir(bench.path(folder)).unwrap();
        }
        set_up(&bench.folders()).unwrap();
        bench
    }

    /// `music/…`, `incoming/…` or `bin/…`.
    fn path(&self, below: &str) -> PathBuf {
        match &self.elsewhere {
            Some(elsewhere) if !below.starts_with("music") => elsewhere.path().join(below),
            _ => self.dir.path().join(below),
        }
    }

    fn folders(&self) -> Folders {
        Folders {
            incoming: self.path("incoming"),
            music: self.path("music"),
            bin: self.path("bin"),
        }
    }

    fn delivered(&self) -> PathBuf {
        self.path("incoming/500")
    }

    /// Delivers `01 - Title.flac` for each of `tracks`, numbered as in
    /// `titles`.
    fn deliver(&self, titles: &[&str], tracks: impl IntoIterator<Item = usize>) {
        for at in tracks {
            let name = format!("{:02} - {}.flac", at + 1, titles[at]);
            self.put(&name, &flac_of(length(titles[at]), self.recording));
        }
    }

    fn put(&self, path: &str, bytes: &[u8]) {
        let path = self.delivered().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// Sorts and takes note of the success, as every caller does.
    fn sort(&self) -> Result<Sorted, Problem> {
        let sorted = self.sort_on(&roomy())?;
        confirm(&self.folders(), self.order.id).unwrap();
        Ok(sorted)
    }

    /// What the admin is shown before old files go to the bin.
    fn offer(&self) -> Option<Replacement> {
        let mut problem = self.sort().unwrap_err();
        Some(*problem.replacement()?.take()?)
    }

    /// The admin agrees to it.
    fn agree(&mut self) {
        self.order.replace = Some(self.offer().unwrap().token);
    }

    fn sort_on(&self, disk: &Disk) -> Result<Sorted, Problem> {
        let folders = self.folders();
        sort_on(
            disk,
            &self.order,
            &folders,
            &Tagger::inside(),
            today(),
            &|| true,
            &mut Vec::new(),
        )
    }

    /// The folder with files in the way that say not what they are.
    fn unknown_in(&self) -> String {
        match self.sort() {
            Err(Problem::UnknownFiles { folder, .. }) => folder,
            other => panic!("{other:?}"),
        }
    }

    /// Every file below `folder` but the workshop's, with its content.
    fn files(&self, folder: &str) -> BTreeMap<String, Vec<u8>> {
        fn below(root: &Path, folder: &str, found: &mut Vec<String>) {
            for entry in fs::read_dir(root.join(folder)).into_iter().flatten() {
                let entry = entry.unwrap();
                let name = entry.file_name().into_string().unwrap();
                let path = Path::new(folder).join(name);
                let path = path.into_os_string().into_string().unwrap();
                match entry.file_type().unwrap() {
                    kind if kind.is_dir() => below(root, &path, found),
                    kind if kind.is_file() => found.push(path),
                    _ => {}
                }
            }
        }
        let root = self.path(folder);
        let mut found = Vec::new();
        below(&root, "", &mut found);
        found
            .into_iter()
            .filter(|file| {
                !file.starts_with(&format!("{WORKSHOP}/")) && !file.ends_with(disk::PART)
            })
            .map(|file| (file.clone(), fs::read(root.join(&file)).unwrap()))
            .collect()
    }

    fn names(&self, folder: &str) -> Vec<String> {
        self.files(folder).into_keys().collect()
    }

    fn facts(&self, path: &str) -> FileFacts {
        let path = self.path("music").join(path);
        tags::read(&mut File::open(path).unwrap()).unwrap()
    }
}

/// The other disk of a small machine may not have room for a real one.
fn roomy() -> Disk {
    Disk {
        free: Some(1 << 40),
        ..Disk::real()
    }
}

fn today() -> NaiveDate {
    "2026-12-27".parse().unwrap()
}

#[test]
fn folders_that_were_never_set_up_are_named_before_any_work() {
    let bench = six();
    let folders = bench.folders();
    assert_eq!(check(&folders), Ok(()));
    fs::remove_dir_all(folders.bin.join(BIN)).unwrap();
    assert_eq!(check(&folders), Err(Problem::NotSetUp));
    set_up(&folders).unwrap();
    // Not mounted: the folder below is there and empty.
    fs::remove_dir_all(folders.music.join(WORKSHOP)).unwrap();
    assert_eq!(check(&folders), Err(Problem::NotSetUp));
    let inside = Folders {
        bin: folders.music.join("bin"),
        ..folders
    };
    assert_eq!(check(&inside), Err(Problem::FoldersOverlap));
}

const PLACE: &str = "The Band/The Album (1999)";

fn six() -> Bench {
    Bench::new(vec![edition(1, &[SIX])])
}

#[test]
fn a_delivery_becomes_an_album() {
    let bench = six();
    bench.deliver(SIX, 0..6);
    bench.put(".DS_Store", b"x");
    let sorted = bench.sort().unwrap();
    let expected = Sorted {
        folder: PLACE.to_owned(),
        release: id(1),
        sure: Sure::Titles,
        added: 6,
        replaced: Vec::new(),
        kept: Vec::new(),
        there: 6,
        expected: 6,
        missing: Vec::new(),
        left: Some(Vec::new()),
        decisions: Vec::new(),
        seen: sorted.seen.clone(),
    };
    assert_eq!(sorted, expected);
    assert_eq!(
        bench.names("music"),
        [
            "The Band/The Album (1999)/01 - One.flac",
            "The Band/The Album (1999)/02 - Second.flac",
            "The Band/The Album (1999)/03 - Third Man.flac",
            "The Band/The Album (1999)/04 - Fourth.flac",
            "The Band/The Album (1999)/05 - Five Alive.flac",
            "The Band/The Album (1999)/06 - Sixth.flac",
            "The Band/The Album (1999)/cover.png",
        ]
    );
    let facts = bench.facts(&format!("{PLACE}/03 - Third Man.flac"));
    assert_eq!(facts.cover, Some(cover().len()));
    let tags = facts.tags;
    assert_eq!(tags.release_group, Some(id(9000).to_string()));
    assert_eq!(tags.release, Some(id(1).to_string()));
    assert_eq!(tags.recording, Some(id(1003).to_string()));
    assert_eq!(tags.artists, ["The Band"]);
    assert_eq!((tags.number, tags.total), (Some(3), Some(6)));
    assert_eq!((tags.disc, tags.discs), (Some(1), Some(1)));
    assert_eq!(tags.date.as_deref(), Some("2001-02-03"));
    assert_eq!(tags.original_date.as_deref(), Some("1999"));
    assert!(!bench.delivered().exists());
    // Only the lock is left of the workshop, and what is known of albums.
    let left = fs::read_dir(bench.dir.path().join("music").join(WORKSHOP));
    assert_eq!(left.unwrap().count(), 2);
    // Asked again, it says what is there.
    let again = Sorted {
        sure: Sure::Ids,
        added: 0,
        seen: Vec::new(),
        ..expected
    };
    let album = Box::new(again);
    let replacement = None;
    assert_eq!(
        bench.sort(),
        Err(Problem::AlreadyThere { album, replacement })
    );
}

#[test]
fn every_format_together_and_names_by_content() {
    let mut edition = edition(
        1,
        &[&["One", "Second", "Third Man", "Fourth", "Five Alive"]],
    );
    for track in &mut edition.discs[0] {
        track.length_ms = Some(1_000);
    }
    let bench = Bench::new(vec![edition]);
    bench.put("01 - One.flac", &fixture("tone.flac"));
    bench.put("02 - Second.MP3", &fixture("tone.mp3"));
    bench.put("03 - Third Man.m4a", &fixture("tone.m4a"));
    bench.put("04 - Fourth.oga", &fixture("tone.ogg"));
    bench.put("05 - Five Alive.ogg", &fixture("tone.opus"));
    assert_eq!(bench.sort().unwrap().added, 5);
    let names = bench.names("music").join("\n");
    for name in ["01 - One.flac", "02 - Second.mp3", "03 - Third Man.m4a"] {
        assert!(names.contains(name), "{names}");
    }
    assert!(names.contains("04 - Fourth.ogg") && names.contains("05 - Five Alive.opus"));
}

#[test]
fn two_discs_flat_and_in_folders() {
    let (first, second) = (["A Song", "Another"], ["Third One", "Last"]);
    for folders in [false, true] {
        let bench = Bench::new(vec![edition(1, &[&first, &second])]);
        for (disc, titles) in [(1, first), (2, second)] {
            for (n, title) in (1..).zip(titles) {
                let name = if folders {
                    format!("CD{disc}/0{n} {title}.flac")
                } else {
                    format!("{disc}-0{n} {title}.flac")
                };
                bench.put(&name, &flac(length(title)));
            }
        }
        assert_eq!(bench.sort().unwrap().there, 4);
        assert_eq!(
            bench.names(&format!("music/{PLACE}")),
            [
                "1-01 - A Song.flac",
                "1-02 - Another.flac",
                "2-01 - Third One.flac",
                "2-02 - Last.flac",
                "cover.png"
            ]
        );
        assert!(!bench.delivered().exists());
    }
}

#[test]
fn compilation_and_joint_album() {
    let mut bench = six();
    bench.order.album.artists = vec![artist(0, "Verschiedene", "")];
    bench.order.album.artists[0].id = VARIOUS_ARTISTS;
    bench.order.album.editions[0].discs[0][0].artists =
        vec![artist(7, "Some", " feat. "), artist(8, "Body", "")];
    bench.deliver(SIX, 0..6);
    let sorted = bench.sort().unwrap();
    assert_eq!(sorted.folder, "Various Artists/The Album (1999)");
    let tags = bench
        .facts(&format!("{}/01 - One.flac", sorted.folder))
        .tags;
    assert!(tags.compilation);
    assert_eq!(tags.artist.as_deref(), Some("Some feat. Body"));
    assert_eq!(tags.artists, ["Some", "Body"]);
    assert_eq!(tags.album_artist.as_deref(), Some("Verschiedene"));

    let mut bench = six();
    bench.order.album.artists = vec![artist(7, "Some", " & "), artist(8, "Body", "")];
    bench.deliver(SIX, 0..6);
    let sorted = bench.sort().unwrap();
    assert_eq!(sorted.folder, "Some & Body/The Album (1999)");
    let tags = bench
        .facts(&format!("{}/01 - One.flac", sorted.folder))
        .tags;
    assert!(!tags.compilation);
    assert_eq!(tags.album_artists, ["Some", "Body"]);
    let ids = [id(7).to_string(), id(8).to_string()];
    assert_eq!(
        (tags.artist_ids, tags.album_artist_ids),
        (ids.to_vec(), ids.to_vec())
    );
}

/// The second half alone would also fit another edition, listed first; all
/// files must still carry one release ID, or Navidrome shows two albums.
#[test]
fn halves_get_one_release_id() {
    let mut newer = edition(2, &[SIX]);
    newer.date = Some("2020-01-01".parse().unwrap());
    let mut bench = Bench::new(vec![newer]);
    bench.deliver(SIX, 0..3);
    let half = bench.sort().unwrap();
    assert_eq!((half.there, half.expected), (3, 6));
    assert_eq!(half.missing[0].title, "Fourth");

    bench.order.album.editions.insert(0, edition(1, &[SIX]));
    bench.deliver(SIX, 3..6);
    let whole = bench.sort().unwrap();
    assert_eq!((whole.added, whole.there, whole.release), (3, 6, id(2)));
    for (n, title) in (1..).zip(SIX) {
        let facts = bench.facts(&format!("{PLACE}/{n:02} - {title}.flac"));
        assert_eq!(facts.tags.release, Some(id(2).to_string()));
    }
}

#[test]
fn what_is_there_already_is_not_touched() {
    let bench = six();
    bench.deliver(SIX, 0..5);
    bench.sort().unwrap();
    let before = bench.files("music");
    bench.deliver(SIX, 0..6);
    let sorted = bench.sort().unwrap();
    assert_eq!((sorted.added, sorted.there), (1, 6));
    let left = sorted.left.unwrap();
    assert_eq!(left.len(), 5);
    assert_eq!(bench.names("incoming/500"), left);
    let after = bench.files("music");
    assert!(
        before
            .iter()
            .all(|(path, bytes)| after.get(path) == Some(bytes))
    );
    // Nothing new at all.
    let result = bench.sort();
    assert!(matches!(result, Err(Problem::AlreadyThere { album, .. }) if album.there == 6));
    assert_eq!(bench.files("music"), after);
}

#[test]
fn a_new_version_replaces_when_the_admin_agrees_only() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    let old = bench.files(&format!("music/{PLACE}"));
    bench.recording = 1;
    // A part of it would leave a mix of both.
    bench.deliver(SIX, 1..3);
    assert_eq!(bench.offer(), None);
    bench.deliver(SIX, 0..6);
    let offer = bench.offer().unwrap();
    assert_eq!((offer.folder.as_str(), offer.release), (PLACE, id(1)));
    let names: Vec<&String> = old.keys().collect();
    assert_eq!(offer.files.iter().collect::<Vec<_>>(), names);
    assert_eq!(bench.files(&format!("music/{PLACE}")), old);
    bench.agree();
    let sorted = bench.sort().unwrap();
    assert_eq!((sorted.added, sorted.there), (6, 6));
    assert_eq!(sorted.replaced.len(), 7);
    assert_eq!(bench.names(&format!("music/{PLACE}")).len(), 7);
    let bin = bench.files("bin/starr-bin");
    assert_eq!(bin.len(), 7, "six tracks and the cover: {:?}", bin.keys());
    for (path, bytes) in bin {
        assert!(path.starts_with("2026-12-27/"), "{path}");
        let name = path.rsplit('/').next().unwrap();
        assert!(path.contains(PLACE) && old[name] == bytes, "{path}");
    }
}

#[test]
fn another_edition_needs_an_order_and_all_its_tracks() {
    let long = [
        "One",
        "Second",
        "Third Man",
        "Fourth",
        "Five Alive",
        "Sixth",
        "Bonus",
    ];
    let mut bench = Bench::new(vec![edition(1, &[SIX]), edition(2, &[&long])]);
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    let before = bench.files("music");
    bench.deliver(&long, 1..7);
    assert_eq!(
        bench.sort(),
        Err(Problem::OtherEdition {
            folder: PLACE.to_owned(),
            there: Some(id(1)),
            delivered: id(2),
            missing: vec![MissingTrack {
                disc: None,
                position: 1,
                title: "One".to_owned(),
            }],
            replacement: None,
        })
    );
    assert_eq!(bench.files("music"), before);
    bench.deliver(&long, 0..1);
    bench.agree();
    let sorted = bench.sort().unwrap();
    assert_eq!(
        (sorted.added, sorted.replaced.len(), sorted.there),
        (7, 7, 7)
    );
    assert_eq!(bench.names("music").len(), 8);
}

#[test]
fn albums_of_the_same_name_stay_apart() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    let before = bench.files("music");
    // Another album, spelled differently.
    bench.order.album.id = Uuid::from_u128(0xabcd_ef01 << 96);
    bench.order.album.title = "the ALBUM".to_owned();
    bench.order.album.artists[0].name = "THE BAND".to_owned();
    for _ in 0..2 {
        bench.deliver(SIX, 0..3);
        let result = bench.sort();
        let sorted = match result {
            Err(Problem::AlreadyThere { album, .. }) => *album,
            other => other.unwrap(),
        };
        assert_eq!(sorted.folder, "The Band/the ALBUM (1999) [abcdef01]");
    }
    let after = bench.files("music");
    assert!(
        before
            .iter()
            .all(|(path, bytes)| after.get(path) == Some(bytes))
    );
}

/// The year or the title changed in the catalog between two halves.
#[test]
fn an_album_is_found_under_its_old_name() {
    let mut bench = six();
    bench.deliver(SIX, 0..3);
    bench.sort().unwrap();
    bench.order.album.first_release = Some("1998".parse().unwrap());
    bench.order.album.title = "The Album (Deluxe)".to_owned();
    bench.deliver(SIX, 3..6);
    let sorted = bench.sort().unwrap();
    assert_eq!((sorted.folder.as_str(), sorted.there), (PLACE, 6));
}

#[test]
fn files_without_ids_are_in_the_way() {
    let mut bench = six();
    let old = bench.dir.path().join("music").join(PLACE);
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("Old - 01.flac"), flac(1_000)).unwrap();
    fs::write(old.join("booklet.pdf"), "x").unwrap();
    bench.deliver(SIX, 0..6);
    assert_eq!(bench.unknown_in(), PLACE);
    assert_eq!(bench.names("music").len(), 2);
    bench.agree();
    assert_eq!(bench.sort().unwrap().replaced, ["Old - 01.flac"]);
    let names = bench.names(&format!("music/{PLACE}"));
    assert!(names.contains(&"booklet.pdf".to_owned()) && names.len() == 8);
    assert_eq!(bench.names("bin/starr-bin").len(), 1);
}

#[test]
fn unclear_wrong_and_empty_deliveries_stay() {
    let bench = six();
    let empty = Problem::NoAudio { other: Vec::new() };
    assert_eq!(bench.sort(), Err(empty));
    bench.put("readme.txt", b"x");
    bench.put("track.wav", b"x");
    // Not a file of the delivery.
    bench.put(".done", b"");
    let other = vec!["readme.txt".to_owned(), "track.wav".to_owned()];
    assert_eq!(bench.sort(), Err(Problem::NoAudio { other }));

    bench.deliver(SIX, 0..3);
    bench.put("07 - Bonus.flac", &flac(length("Bonus")));
    bench.put("08 - Extra.flac", &flac(length("Extra")));
    let before = bench.files("incoming");
    let result = bench.sort();
    assert!(matches!(
        result,
        Err(Problem::Unclear {
            reason: Unclear::NotAllFit,
            ..
        })
    ));
    assert_eq!(bench.files("incoming"), before);
    assert!(bench.files("music").is_empty());
}

#[test]
fn unreadable_files_are_named() {
    let bench = six();
    bench.deliver(SIX, 0..5);
    bench.put("06 - Sixth.flac", b"<!doctype html>");
    // A download that stopped half way says its full length all the same.
    bench.put("05 - Five Alive.flac", &flac(length("Five Alive"))[..42]);
    let files = ["05 - Five Alive.flac", "06 - Sixth.flac"].map(|path| BadFile {
        path: path.to_owned(),
        reason: BadReason::Damaged,
    });
    let files = files.to_vec();
    assert_eq!(bench.sort(), Err(Problem::Unreadable { files }));
    assert!(bench.files("music").is_empty());
}

/// Whatever the catalog or the delivery says, nothing leaves the folders.
#[test]
fn hostile_names_and_links() {
    let mut bench = six();
    bench.order.album.artists[0].name = "..".to_owned();
    bench.order.album.title = "../../../outside\0".to_owned();
    bench.order.album.editions[0].discs[0][0].title = "/etc/../One".to_owned();
    bench.deliver(SIX, 1..6);
    bench.put("01 - etc One.flac", &flac(length("One")));
    let secret = bench.dir.path().join("secret.flac");
    fs::write(&secret, flac(1_000)).unwrap();
    symlink(&secret, bench.delivered().join("07 - Link.flac")).unwrap();
    let sorted = bench.sort().unwrap();
    assert_eq!(sorted.folder, "_/_._.._.._outside (1999)");
    assert_eq!(sorted.left.unwrap(), ["07 - Link.flac"]);
    assert!(secret.exists());
    let mut top: Vec<_> = fs::read_dir(bench.dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    top.sort();
    assert_eq!(top, ["bin", "incoming", "music", "secret.flac"]);

    // An artist's folder that leads elsewhere.
    let bench = six();
    let outside = bench.dir.path().join("outside");
    fs::create_dir(&outside).unwrap();
    symlink(&outside, bench.dir.path().join("music/The Band")).unwrap();
    bench.deliver(SIX, 0..6);
    let path = "The Band".to_owned();
    assert_eq!(bench.sort(), Err(Problem::NameTaken { path }));
    assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
}

#[test]
fn a_full_disk_is_seen_before_anything_is_written() {
    let bench = six();
    bench.deliver(SIX, 0..6);
    let before = bench.files("incoming");
    let mut disk = Disk::real();
    disk.free = Some(KEEP_FREE);
    let result = bench.sort_on(&disk);
    assert!(matches!(result, Err(Problem::DiskFull { needed, .. }) if needed > 0));
    assert_eq!(bench.files("incoming"), before);
    assert!(bench.files("music").is_empty());
}

#[test]
fn one_run_at_a_time() {
    let bench = six();
    bench.deliver(SIX, 0..6);
    let workshop = bench.dir.path().join("music").join(WORKSHOP);
    let lock = lock(&workshop).unwrap();
    assert_eq!(bench.sort(), Err(Problem::Busy));
    drop(lock);
    assert!(bench.sort().is_ok());
}

/// A child that another thread is just starting has a copy of every open
/// file until it becomes the other program.
#[test]
fn the_lock_ends_with_the_run_although_a_child_has_a_copy() {
    let bench = six();
    let workshop = bench.path("music").join(WORKSHOP);
    let lock = lock(&workshop).unwrap();
    let copy = lock.0.try_clone().unwrap();
    assert!(matches!(super::lock(&workshop), Err(Problem::Busy)));
    drop(lock);
    assert!(super::lock(&workshop).is_ok());
    drop(copy);
}

/// Two orders for the same album: the second finds what the first did.
#[test]
fn two_orders_for_one_folder() {
    let mut bench = six();
    bench.deliver(SIX, 0..4);
    bench.sort().unwrap();
    bench.order.id = id(501);
    bench.deliver(SIX, 2..6);
    let sorted = bench.sort().unwrap();
    assert_eq!((sorted.added, sorted.there), (2, 6));
    assert_eq!(sorted.left.unwrap().len(), 2);
}

/// Fails at step `at`; with `for_good`, at every step after it too, as if
/// the program had ended.
fn failing(at: usize, for_good: bool, kind: ErrorKind) -> (Disk, Rc<Cell<usize>>) {
    let steps = Rc::new(Cell::new(0));
    let count = Rc::clone(&steps);
    let mut disk = roomy();
    disk.before = Box::new(move || {
        let now = count.get();
        count.set(now + 1);
        if now == at || (for_good && now > at) {
            return Err(kind.into());
        }
        Ok(())
    });
    (disk, steps)
}

/// Every audio file that lies in one of the folders, by its audio, and every
/// other file by its content.
fn everything(bench: &Bench, folders: &[&str]) -> BTreeMap<Vec<u8>, usize> {
    let mut all = BTreeMap::new();
    for folder in folders {
        for (path, bytes) in bench.files(folder) {
            let mut file = File::open(bench.path(folder).join(&path)).unwrap();
            let content = match tags::read(&mut file) {
                Ok(facts) => audio::sum(&mut file, facts.format).unwrap().to_vec(),
                Err(_) => bytes,
            };
            *all.entry(content).or_default() += 1;
        }
    }
    all
}

/// Whether everything that was there still is, as often.
fn all_there(bench: &Bench, before: &BTreeMap<Vec<u8>, usize>) -> bool {
    let now = everything(bench, ALL);
    before
        .iter()
        .all(|(content, count)| now.get(content) >= Some(count))
}

const ALL: &[&str] = &["incoming", "music", "bin/starr-bin"];

/// Ends at every single step of the job `prepare` sets up. Right after, no
/// file is lost or half there; after the next run, all is as if nothing had
/// happened. `apart`: the bin is on another disk.
fn at_every_step(prepare: impl Fn() -> Bench, whole: bool, apart: bool) {
    let undisturbed = prepare();
    let old = undisturbed.names("music");
    let undisturbed_result = undisturbed.sort().unwrap();
    let new = undisturbed.names("music");
    let bin = undisturbed.names("bin/starr-bin").len();
    assert_eq!(bin, undisturbed_result.replaced.len());

    for (for_good, kind) in [(true, ErrorKind::Other), (false, ErrorKind::StorageFull)] {
        for at in 0.. {
            let bench = prepare();
            let before = everything(&bench, ALL);
            let (mut disk, steps) = failing(at, for_good, kind);
            disk.mount = apart.then(|| bench.path("bin"));
            let result = bench.sort_on(&disk);
            if steps.get() <= at {
                assert!(at > 10, "only {at} steps");
                break;
            }
            assert!(all_there(&bench, &before), "step {at}");
            let mut now = bench.names("music");
            now.retain(|name| !name.ends_with(PROBE));
            if whole {
                assert!(now == old || now == new, "step {at}: {now:?}");
            }
            for (path, bytes) in bench.files("music") {
                if is_audio(&path) {
                    assert!(bytes.len() > 40, "step {at}: {path}");
                    bench.facts(&path);
                }
            }
            if !for_good && let Err(problem) = &result {
                assert!(
                    matches!(
                        problem,
                        Problem::DiskFull { .. } | Problem::Unfinished { .. }
                    ),
                    "step {at}: {problem:?}"
                );
            }
            // The next run ends early too.
            let (mut second, _) = failing(at % 17, true, ErrorKind::Other);
            second.mount.clone_from(&disk.mount);
            if at % 3 == 0 {
                let _ = bench.sort_on(&second);
                assert!(all_there(&bench, &before), "step {at}");
            }
            // Another order comes first and finishes what was begun.
            let mut again = roomy();
            again.mount.clone_from(&disk.mount);
            if at % 2 == 0 {
                let mut other = bench.order.clone();
                (other.id, other.folder) = (id(777), "777".to_owned());
                let tagger = Tagger::inside();
                let _ = sort_on(
                    &again,
                    &other,
                    &bench.folders(),
                    &tagger,
                    today(),
                    &|| true,
                    &mut Vec::new(),
                );
            }
            // The same answer as without the crash, but for what could not
            // be cleared away.
            let sorted = bench.sort_on(&again).unwrap();
            confirm(&bench.folders(), bench.order.id).unwrap();
            assert!(all_there(&bench, &before), "step {at}");
            let expected = Sorted {
                left: sorted.left.clone(),
                ..undisturbed_result.clone()
            };
            assert_eq!(sorted, expected, "step {at}");
            assert_eq!(bench.names("music"), new, "step {at}");
            // A run that had only copied a file to another disk was given up,
            // and so may the next one: their copies stay until they are old.
            let device = |path| fs::metadata(bench.path(path)).unwrap().dev();
            let spare = if apart || device("bin") != device("music") {
                2
            } else {
                0
            };
            let binned = bench.names("bin/starr-bin").len();
            assert!((bin..=bin + spare).contains(&binned), "step {at}: {binned}");
            let workshop = bench.path("music").join(WORKSHOP);
            assert_eq!(fs::read_dir(workshop).unwrap().count(), 2, "step {at}");
        }
    }
}

/// Another real file system, where the machine has one.
fn other_disk(bench: &Path) -> Option<TempDir> {
    let there = TempDir::inside(Path::new("/dev/shm")).ok()?;
    let device = |path| fs::metadata(path).unwrap().dev();
    (device(there.path()) != device(bench)).then_some(there)
}

/// On one disk, with a bin that only pretends to be on another, and with a
/// real other disk.
fn wherever_the_bin_is(prepare: impl Fn(Bench) -> Bench, whole: bool) {
    let one_disk = || prepare(six());
    at_every_step(one_disk, whole, false);
    at_every_step(one_disk, whole, true);
    if other_disk(&std::env::temp_dir()).is_some() {
        let two = || {
            let elsewhere = other_disk(&std::env::temp_dir());
            prepare(Bench::on(vec![edition(1, &[SIX])], elsewhere))
        };
        at_every_step(two, whole, false);
    }
}

#[test]
fn a_crash_while_a_new_album_arrives() {
    let prepare = |bench: Bench| {
        bench.deliver(SIX, 0..3);
        bench
    };
    wherever_the_bin_is(prepare, true);
}

#[test]
fn a_crash_while_an_album_is_completed() {
    let prepare = |mut bench: Bench| {
        bench.deliver(SIX, 0..3);
        bench.sort().unwrap();
        bench.recording = 1;
        bench.deliver(SIX, 2..6);
        bench
    };
    wherever_the_bin_is(prepare, false);
}

#[test]
fn a_crash_while_an_album_is_replaced() {
    let prepare = |mut bench: Bench| {
        bench.deliver(SIX, 0..6);
        bench.sort().unwrap();
        bench.recording = 1;
        bench.deliver(SIX, 0..6);
        // Must never take the place of the better one.
        bench.put("06 - Sixth (Album Version).mp3", &fixture("tone.mp3"));
        bench.order.album.editions[0].discs[0][5].length_ms = Some(1_000);
        bench.put("06 - Sixth.flac", &flac(1_000));
        bench.agree();
        bench
    };
    wherever_the_bin_is(prepare, false);
}

/// The disk does not promise to keep what was written: nothing is deleted
/// that may be needed then, and it is no success.
#[test]
fn a_failed_sync_stops_the_job() {
    for apart in [false, true] {
        let mut seen = 0;
        for at in 0.. {
            let mut bench = six();
            bench.deliver(SIX, 0..6);
            bench.sort().unwrap();
            bench.recording = 1;
            bench.deliver(SIX, 0..6);
            bench.agree();
            let (before, delivered) = (everything(&bench, ALL), bench.files("incoming"));
            let synced = Rc::new(std::cell::RefCell::new(Vec::new()));
            let log = Rc::clone(&synced);
            let mut disk = roomy();
            disk.mount = apart.then(|| bench.path("bin"));
            disk.syncs = Box::new(move |path| {
                if log.borrow().len() == at {
                    return Err(ErrorKind::Other.into());
                }
                log.borrow_mut().push(path.to_owned());
                Ok(())
            });
            let result = bench.sort_on(&disk);
            if result.is_ok() {
                assert!(at > 10 && synced.borrow().len() == at, "sync {at}");
                break;
            }
            assert!(all_there(&bench, &before), "sync {at}");
            let place = bench.path("music").join(PLACE);
            if !synced.borrow().contains(&place) {
                assert_eq!(bench.files("incoming"), delivered, "sync {at}");
                seen += 1;
            }
            let mut again = roomy();
            again.mount.clone_from(&disk.mount);
            assert_eq!(bench.sort_on(&again).unwrap().there, 6);
        }
        assert!(seen > 3);
    }
}

/// Cut off while files are copied to the bin on another disk, finished the
/// day after.
#[test]
fn a_replacement_that_takes_two_days() {
    for at in 0.. {
        let mut bench = six();
        bench.deliver(SIX, 0..6);
        bench.sort().unwrap();
        bench.recording = 1;
        bench.deliver(SIX, 0..6);
        bench.agree();
        let before = everything(&bench, ALL);
        let (mut disk, steps) = failing(at, true, ErrorKind::Other);
        disk.mount = Some(bench.path("bin"));
        let _ = bench.sort_on(&disk);
        if steps.get() <= at {
            break;
        }
        let mut again = roomy();
        again.mount.clone_from(&disk.mount);
        let tomorrow = "2026-12-28".parse().unwrap();
        let folders = bench.folders();
        let sorted = sort_on(
            &again,
            &bench.order,
            &folders,
            &Tagger::inside(),
            tomorrow,
            &|| true,
            &mut Vec::new(),
        );
        assert_eq!(sorted.unwrap().there, 6, "step {at}");
        assert!(all_there(&bench, &before), "step {at}");
        assert_eq!(bench.names("music").len(), 7, "step {at}");
    }
}

/// Every folder that holds old files is tried, not only the album's.
#[test]
fn a_disc_folder_that_cannot_be_moved_from() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    let old = bench.path("music").join(PLACE);
    fs::create_dir(old.join("CD1")).unwrap();
    fs::rename(old.join("01 - One.flac"), old.join("CD1/01 - One.flac")).unwrap();
    bench.deliver(SIX, 0..6);
    bench.agree();
    let before = (bench.files("music"), bench.files("incoming"));
    let mut disk = roomy();
    let below = bench.path("music").join(PLACE).join("CD1");
    disk.mount = Some(below);
    let path = disk.mount.as_ref().unwrap().display().to_string();
    let result = bench.sort_on(&disk).unwrap_err();
    assert!(
        matches!(&result, Problem::DiskAt { path: at, .. } if *at == path),
        "{result:?}"
    );
    assert_eq!((bench.files("music"), bench.files("incoming")), before);
}

/// The admin reads which folder it is, and not only which delivery.
#[test]
fn a_folder_without_rights_is_named() {
    // Root may look anywhere.
    if rustix::process::geteuid().is_root() {
        return;
    }
    for (below, rights) in [
        ("music/The Band/The Album (1999)", 0o555),
        ("music/The Band/The Album (1999)", 0o000),
        ("music/The Band", 0o000),
        ("bin/starr-bin", 0o555),
    ] {
        let mut bench = six();
        bench.deliver(SIX, 0..6);
        bench.sort().unwrap();
        bench.deliver(SIX, 0..6);
        bench.agree();
        let folder = bench.path(below);
        fs::set_permissions(&folder, Permissions::from_mode(rights)).unwrap();
        let result = bench.sort();
        fs::set_permissions(&folder, Permissions::from_mode(0o755)).unwrap();
        let path = folder.display().to_string();
        let detail = "permission denied".to_owned();
        assert_eq!(result, Err(Problem::DiskAt { path, detail }), "{rights:o}");
        assert_eq!(bench.names("music").len(), 7);
        assert_eq!(bench.names("incoming").len(), 6);
    }
}

/// A journal Starr does not understand may stand for files in the bin: it
/// stays, and somebody is told.
#[test]
fn a_journal_of_another_version() {
    let bench = six();
    bench.deliver(SIX, 0..6);
    let run = bench.path("music").join(WORKSHOP).join(id(1).to_string());
    fs::create_dir(&run).unwrap();
    fs::write(run.join(JOURNAL), "{}").unwrap();
    let result = bench.sort();
    assert!(
        matches!(result, Err(Problem::Unfinished { .. })),
        "{result:?}"
    );
    assert!(run.join(JOURNAL).exists());
    assert_eq!(bench.names("incoming").len(), 6);
}

/// Room is needed for the old files only where they must be copied.
#[test]
fn a_bin_on_another_disk_needs_room() {
    for apart in [false, true] {
        let mut bench = six();
        bench.deliver(SIX, 0..6);
        bench.sort().unwrap();
        let before = bench.files("music");
        bench.deliver(SIX, 0..6);
        bench.agree();
        let new: u64 = bench
            .files("incoming")
            .values()
            .map(|b| b.len() as u64)
            .sum();
        let mut disk = Disk::real();
        disk.mount = apart.then(|| bench.path("bin"));
        disk.free = Some(KEEP_FREE + new + 8 * cover().len() as u64);
        let result = bench.sort_on(&disk);
        if apart {
            assert!(
                matches!(result, Err(Problem::DiskFull { .. })),
                "{result:?}"
            );
            assert_eq!(bench.files("music"), before);
        } else {
            assert_eq!(result.unwrap().replaced.len(), 7);
        }
    }
}

/// The album's folder is a mount of its own: seen before the old files go.
#[test]
fn a_target_that_cannot_be_renamed_into() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    bench.deliver(SIX, 0..6);
    bench.agree();
    let before = (bench.files("music"), bench.files("incoming"));
    let mut disk = Disk::real();
    disk.mount = Some(bench.path("music").join(PLACE));
    let path = disk.mount.as_ref().unwrap().display().to_string();
    let result = bench.sort_on(&disk).unwrap_err();
    assert!(
        matches!(&result, Problem::DiskAt { path: at, .. } if *at == path),
        "{result:?}"
    );
    assert_eq!((bench.files("music"), bench.files("incoming")), before);
    assert_eq!(bench.names("bin/starr-bin").len(), 0);
}

#[test]
fn folders_that_are_not_set_up_or_overlap() {
    let bench = six();
    bench.deliver(SIX, 0..6);
    let before = bench.files("incoming");
    // What a missing mount looks like: an empty folder.
    let empty = TempDir::new();
    let mut folders = bench.folders();
    folders.music = empty.path().to_owned();
    let result = super::sort(
        &bench.order,
        &folders,
        &Tagger::inside(),
        today(),
        &|| true,
        &mut Vec::new(),
    );
    assert_eq!(result, Err(Problem::NotSetUp));
    assert_eq!(fs::read_dir(empty.path()).unwrap().count(), 0);
    folders.music = empty.path().join("none");
    assert_eq!(set_up(&folders), Err(Problem::NotSetUp));

    fs::create_dir(bench.path("music/inside")).unwrap();
    symlink(bench.path("music"), empty.path().join("link")).unwrap();
    for bin in [
        bench.path("music/inside"),
        bench.path("music"),
        empty.path().join("link"),
        bench.dir.path().to_owned(),
    ] {
        let folders = Folders {
            bin,
            ..bench.folders()
        };
        assert_eq!(set_up(&folders), Err(Problem::FoldersOverlap));
        let result = super::sort(
            &bench.order,
            &folders,
            &Tagger::inside(),
            today(),
            &|| true,
            &mut Vec::new(),
        );
        assert_eq!(result, Err(Problem::FoldersOverlap));
    }
    assert_eq!(bench.files("incoming"), before);
}

/// It may be a good file on a machine that is busy.
#[test]
fn an_old_file_that_cannot_be_read_is_not_replaced() {
    let bench = six();
    let old = bench.path("music").join(PLACE);
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("01.flac"), flac(1_000)).unwrap();
    bench.deliver(SIX, 0..6);
    let shelf = Shelf {
        folder: PLACE.to_owned(),
        exists: true,
        unread: vec![BadFile {
            path: "01.flac".to_owned(),
            reason: BadReason::TooSlow,
        }],
        ..Shelf::default()
    };
    let edition = &bench.order.album.editions[0];
    let fit = Fit {
        release: edition.id,
        sure: Sure::Ids,
        tracks: Vec::new(),
        spare: Vec::new(),
        missing: Vec::new(),
        decisions: Vec::new(),
    };
    let result = plan(&bench.order.album, edition, &fit, &[], &shelf, true, false);
    assert!(matches!(result, Err(Problem::UnreadableThere { .. })));
}

/// The names a report shows are safe to show.
#[test]
fn reports_hide_nothing() {
    let bench = six();
    bench.put("a\u{202e}cilf.\ntxt", b"x");
    let result = super::sort(
        &bench.order,
        &bench.folders(),
        &Tagger::inside(),
        today(),
        &|| true,
        &mut Vec::new(),
    );
    let other = vec!["a\u{fffd}cilf.\u{fffd}txt".to_owned()];
    assert_eq!(result, Err(Problem::NoAudio { other }));
}

#[test]
fn a_journal_that_points_elsewhere_is_not_followed() {
    for (delivered, from, linked) in [
        ("500", "../../Other/victim", false),
        ("500", "link/victim", false),
        ("500", "/etc/hosts", false),
        ("..", "", false),
        ("a/b", "", false),
        ("own", "", false),
        ("own/.", "", false),
        ("own/a/b", "", false),
        ("500", "", true),
    ] {
        let bench = six();
        let root = bench.dir.path();
        for folder in ["elsewhere", "music/Other", &format!("music/{PLACE}")] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let link = root.join("music").join(PLACE).join("link");
        symlink(root.join("elsewhere"), link).unwrap();
        for victim in ["victim", "elsewhere/victim", "music/Other/victim"] {
            fs::write(root.join(victim), "x").unwrap();
        }
        let run = root.join("music").join(WORKSHOP).join(id(1).to_string());
        fs::create_dir_all(&run).unwrap();
        if linked {
            symlink(root.join("elsewhere"), run.join(STAGED)).unwrap();
        }
        let mut replaced = vec![from.to_owned()];
        replaced.retain(|from| !from.is_empty());
        let place = root.join("music").join(PLACE);
        let stamp = |path: &String| {
            let file = File::open(place.join(path)).ok()?;
            Some((path.clone(), disk::stamp_of(&file).unwrap()))
        };
        let journal = Journal {
            note: None,
            old: replaced.iter().filter_map(stamp).collect(),
            order: id(1),
            album: id(9000),
            whole: false,
            bin: "gone".to_owned(),
            cover: None,
            files: vec![StagedFile {
                name: "victim".to_owned(),
                source: None,
            }],
            delivered: delivered.to_owned(),
            delivery: String::new(),
            agreed: None,
            result: Sorted {
                folder: PLACE.to_owned(),
                release: id(1),
                sure: Sure::Ids,
                added: 0,
                replaced,
                kept: Vec::new(),
                there: 0,
                expected: 0,
                missing: Vec::new(),
                left: Some(Vec::new()),
                decisions: Vec::new(),
                seen: Vec::new(),
            },
        };
        fs::write(run.join(JOURNAL), serde_json::to_vec(&journal).unwrap()).unwrap();
        let _ = bench.sort();
        for victim in ["victim", "elsewhere/victim", "music/Other/victim"] {
            assert!(root.join(victim).exists(), "{delivered} {from} {linked}");
        }
        assert_eq!(bench.names("bin/starr-bin").len(), 0);
    }
}

/// A cover that is a link is none of Starr's business.
#[test]
fn a_cover_that_is_a_link_does_not_block() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    let link = bench
        .dir
        .path()
        .join("music")
        .join(PLACE)
        .join("folder.jpg");
    symlink("nowhere", &link).unwrap();
    bench.deliver(SIX, 0..6);
    bench.agree();
    assert_eq!(bench.sort().unwrap().replaced.len(), 7);
    assert!(fs::symlink_metadata(&link).is_ok());
}

#[test]
fn the_bin_is_emptied_after_a_month() {
    let bench = six();
    // Somebody's dated backup, not Starr's.
    fs::create_dir(bench.path("bin/2025-03-01")).unwrap();
    let dir = bench.path("bin").join(BIN);
    for name in ["2026-11-26", "2026-11-27", "2026-12-27", "keep", "2026-1-1"] {
        fs::create_dir_all(dir.join(name).join("a")).unwrap();
    }
    fs::write(dir.join("2020-01-01"), "a file").unwrap();
    let empty = |day: &str| empty_bin(&bench.folders(), day.parse().unwrap(), &[]).unwrap();
    assert_eq!(empty("2026-12-27"), 1);
    assert!(!dir.join("2026-11-26").exists());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 5);
    assert!(bench.path("bin/2025-03-01").exists());
    // A clock that was never set.
    fs::create_dir(dir.join("1960-01-01")).unwrap();
    assert_eq!(empty("1970-01-01"), 0);
    // Nor does its date count once the clock is right.
    assert_eq!(empty("2026-12-27"), 0);
}

/// The old files are in the bin, the new ones not yet in their places, for a
/// month: the bin has the only copy. When they are moved later, that day
/// counts.
#[test]
fn the_bin_keeps_what_an_unfinished_job_needs() {
    let later = "2027-03-01".parse().unwrap();
    let mut seen = false;
    for at in 0.. {
        let mut bench = six();
        bench.deliver(SIX, 0..6);
        bench.sort().unwrap();
        bench.deliver(SIX, 0..6);
        bench.agree();
        let (disk, steps) = failing(at, true, ErrorKind::Other);
        let result = bench.sort_on(&disk);
        if steps.get() <= at {
            break;
        }
        let mut bin = bench.names("bin/starr-bin");
        bin.retain(|name| !name.starts_with(PROBE));
        if !bin.is_empty() && bin.len() < 7 {
            assert!(matches!(result, Err(Problem::Unfinished { .. })));
            assert_eq!(empty_bin(&bench.folders(), later, &[]).unwrap(), 0);
            let folders = bench.folders();
            sort_on(
                &Disk::real(),
                &bench.order,
                &folders,
                &Tagger::inside(),
                later,
                &|| true,
                &mut Vec::new(),
            )
            .unwrap();
            let names = bench.names("bin/starr-bin");
            assert!(names[0].starts_with("2026-12-27/"), "{names:?}");
            assert!(names[6].starts_with("2027-03-01/"), "{names:?}");
            assert_eq!(empty_bin(&folders, later, &[]).unwrap(), 1);
            seen = true;
            break;
        }
    }
    assert!(seen);
}

#[test]
fn problems_are_codes() {
    let problem = Problem::Unclear {
        reason: Unclear::NoEdition,
        candidates: Vec::new(),
        lengths: Vec::new(),
    };
    assert_eq!(
        serde_json::to_value(problem).unwrap(),
        serde_json::json!({"code": "unclear", "reason": "no_edition", "candidates": []})
    );
}

/// Until the caller has noted it, a success is told again and nothing is
/// done twice.
#[test]
fn a_success_is_told_until_it_is_confirmed() {
    let mut bench = six();
    bench.deliver(SIX, 0..3);
    let first = bench.sort_on(&Disk::real()).unwrap();
    bench.deliver(SIX, 3..6);
    assert_eq!(bench.sort_on(&Disk::real()).unwrap(), first);
    // A new question gets its own answer.
    bench.order.replace = Some("another".to_owned());
    assert_eq!(bench.sort().unwrap().there, 6);
    assert_eq!(bench.names("music").len(), 7);
}

/// A crash at any step, and then the same order comes with other files: the
/// success of the first delivery is no answer for them.
#[test]
fn a_new_delivery_after_a_crash_is_sorted_too() {
    for at in 0.. {
        let mut bench = six();
        bench.deliver(SIX, 0..3);
        let (disk, steps) = failing(at, true, ErrorKind::Other);
        let _ = bench.sort_on(&disk);
        if steps.get() <= at {
            break;
        }
        bench.deliver(SIX, 3..6);
        bench.order.delivery = "second".to_owned();
        assert_eq!(bench.sort().unwrap().there, 6, "step {at}");
        assert_eq!(bench.names("incoming"), [""; 0], "step {at}");
    }
}

/// The admin's files lie one folder deeper; nothing else does.
#[test]
fn only_the_folder_of_the_admin_holds_deliveries() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    fs::create_dir(bench.path("incoming/own")).unwrap();
    fs::rename(bench.delivered(), bench.path("incoming/own/500")).unwrap();
    for folder in [
        "own",
        "own/",
        "own/.",
        "own//500",
        "./own/500",
        "own/500/",
        "other/500",
    ] {
        bench.order.folder = folder.to_owned();
        assert!(
            matches!(bench.sort(), Err(Problem::Disk { .. })),
            "{folder}"
        );
    }
    // Whoever makes a link of it leads the sorter nowhere.
    fs::rename(bench.path("incoming/own"), bench.path("incoming/real")).unwrap();
    symlink(bench.path("incoming/real"), bench.path("incoming/own")).unwrap();
    bench.order.folder = "own/500".to_owned();
    assert!(matches!(bench.sort(), Err(Problem::Disk { .. })));
    fs::remove_file(bench.path("incoming/own")).unwrap();
    fs::rename(bench.path("incoming/real"), bench.path("incoming/own")).unwrap();
    assert_eq!(bench.sort().unwrap().there, 6);
    assert!(!bench.path("incoming/own/500").exists());
}

/// Somebody makes the album's folder in the last moment, and then the
/// clearing up fails at every step.
#[test]
fn a_folder_that_appears_loses_no_delivery() {
    for at in 0..60 {
        let bench = six();
        bench.deliver(SIX, 0..6);
        let place = bench.dir.path().join("music").join(PLACE);
        fs::create_dir(place.parent().unwrap()).unwrap();
        let workshop = bench.dir.path().join("music").join(WORKSHOP);
        let left = Rc::new(Cell::new(None));
        let mut disk = Disk::real();
        disk.before = Box::new(move || {
            let staged = fs::read_dir(&workshop)
                .into_iter()
                .flatten()
                .any(|run| run.unwrap().path().join(JOURNAL).exists());
            if staged && !place.exists() {
                fs::create_dir_all(&place).unwrap();
                fs::write(place.join("theirs.txt"), "x").unwrap();
                left.set(Some(at));
            }
            match left.get() {
                Some(0) => Err(ErrorKind::Other.into()),
                Some(more) => {
                    left.set(Some(more - 1));
                    Ok(())
                }
                None => Ok(()),
            }
        });
        let result = bench.sort_on(&disk);
        if at == 59 {
            // Nothing failed: the place was taken, and all is cleared up.
            let path = PLACE.to_owned();
            assert_eq!(result, Err(Problem::NameTaken { path }));
        }
        assert_eq!(bench.names("incoming").len(), 6, "step {at}");
        assert_eq!(bench.sort().unwrap().there, 6, "step {at}");
        assert_eq!(bench.names("music").len(), 8, "step {at}");
    }
}

/// Old files of a format Starr does not sort would double every track.
#[test]
fn other_audio_is_in_the_way_too() {
    let bench = six();
    let old = bench.dir.path().join("music").join(PLACE);
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("01.wma"), "x").unwrap();
    bench.deliver(SIX, 0..6);
    assert_eq!(bench.unknown_in(), PLACE);
}

/// What was not used stays, and is named.
#[test]
fn what_was_not_used_stays() {
    // This is no cover, whatever its name says: that of the order is used.
    let bench = six();
    bench.deliver(SIX, 0..6);
    for name in ["cover.jpg", "rip.log", "album.cue", "info.nfo", "a.md5"] {
        bench.put(name, b"x");
    }
    bench.put(".DS_Store", b"x");
    assert_eq!(
        bench.sort().unwrap().left.unwrap(),
        ["a.md5", "album.cue", "cover.jpg", "info.nfo", "rip.log"]
    );

    // The delivered one is used, wherever it lies, and only that one goes;
    // also when the order brings one.
    let mut bench = six();
    bench.order.cover = Some(b"\xff\xd8\xff of the order".to_vec());
    bench.deliver(SIX, 0..6);
    bench.put("CD1/cover.png", &cover());
    bench.put("CD2/cover.png", &cover());
    bench.sort().unwrap();
    let facts = bench.facts(&format!("{PLACE}/01 - One.flac"));
    assert_eq!(facts.cover, Some(cover().len()));
    assert_eq!(bench.names("incoming/500"), ["CD2/cover.png"]);

    // The album has a cover already.
    let mut bench = six();
    bench.deliver(SIX, 0..3);
    bench.sort().unwrap();
    bench.order.cover = None;
    bench.deliver(SIX, 3..6);
    bench.put("cover.png", &cover());
    assert_eq!(bench.sort().unwrap().left.unwrap(), ["cover.png"]);
    assert_eq!(bench.names("incoming/500"), ["cover.png"]);
}

/// The album under a slightly other name, without IDs: sorting beside it
/// would double it.
#[test]
fn unknown_files_under_a_similar_name() {
    for name in ["The Album", "The Album (Remastered) (1999)"] {
        let mut bench = six();
        let folder = format!("The Band/{name}");
        let old = bench.dir.path().join("music").join(&folder);
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("Old - 01.flac"), flac(1_000)).unwrap();
        bench.deliver(SIX, 0..6);
        assert_eq!(bench.unknown_in(), folder);
        bench.agree();
        assert_eq!(bench.sort().unwrap().folder, folder);
    }
    // Other albums, as the year and the name say.
    for name in [
        "The Album (2015)",
        "The Album (Live) (1999)",
        "The Album (Instrumental)",
    ] {
        let bench = six();
        let old = bench.path(&format!("music/The Band/{name}"));
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("Old - 01.flac"), flac(1_000)).unwrap();
        bench.deliver(SIX, 0..6);
        assert_eq!(bench.sort().unwrap().folder, PLACE, "{name}");
    }
    // The catalog knows no year.
    let mut bench = six();
    bench.order.album.first_release = None;
    let old = bench.path("music").join(PLACE);
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("Old - 01.flac"), flac(1_000)).unwrap();
    bench.deliver(SIX, 0..6);
    assert_eq!(bench.unknown_in(), PLACE);
}

/// An old file with the album's IDs that is no track of the edition.
#[test]
fn an_old_file_that_is_no_track() {
    let mut bench = six();
    bench.deliver(SIX, 0..5);
    bench.sort().unwrap();
    let old = bench.dir.path().join("music").join(PLACE);
    let mut odd = tags::read(&mut File::open(old.join("05 - Five Alive.flac")).unwrap())
        .unwrap()
        .tags;
    (odd.track, odd.number) = (None, Some(99));
    let path = old.join("99 - Odd.flac");
    fs::copy(old.join("05 - Five Alive.flac"), &path).unwrap();
    let mut file = OpenOptions::new().read(true).write(true).open(&path);
    tags::write(file.as_mut().unwrap(), &odd, None).unwrap();
    bench.deliver(SIX, 5..6);
    assert_eq!(bench.unknown_in(), PLACE);
    bench.deliver(SIX, 0..6);
    bench.agree();
    bench.sort().unwrap();
    assert!(!path.exists());
}

/// `(Live)` comes, and the studio album lies there without IDs.
#[test]
fn a_live_album_does_not_replace_the_studio_album() {
    let mut bench = six();
    bench.order.album.title = "The Album (Live)".to_owned();
    bench.order.album.types.push("Live".to_owned());
    let old = bench.path("music/The Band/The Album");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("Old - 01.flac"), flac(1_000)).unwrap();
    bench.deliver(SIX, 0..6);
    let sorted = bench.sort().unwrap();
    assert_eq!(sorted.folder, "The Band/The Album (Live) (1999)");
    assert!(old.join("Old - 01.flac").exists());
}

/// All files of an album are in the bin and its job cannot go on: another
/// album of that name must not move into its folder.
#[test]
fn another_album_waits_for_an_unfinished_one() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    bench.deliver(SIX, 0..6);
    bench.agree();
    // Nothing can get into the album's folder any more, once the old files
    // have left it.
    let place = bench.path("music").join(PLACE);
    let broken = |place: PathBuf| {
        let mut disk = roomy();
        disk.before = Box::new(move || {
            let left = fs::read_dir(&place).unwrap().count();
            if left == 0 {
                return Err(ErrorKind::Other.into());
            }
            Ok(())
        });
        disk
    };
    let result = bench.sort_on(&broken(place.clone()));
    assert!(
        matches!(result, Err(Problem::Unfinished { .. })),
        "{result:?}"
    );
    let mut other = bench.order.clone();
    (other.id, other.album.id, other.folder) = (id(777), id(9001), "777".to_owned());
    fs::rename(bench.delivered(), bench.path("incoming/777")).unwrap();
    let folders = bench.folders();
    let result = sort_on(
        &broken(place),
        &other,
        &folders,
        &Tagger::inside(),
        today(),
        &|| true,
        &mut Vec::new(),
    );
    assert!(
        matches!(result, Err(Problem::Unfinished { .. })),
        "{result:?}"
    );
}

/// Whatever changes between the question and the answer, the answer is none
/// for what is there now: nothing goes to the bin, and the names are shown
/// anew.
#[test]
fn a_permission_is_for_these_files_only() {
    type Change = (&'static str, fn(&mut Bench));
    let changes: [Change; 8] = [
        ("an old file more", |b| {
            let place = b.path("music").join(PLACE);
            fs::write(place.join("Old - 07.flac"), flac(1_000)).unwrap();
        }),
        ("an old file less", |b| {
            fs::remove_file(b.path("music").join(PLACE).join("Old - 01.flac")).unwrap();
        }),
        ("another old file of that name", |b| {
            fs::write(b.path("music").join(PLACE).join("Old - 01.flac"), "x").unwrap();
        }),
        ("another cover", |b| {
            fs::write(b.path("music").join(PLACE).join("cover.jpg"), "xy").unwrap();
        }),
        ("another file delivered", |b| {
            b.put("02 - Second.flac", &flac(length("Second") + 1_000));
        }),
        ("the same files, delivered anew", |b| {
            b.order.delivery = "second".to_owned();
        }),
        ("another order", |b| b.order.id = id(501)),
        ("another edition", |b| {
            b.order.album.editions = vec![edition(2, &[SIX])];
        }),
    ];
    for (what, change) in changes {
        let mut bench = six();
        let old = bench.path("music").join(PLACE);
        fs::create_dir_all(&old).unwrap();
        for name in ["Old - 01.flac", "Old - 02.flac"] {
            fs::write(old.join(name), flac(1_000)).unwrap();
        }
        fs::write(old.join("cover.jpg"), "x").unwrap();
        bench.deliver(SIX, 0..6);
        bench.order.replace = Some("made up".to_owned());
        bench.agree();
        let agreed = bench.order.replace.clone();
        change(&mut bench);
        let before = (bench.files("music"), bench.files("incoming"));
        let offer = bench.offer().unwrap();
        assert_ne!(Some(&offer.token), agreed.as_ref(), "{what}");
        assert_eq!(
            (bench.files("music"), bench.files("incoming")),
            before,
            "{what}"
        );
        assert_eq!(bench.names("bin/starr-bin"), [""; 0], "{what}");
        // Agreed to anew, exactly the files that were named go.
        bench.agree();
        assert_eq!(bench.sort().unwrap().replaced, offer.files, "{what}");
    }
}

/// The permission is used up: it arrives twice, or the same files come again
/// under the same mark.
#[test]
fn a_permission_is_good_for_one_time() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    bench.deliver(SIX, 0..6);
    let delivered = bench.files("incoming/500");
    bench.agree();
    assert_eq!(bench.sort().unwrap().replaced.len(), 7);
    let after = (bench.files("music"), bench.files("bin/starr-bin"));
    // Nothing is there to take their place.
    assert!(matches!(
        bench.sort(),
        Err(Problem::AlreadyThere {
            replacement: None,
            ..
        })
    ));
    for (path, bytes) in delivered {
        bench.put(&path, &bytes);
    }
    let agreed = bench.order.replace.clone();
    assert_ne!(Some(bench.offer().unwrap().token), agreed);
    assert_eq!((bench.files("music"), bench.files("bin/starr-bin")), after);
}

/// An old file changes while the copies are made, or after a crash in the
/// middle of the move: whatever step it is, that file is not one the admin
/// saw, and it stays.
#[test]
fn an_old_file_that_changes_meanwhile_stays() {
    let mut seen = (0, 0);
    for at in 0.. {
        let mut bench = six();
        bench.deliver(SIX, 0..6);
        bench.sort().unwrap();
        let old = bench.names(&format!("music/{PLACE}"));
        bench.recording = 1;
        bench.deliver(SIX, 0..6);
        bench.agree();
        let theirs = bench.path("music").join(PLACE).join("04 - Fourth.flac");
        let (disk, steps) = failing(at, true, ErrorKind::Other);
        let _ = bench.sort_on(&disk);
        if steps.get() <= at {
            break;
        }
        let journal = fs::read_dir(bench.path("music").join(WORKSHOP))
            .unwrap()
            .any(|run| run.unwrap().path().join(JOURNAL).exists());
        let place = bench.path("music").join(PLACE);
        let begun = old.iter().any(|old| !place.join(old).exists());
        // Until it is in the bin, it is the old one.
        let mut bin = bench.names("bin/starr-bin").into_iter();
        if bin.any(|name| name.ends_with("04 - Fourth.flac") && !name.starts_with(PROBE)) {
            continue;
        }
        fs::write(&theirs, "changed by somebody").unwrap();
        let result = bench.sort_on(&roomy());
        assert_eq!(
            fs::read(&theirs).unwrap(),
            b"changed by somebody",
            "step {at}: {result:?}"
        );
        if journal && begun {
            // Under way already: the new file of that name stays where it is.
            let sorted = result.unwrap();
            assert!(!sorted.replaced.contains(&"04 - Fourth.flac".to_owned()));
            assert_eq!(sorted.kept, ["04 - Fourth.flac"]);
            assert_eq!(sorted.missing.len(), 1, "step {at}");
            assert_eq!(bench.names("incoming/500"), ["04 - Fourth.flac"]);
            seen.0 += 1;
        } else {
            assert!(result.is_err(), "step {at}");
            assert_eq!(bench.names("incoming/500").len(), 6);
            let mut bin = bench.names("bin/starr-bin").into_iter();
            assert!(bin.all(|name| name.starts_with(PROBE)), "step {at}");
            seen.1 += 1;
        }
    }
    assert!(seen.0 > 3 && seen.1 > 10, "{seen:?}");
}

/// The new cover came from Starr when the admin was asked and does not now:
/// the old one stays, and the answer still counts.
#[test]
fn a_cover_that_fails_to_come_does_not_undo_the_answer() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    bench.deliver(SIX, 0..6);
    bench.agree();
    bench.order.cover = None;
    let sorted = bench.sort().unwrap();
    assert_eq!(sorted.replaced.len(), 6);
    assert!(bench.path("music").join(PLACE).join("cover.png").exists());
}

/// The admin names the edition although a file is no track of it: that one
/// stays.
#[test]
fn a_chosen_edition_leaves_the_rest() {
    let mut bench = six();
    bench.deliver(SIX, 0..2);
    bench.put("07 - Bonus.flac", &flac(length("Bonus")));
    let Err(Problem::Unclear { candidates, .. }) = bench.sort() else {
        panic!("clear");
    };
    assert_eq!(candidates[0].left, ["07 - Bonus.flac"]);
    bench.order.wishes.chosen = Some(candidates[0].release);
    let sorted = bench.sort().unwrap();
    assert_eq!((sorted.sure, sorted.there), (Sure::Chosen, 2));
    assert_eq!(sorted.left.unwrap(), ["07 - Bonus.flac"]);
    assert_eq!(bench.names("incoming/500"), ["07 - Bonus.flac"]);
}

/// Whether the files that were there and are not `gone` still are, and nothing
/// else.
fn only_lost(bench: &Bench, before: &BTreeMap<String, Vec<u8>>, gone: &str) {
    let mut left = before.clone();
    left.retain(|path, _| path != gone);
    let mut now = bench.files("music");
    now.retain(|path, _| !path.ends_with(PROBE));
    assert_eq!(
        now.keys().collect::<Vec<_>>(),
        left.keys().collect::<Vec<_>>()
    );
    assert_eq!(now, left);
}

/// The answer is there, the journal too, and then the sorter is killed.
fn killed_before_the_move(apart: bool) -> Bench {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    bench.recording = 1;
    bench.deliver(SIX, 0..6);
    bench.agree();
    let workshop = bench.path("music").join(WORKSHOP);
    let bin = bench.path("bin");
    let mut disk = roomy();
    disk.mount = apart.then(|| bin.clone());
    disk.before = Box::new(move || {
        let mut runs = fs::read_dir(&workshop).unwrap();
        let journal = runs.any(|run| run.unwrap().path().join(JOURNAL).exists());
        // On another disk, once the first copy is complete.
        let copied = || {
            let day = bin.join(BIN).join(today().to_string());
            fs::read_dir(day).into_iter().flatten().any(|run| {
                let album = run.unwrap().path().join(PLACE);
                let mut files = fs::read_dir(album).into_iter().flatten();
                files.any(|file| file.unwrap().path().extension() == Some("flac".as_ref()))
            })
        };
        if journal && (!apart || copied()) {
            return Err(ErrorKind::Other.into());
        }
        Ok(())
    });
    let result = bench.sort_on(&disk);
    assert!(result.is_err(), "{result:?}");
    bench
}

/// Nothing was moved yet, the album is started over, and somebody deletes or
/// renames an old file, or the folder: that is no work of the sorter's which
/// it must finish.
#[test]
fn a_file_somebody_deleted_does_not_carry_out_a_replacement() {
    for apart in [false, true] {
        let bench = killed_before_the_move(apart);
        let before = bench.files("music");
        assert_eq!(before.len(), 7);
        let gone = format!("{PLACE}/04 - Fourth.flac");
        fs::remove_file(bench.path("music").join(&gone)).unwrap();
        assert_eq!(resume(&bench.folders(), &Tagger::inside(), today()), Ok(()));
        only_lost(&bench, &before, &gone);
        assert_eq!(bench.names("incoming/500").len(), 6, "{apart}");

        let bench = killed_before_the_move(apart);
        let music = bench.path("music");
        fs::rename(music.join(PLACE), music.join("The Band/Mine")).unwrap();
        let before = bench.files("music");
        assert_eq!(resume(&bench.folders(), &Tagger::inside(), today()), Ok(()));
        only_lost(&bench, &before, "");
    }
}

/// With the bin on another disk, the first old file or its folder goes at any
/// moment while the sorter copies it: the sorter has not moved it, so it
/// moves none, now or later.
#[test]
fn a_file_that_goes_while_it_is_copied_begins_nothing() {
    for folder in [false, true] {
        let mut at = 0;
        loop {
            let mut bench = six();
            bench.deliver(SIX, 0..6);
            bench.sort().unwrap();
            bench.recording = 1;
            bench.deliver(SIX, 0..6);
            bench.agree();
            let before = bench.files("music");
            let (music, workshop) = (bench.path("music"), bench.path("music").join(WORKSHOP));
            let first = format!("{PLACE}/01 - One.flac");
            let (left, went) = (Cell::new(at), Rc::new(Cell::new(false)));
            let mut disk = roomy();
            disk.mount = Some(bench.path("bin"));
            let (there, gone) = (first.clone(), went.clone());
            disk.before = Box::new(move || {
                let mut runs = fs::read_dir(&workshop)?;
                if gone.get() || !runs.any(|run| run.unwrap().path().join(JOURNAL).exists()) {
                    return Ok(());
                }
                if !music.join(&there).exists() {
                    // The sorter was first: another file will have its name.
                    left.set(usize::MAX);
                }
                if left.get() > 0 {
                    left.set(left.get() - 1);
                } else {
                    gone.set(true);
                    if folder {
                        fs::rename(music.join(PLACE), music.join("The Band/Mine"))?;
                    } else {
                        fs::remove_file(music.join(&there))?;
                    }
                }
                Ok(())
            });
            let result = bench.sort_on(&disk);
            if !went.get() {
                result.unwrap();
                assert!(at > 8, "{at}");
                break;
            }
            assert!(result.is_err(), "{folder} {at}: {result:?}");
            assert_eq!(resume(&bench.folders(), &Tagger::inside(), today()), Ok(()));
            assert_eq!(bench.names("incoming/500").len(), 6, "{folder} {at}");
            if folder {
                let moved = bench.files("music/The Band/Mine");
                assert_eq!(moved.len(), before.len(), "{at}");
                assert!(!bench.path("music").join(PLACE).exists(), "{at}");
            } else {
                only_lost(&bench, &before, &first);
            }
            at += 1;
        }
    }
}

/// The copy is in the bin, but the original cannot be deleted, as somebody
/// has it open. Then they delete it themselves: that is no work of the
/// sorter's either.
#[test]
fn a_file_that_could_not_be_moved_begins_nothing() {
    for at in 0..2 {
        let mut bench = six();
        bench.deliver(SIX, 0..6);
        bench.sort().unwrap();
        bench.recording = 1;
        bench.deliver(SIX, 0..6);
        bench.agree();
        let before = bench.files("music");
        let first = format!("{PLACE}/01 - One.flac");
        let workshop = bench.path("music").join(WORKSHOP);
        let calls = Cell::new(0);
        let mut disk = roomy();
        disk.mount = Some(bench.path("bin"));
        disk.before = Box::new(move || {
            let mut runs = fs::read_dir(&workshop)?;
            if runs.any(|run| run.unwrap().path().join(DELETING).exists()) {
                calls.set(calls.get() + 1);
                if calls.get() == at + 1 {
                    return Err(ErrorKind::PermissionDenied.into());
                }
            }
            Ok(())
        });
        let result = bench.sort_on(&disk);
        assert!(
            matches!(result, Err(Problem::Unfinished { .. })),
            "{at}: {result:?}"
        );
        fs::remove_file(bench.path("music").join(&first)).unwrap();
        assert_eq!(resume(&bench.folders(), &Tagger::inside(), today()), Ok(()));
        only_lost(&bench, &before, &first);
        assert_eq!(bench.names("incoming/500").len(), 6, "{at}");
    }
}

/// What a file manager leaves in the bin does not stop the sorter from
/// finishing its work.
#[test]
fn other_files_in_the_bin_are_no_obstacle() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    bench.recording = 1;
    bench.deliver(SIX, 0..6);
    bench.agree();
    let first = bench.path("music").join(PLACE).join("01 - One.flac");
    let mut disk = roomy();
    disk.before = Box::new(move || {
        if first.exists() {
            return Ok(());
        }
        Err(ErrorKind::Other.into())
    });
    let result = bench.sort_on(&disk);
    assert!(
        matches!(result, Err(Problem::Unfinished { .. })),
        "{result:?}"
    );
    fs::write(bench.path("bin/starr-bin/.DS_Store"), "x").unwrap();
    assert_eq!(resume(&bench.folders(), &Tagger::inside(), today()), Ok(()));
    assert_eq!(bench.names("incoming/500"), [""; 0]);
}

/// A new version of a delivered file, or a new `.done`, comes while the
/// copies are made: what was copied is not what is wanted any more.
#[test]
fn a_delivery_that_changes_during_the_copies_replaces_nothing() {
    for path in ["01 - One.flac", ".done"] {
        let mut bench = six();
        bench.deliver(SIX, 0..6);
        bench.sort().unwrap();
        bench.recording = 1;
        bench.deliver(SIX, 0..6);
        bench.agree();
        let before = bench.files("music");
        let changed = bench.path("incoming/500").join(path);
        let still = || {
            fs::write(&changed, flac(1_000)).unwrap();
            true
        };
        let folders = bench.folders();
        let tagger = Tagger::inside();
        let result = sort_on(
            &roomy(),
            &bench.order,
            &folders,
            &tagger,
            today(),
            &still,
            &mut Vec::new(),
        );
        assert!(
            matches!(result, Err(Problem::StillWriting { .. })),
            "{path}: {result:?}"
        );
        assert_eq!(bench.files("music"), before, "{path}");
    }
}

/// The first old file is in the bin, and somebody puts another one in its
/// place: the sorter still finishes what it began.
#[test]
fn a_file_put_back_does_not_hide_that_the_move_began() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    bench.recording = 1;
    bench.deliver(SIX, 0..6);
    bench.agree();
    let first = bench.path("music").join(PLACE).join("01 - One.flac");
    let mut disk = roomy();
    let there = first.clone();
    disk.before = Box::new(move || {
        if there.exists() {
            return Ok(());
        }
        Err(ErrorKind::Other.into())
    });
    let result = bench.sort_on(&disk);
    assert!(
        matches!(result, Err(Problem::Unfinished { .. })),
        "{result:?}"
    );
    fs::write(&first, "theirs").unwrap();
    // Without the bin nobody can tell.
    let (bin, away) = (bench.path("bin/starr-bin"), bench.path("bin/away"));
    fs::rename(&bin, &away).unwrap();
    let result = bench.sort_on(&roomy());
    assert!(
        matches!(result, Err(Problem::Unfinished { .. })),
        "{result:?}"
    );
    fs::rename(&away, &bin).unwrap();
    assert_eq!(resume(&bench.folders(), &Tagger::inside(), today()), Ok(()));
    assert_eq!(fs::read(&first).unwrap(), b"theirs");
    assert_eq!(bench.names("bin/starr-bin").len(), 7);
    assert_eq!(bench.names("incoming/500"), ["01 - One.flac"]);
}

/// While the copies are made and tagged, an old file is added, saved or
/// deleted: nothing at all is replaced, and the new list is offered.
#[test]
fn a_folder_that_changes_during_the_copies_is_asked_about_anew() {
    type Change = (&'static str, usize, fn(&Path));
    let changes: [Change; 5] = [
        ("one more", 8, |place| {
            fs::write(place.join("Old - 07.flac"), flac(1_000)).unwrap();
        }),
        ("one more below", 8, |place| {
            fs::create_dir(place.join("CD2")).unwrap();
            fs::write(place.join("CD2/Old.flac"), flac(1_000)).unwrap();
        }),
        ("another cover", 8, |place| {
            fs::write(place.join("folder.jpg"), "x").unwrap();
        }),
        ("one saved", 7, |place| {
            fs::write(place.join("04 - Fourth.flac"), "x").unwrap();
        }),
        ("one less", 6, |place| {
            fs::remove_file(place.join("04 - Fourth.flac")).unwrap();
        }),
    ];
    let when = [false, true];
    for ((what, count, change), asked) in changes.into_iter().flat_map(|c| when.map(|w| (c, w))) {
        let mut bench = six();
        bench.deliver(SIX, 0..6);
        bench.sort().unwrap();
        bench.recording = 1;
        bench.deliver(SIX, 0..6);
        bench.agree();
        let place = bench.path("music").join(PLACE);
        let (folders, tagger) = (bench.folders(), Tagger::inside());
        let still = || {
            if asked {
                change(&place);
            } else {
                panic!("{what}: asked although the folder had changed");
            }
            true
        };
        let mut disk = roomy();
        if !asked {
            let (place, once) = (place.clone(), Cell::new(false));
            let workshop = bench.path("music").join(WORKSHOP);
            disk.before = Box::new(move || {
                let mut runs = fs::read_dir(&workshop)?;
                if !once.get() && runs.any(|run| run.unwrap().path().join(STAGED).exists()) {
                    once.set(true);
                    change(&place);
                }
                Ok(())
            });
        }
        let result = sort_on(
            &disk,
            &bench.order,
            &folders,
            &tagger,
            today(),
            &still,
            &mut Vec::new(),
        );
        assert!(
            matches!(result, Err(Problem::StillWriting { .. })),
            "{what}: {result:?}"
        );
        assert_eq!(bench.names("music").len(), count, "{what}");
        assert_eq!(bench.names("bin/starr-bin"), [""; 0], "{what}");
        assert_eq!(bench.names("incoming/500").len(), 6, "{what}");
        if count > 6 {
            assert_eq!(bench.offer().unwrap().files.len(), count, "{what}");
        } else {
            // Its place is free: the new one goes there without a word.
            assert_eq!(bench.sort().unwrap().added, 1);
        }
    }
}

/// An old file was changed and stays, and the sorter is killed right after
/// it noted that.
#[test]
fn a_kept_file_is_told_after_another_crash() {
    let mut seen = 0;
    for at in 0.. {
        let mut bench = six();
        bench.deliver(SIX, 0..6);
        bench.sort().unwrap();
        bench.recording = 1;
        bench.deliver(SIX, 0..6);
        bench.agree();
        let place = bench.path("music").join(PLACE);
        let first = place.join("01 - One.flac");
        let mut disk = roomy();
        disk.before = Box::new(move || {
            if first.exists() {
                return Ok(());
            }
            Err(ErrorKind::Other.into())
        });
        bench.sort_on(&disk).unwrap_err();
        fs::write(place.join("04 - Fourth.flac"), "theirs").unwrap();
        let (disk, steps) = failing(at, true, ErrorKind::Other);
        let _ = bench.sort_on(&disk);
        if steps.get() <= at {
            break;
        }
        let noted = fs::read_dir(bench.path("music").join(WORKSHOP))
            .unwrap()
            .any(|run| run.unwrap().path().join(BIN_DONE).exists());
        if noted {
            seen += 1;
            let sorted = bench.sort_on(&roomy()).unwrap();
            assert_eq!(sorted.kept, ["04 - Fourth.flac"], "step {at}");
            assert_eq!(sorted.replaced.len(), 6, "step {at}");
        }
    }
    assert!(seen > 3, "{seen}");
}

/// The files the caller decided about are not the ones there now.
#[test]
fn files_other_than_those_looked_at_are_not_sorted() {
    let mut bench = six();
    bench.deliver(SIX, 0..5);
    let listing = disk::list_below(&bench.path("incoming"), "500").unwrap();
    bench.order.look = Some(listing.look());
    bench.put("notes.txt", b"more");
    let result = bench.sort();
    assert!(
        matches!(result, Err(Problem::StillWriting { .. })),
        "{result:?}"
    );
    fs::remove_file(bench.path("incoming/500/notes.txt")).unwrap();
    assert_eq!(bench.sort().unwrap().there, 5);
}

/// The admin takes the permission back while the copies are made.
#[test]
fn nothing_is_replaced_once_the_permission_is_gone() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    bench.recording = 1;
    bench.deliver(SIX, 0..6);
    bench.agree();
    let before = (bench.files("music"), bench.names("incoming/500"));
    let folders = bench.folders();
    let gone = &|| false;
    let result = sort_on(
        &roomy(),
        &bench.order,
        &folders,
        &Tagger::inside(),
        today(),
        gone,
        &mut Vec::new(),
    );
    assert_eq!(result, Err(Problem::Withdrawn));
    assert_eq!((bench.files("music"), bench.names("incoming/500")), before);
    assert_eq!(resume(&folders, &Tagger::inside(), today()), Ok(()));
    assert_eq!(bench.files("music"), before.0);
}

/// The bin fails before the first old file is moved, and then the admin wants
/// it no more, or changes the old files.
#[test]
fn a_replacement_that_moved_nothing_is_given_up() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    bench.recording = 1;
    bench.deliver(SIX, 0..6);
    bench.agree();
    let before = (bench.files("music"), bench.names("incoming/500"));
    let journal = bench.path("music").join(WORKSHOP);
    let mut disk = roomy();
    disk.before = Box::new(move || {
        let mut runs = fs::read_dir(&journal).unwrap();
        if runs.any(|run| run.unwrap().path().join(JOURNAL).exists()) {
            return Err(ErrorKind::Other.into());
        }
        Ok(())
    });
    let result = bench.sort_on(&disk);
    assert!(result.is_err(), "{result:?}");
    assert_eq!(resume(&bench.folders(), &Tagger::inside(), today()), Ok(()));
    assert_eq!((bench.files("music"), bench.names("incoming/500")), before);
    // The answer still counts for the same files.
    assert_eq!(bench.sort().unwrap().replaced.len(), 7);
}

/// A crash in the middle, and then nobody asks for the album again.
#[test]
fn an_interrupted_replacement_is_finished_without_its_order() {
    let mut finished = 0;
    for at in (0..).step_by(4) {
        let mut bench = six();
        bench.deliver(SIX, 0..6);
        bench.sort().unwrap();
        let old = bench.files(&format!("music/{PLACE}"));
        bench.recording = 1;
        bench.deliver(SIX, 0..6);
        bench.agree();
        let (disk, steps) = failing(at, true, ErrorKind::Other);
        let _ = bench.sort_on(&disk);
        if steps.get() <= at {
            break;
        }
        resume(&bench.folders(), &Tagger::inside(), today()).unwrap();
        let mut now = bench.files(&format!("music/{PLACE}"));
        now.remove(PROBE);
        assert_eq!(now.len(), 7, "step {at}");
        if now != old {
            finished += 1;
            let bin = bench.files("bin/starr-bin");
            for bytes in old.values() {
                assert!(bin.values().any(|binned| binned == bytes), "step {at}");
            }
        }
    }
    assert!(finished > 5, "{finished}");
}

/// Somebody puts a cover there after the old one is in the bin: the
/// delivered one is not lost.
#[test]
fn a_cover_without_a_place_stays_in_the_delivery() {
    let mut seen = 0;
    for at in 0.. {
        let mut bench = six();
        bench.deliver(SIX, 0..6);
        bench.sort().unwrap();
        bench.recording = 1;
        bench.order.cover = None;
        bench.deliver(SIX, 0..6);
        bench.put("cover.png", &cover());
        bench.agree();
        let (disk, steps) = failing(at, true, ErrorKind::Other);
        let _ = bench.sort_on(&disk);
        if steps.get() <= at {
            break;
        }
        let theirs = bench.path("music").join(PLACE).join("cover.png");
        let binned = bench
            .names("bin/starr-bin")
            .iter()
            .any(|name| name.ends_with("cover.png") && !name.starts_with(PROBE));
        if theirs.exists() || !binned {
            continue;
        }
        fs::write(&theirs, "theirs").unwrap();
        bench.sort_on(&roomy()).unwrap();
        assert_eq!(fs::read(&theirs).unwrap(), b"theirs");
        assert_eq!(bench.names("incoming/500"), ["cover.png"], "step {at}");
        seen += 1;
        if seen == 3 {
            break;
        }
    }
    assert!(seen > 0);
}

/// What came is told as it was before the tags of the album went into it,
/// with a checksum that does not depend on them.
#[test]
fn a_delivery_is_remembered_as_it_came() {
    let bench = six();
    bench.deliver(SIX, 0..6);
    bench.put("07 - Bonus.flac", &flac_of(length("Bonus"), 9));
    let sort = |seen: &mut Vec<Seen>| {
        let folders = bench.folders();
        sort_on(
            &roomy(),
            &bench.order,
            &folders,
            &Tagger::inside(),
            today(),
            &|| true,
            seen,
        )
    };
    let sorted = sort(&mut Vec::new()).unwrap();
    confirm(&bench.folders(), bench.order.id).unwrap();
    assert_eq!(sorted.seen.len(), 7);
    let first = &sorted.seen[0];
    assert_eq!((&first.path[..], &first.title), ("01 - One.flac", &None));
    assert_eq!((first.disc, first.length_ms), (None, length("One")));
    let track = first.track.as_ref().unwrap();
    assert_eq!((&track.title[..], track.position), ("One", 1));
    assert_eq!(sorted.seen[6].track, None);
    let sums: std::collections::HashSet<_> = sorted.seen.iter().map(|s| s.audio.clone()).collect();
    assert!(!sums.contains(&None) && sums.len() == 7);

    // The same file with other tags, in a delivery that is of no use.
    let tagged = bench.path("music").join(PLACE).join("01 - One.flac");
    let mut again = six();
    again.order.album.id = id(9002);
    again.put("x.flac", &fs::read(tagged).unwrap());
    let mut seen = Vec::new();
    let folders = again.folders();
    let result = super::sort(
        &again.order,
        &folders,
        &Tagger::inside(),
        today(),
        &|| true,
        &mut seen,
    );
    assert!(
        matches!(result, Err(Problem::WrongAlbum { .. })),
        "{result:?}"
    );
    assert_eq!(seen[0].audio, first.audio);
    assert_eq!(
        (seen[0].disc, seen[0].title.as_deref()),
        (Some(1), Some("One"))
    );
}

/// What came as delivered, with the checksums.
fn heard(bench: &Bench) -> Vec<String> {
    let mut sums = Vec::new();
    for (path, _) in bench.files("incoming") {
        if is_audio(&path) {
            let mut file = File::open(bench.path("incoming").join(path)).unwrap();
            sums.push(tags::sum(&mut file).unwrap());
        }
    }
    sums
}

#[test]
fn the_same_files_are_not_taken_again_whatever_they_are_called() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    let audio = heard(&bench);
    let all = |some| Rejected {
        audio: audio.clone(),
        some,
    };
    let other = Rejected {
        audio: vec!["0".to_owned()],
        some: true,
    };
    bench.order.rejected = vec![other.clone(), all(false)];
    let file = bench.delivered().join("01 - One.flac");
    fs::rename(&file, bench.delivered().join("a b c.flac")).unwrap();
    let problem = bench.sort().unwrap_err();
    assert_eq!(problem, Problem::RejectedBefore { at: 1 });
    // One of them was damaged and is another one now: that may be good.
    bench.put("a b c.flac", &flac_of(length("One"), 3));
    bench.sort().unwrap();
}

/// Of a wrong album, a part is wrong too; but the usual edition can be a
/// part of a wrong longer one.
#[test]
fn a_part_of_a_wrong_album_is_wrong_unless_it_is_whole() {
    let titles = [SIX, &["Bonus"]].concat();
    for (tracks, some, good) in [(5, true, false), (5, false, true), (6, true, true)] {
        let mut bench = six();
        bench.deliver(&titles, 0..7);
        let audio = heard(&bench);
        fs::remove_dir_all(bench.delivered()).unwrap();
        bench.order.rejected = vec![Rejected { audio, some }];
        bench.deliver(SIX, 0..tracks);
        let result = bench.sort();
        assert_eq!(result.is_ok(), good, "{tracks} {some}: {result:?}");
        if !good {
            assert_eq!(result, Err(Problem::RejectedBefore { at: 0 }));
        }
    }
}

#[test]
fn only_the_files_that_were_meant() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    let mut only = heard(&bench);
    only.reverse();
    bench.order.only = Some(only.clone());
    bench.put("07 - Other.flac", &flac(2_000));
    assert_eq!(bench.sort().unwrap_err(), Problem::OtherFiles);
    fs::remove_file(bench.delivered().join("07 - Other.flac")).unwrap();
    bench.sort().unwrap();
}

fn instead(bench: &Bench, worse: bool) -> Option<Instead> {
    let run = crate::holds(&bench.folders(), bench.order.album.id)?.run;
    Some(Instead { run, worse })
}

/// "Look for a better one": the files stay until one comes.
#[test]
fn better_files_replace_those_of_starr_without_another_question() {
    let mp3 = fixture("tone.mp3");
    let bring = |bench: &Bench, tracks: std::ops::Range<usize>, mp3: Option<&[u8]>| {
        for at in tracks {
            let name = format!("{:02} - {}", at + 1, SIX[at]);
            match mp3 {
                Some(bytes) => bench.put(&format!("{name}.mp3"), bytes),
                None => bench.put(&format!("{name}.flac"), &flac_of(length(SIX[at]), 5)),
            }
        }
    };
    // What is there, what comes, and whether it takes the place.
    let old = |bench: &mut Bench, lossless: bool| {
        if lossless {
            bench.deliver(SIX, 0..6);
        } else {
            for disc in &mut bench.order.album.editions[0].discs {
                for track in disc {
                    track.length_ms = None;
                }
            }
            bring(bench, 0..6, Some(&mp3));
        }
        bench.sort().unwrap();
    };
    for (lossless, tracks, new_mp3, worse, taken) in [
        (true, 6, false, false, true),
        (false, 6, false, false, true),
        (true, 5, false, false, false),
        (true, 6, true, false, false),
        (true, 6, true, true, true),
    ] {
        let what = format!("{lossless} {tracks} {new_mp3} {worse}");
        let mut bench = six();
        old(&mut bench, lossless);
        for disc in &mut bench.order.album.editions[0].discs {
            if new_mp3 {
                for track in disc {
                    track.length_ms = None;
                }
            }
        }
        let before = bench.files("music");
        bench.order.instead = instead(&bench, worse);
        bring(&bench, 0..tracks, new_mp3.then_some(&mp3[..]));
        let result = bench.sort();
        if taken {
            let sorted = result.unwrap_or_else(|err| panic!("{what}: {err:?}"));
            assert_eq!((sorted.added, sorted.replaced.len()), (6, 7), "{what}");
        } else {
            let Err(Problem::NotBetter { tracks: 6, fit, .. }) = result else {
                panic!("{what}: {result:?}");
            };
            assert_eq!(fit, tracks, "{what}");
            assert_eq!(bench.files("music"), before, "{what}");
        }
    }
}

/// The word is for what Starr put there, as it was then.
#[test]
fn leave_to_replace_ends_with_any_other_file() {
    type Change = fn(&mut Bench);
    let changes: [Change; 3] = [
        |bench| {
            let more = bench.path("music").join(PLACE).join("mine.flac");
            fs::write(more, flac(1_234)).unwrap();
        },
        |bench| {
            let path = bench.path("music").join(PLACE).join("02 - Second.flac");
            let mut tags = bench.facts(&format!("{PLACE}/02 - Second.flac")).tags;
            tags.title = Some("Mine".to_owned());
            let mut file = File::options().read(true).write(true).open(path).unwrap();
            tags::write(&mut file, &tags, None).unwrap();
        },
        |bench| bench.order.instead.as_mut().unwrap().run = id(77),
    ];
    for change in changes {
        let mut bench = six();
        bench.deliver(SIX, 0..6);
        bench.sort().unwrap();
        bench.order.instead = instead(&bench, true);
        change(&mut bench);
        let before = bench.files("music");
        bench.recording = 1;
        bench.deliver(SIX, 0..6);
        // Asked about, as ever.
        assert!(bench.offer().is_some());
        assert_eq!(bench.files("music"), before);
    }
}

#[path = "swap_tests.rs"]
mod swap;

/// A whole edition that lacks a track the album has now is not better.
#[test]
fn better_files_have_every_track_of_the_old_ones() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    bench.order.instead = instead(&bench, false);
    let discs = &mut bench.order.album.editions[0].discs;
    discs.last_mut().unwrap().pop();
    let before = bench.files("music");
    bench.recording = 1;
    bench.deliver(SIX, 0..5);
    assert!(matches!(bench.sort(), Err(Problem::NotBetter { .. })));
    assert_eq!(bench.files("music"), before);
}

#[path = "old_tests.rs"]
mod old;
