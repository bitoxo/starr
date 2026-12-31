//! Taking back what was decided, on the bench of the sort.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, SystemTime};

use super::*;
use crate::note::{Corrected, holds};
use crate::swap::{Correction, Refused, Uncorrected, Word, correct_on};

const TASK: Uuid = Uuid::from_u128(0xc0);

fn word(bench: &Bench, word: Word) -> Correction {
    let album = bench.order.album.id;
    Correction {
        task: Uuid::new_v4(),
        album,
        run: holds(&bench.folders(), album).unwrap().run,
        word,
    }
}

fn carry_out(bench: &Bench, correction: Correction) -> Result<Corrected, Uncorrected> {
    let folders = bench.folders();
    correct_on(
        &roomy(),
        correction,
        &folders,
        &Tagger::inside(),
        today(),
        &|| true,
    )
}

fn say(bench: &Bench, what: Word) -> Result<Corrected, Uncorrected> {
    carry_out(bench, word(bench, what))
}

fn refused(result: Result<Corrected, Uncorrected>) -> Refused {
    match result {
        Err(Uncorrected::Refused(why)) => why,
        other => panic!("{other:?}"),
    }
}

/// Six old files in the folder, by Starr, and six new ones for them.
fn replaced() -> Bench {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    bench.recording = 1;
    bench.deliver(SIX, 0..6);
    bench.agree();
    bench.sort().unwrap();
    bench.order.replace = None;
    bench
}

/// The audio in the folder, by name.
fn recordings(bench: &Bench) -> Vec<(String, String)> {
    let music = bench.files("music");
    let audio = music.keys().filter(|path| is_audio(path));
    let sum = |path: &String| {
        let mut file = File::open(bench.path("music").join(path)).unwrap();
        tags::sum(&mut file).unwrap()
    };
    audio.map(|path| (path.clone(), sum(path))).collect()
}

#[test]
fn old_files_come_back_and_the_new_ones_go_and_again() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    let old = recordings(&bench);
    bench.recording = 1;
    bench.deliver(SIX, 0..6);
    bench.agree();
    bench.sort().unwrap();
    let new = recordings(&bench);
    assert_ne!(old, new);
    let held = holds(&bench.folders(), bench.order.album.id).unwrap();
    assert_eq!(held.placed, 7, "with the cover");
    let bin = held.bin.unwrap();
    assert_eq!((bin.day, bin.files.len()), (Some(today()), 7));

    // Old files, by their date: what returns has that of today.
    let day = bench.path("bin/starr-bin").join(today().to_string());
    let run = fs::read_dir(day).unwrap().next().unwrap().unwrap();
    let old_day = std::time::SystemTime::now() - std::time::Duration::from_hours(960);
    let file = File::open(run.path().join(PLACE).join("01 - One.flac")).unwrap();
    file.set_modified(old_day).unwrap();
    drop(file);

    let done = say(&bench, Word::PutBack).unwrap();
    assert_eq!((done.binned, done.returned), (7, 7));
    assert_eq!(done.kept, Vec::<String>::new());
    assert_eq!(done.edition.unwrap().expected, 6);
    assert_eq!(recordings(&bench), old);
    let back = bench.path("music").join(PLACE).join("01 - One.flac");
    let age = fs::metadata(back).unwrap().modified().unwrap().elapsed();
    assert!(age.unwrap() < std::time::Duration::from_hours(1));

    say(&bench, Word::PutBack).unwrap();
    assert_eq!(recordings(&bench), new);
    say(&bench, Word::PutBack).unwrap();
    assert_eq!(recordings(&bench), old);
}

#[test]
fn a_wrong_album_goes_to_the_bin_whole_and_can_return() {
    let bench = six();
    bench.deliver(SIX, 0..3);
    bench.sort().unwrap();
    // A second delivery completes it: both were wrong.
    bench.deliver(SIX, 3..6);
    bench.sort().unwrap();
    let all = bench.names("music");
    let note = bench.path("music").join(PLACE).join("notes.txt");
    fs::write(&note, "mine").unwrap();

    let done = say(&bench, Word::Wrong).unwrap();
    assert_eq!((done.binned, done.returned, done.edition), (7, 0, None));
    assert_eq!(bench.names("music"), [format!("{PLACE}/notes.txt")]);
    assert_eq!(bench.names("bin/starr-bin").len(), 7);
    // Nothing is left that Starr put there.
    assert_eq!(refused(say(&bench, Word::Wrong)), Refused::Gone);

    say(&bench, Word::PutBack).unwrap();
    fs::remove_file(&note).unwrap();
    assert_eq!(bench.names("music"), all);
}

/// What an admin called wrong once does not return because the next one is
/// wrong too.
#[test]
fn wrong_files_do_not_come_back_for_other_wrong_ones() {
    let mut bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    say(&bench, Word::Wrong).unwrap();
    bench.recording = 1;
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    let done = say(&bench, Word::Wrong).unwrap();
    assert_eq!((done.binned, done.returned), (7, 0));
    assert_eq!(bench.names("music"), Vec::<String>::new());
}

#[test]
fn what_was_there_before_starr_is_never_wrong() {
    let mut bench = six();
    let own = bench.path("music").join(PLACE);
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("a.flac"), flac_of(9_000, 7)).unwrap();
    bench.recording = 1;
    bench.deliver(SIX, 0..6);
    bench.agree();
    bench.sort().unwrap();
    bench.order.replace = None;

    // The new ones are wrong: the old one returns.
    let done = say(&bench, Word::Wrong).unwrap();
    assert_eq!((done.binned, done.returned), (7, 1));
    assert_eq!(bench.names("music"), [format!("{PLACE}/a.flac")]);
    // It is no work of Starr's, and stays whoever calls it wrong.
    assert_eq!(
        holds(&bench.folders(), bench.order.album.id)
            .unwrap()
            .placed,
        0
    );
    assert_eq!(refused(say(&bench, Word::Wrong)), Refused::Gone);
    assert_eq!(bench.names("music"), [format!("{PLACE}/a.flac")]);
    // But the admin can have the others back.
    say(&bench, Word::PutBack).unwrap();
    assert_eq!(bench.names("music").len(), 7);
}

#[test]
fn a_word_is_carried_out_once_and_for_what_the_admin_saw() {
    let bench = replaced();
    let first = Correction {
        task: TASK,
        ..word(&bench, Word::PutBack)
    };
    let done = carry_out(&bench, first).unwrap();
    let after = recordings(&bench);
    // Starr did not hear it: the same answer, and nothing moves.
    assert_eq!(carry_out(&bench, first).unwrap(), done);
    assert_eq!(recordings(&bench), after);
    // Another admin with a page from before.
    let late = Correction {
        task: Uuid::new_v4(),
        ..first
    };
    assert_eq!(refused(carry_out(&bench, late)), Refused::Changed);
    assert_eq!(recordings(&bench), after);
}

#[test]
fn nothing_moves_if_something_is_not_as_it_was() {
    type Change = fn(&Bench, &Path, &Path);
    let changes: [(&str, Change, Option<Refused>); 9] = [
        (
            "other tags are no other file",
            |bench, album, _| {
                let path = album.join("01 - One.flac");
                let mut tags = bench.facts(&format!("{PLACE}/01 - One.flac")).tags;
                tags.title = Some("Other".to_owned());
                let mut file = File::options().read(true).write(true).open(path).unwrap();
                tags::write(&mut file, &tags, None).unwrap();
            },
            None,
        ),
        (
            "a deleted file is no loss",
            |_, album, _| fs::remove_file(album.join("01 - One.flac")).unwrap(),
            None,
        ),
        (
            "nor is a deleted album",
            |_, album, _| fs::remove_dir_all(album).unwrap(),
            None,
        ),
        (
            "another file of that name",
            |_, album, _| {
                fs::write(album.join("01 - One.flac"), flac_of(1_000, 9)).unwrap();
            },
            Some(Refused::Changed),
        ),
        (
            "another name for a file",
            |_, album, _| {
                fs::rename(album.join("01 - One.flac"), album.join("One.flac")).unwrap();
            },
            Some(Refused::Changed),
        ),
        (
            "another name for the album",
            |_, album, _| fs::rename(album, album.with_file_name("Album")).unwrap(),
            Some(Refused::Changed),
        ),
        (
            "gone from the bin",
            |_, _, binned| fs::remove_file(binned.join("02 - Second.flac")).unwrap(),
            Some(Refused::Gone),
        ),
        (
            "changed in the bin",
            |_, _, binned| {
                fs::write(binned.join("02 - Second.flac"), flac_of(1_000, 9)).unwrap();
            },
            Some(Refused::Changed),
        ),
        (
            "the place is taken",
            |_, album, _| {
                fs::remove_file(album.join("cover.png")).unwrap();
                fs::create_dir(album.join("cover.png")).unwrap();
            },
            Some(Refused::NameTaken),
        ),
    ];
    for (what, change, expected) in changes {
        let bench = replaced();
        let day = bench.path("bin/starr-bin").join(today().to_string());
        let run = fs::read_dir(day).unwrap().next().unwrap().unwrap();
        change(
            &bench,
            &bench.path("music").join(PLACE),
            &run.path().join(PLACE),
        );
        let (music, bin) = (bench.files("music"), bench.files("bin"));
        let result = say(&bench, Word::PutBack);
        match expected {
            None => {
                result.unwrap_or_else(|err| panic!("{what}: {err:?}"));
                assert_eq!(bench.names("music").len(), 7, "{what}");
                let of_bin = bench.files("bin");
                assert!(bin.iter().all(|(path, _)| of_bin.contains_key(path)));
            }
            Some(why) => {
                assert_eq!(refused(result), why, "{what}");
                assert_eq!(
                    (bench.files("music"), bench.files("bin")),
                    (music, bin),
                    "{what}"
                );
            }
        }
    }
}

/// An old file in the bin for a month: a wrong album still goes.
#[test]
fn an_empty_bin_keeps_no_wrong_album() {
    let bench = replaced();
    let later = today().checked_add_days(Days::new(31)).unwrap();
    let album = bench.order.album.id;
    assert_eq!(empty_bin(&bench.folders(), later, &[album]).unwrap(), 0);
    assert_eq!(empty_bin(&bench.folders(), later, &[id(9)]).unwrap(), 1);
    assert_eq!(refused(say(&bench, Word::PutBack)), Refused::Gone);
    let done = say(&bench, Word::Wrong).unwrap();
    assert_eq!((done.binned, done.returned), (7, 0));
}

#[test]
fn the_word_can_be_taken_back_until_the_first_file_moves() {
    let bench = replaced();
    let (music, bin) = (bench.files("music"), bench.files("bin"));
    let correction = word(&bench, Word::PutBack);
    let result = correct_on(
        &roomy(),
        correction,
        &bench.folders(),
        &Tagger::inside(),
        today(),
        &|| false,
    );
    assert_eq!(result, Err(Uncorrected::Problem(Problem::Withdrawn)));
    assert_eq!((bench.files("music"), bench.files("bin")), (music, bin));
}

/// Old files in folders of their own, as other programs name them, and one
/// in the way that Starr put there.
fn discs() -> Bench {
    let mut bench = six();
    let album = bench.path("music").join(PLACE);
    for disc in ["CD1", "CD2"] {
        fs::create_dir_all(album.join(disc)).unwrap();
        for at in 1..=2 {
            let name = format!("{disc}/{at:02} - x.flac");
            fs::write(album.join(name), flac_of(5_000 + at, disc.as_bytes()[2])).unwrap();
        }
    }
    bench.recording = 1;
    bench.deliver(SIX, 0..6);
    bench.agree();
    bench.sort().unwrap();
    bench.order.replace = None;
    bench
}

/// What an admin said, of a word or of an edition.
#[derive(Clone, Copy)]
enum What {
    Word(Word),
    Edition(u128),
}

/// The same for what was there when it was said.
enum Act {
    Word(Correction),
    Edition(relabel::Shown),
}

impl Act {
    fn new(bench: &Bench, what: What) -> Self {
        match what {
            What::Word(what) => Self::Word(word(bench, what)),
            What::Edition(number) => Self::Edition(relabel::shown(bench, number)),
        }
    }

    fn on(&self, disk: &Disk, bench: &Bench, day: NaiveDate) -> Result<Corrected, Uncorrected> {
        let (folders, tagger) = (bench.folders(), Tagger::inside());
        match self {
            Self::Word(correction) => {
                correct_on(disk, *correction, &folders, &tagger, day, &|| true)
            }
            Self::Edition(shown) => relabel::take_on(disk, bench, shown, day, &|| true),
        }
    }
}

/// Ends at every step of a swap. Right after, every file is somewhere; after
/// the next run, all is as if nothing had happened, also if that is a day
/// later or begins with another album.
fn swapped_at_every_step(prepare: impl Fn() -> Bench, what: What, apart: bool) {
    let undisturbed = prepare();
    let old = recordings(&undisturbed);
    let expected = Act::new(&undisturbed, what)
        .on(&roomy(), &undisturbed, today())
        .unwrap();
    let (new, sounds) = (undisturbed.names("music"), recordings(&undisturbed));
    let tomorrow = today().succ_opt().unwrap();
    for (for_good, kind, by) in [
        (true, ErrorKind::Other, 1),
        // One step fails and the rest go on: what is tidied is tidied.
        (false, ErrorKind::StorageFull, 3),
    ] {
        for at in (0..).step_by(by) {
            let bench = prepare();
            let before = everything(&bench, ALL);
            let act = Act::new(&bench, what);
            let folders = bench.folders();
            let (mut disk, steps) = failing(at, for_good, kind);
            disk.mount = apart.then(|| bench.path("bin"));
            let on = |disk: &Disk, day| act.on(disk, &bench, day);
            let result = on(&disk, today());
            if steps.get() <= at {
                assert!(at > 20, "only {at} steps");
                break;
            }
            assert!(all_there(&bench, &before), "step {at}: {result:?}");
            assert!(
                !matches!(result, Err(Uncorrected::Refused(_))),
                "step {at}: {result:?}"
            );
            let (mut second, _) = failing(at % 13, true, ErrorKind::Other);
            second.mount.clone_from(&disk.mount);
            if at % 3 == 0 {
                let _ = on(&second, tomorrow);
                assert!(all_there(&bench, &before), "step {at}");
            }
            if at % 2 == 0 && !apart {
                resume(&folders, &Tagger::inside(), tomorrow).unwrap();
            }
            let mut again = roomy();
            again.mount.clone_from(&disk.mount);
            let done = on(&again, tomorrow).unwrap_or_else(|err| panic!("step {at}: {err:?}"));
            assert_eq!(done, expected, "step {at}");
            assert!(all_there(&bench, &before), "step {at}");
            assert_eq!(bench.names("music"), new, "step {at}");
            assert_eq!(recordings(&bench), sounds, "step {at}");
            let workshop = bench.path("music").join(WORKSHOP);
            assert_eq!(fs::read_dir(workshop).unwrap().count(), 2, "step {at}");
            // It can be taken back all the same.
            let mut whole = everything(&bench, ALL);
            say_on(&again, &bench, Word::PutBack).unwrap();
            assert_eq!(recordings(&bench), old, "step {at}");
            whole.retain(|_, count| *count > 0);
            assert!(all_there(&bench, &whole), "step {at}");
        }
    }
}

fn say_on(disk: &Disk, bench: &Bench, what: Word) -> Result<Corrected, Uncorrected> {
    let correction = word(bench, what);
    let folders = bench.folders();
    correct_on(
        disk,
        correction,
        &folders,
        &Tagger::inside(),
        today(),
        &|| true,
    )
}

#[test]
fn a_crash_while_old_files_return() {
    swapped_at_every_step(discs, What::Word(Word::PutBack), false);
}

#[test]
fn a_crash_while_old_files_return_from_another_disk() {
    swapped_at_every_step(discs, What::Word(Word::Wrong), true);
}

fn wrong_album() -> Bench {
    let bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    bench
}

#[test]
fn a_crash_while_a_wrong_album_goes() {
    swapped_at_every_step(wrong_album, What::Word(Word::Wrong), false);
}

#[test]
fn a_crash_while_a_wrong_album_goes_to_another_disk() {
    swapped_at_every_step(wrong_album, What::Word(Word::Wrong), true);
}

/// A crash after half of the files went, and somebody saves another one
/// under the name of one that returns: it stays, and is no file of Starr's.
#[test]
fn a_file_saved_in_the_middle_stays_and_is_not_noted() {
    for at in 0.. {
        let bench = replaced();
        let correction = word(&bench, Word::PutBack);
        let (disk, steps) = failing(at, true, ErrorKind::Other);
        let folders = bench.folders();
        let day = today();
        let result = correct_on(&disk, correction, &folders, &Tagger::inside(), day, &|| {
            true
        });
        if steps.get() <= at {
            break;
        }
        assert!(result.is_err());
        let path = bench.path("music").join(PLACE).join("03 - Third Man.flac");
        if path.exists() {
            continue;
        }
        let mine = flac_of(3_333, 33);
        fs::write(&path, &mine).unwrap();
        let done = carry_out(&bench, correction).unwrap();
        assert_eq!(done.kept, ["03 - Third Man.flac"], "step {at}");
        assert_eq!((done.returned, done.edition), (6, None));
        assert_eq!(fs::read(&path).unwrap(), mine);
        // Nor does a second word move it.
        let result = say(&bench, Word::PutBack);
        assert_eq!(fs::read(&path).unwrap(), mine, "{result:?}");
        return;
    }
    panic!("the file was never away");
}

/// An older sorter finds a journal it cannot read, and touches nothing.
#[test]
fn a_swap_is_no_sort_to_an_older_sorter() {
    let bench = replaced();
    let workshop = bench.path("music").join(WORKSHOP);
    let mut disk = roomy();
    let there = workshop.clone();
    disk.before = Box::new(move || {
        let mut runs = fs::read_dir(&there).unwrap();
        if runs.any(|run| run.unwrap().path().join(JOURNAL).exists()) {
            return Err(ErrorKind::Other.into());
        }
        Ok(())
    });
    say_on(&disk, &bench, Word::PutBack).unwrap_err();
    let mut runs = fs::read_dir(&workshop).unwrap();
    let text = runs
        .find_map(|run| fs::read(run.unwrap().path().join(JOURNAL)).ok())
        .unwrap();
    assert!(serde_json::from_slice::<Journal>(&text).is_err());
    let swap = Swap::read(&text);
    assert!(swap.is_some());
    // One that leads elsewhere is not followed.
    let text = String::from_utf8(text).unwrap();
    let bad = text.replacen("01 - One.flac", "../../../x.flac", 1);
    assert!(Swap::read(bad.as_bytes()).is_none());
}

/// After a delivery that only adds, what the admin saw is no longer so.
#[test]
fn a_delivery_in_between_makes_the_word_an_old_one() {
    let bench = six();
    bench.deliver(SIX, 0..3);
    bench.sort().unwrap();
    let correction = word(&bench, Word::Wrong);
    bench.deliver(SIX, 3..6);
    bench.sort().unwrap();
    assert_eq!(refused(carry_out(&bench, correction)), Refused::Changed);
    assert_eq!(bench.names("music").len(), 7);
}

/// One of the old files is no longer in the bin: the wrong ones go all the
/// same, and no half album returns.
#[test]
fn a_part_of_the_old_files_keeps_no_wrong_album() {
    let bench = replaced();
    let day = bench.path("bin/starr-bin").join(today().to_string());
    let run = fs::read_dir(day).unwrap().next().unwrap().unwrap();
    fs::remove_file(run.path().join(PLACE).join("02 - Second.flac")).unwrap();
    let done = say(&bench, Word::Wrong).unwrap();
    assert_eq!((done.binned, done.returned), (7, 0));
    assert_eq!(bench.names("music"), Vec::<String>::new());
}

#[path = "relabel_tests.rs"]
mod relabel;

/// A disk as a network share can be: the time of a file that was written is
/// set only a while after it was closed, by a rename at the latest.
fn share(bench: &Bench) -> Disk {
    fn settle(folder: &Path, known: &mut HashMap<u64, SystemTime>) -> io::Result<()> {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let found = entry.metadata()?;
            if found.is_dir() {
                settle(&entry.path(), known)?;
            } else if known.get(&found.ino()) != Some(&found.modified()?) {
                let late = found.modified()? + Duration::from_millis(20);
                File::open(entry.path())?.set_modified(late)?;
                known.insert(found.ino(), fs::metadata(entry.path())?.modified()?);
            }
        }
        Ok(())
    }
    let folders = [bench.path("music").join(WORKSHOP), bench.path("bin")];
    let known = RefCell::new(HashMap::new());
    Disk {
        before: Box::new(move || {
            let mut folders = folders.iter();
            folders.try_for_each(|folder| settle(folder, &mut known.borrow_mut()))
        }),
        ..roomy()
    }
}

/// The stamp noted for each file is the one it has.
fn noted(bench: &Bench) -> usize {
    let album = bench.order.album.id;
    let note = note::read(&bench.path("music"), album).unwrap().unwrap();
    for file in &note.placed {
        let path = format!("{}/{}", note.folder, file.name);
        let (_, now) = disk::open_below(&bench.path("music"), &path).unwrap();
        assert!(disk::is_moved(&now, &file.stamp), "{path}");
    }
    note.placed.len()
}

#[test]
fn a_share_that_sets_times_late_hides_no_file() {
    for apart in [false, true] {
        let mut bench = six();
        let mount = apart.then(|| bench.path("bin"));
        let disk = Disk {
            mount,
            ..share(&bench)
        };
        // From before Starr: nobody has a checksum of them.
        bench.deliver(SIX, 0..6);
        bench.sort().unwrap();
        fs::remove_dir_all(bench.path("music").join(WORKSHOP).join("albums")).unwrap();
        let old = recordings(&bench);

        bench.recording = 1;
        bench.deliver(SIX, 0..6);
        bench.agree();
        bench.sort_on(&disk).unwrap();
        confirm(&bench.folders(), bench.order.id).unwrap();
        assert_eq!(noted(&bench), 7);
        let new = recordings(&bench);

        for expected in [&old, &new] {
            let done = say_on(&disk, &bench, Word::PutBack).unwrap();
            assert_eq!((done.binned, done.returned), (7, 7), "{apart}");
            assert_eq!(done.kept, Vec::<String>::new());
            assert_eq!(recordings(&bench), *expected);
            assert_eq!(noted(&bench), 7);
        }
        let done = say_on(&disk, &bench, Word::Wrong).unwrap();
        assert_eq!(done.binned, 7, "{apart}");
    }
}

fn held(bench: &Bench) -> usize {
    let held = holds(&bench.folders(), bench.order.album.id);
    held.unwrap().placed
}

/// Changes a file as soon as it is in its place, before it is noted.
fn meddling(bench: &Bench, change: impl Fn(&Path) + 'static) -> Disk {
    let path = bench.path("music").join(PLACE).join("02 - Second.flac");
    let done = Cell::new(false);
    Disk {
        before: Box::new(move || {
            if path.exists() && !done.replace(true) {
                change(&path);
            }
            Ok(())
        }),
        ..roomy()
    }
}

/// A time says that somebody may have been at a file; its audio says whether
/// it is still the same.
#[test]
fn a_file_with_another_time_is_known_by_its_audio() {
    let late = |path: &Path| {
        let file = File::open(path).unwrap();
        let time = file.metadata().unwrap().modified().unwrap();
        file.set_modified(time + Duration::from_secs(1)).unwrap();
    };
    let bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort_on(&meddling(&bench, late)).unwrap();
    assert_eq!(held(&bench), 7);

    // The same size, but other audio.
    let other = move |path: &Path| {
        let mut bytes = fs::read(path).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(path, bytes).unwrap();
        late(path);
    };
    let bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort_on(&meddling(&bench, other)).unwrap();
    assert_eq!(held(&bench), 6);
    // It is nobody's but the admin's, and stays.
    say(&bench, Word::Wrong).unwrap();
    let left = [format!("{PLACE}/02 - Second.flac")];
    assert_eq!(bench.names("music"), left);
}

/// Reading every file once more would take long on a share.
#[test]
fn audio_is_read_only_if_the_time_is_another() {
    let bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    let (folders, album) = (bench.folders(), bench.order.album.id);
    let mut placed = note::read(&folders.music, album).unwrap().unwrap().placed;
    let nobody = Tagger::new("/nonexistent".into());
    let run = folders.music.join(WORKSHOP).join("run");
    let there = note::in_place(&folders, &nobody, &run, PLACE, &placed).unwrap();
    assert_eq!(there, placed);
    // A tagger that does not start says nothing about the file.
    for file in &mut placed {
        file.stamp = file.stamp.replace('.', ".1");
    }
    assert!(note::in_place(&folders, &nobody, &run, PLACE, &placed).is_err());
}

/// Somebody else's file in the place of a new one is not Starr's, even with
/// the same audio.
#[test]
fn a_file_that_did_not_get_its_place_is_not_noted() {
    let bench = six();
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    let (folders, album) = (bench.folders(), bench.order.album.id);
    let mut placed = note::read(&folders.music, album).unwrap().unwrap().placed;
    for file in &mut placed {
        file.stamp = file.stamp.replace('.', ".1");
    }
    let run = folders.music.join(WORKSHOP).join("run");
    fs::create_dir_all(run.join(STAGED)).unwrap();
    fs::write(run.join(STAGED).join("02 - Second.flac"), "new").unwrap();
    let there = note::in_place(&folders, &Tagger::inside(), &run, PLACE, &placed).unwrap();
    assert_eq!(there.len(), 6);
    assert!(there.iter().all(|file| file.name != "02 - Second.flac"));
}
