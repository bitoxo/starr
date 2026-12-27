use std::cell::Cell;
use std::collections::BTreeMap;
use std::os::unix::fs::symlink;
use std::rc::Rc;

use super::*;
use crate::album::{Edition, VARIOUS_ARTISTS};
use crate::choose::{Sure, Unclear};
use crate::tags::{self, FileFacts};
use crate::testing::{SIX, TempDir, album, artist, cover, edition, fixture, flac, id, length};

struct Bench {
    dir: TempDir,
    order: Order,
}

impl Bench {
    fn new(editions: Vec<Edition>) -> Self {
        let dir = TempDir::new();
        for folder in ["music", "incoming"] {
            fs::create_dir(dir.path().join(folder)).unwrap();
        }
        let order = Order {
            id: id(500),
            folder: "500".to_owned(),
            album: album(editions),
            edition: None,
            cover: Some(cover()),
            replace: false,
        };
        Self { dir, order }
    }

    fn folders(&self) -> Folders {
        Folders {
            incoming: self.dir.path().join("incoming"),
            music: self.dir.path().join("music"),
            bin: self.dir.path().join("bin"),
        }
    }

    fn delivered(&self) -> PathBuf {
        self.dir.path().join("incoming/500")
    }

    /// Delivers `01 - Title.flac` for each of `tracks`, numbered as in
    /// `titles`.
    fn deliver(&self, titles: &[&str], tracks: impl IntoIterator<Item = usize>) {
        for at in tracks {
            let name = format!("{:02} - {}.flac", at + 1, titles[at]);
            self.put(&name, &flac(length(titles[at])));
        }
    }

    fn put(&self, path: &str, bytes: &[u8]) {
        let path = self.delivered().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// Sorts and takes note of the success, as every caller does.
    fn sort(&self) -> Result<Sorted, Problem> {
        let sorted = self.sort_on(&Disk::real())?;
        confirm(&self.folders(), self.order.id).unwrap();
        Ok(sorted)
    }

    fn sort_on(&self, disk: &Disk) -> Result<Sorted, Problem> {
        let folders = self.folders();
        sort_on(disk, &self.order, &folders, &Tagger::inside(), today())
    }

    /// Every file below `folder` but the workshop's, with its content.
    fn files(&self, folder: &str) -> BTreeMap<String, Vec<u8>> {
        let root = self.dir.path().join(folder);
        let listing = match disk::list(&root) {
            Ok(listing) => listing,
            Err(ListError::Io(_)) => return BTreeMap::new(),
            Err(ListError::TooMuch) => panic!("{folder} is too deep for this"),
        };
        listing
            .files
            .into_iter()
            .filter(|file| !file.path.starts_with(WORKSHOP))
            .map(|file| (file.path.clone(), fs::read(root.join(&file.path)).unwrap()))
            .collect()
    }

    fn names(&self, folder: &str) -> Vec<String> {
        self.files(folder).into_keys().collect()
    }

    fn facts(&self, path: &str) -> FileFacts {
        let path = self.dir.path().join("music").join(path);
        tags::read(&mut File::open(path).unwrap()).unwrap()
    }
}

fn today() -> NaiveDate {
    "2026-12-27".parse().unwrap()
}

const PLACE: &str = "The Band/The Album (1999)";

fn six() -> Bench {
    Bench::new(vec![edition(1, &[SIX])])
}

#[test]
fn a_delivery_becomes_an_album() {
    let bench = six();
    bench.deliver(SIX, 0..6);
    bench.put("list.m3u", b"x");
    let sorted = bench.sort().unwrap();
    let expected = Sorted {
        folder: PLACE.to_owned(),
        release: id(1),
        sure: Sure::Titles,
        added: 6,
        replaced: 0,
        there: 6,
        expected: 6,
        missing: Vec::new(),
        left: Vec::new(),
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
    // Only the lock is left of the workshop.
    let left = fs::read_dir(bench.dir.path().join("music").join(WORKSHOP));
    assert_eq!(left.unwrap().count(), 1);
    // Asked again, it says what is there.
    let again = Sorted {
        sure: Sure::Ids,
        added: 0,
        ..expected
    };
    let album = Box::new(again);
    assert_eq!(bench.sort(), Err(Problem::AlreadyThere { album }));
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
    assert_eq!(sorted.left.len(), 5);
    assert_eq!(bench.names("incoming/500"), sorted.left);
    let after = bench.files("music");
    assert!(
        before
            .iter()
            .all(|(path, bytes)| after.get(path) == Some(bytes))
    );
    // Nothing new at all.
    let result = bench.sort();
    assert!(matches!(result, Err(Problem::AlreadyThere { album }) if album.there == 6));
    assert_eq!(bench.files("music"), after);
}

#[test]
fn a_better_version_replaces_on_order_only() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    let old = bench.files(&format!("music/{PLACE}"));
    bench.order.replace = true;
    bench.deliver(SIX, 1..3);
    let sorted = bench.sort().unwrap();
    assert_eq!((sorted.added, sorted.replaced, sorted.there), (2, 2, 6));
    assert_eq!(bench.names(&format!("music/{PLACE}")).len(), 7);
    let bin = bench.files("bin/starr-bin");
    assert_eq!(bin.len(), 3, "two tracks and the cover: {:?}", bin.keys());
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
        })
    );
    bench.order.replace = true;
    let result = bench.sort();
    assert!(matches!(result, Err(Problem::Incomplete { missing }) if missing[0].title == "One"));
    assert_eq!(bench.files("music"), before);
    bench.deliver(&long, 0..1);
    let sorted = bench.sort().unwrap();
    assert_eq!((sorted.added, sorted.replaced, sorted.there), (7, 6, 7));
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
            Err(Problem::AlreadyThere { album }) => *album,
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
    let folder = PLACE.to_owned();
    assert_eq!(bench.sort(), Err(Problem::UnknownFiles { folder }));
    assert_eq!(bench.names("music").len(), 2);
    bench.order.replace = true;
    assert_eq!(bench.sort().unwrap().replaced, 1);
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
    let other = vec!["readme.txt".to_owned(), "track.wav".to_owned()];
    assert_eq!(bench.sort(), Err(Problem::NoAudio { other }));

    bench.deliver(SIX, 0..6);
    bench.put("07 - Bonus.flac", &flac(length("Bonus")));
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
    assert_eq!(sorted.left, ["07 - Link.flac"]);
    assert!(secret.exists());
    let mut top: Vec<_> = fs::read_dir(bench.dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    top.sort();
    assert_eq!(top, ["incoming", "music", "secret.flac"]);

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
    fs::create_dir(&workshop).unwrap();
    let lock = lock(&workshop).unwrap();
    assert_eq!(bench.sort(), Err(Problem::Busy));
    drop(lock);
    assert!(bench.sort().is_ok());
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
    assert_eq!(sorted.left.len(), 2);
}

/// Fails at step `at`; with `for_good`, at every step after it too, as if
/// the program had ended.
fn failing(at: usize, for_good: bool, kind: ErrorKind) -> (Disk, Rc<Cell<usize>>) {
    let steps = Rc::new(Cell::new(0));
    let count = Rc::clone(&steps);
    let mut disk = Disk::real();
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

/// Ends at every single step of the job `prepare` sets up. Right after, no
/// file is lost or half there; after the next run, all is as if nothing had
/// happened.
fn at_every_step(prepare: impl Fn() -> Bench, whole: bool) {
    let undisturbed = prepare();
    let old = undisturbed.names("music");
    let undisturbed_result = undisturbed.sort().unwrap();
    let new = undisturbed.names("music");
    let bin = undisturbed.names("bin/starr-bin").len();
    assert_eq!(bin > 0, undisturbed_result.replaced > 0);

    for (for_good, kind) in [(true, ErrorKind::Other), (false, ErrorKind::StorageFull)] {
        for at in 0.. {
            let bench = prepare();
            let (disk, steps) = failing(at, for_good, kind);
            let result = bench.sort_on(&disk);
            if steps.get() <= at {
                assert!(at > 10, "only {at} steps");
                break;
            }
            let now = bench.names("music");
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
            // Another order comes first and finishes what was begun.
            if at % 2 == 0 {
                let mut other = bench.order.clone();
                (other.id, other.folder) = (id(777), "777".to_owned());
                let tagger = Tagger::inside();
                let _ = super::sort(&other, &bench.folders(), &tagger, today());
            }
            // The same answer as without the crash, but for what could not
            // be cleared away.
            let sorted = bench.sort().unwrap();
            let expected = (
                undisturbed_result.added,
                undisturbed_result.replaced,
                undisturbed_result.there,
            );
            assert_eq!(
                (sorted.added, sorted.replaced, sorted.there),
                expected,
                "step {at}"
            );
            assert_eq!(bench.names("music"), new, "step {at}");
            assert_eq!(bench.names("bin/starr-bin").len(), bin, "step {at}");
            let workshop = bench.dir.path().join("music").join(WORKSHOP);
            assert_eq!(fs::read_dir(workshop).unwrap().count(), 1, "step {at}");
        }
    }
}

#[test]
fn a_crash_while_a_new_album_arrives() {
    let prepare = || {
        let bench = six();
        bench.deliver(SIX, 0..3);
        bench
    };
    at_every_step(prepare, true);
}

#[test]
fn a_crash_while_an_album_is_completed() {
    let prepare = || {
        let bench = six();
        bench.deliver(SIX, 0..3);
        bench.sort().unwrap();
        bench.deliver(SIX, 2..6);
        bench
    };
    at_every_step(prepare, false);
}

#[test]
fn a_crash_while_an_album_is_replaced() {
    let prepare = || {
        let mut bench = six();
        bench.deliver(SIX, 0..3);
        bench.sort().unwrap();
        bench.order.replace = true;
        bench.deliver(SIX, 0..6);
        // Must never take the place of the better one.
        bench.put("06 - Sixth (Album Version).mp3", &fixture("tone.mp3"));
        bench.order.album.editions[0].discs[0][5].length_ms = Some(1_000);
        bench.put("06 - Sixth.flac", &flac(1_000));
        bench
    };
    at_every_step(prepare, false);
}

/// Delivery and bin on another file system than the music.
#[cfg(target_os = "linux")]
#[test]
fn across_file_systems() {
    let elsewhere = Path::new("/dev/shm").join(format!("starr-sort-{}", Uuid::new_v4()));
    let mut bench = six();
    if fs::create_dir(&elsewhere).is_err()
        || fs::metadata(&elsewhere).unwrap().dev() == fs::metadata(bench.dir.path()).unwrap().dev()
    {
        return;
    }
    for name in ["incoming", "bin"] {
        let _ = fs::remove_dir(bench.dir.path().join(name));
        fs::create_dir(elsewhere.join(name)).unwrap();
        symlink(elsewhere.join(name), bench.dir.path().join(name)).unwrap();
    }
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    let old = bench.files("music");
    bench.order.replace = true;
    bench.deliver(SIX, 0..6);
    assert_eq!(bench.sort().unwrap().replaced, 6);
    let bin = disk::list(&elsewhere.join("bin").join(BIN)).unwrap();
    assert_eq!(bin.files.len(), old.len());
    let _ = fs::remove_dir_all(elsewhere);
}

#[test]
fn a_journal_that_points_elsewhere_is_not_followed() {
    let inside = format!("{PLACE}/link/victim");
    for (delivered, from, linked) in [
        ("500", "../victim", false),
        ("500", "Other/victim", false),
        ("500", inside.as_str(), false),
        ("..", "", false),
        ("a/b", "", false),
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
        let bin = if from.is_empty() {
            Vec::new()
        } else {
            vec![(from.to_owned(), "gone".to_owned())]
        };
        let journal = Journal {
            order: id(1),
            whole: false,
            bin,
            files: vec![StagedFile {
                name: "victim".to_owned(),
                source: None,
            }],
            delivered: delivered.to_owned(),
            replace: false,
            result: Sorted {
                folder: PLACE.to_owned(),
                release: id(1),
                sure: Sure::Ids,
                added: 0,
                replaced: 0,
                there: 0,
                expected: 0,
                missing: Vec::new(),
                left: Vec::new(),
            },
        };
        fs::write(run.join(JOURNAL), serde_json::to_vec(&journal).unwrap()).unwrap();
        let _ = bench.sort();
        for victim in ["victim", "elsewhere/victim", "music/Other/victim"] {
            assert!(root.join(victim).exists(), "{delivered} {from} {linked}");
        }
        assert!(!root.join("bin/gone").exists());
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
    bench.order.replace = true;
    bench.deliver(SIX, 0..6);
    assert_eq!(bench.sort().unwrap().replaced, 6);
    assert!(fs::symlink_metadata(&link).is_ok());
}

#[test]
fn the_bin_is_emptied_after_a_month() {
    let bin = TempDir::new();
    // Somebody's dated backup, not Starr's.
    fs::create_dir(bin.path().join("2025-03-01")).unwrap();
    let dir = bin.path().join(BIN);
    for name in ["2026-11-26", "2026-11-27", "2026-12-27", "keep", "2026-1-1"] {
        fs::create_dir_all(dir.join(name).join("a")).unwrap();
    }
    fs::write(dir.join("2020-01-01"), "a file").unwrap();
    assert_eq!(empty_bin(bin.path(), today()).unwrap(), 1);
    assert!(!dir.join("2026-11-26").exists());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 5);
    assert_eq!(empty_bin(&dir.join("none"), today()).unwrap(), 0);
    assert!(bin.path().join("2025-03-01").exists());
}

#[test]
fn problems_are_codes() {
    let problem = Problem::Unclear {
        reason: Unclear::NoEdition,
        candidates: Vec::new(),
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
    bench.order.replace = true;
    assert_eq!(bench.sort().unwrap().there, 6);
    assert_eq!(bench.names("music").len(), 7);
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
    let folder = PLACE.to_owned();
    assert_eq!(bench.sort(), Err(Problem::UnknownFiles { folder }));
}
