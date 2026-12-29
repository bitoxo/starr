//! Another edition of an album that has its place, on the bench of the sort.

use super::*;
use crate::choose::Quality;
use crate::note::{self, Note};
use crate::relabel::{Chosen, Offer, Offers, Shelved, offers, relabel_on};

/// The six in another order, and one more.
const SEVEN: &[&str] = &[
    "Second",
    "One",
    "Third Man",
    "Fourth",
    "Five Alive",
    "Sixth",
    "Seventh",
];
const FOUR: &[&str] = &["One", "Second", "Third Man", "Fourth"];
const ASIDE: &str = "own/500";

/// Six files that were taken for the first of these.
fn labelled() -> Bench {
    let bench = Bench::new(vec![
        edition(1, &[SIX]),
        edition(2, &[SEVEN]),
        edition(3, &[FOUR]),
    ]);
    bench.deliver(SIX, 0..6);
    let sorted = bench.sort().unwrap();
    assert_eq!(sorted.release, id(1));
    bench
}

fn note_of(bench: &Bench) -> Note {
    let album = bench.order.album.id;
    note::read(&bench.path("music"), album).unwrap().unwrap()
}

fn shelved<'a>(bench: &'a Bench, aside: &'a [String]) -> Shelved<'a> {
    Shelved {
        album: &bench.order.album,
        run: note_of(bench).run,
        quality: Quality::Best,
        aside,
    }
}

fn aside() -> Vec<String> {
    vec!["500".to_owned(), ASIDE.to_owned()]
}

fn look(bench: &Bench) -> Result<Offers, Uncorrected> {
    offers(
        shelved(bench, &aside()),
        &bench.folders(),
        &Tagger::inside(),
        today(),
    )
}

fn offer(bench: &Bench, number: u128) -> Offer {
    let mut all = look(bench).unwrap().editions.into_iter();
    all.find(|offer| offer.release == id(number)).unwrap()
}

/// One an admin was shown, whatever happened since.
pub(super) struct Shown {
    task: Uuid,
    run: Uuid,
    offer: Offer,
}

pub(super) fn shown(bench: &Bench, number: u128) -> Shown {
    Shown {
        task: Uuid::new_v4(),
        run: note_of(bench).run,
        offer: offer(bench, number),
    }
}

pub(super) fn take_on(
    disk: &Disk,
    bench: &Bench,
    shown: &Shown,
    day: NaiveDate,
    still: &dyn Fn() -> bool,
) -> Result<Corrected, Uncorrected> {
    let aside = aside();
    relabel_on(
        disk,
        Shelved {
            run: shown.run,
            ..shelved(bench, &aside)
        },
        Chosen {
            task: shown.task,
            release: shown.offer.release,
            plan: &shown.offer.plan,
        },
        &bench.folders(),
        &Tagger::inside(),
        day,
        still,
    )
}

fn take(bench: &Bench, shown: &Shown) -> Result<Corrected, Uncorrected> {
    take_on(&roomy(), bench, shown, today(), &|| true)
}

fn becomes(bench: &Bench, number: u128) -> Corrected {
    take(bench, &shown(bench, number)).unwrap()
}

/// The audio there is, whatever its names.
fn sounds(bench: &Bench) -> Vec<String> {
    let mut sums: Vec<String> = recordings(bench).into_iter().map(|(_, sum)| sum).collect();
    sums.sort();
    sums
}

fn file_names(bench: &Bench) -> Vec<String> {
    let names = recordings(bench).into_iter();
    let below = names.map(|(path, _)| path.rsplit_once('/').unwrap().1.to_owned());
    below.collect()
}

#[test]
fn an_offer_says_what_would_happen() {
    let bench = labelled();
    let all = look(&bench).unwrap();
    assert_eq!((all.there, all.day), (Some(id(1)), None));
    let mut releases: Vec<Uuid> = all.editions.iter().map(|offer| offer.release).collect();
    releases.sort();
    assert_eq!(releases, [id(1), id(2), id(3)]);

    let seven = offer(&bench, 2);
    assert_eq!((seven.tracks, seven.fit, seven.added), (7, 6, 0));
    assert_eq!(seven.missing[0].title, "Seventh");
    assert_eq!(seven.left, Vec::<String>::new());
    // The first two changed places.
    assert_eq!((seven.renamed, seven.retitled), (2, 2));

    let four = offer(&bench, 3);
    assert_eq!((four.tracks, four.fit, four.missing.len()), (4, 4, 0));
    assert_eq!(four.left, ["05 - Five Alive.flac", "06 - Sixth.flac"]);
    assert_eq!((four.renamed, four.retitled), (0, 0));

    let same = offer(&bench, 1);
    assert_eq!((same.renamed, same.retitled, same.left.len()), (0, 0, 0));
}

#[test]
fn the_same_audio_gets_the_names_and_tags_of_the_other_edition() {
    let bench = labelled();
    let (old, before) = (recordings(&bench), sounds(&bench));
    let done = becomes(&bench, 2);
    assert_eq!((done.binned, done.returned), (6, 6));
    assert_eq!(done.kept, Vec::<String>::new());
    let there = done.edition.unwrap();
    assert_eq!((there.release, there.expected), (id(2), 7));
    assert_eq!(there.missing.len(), 1);
    assert_eq!(sounds(&bench), before);
    assert_eq!(
        file_names(&bench),
        [
            "01 - Second.flac",
            "02 - One.flac",
            "03 - Third Man.flac",
            "04 - Fourth.flac",
            "05 - Five Alive.flac",
            "06 - Sixth.flac",
        ]
    );
    let facts = bench.facts(&format!("{PLACE}/02 - One.flac"));
    let tags = &facts.tags;
    assert_eq!((tags.title.as_deref(), tags.number), (Some("One"), Some(2)));
    assert_eq!(tags.release, Some(id(2).to_string()));
    assert_eq!(tags.track, Some(id(2_001_002).to_string()));
    assert_eq!(tags.total, Some(7));
    // The cover stays, in the folder and in the files.
    assert!(facts.cover.is_some());
    assert_eq!(bench.names("music").len(), 7);

    // And back, and again.
    let back = say(&bench, Word::PutBack).unwrap();
    assert_eq!((back.binned, back.returned), (6, 6));
    assert_eq!(back.edition.unwrap().release, id(1));
    assert_eq!(recordings(&bench), old);
    assert_eq!(bench.names("music").len(), 7, "with the cover");
    say(&bench, Word::PutBack).unwrap();
    assert_eq!(bench.facts(&format!("{PLACE}/02 - One.flac")), facts);
    assert_eq!(bench.names("music").len(), 7);
}

/// By what the files said when they came, not by what Starr wrote into them.
#[test]
fn a_wrong_choice_leaves_no_trace_in_the_next_one() {
    let bench = labelled();
    let direct = labelled();
    becomes(&bench, 2);
    becomes(&bench, 3);
    becomes(&direct, 3);
    assert_eq!(recordings(&bench), recordings(&direct));
    for file in note_of(&bench).placed {
        if let Some(came) = file.came {
            assert_eq!(came.tags.release, None, "{}", file.name);
        }
    }
}

#[test]
fn files_without_a_track_count_again_in_the_next_edition() {
    let bench = labelled();
    let (old, all) = (recordings(&bench), sounds(&bench));
    let done = becomes(&bench, 3);
    assert_eq!((done.binned, done.returned), (6, 4));
    assert_eq!(file_names(&bench).len(), 4);
    assert_eq!(look(&bench).unwrap().day, Some(today()));

    let six = offer(&bench, 1);
    assert_eq!((six.fit, six.added, six.missing.len()), (6, 2, 0));
    becomes(&bench, 1);
    assert_eq!(recordings(&bench), old);

    // Neither do they get lost by taking a word back.
    becomes(&bench, 3);
    becomes(&bench, 2);
    say(&bench, Word::PutBack).unwrap();
    assert_eq!(file_names(&bench).len(), 4);
    assert_eq!(offer(&bench, 1).fit, 6);
    becomes(&bench, 2);
    assert_eq!(sounds(&bench), all);
    let spare = note_of(&bench).aside.spare;
    assert!(spare.is_empty(), "{spare:?}");
}

/// Only what is there still, and is still the same.
#[test]
fn files_in_the_bin_that_are_gone_or_others_do_not_count() {
    let bench = labelled();
    becomes(&bench, 3);
    let spare = note_of(&bench).aside.spare;
    let path = |at: usize| bench.path("bin").join(BIN).join(&spare[at].path);
    fs::write(path(0), flac_of(length("Five Alive"), 8)).unwrap();
    let six = offer(&bench, 1);
    assert_eq!((six.fit, six.added), (5, 1));
    fs::remove_file(path(1)).unwrap();
    let all = look(&bench).unwrap();
    assert_eq!(all.day, None, "since when nothing is there");
    assert_eq!(offer(&bench, 1).added, 0);
}

/// Somebody saves a file set aside between the look and the copy.
#[test]
fn a_file_set_aside_that_changes_is_not_taken() {
    let mut bench = Bench::new(vec![edition(3, &[FOUR]), edition(1, &[SIX])]);
    bench.order.wishes.chosen = Some(id(3));
    bench.deliver(SIX, 0..6);
    bench.sort().unwrap();
    let shown = shown(&bench, 1);
    let before = recordings(&bench);
    let path = bench.delivered().join("06 - Sixth.flac");
    let mut disk = roomy();
    disk.before = Box::new(move || {
        fs::write(&path, flac_of(length("Sixth"), 8)).unwrap();
        Ok(())
    });
    let result = take_on(&disk, &bench, &shown, today(), &|| true);
    assert_eq!(refused(result), Refused::Changed);
    assert_eq!(recordings(&bench), before);
}

/// Two silent tracks are the same audio, and still two.
#[test]
fn equal_files_are_as_many_as_before() {
    let bench = Bench::new(vec![edition(1, &[SIX]), edition(3, &[FOUR])]);
    bench.deliver(SIX, 0..6);
    let silent = flac_of(1_000, 9);
    for name in ["05 - Five Alive.flac", "06 - Sixth.flac"] {
        bench.put(name, &silent);
    }
    let mut order = bench.order.clone();
    order.wishes.chosen = Some(id(1));
    let bench = Bench { order, ..bench };
    // Of another length than the catalog says, but numbered and titled.
    bench.sort().unwrap();
    assert_eq!(sounds(&bench).len(), 6);
    becomes(&bench, 3);
    assert_eq!(note_of(&bench).aside.spare.len(), 2);
    assert_eq!(offer(&bench, 1).fit, 6);
    becomes(&bench, 1);
    assert_eq!(sounds(&bench).len(), 6);
}

/// Files the sort left over are read where they lie, and stay there.
#[test]
fn files_set_aside_come_in_as_copies() {
    let mut bench = Bench::new(vec![edition(3, &[FOUR]), edition(1, &[SIX])]);
    bench.order.wishes.chosen = Some(id(3));
    bench.deliver(SIX, 0..6);
    let sorted = bench.sort().unwrap();
    assert_eq!((sorted.release, sorted.left.unwrap().len()), (id(3), 2));
    // Whoever cleaned up put one elsewhere, beside another program's file.
    let other = bench.path("incoming").join(ASIDE);
    fs::create_dir_all(&other).unwrap();
    fs::rename(
        bench.delivered().join("05 - Five Alive.flac"),
        other.join("05 - Five Alive.flac"),
    )
    .unwrap();
    fs::write(other.join("06 - Sixth.flac"), flac_of(length("Sixth"), 8)).unwrap();
    let incoming = bench.files("incoming");

    let six = offer(&bench, 1);
    assert_eq!((six.fit, six.added), (6, 2));
    let done = becomes(&bench, 1);
    assert_eq!((done.binned, done.returned), (4, 6));
    assert_eq!(bench.files("incoming"), incoming);
    let sixth = bench.path("music").join(PLACE).join("06 - Sixth.flac");
    let sum = |bytes: &[u8]| {
        let path = bench.path("sum.flac");
        fs::write(&path, bytes).unwrap();
        tags::sum(&mut File::open(&path).unwrap()).unwrap()
    };
    assert_eq!(
        sum(&fs::read(sixth).unwrap()),
        sum(&flac_of(length("Sixth"), 0))
    );
    // Taken back, they are out of the folder, and can come again.
    say(&bench, Word::PutBack).unwrap();
    assert_eq!(file_names(&bench).len(), 4);
    fs::remove_dir_all(bench.path("incoming")).unwrap();
    fs::create_dir(bench.path("incoming")).unwrap();
    assert_eq!(offer(&bench, 1).fit, 6);
}

/// What was left over of the files an admin did not want is none of those
/// that are back.
#[test]
fn files_of_another_set_never_come_in() {
    let mut bench = Bench::new(vec![edition(3, &[FOUR]), edition(1, &[SIX])]);
    bench.order.wishes.chosen = Some(id(3));
    bench.deliver(FOUR, 0..4);
    bench.sort().unwrap();
    bench.recording = 1;
    bench.deliver(SIX, 0..6);
    bench.agree();
    bench.sort().unwrap();
    bench.order.replace = None;
    assert_eq!(offer(&bench, 1).fit, 6);
    say(&bench, Word::PutBack).unwrap();
    assert_eq!(offer(&bench, 1).fit, 4);
    say(&bench, Word::PutBack).unwrap();
    assert_eq!(offer(&bench, 1).fit, 6);
}

/// As another edition, a wrong album is as wrong; but what was there before
/// it comes back.
#[test]
fn wrong_files_do_not_return_with_other_names() {
    let mut bench = labelled();
    becomes(&bench, 2);
    let done = say(&bench, Word::Wrong).unwrap();
    assert_eq!((done.binned, done.returned), (7, 0));
    assert_eq!(bench.names("music"), Vec::<String>::new());
    // Taken back: the edition that was there last.
    say(&bench, Word::PutBack).unwrap();
    assert_eq!(bench.names("music").len(), 7);
    assert_eq!(note_of(&bench).edition.unwrap().release, id(2));

    // Files from before those.
    let before = sounds(&bench);
    bench.recording = 1;
    bench.order.wishes.chosen = Some(id(1));
    bench.deliver(SIX, 0..6);
    bench.agree();
    bench.sort().unwrap();
    bench.order.replace = None;
    assert_ne!(sounds(&bench), before);
    becomes(&bench, 2);
    becomes(&bench, 3);
    say(&bench, Word::PutBack).unwrap();
    let done = say(&bench, Word::Wrong).unwrap();
    assert_eq!(done.returned, 7);
    assert_eq!(sounds(&bench), before);
}

/// Refused files are no files from before.
#[test]
fn files_called_wrong_once_do_not_return_after_a_choice() {
    let bench = replaced();
    say(&bench, Word::PutBack).unwrap();
    let mut order = bench.order.clone();
    order.album = album(vec![edition(1, &[SIX]), edition(2, &[SEVEN])]);
    let bench = Bench { order, ..bench };
    becomes(&bench, 2);
    let done = say(&bench, Word::Wrong).unwrap();
    assert_eq!((done.binned, done.returned), (7, 0));
}

#[test]
fn another_edition_moves_nothing_if_something_is_not_as_it_was() {
    type Change = fn(&Bench, &Path);
    let changes: [(&str, Change, Option<Refused>); 8] = [
        (
            "nothing",
            |_, album| fs::write(album.join("notes.txt"), "mine").unwrap(),
            None,
        ),
        (
            "a file of the admin's",
            |_, album| fs::write(album.join("07 - Mine.flac"), flac_of(9_000, 7)).unwrap(),
            Some(Refused::OwnFiles),
        ),
        (
            "a deleted file",
            |_, album| fs::remove_file(album.join("03 - Third Man.flac")).unwrap(),
            Some(Refused::Changed),
        ),
        (
            "a deleted album",
            |_, album| fs::remove_dir_all(album).unwrap(),
            Some(Refused::Gone),
        ),
        (
            "other audio",
            |_, album| fs::write(album.join("01 - One.flac"), flac_of(1_000, 9)).unwrap(),
            Some(Refused::Changed),
        ),
        (
            "another name for a file",
            |_, album| fs::rename(album.join("01 - One.flac"), album.join("One.flac")).unwrap(),
            Some(Refused::Changed),
        ),
        (
            "another name for the album",
            |_, album| fs::rename(album, album.with_file_name("Album")).unwrap(),
            Some(Refused::Changed),
        ),
        (
            "a new name is taken",
            |_, album| fs::create_dir(album.join("02 - one.flac")).unwrap(),
            Some(Refused::NameTaken),
        ),
    ];
    for (what, change, expected) in changes {
        let bench = labelled();
        let shown = shown(&bench, 2);
        change(&bench, &bench.path("music").join(PLACE));
        let (music, bin) = (bench.files("music"), bench.files("bin"));
        let result = take(&bench, &shown);
        match expected {
            None => assert!(result.is_ok(), "{what}: {result:?}"),
            // Only a file system that ignores case takes it for the same.
            Some(Refused::NameTaken) if result.is_ok() => {
                assert!(
                    !bench
                        .path("music")
                        .join(PLACE)
                        .join("02 - ONE.flac")
                        .exists()
                );
            }
            Some(why) => {
                assert_eq!(refused(result), why, "{what}");
                let now = (bench.files("music"), bench.files("bin"));
                assert_eq!(now, (music, bin), "{what}");
            }
        }
    }
}

/// Files the admin has among Starr's, or that Starr took back for them.
#[test]
fn files_from_before_starr_get_no_other_names() {
    let mut bench = Bench::new(vec![edition(1, &[SIX]), edition(2, &[SEVEN])]);
    let own = bench.path("music").join(PLACE);
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("a.flac"), flac_of(9_000, 7)).unwrap();
    bench.deliver(SIX, 0..6);
    bench.agree();
    bench.sort().unwrap();
    bench.order.replace = None;
    say(&bench, Word::PutBack).unwrap();
    assert_eq!(
        look(&bench).unwrap_err(),
        Uncorrected::Refused(Refused::OwnFiles)
    );
}

#[test]
fn only_what_the_admin_saw_is_carried_out_and_once() {
    let bench = labelled();
    let (first, late) = (shown(&bench, 2), shown(&bench, 3));
    // The catalog says something else by now.
    let mut order = bench.order.clone();
    let mut other = SEVEN.to_vec();
    other[1] = "One (live)";
    order.album.editions[1] = edition(2, &[&other]);
    let mut bench = Bench { order, ..bench };
    let before = recordings(&bench);
    assert_eq!(refused(take(&bench, &first)), Refused::Changed);
    assert_eq!(recordings(&bench), before);
    // Or it does not have the edition any more.
    bench.order.album.editions.remove(1);
    assert_eq!(refused(take(&bench, &first)), Refused::Changed);
    assert_eq!(recordings(&bench), before);

    bench.order.album = labelled().order.album;
    let done = take(&bench, &first).unwrap();
    let after = recordings(&bench);
    assert_eq!(take(&bench, &first).unwrap(), done);
    assert_eq!(refused(take(&bench, &late)), Refused::Changed);
    assert_eq!(recordings(&bench), after);
}

/// A tag editor saves a file while the copies are made.
#[test]
fn a_file_saved_while_copies_are_made_stops_it() {
    for words in [false, true] {
        let bench = if words { replaced() } else { labelled() };
        let path = bench.path("music").join(PLACE).join("04 - Fourth.flac");
        let edited = || {
            let mut bytes = fs::read(&path).unwrap();
            bytes.extend([0; 7]);
            fs::write(&path, bytes).unwrap();
            true
        };
        let result = if words {
            let correction = word(&bench, Word::PutBack);
            let folders = bench.folders();
            let tagger = Tagger::inside();
            correct_on(&roomy(), correction, &folders, &tagger, today(), &edited)
        } else {
            take_on(&roomy(), &bench, &shown(&bench, 2), today(), &edited)
        };
        assert_eq!(refused(result), Refused::Changed);
        assert_eq!(bench.names("music").len(), 7);
        assert!(
            !bench
                .names("bin")
                .iter()
                .any(|path| path.contains("04 - Fourth") && !words)
        );
    }
}

/// A server that starts again may set the owner of all music anew.
#[test]
fn other_rights_in_the_middle_do_not_keep_half_of_the_old_files() {
    use std::os::unix::fs::PermissionsExt;
    let mut halves = 0;
    for at in 0.. {
        let bench = labelled();
        let shown = shown(&bench, 2);
        let (disk, steps) = failing(at, true, ErrorKind::Other);
        let result = take_on(&disk, &bench, &shown, today(), &|| true);
        if steps.get() <= at {
            break;
        }
        if result.is_ok() {
            continue;
        }
        let left = file_names(&bench).len();
        halves += usize::from((1..6).contains(&left));
        for name in bench.names("music") {
            let path = bench.path("music").join(name);
            fs::set_permissions(path, fs::Permissions::from_mode(0o664)).unwrap();
        }
        let done = take(&bench, &shown).unwrap_or_else(|err| panic!("step {at}: {err:?}"));
        assert_eq!(done.kept, Vec::<String>::new(), "step {at}");
        assert_eq!(file_names(&bench).len(), 6, "step {at}");
        assert_eq!(note_of(&bench).edition.unwrap().release, id(2));
    }
    assert!(halves > 0);
}

/// Days in the bin that a word still needs.
#[test]
fn the_bin_keeps_what_another_edition_may_need() {
    let bench = labelled();
    becomes(&bench, 3);
    let later = today().checked_add_days(Days::new(31)).unwrap();
    // The later one is emptied, the first holds the two files.
    let fourth = shown(&bench, 2);
    assert_eq!(fourth.offer.fit, 6);
    let album = bench.order.album.id;
    assert_eq!(empty_bin(&bench.folders(), later, &[album]).unwrap(), 0);
    take_on(&roomy(), &bench, &fourth, later, &|| true).unwrap();
    assert_eq!(empty_bin(&bench.folders(), later, &[]).unwrap(), 1);
    // Nothing that is needed was there any more.
    say(&bench, Word::PutBack).unwrap();
    assert_eq!(file_names(&bench).len(), 4);
}

/// An older sorter would forget which files belong together.
#[test]
fn an_older_sorter_cannot_read_its_journal() {
    let bench = labelled();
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
    take_on(&disk, &bench, &shown(&bench, 2), today(), &|| true).unwrap_err();
    let mut runs = fs::read_dir(&workshop).unwrap();
    let text = runs
        .find_map(|run| fs::read(run.unwrap().path().join(JOURNAL)).ok())
        .unwrap();
    assert!(serde_json::from_slice::<Journal>(&text).is_err());
    assert!(Swap::read(&text).is_some());
    // It asked for a number there.
    let value: serde_json::Value = serde_json::from_slice(&text).unwrap();
    assert!(value["swap"].is_object() && value["bin"].is_string());
}

fn with_spare() -> Bench {
    let bench = labelled();
    becomes(&bench, 3);
    bench
}

#[test]
fn a_crash_while_it_becomes_another_edition() {
    swapped_at_every_step(labelled, What::Edition(2), false);
}

#[test]
fn a_crash_while_it_becomes_a_shorter_edition_on_another_disk() {
    swapped_at_every_step(labelled, What::Edition(3), true);
}

#[test]
fn a_crash_while_files_from_the_bin_get_a_track_again() {
    swapped_at_every_step(with_spare, What::Edition(1), true);
}

#[test]
fn a_crash_while_another_edition_is_taken_back() {
    swapped_at_every_step(with_spare, What::Word(Word::PutBack), false);
}
