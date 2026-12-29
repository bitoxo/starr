//! Old files that go, or stay, without a question.

use super::*;
use crate::choose::{Decision, Quality, Rival};
use crate::old::{Kept, WhyKept};
use crate::swap::{Correction, Word, correct_on};

/// Two songs of which the second edition has one more.
const TWO: &[&str] = &["One", "Second"];
const THREE: &[&str] = &["One", "Second", "Third Man"];

/// The album in `titles` is there as Starr would put it, in edition 1, but
/// Starr knows nothing of it; the same audio comes as edition 2, `delivered`.
fn bench(titles: &[&str], delivered: &[&str], servers: &[&str]) -> Bench {
    bench_by(id(1), titles, delivered, servers)
}

fn bench_by(artist: Uuid, titles: &[&str], delivered: &[&str], servers: &[&str]) -> Bench {
    let mut bench = Bench::new(vec![edition(1, &[titles]), edition(2, &[delivered])]);
    bench.order.album.artists[0].id = artist;
    bench.order.cover = None;
    bench.order.wishes.wanted = Some(id(1));
    bench.deliver(titles, 0..titles.len());
    bench.sort().unwrap();
    forget(&bench);
    bench.order.wishes.wanted = None;
    bench.order.id = id(501);
    bench.recording = 1;
    bench.order.decide = Some(servers.iter().map(|&s| s.to_owned()).collect());
    bench.deliver(delivered, 0..delivered.len());
    bench
}

/// Only edition 2 can be meant; the files say so with their titles.
fn other(servers: &[&str]) -> Bench {
    bench(TWO, THREE, servers)
}

fn forget(bench: &Bench) {
    fs::remove_dir_all(bench.path("music").join(WORKSHOP).join("albums")).unwrap();
}

/// Changes what the old file at `at` says of itself.
fn retag(bench: &Bench, at: usize, change: impl Fn(&mut Tags)) {
    let name = bench.names(&format!("music/{PLACE}")).remove(at);
    retag_at(&bench.path("music").join(PLACE).join(name), change);
}

fn retag_at(path: &Path, change: impl Fn(&mut Tags)) {
    let mut file = File::options().read(true).write(true).open(path).unwrap();
    let mut tags = tags::read(&mut file).unwrap().tags;
    change(&mut tags);
    tags::write(&mut file, &tags, None).unwrap();
}

/// Puts other audio with the same tags into the place of the old file.
fn swap(bench: &Bench, at: usize, audio: &[u8], extension: &str) {
    let folder = bench.path("music").join(PLACE);
    let name = bench.names(&format!("music/{PLACE}")).remove(at);
    let tags = tags::read(&mut File::open(folder.join(&name)).unwrap())
        .unwrap()
        .tags;
    fs::remove_file(folder.join(&name)).unwrap();
    let path = folder.join(Path::new(&name).with_extension(extension));
    fs::write(&path, audio).unwrap();
    let mut file = File::options().read(true).write(true).open(path).unwrap();
    tags::write(&mut file, &tags, None).unwrap();
}

fn kept(result: Result<Sorted, Problem>) -> Kept {
    match result {
        Err(Problem::OldKept { kept, .. }) => *kept,
        other => panic!("{other:?}"),
    }
}

/// Why the old files stay; nothing was moved.
fn why(bench: &Bench) -> WhyKept {
    let before = everything(bench, ALL);
    let why = kept(bench.sort()).why;
    assert_eq!(everything(bench, ALL), before);
    assert_eq!(bench.names("bin/starr-bin"), [""; 0]);
    why
}

fn asks(bench: &Bench) -> bool {
    let before = everything(bench, ALL);
    let mut problem = bench.sort().unwrap_err();
    assert_eq!(everything(bench, ALL), before);
    !matches!(problem, Problem::OldKept { .. })
        && (problem.replacement().is_some() || matches!(problem, Problem::UnknownFiles { .. }))
}

#[test]
fn old_files_go_if_nothing_is_lost() {
    let bench = other(&["navidrome", "jellyfin", "emby"]);
    let sorted = bench.sort().unwrap();
    let old = ["01 - One.flac", "02 - Second.flac"].map(str::to_owned);
    assert_eq!((sorted.release, sorted.added), (id(2), 3));
    assert_eq!(sorted.replaced, old);
    let there = Rival {
        release: id(1),
        tracks: 2,
        fit: 2,
    };
    assert_eq!(
        sorted.decisions,
        [Decision::ReplacedOld {
            there: Some(there),
            old: old.to_vec()
        }]
    );
    assert_eq!(bench.names("bin/starr-bin").len(), 2);
    assert_eq!(bench.names(&format!("music/{PLACE}")).len(), 3);
}

#[test]
fn without_leave_it_is_asked() {
    let mut bench = other(&["navidrome"]);
    bench.order.decide = None;
    assert!(asks(&bench));
}

#[test]
fn they_come_back_and_then_nothing_goes_by_itself() {
    let mut bench = other(&["navidrome"]);
    bench.sort().unwrap();
    let there = crate::note::holds(&bench.folders(), bench.order.album.id).unwrap();
    let correction = Correction {
        task: Uuid::new_v4(),
        album: bench.order.album.id,
        run: there.run,
        word: Word::PutBack,
    };
    let (folders, tagger) = (bench.folders(), Tagger::inside());
    let back = correct_on(&roomy(), correction, &folders, &tagger, today(), &|| true).unwrap();
    assert_eq!((back.binned, back.returned), (3, 2));
    assert_eq!(bench.names(&format!("music/{PLACE}")).len(), 2);

    bench.order.id = id(502);
    bench.deliver(THREE, 0..3);
    let before = everything(&bench, ALL);
    assert_eq!(kept(bench.sort()).why, WhyKept::NotAllowed);
    assert_eq!(everything(&bench, ALL), before);
}

#[test]
fn a_lost_connection_or_power_cut_loses_no_file() {
    at_every_step(|| other(&["navidrome"]), false, false);
}

#[test]
fn every_server_must_keep_what_members_have() {
    let renamed = |servers: &[&str]| {
        let bench = other(servers);
        let folder = bench.path("music").join(PLACE);
        fs::rename(folder.join("01 - One.flac"), folder.join("1 One.flac")).unwrap();
        bench
    };
    for servers in [
        &["navidrome"][..],
        &["jellyfin"],
        &["emby"],
        &["emby", "jellyfin", "navidrome"],
    ] {
        assert_eq!(why(&renamed(servers)), WhyKept::MembersLose, "{servers:?}");
    }
    for servers in [&["another"][..], &["navidrome", "another"]] {
        assert_eq!(why(&other(servers)), WhyKept::MembersLose, "{servers:?}");
    }
    assert_eq!(why(&other(&[])), WhyKept::NotAllowed);
}

#[test]
fn the_same_edition_goes_only_for_a_better_one() {
    let bench = tones(vec![short(1, TWO)], &lossless(), &lossless());
    assert_eq!(why(&bench), WhyKept::NoBetter);
}

/// An edition with tracks as long as the fixtures.
fn short(number: u128, titles: &[&str]) -> Edition {
    let mut short = edition(number, &[titles]);
    for track in &mut short.discs[0] {
        track.length_ms = Some(1_000);
    }
    short
}

/// The first two titles are there as `old`; `new` comes for them.
fn tones(editions: Vec<Edition>, old: &[(&str, Vec<u8>)], new: &[(&str, Vec<u8>)]) -> Bench {
    let mut bench = Bench::new(editions);
    bench.order.cover = None;
    bench.order.wishes.wanted = Some(id(1));
    for (name, bytes) in old {
        bench.put(name, bytes);
    }
    bench.sort().unwrap();
    forget(&bench);
    bench.order.wishes.wanted = None;
    bench.order.id = id(501);
    bench.order.decide = Some(vec!["navidrome".to_owned()]);
    for (name, bytes) in new {
        bench.put(name, bytes);
    }
    bench
}

fn lossy(name: &str) -> [(&'static str, Vec<u8>); 2] {
    let mp3 = name == "mp3";
    let names = if mp3 {
        ["01 - One.mp3", "02 - Second.mp3"]
    } else {
        ["01 - One.m4a", "02 - Second.m4a"]
    };
    names.map(|file| (file, fixture(&format!("tone.{name}"))))
}

fn lossless() -> [(&'static str, Vec<u8>); 2] {
    [
        ("01 - One.flac", flac_of(1_000, 1)),
        ("02 - Second.flac", flac_of(1_000, 2)),
    ]
}

#[test]
fn navidrome_knows_a_track_by_its_id() {
    let better = || tones(vec![short(1, TWO)], &lossy("mp3"), &lossless());
    let sorted = better().sort().unwrap();
    assert_eq!(sorted.replaced, ["01 - One.mp3", "02 - Second.mp3"]);
    for servers in [&["jellyfin"][..], &["emby"], &["jellyfin", "navidrome"]] {
        let mut bench = better();
        bench.order.decide = Some(servers.iter().map(|&s| s.to_owned()).collect());
        // Whether an MP3 is whole, this one says.
        assert_eq!(why(&bench), WhyKept::MembersLose, "{servers:?}");
    }
    let bench = better();
    retag(&bench, 0, |tags| tags.track = Some(id(77).to_string()));
    assert_eq!(why(&bench), WhyKept::MembersLose);
    // The album is known by its edition: these are of two.
    let bench = better();
    retag(&bench, 0, |tags| tags.release = Some(id(3).to_string()));
    assert!(asks(&bench));
}

#[test]
fn smaller_files_go_for_larger_ones_only_if_wanted() {
    let mut bench = tones(vec![short(1, TWO)], &lossy("mp3"), &lossless());
    bench.order.wishes.quality = Quality::Compact;
    assert_eq!(why(&bench), WhyKept::Worse);
}

#[test]
fn formats_nobody_measured_stay() {
    let bench = tones(vec![short(1, TWO)], &lossy("m4a"), &lossless());
    // Nor does that format tell whether all of it is there.
    assert!(asks(&bench));
    // As new files they fail for that reason already.
    let result = tones(vec![short(1, TWO)], &lossless(), &lossy("m4a")).sort();
    assert!(result.is_err(), "{result:?}");
}

#[test]
fn a_new_file_that_may_be_cut_off_replaces_none() {
    let unknown = |at: usize| {
        let mut files = lossy("mp3");
        // Without its first frame's numbers nobody can tell.
        let bytes = &mut files[at].1;
        let info = bytes.windows(4).position(|w| w == b"Info" || w == b"Xing");
        bytes[info.unwrap()..][..4].fill(0);
        files
    };
    let editions = || vec![short(1, TWO), short(2, THREE)];
    let third = || ("03 - Third Man.mp3", fixture("tone.mp3"));
    let with_third = |files: [(&'static str, Vec<u8>); 2]| {
        let mut files = files.to_vec();
        files.push(third());
        files
    };
    let bench = tones(editions(), &lossy("mp3"), &with_third(lossy("mp3")));
    assert_eq!(bench.sort().unwrap().replaced.len(), 2);
    let bench = tones(editions(), &lossy("mp3"), &with_third(unknown(0)));
    assert_eq!(why(&bench), WhyKept::Unsure);
    // Nor does an old one count as all of it.
    let mut bench = tones(editions(), &unknown(0), &with_third(lossy("mp3")));
    bench.order.decide = Some(Vec::new());
    assert!(asks(&bench));
}

#[test]
fn a_track_known_by_its_number_only_is_not_certain() {
    let eight = &[
        "One",
        "Second",
        "Third Man",
        "Fourth",
        "Five Alive",
        "Sixth",
        "Seven Up",
        "Eighth",
    ];
    let bench = bench(&eight[..7], eight, &["navidrome"]);
    assert_eq!(bench.sort().unwrap().replaced.len(), 7);
    let bench = self::bench(&eight[..7], eight, &["navidrome"]);
    let folder = bench.delivered();
    fs::rename(folder.join("04 - Fourth.flac"), folder.join("04.flac")).unwrap();
    let kept = kept(bench.sort());
    assert_eq!(kept.why, WhyKept::Unsure);
}

#[test]
fn emby_knows_a_track_by_its_names_too() {
    let changes: [fn(&mut Tags); 3] = [
        |tags| tags.title = Some("One (Remastered)".to_owned()),
        |tags| tags.album = Some("Album".to_owned()),
        |tags| tags.disc = None,
    ];
    for change in changes {
        let bench = other(&["emby"]);
        retag(&bench, 0, change);
        assert_eq!(why(&bench), WhyKept::MembersLose);
        let bench = other(&["jellyfin"]);
        retag(&bench, 0, change);
        assert_eq!(bench.sort().unwrap().replaced.len(), 2);
    }
}

#[test]
fn what_nobody_measured_is_a_loss() {
    let changes: [fn(&mut Tags); 2] = [
        |tags| tags.album_artist = Some("Band".to_owned()),
        |tags| tags.number = Some(7),
    ];
    for change in changes {
        let bench = other(&["navidrome"]);
        retag(&bench, 0, change);
        assert_eq!(why(&bench), WhyKept::MembersLose);
    }
    let result = bench_by(VARIOUS_ARTISTS, TWO, THREE, &["navidrome"]).sort();
    assert_eq!(kept(result).why, WhyKept::MembersLose);
}

#[test]
fn several_discs_are_not_measured() {
    let two = |number| edition(number, &[&["One"], &["Second"]]);
    let mut bench = Bench::new(vec![two(1)]);
    bench.order.cover = None;
    bench.put("1-01 - One.flac", &flac(length("One")));
    bench.put("2-01 - Second.flac", &flac(length("Second")));
    bench.sort().unwrap();
    forget(&bench);
    bench.order.album.editions.push(two(2));
    bench.order.wishes.wanted = Some(id(2));
    bench.order.id = id(501);
    bench.order.decide = Some(vec!["navidrome".to_owned()]);
    bench.put("1-01 - One.flac", &flac_of(length("One"), 1));
    bench.put("2-01 - Second.flac", &flac_of(length("Second"), 1));
    // The old edition is not the wanted one: it cannot stay by itself.
    assert!(asks(&bench));
}

#[test]
fn what_a_file_said_before_starr_counts_for_emby() {
    let placed = |servers: &[&str], title: &str| {
        let mut bench = other(servers);
        // As sorted by Starr, of files that said something themselves.
        fs::remove_dir_all(bench.path("music").join(PLACE)).unwrap();
        fs::remove_dir_all(bench.delivered()).unwrap();
        bench.order.decide = None;
        bench.order.wishes.wanted = Some(id(1));
        for (number, name) in (1..).zip(TWO) {
            let file = format!("{number:02} - {name}.flac");
            bench.put(&file, &flac(length(name)));
            let path = bench.delivered().join(file);
            let mut file = File::options().read(true).write(true).open(path).unwrap();
            let tags = Tags {
                title: Some(if number == 1 { title } else { name }.to_owned()),
                album: Some("The Album".to_owned()),
                album_artist: Some("The Band".to_owned()),
                number: Some(number),
                disc: Some(1),
                ..Tags::default()
            };
            tags::write(&mut file, &tags, None).unwrap();
        }
        bench.sort().unwrap();
        bench.order.wishes.wanted = None;
        bench.order.id = id(502);
        bench.order.decide = Some(servers.iter().map(|&s| s.to_owned()).collect());
        bench.deliver(THREE, 0..3);
        bench
    };
    assert_eq!(placed(&["emby"], "One").sort().unwrap().replaced.len(), 2);
    assert_eq!(why(&placed(&["emby"], "ONE")), WhyKept::MembersLose);
    assert!(placed(&["navidrome"], "ONE").sort().is_ok());
    // Not the file any more that Starr put there.
    let bench = placed(&["emby"], "One");
    retag(&bench, 0, |tags| tags.artist = Some("Somebody".to_owned()));
    assert_eq!(why(&bench), WhyKept::MembersLose);
}

#[test]
fn the_new_album_must_have_everything() {
    // Incomplete, but the old one is there with all its tracks.
    let mut bench = self::bench(THREE, SIX, &["navidrome"]);
    fs::remove_file(bench.delivered().join("06 - Sixth.flac")).unwrap();
    let kept = kept(bench.sort());
    assert_eq!(kept.why, WhyKept::Incomplete);
    assert_eq!((kept.release, kept.tracks, kept.fit), (id(2), 6, 5));
    bench.order.decide = None;
    assert!(bench.sort().is_err());
}

#[test]
fn an_old_track_the_new_edition_lacks() {
    let bench = bench(
        &["One", "Second", "Ninth"],
        &["One", "Second", "Third Man", "Fourth"],
        &["navidrome"],
    );
    // Track 3 is another recording there.
    retag(&bench, 2, |tags| tags.recording = Some(id(99).to_string()));
    assert_eq!(why(&bench), WhyKept::OtherTracks);
}

#[test]
fn no_track_gets_worse() {
    let better = |mut bytes: Vec<u8>| {
        // 24 bits a sample, not 16.
        let packed = (8_000_u64 << 44) | (23 << 36) | (u64::from(length("One")) * 8);
        bytes[18..26].copy_from_slice(&packed.to_be_bytes());
        bytes
    };
    let bench = other(&["navidrome"]);
    swap(&bench, 0, &better(flac(length("One"))), "flac");
    assert_eq!(why(&bench), WhyKept::Worse);
}

#[test]
fn small_files_wanted_cost_no_lossless_ones() {
    let mut bench = tones(vec![short(1, TWO)], &lossless(), &lossy("mp3"));
    bench.order.wishes.quality = Quality::Compact;
    assert_eq!(why(&bench), WhyKept::Worse);
}

#[test]
fn which_file_is_which_must_be_certain() {
    // No recording, one twice, another length, not known whether all is there.
    let bench = other(&["navidrome"]);
    retag(&bench, 0, |tags| tags.recording = None);
    assert_eq!(why(&bench), WhyKept::Unsure);

    let bench = other(&["navidrome"]);
    let folder = bench.path("music").join(PLACE);
    fs::copy(folder.join("01 - One.flac"), folder.join("One.flac")).unwrap();
    assert_eq!(why(&bench), WhyKept::Unsure);

    let bench = other(&["navidrome"]);
    swap(&bench, 0, &flac(length("One") - 4_000), "flac");
    assert_eq!(why(&bench), WhyKept::Unsure);

    // The new edition has a recording twice: which one is the old one?
    let mut bench = other(&["navidrome"]);
    let tracks = &mut bench.order.album.editions[1].discs[0];
    tracks[2].recording = tracks[0].recording;
    tracks[2].length_ms = tracks[0].length_ms;
    bench.put("03 - Third Man.flac", &flac_of(length("One"), 9));
    assert_eq!(why(&bench), WhyKept::Unsure);

    // More files than tracks: one was left out.
    let bench = other(&["navidrome"]);
    bench.put("bonus/01 - One.flac", &flac_of(length("One"), 9));
    let result = bench.sort();
    assert!(result.is_err(), "{result:?}");
}

/// Titles and lengths can be the same, as with mono and stereo.
#[test]
fn a_file_that_says_it_is_something_else_replaces_none() {
    let says = |bench: &Bench, change: &dyn Fn(&mut Tags)| {
        retag_at(&bench.delivered().join("01 - One.flac"), change);
    };
    let other_id = || Some(id(99).to_string());
    let changes: [&dyn Fn(&mut Tags); 3] = [
        &|tags| tags.recording = other_id(),
        &|tags| tags.track = other_id(),
        &|tags| tags.release = other_id(),
    ];
    for change in changes {
        let bench = other(&["navidrome"]);
        says(&bench, change);
        assert_eq!(why(&bench), WhyKept::Unsure);
    }

    // The files name nothing, and there may be editions nobody compared.
    let mut bench = other(&["navidrome"]);
    bench.order.album.complete = false;
    assert_eq!(why(&bench), WhyKept::Unsure);

    // The files name nothing, and an edition with other recordings fits too.
    let mut bench = other(&["navidrome"]);
    let mut mono = bench.order.album.editions[1].clone();
    mono.id = id(3);
    for (track, n) in mono.discs[0].iter_mut().zip(300..) {
        (track.id, track.recording) = (id(n), id(n + 50));
    }
    let recordings: Vec<_> = bench.order.album.editions[1].discs[0]
        .iter()
        .map(|track| track.recording.to_string())
        .collect();
    bench.order.album.editions.push(mono);
    assert_eq!(why(&bench), WhyKept::Unsure);
    for (file, recording) in bench.names("incoming/500").iter().zip(recordings) {
        retag_at(&bench.delivered().join(file), |tags| {
            tags.recording = Some(recording.clone());
        });
    }
    assert_eq!(bench.sort().unwrap().replaced.len(), 2);
}

#[test]
fn mono_does_not_replace_stereo() {
    let bench = other(&["navidrome"]);
    let mut stereo = flac(length("One"));
    // The number of channels, less one, in the header.
    stereo[20] ^= 0b10;
    swap(&bench, 0, &stereo, "flac");
    assert_eq!(why(&bench), WhyKept::Unsure);
}

/// What an admin chose is theirs to replace.
#[test]
fn nothing_goes_by_itself_once_an_edition_was_chosen() {
    let mut bench = tones(vec![short(1, TWO)], &lossy("mp3"), &lossless());
    bench.order.wishes.wanted = Some(id(1));
    assert_eq!(why(&bench), WhyKept::NotAllowed);
}

#[test]
fn only_a_complete_known_edition_stays_by_itself() {
    // The new one is worse, so that only the old ones could stay.
    let lossy_name = |bench: &Bench| {
        let folder = bench.path("music").join(PLACE);
        fs::rename(folder.join("01 - One.flac"), folder.join("1 One.flac")).unwrap();
    };
    let bench = other(&["navidrome"]);
    lossy_name(&bench);
    fs::remove_file(bench.path("music").join(PLACE).join("02 - Second.flac")).unwrap();
    assert!(asks(&bench));

    // Much shorter than the track.
    let bench = other(&["navidrome"]);
    swap(&bench, 0, &flac(length("One") - 13_000), "flac");
    assert!(asks(&bench));

    // An edition nobody knows, and one an admin does not want.
    let mut bench = other(&["navidrome"]);
    lossy_name(&bench);
    bench.order.album.editions.remove(0);
    assert!(asks(&bench));
    let mut bench = other(&["navidrome"]);
    lossy_name(&bench);
    bench.order.wishes.wanted = Some(id(2));
    assert!(asks(&bench));
}

#[test]
fn all_that_is_set_aside_has_a_checksum() {
    let bench = other(&[]);
    let mut seen = Vec::new();
    let result = sort_on(
        &roomy(),
        &bench.order,
        &bench.folders(),
        &Tagger::inside(),
        today(),
        &|| true,
        &mut seen,
    );
    assert_eq!(kept(result).old.len(), 2);
    assert!(seen.len() == 3 && seen.iter().all(|file| file.audio.is_some()));
}

#[test]
fn a_note_nobody_can_read_forbids_it() {
    let bench = other(&["navidrome"]);
    let notes = bench.path("music").join(WORKSHOP).join("albums");
    fs::create_dir_all(&notes).unwrap();
    fs::write(notes.join(format!("{}.json", bench.order.album.id)), "{").unwrap();
    assert_eq!(why(&bench), WhyKept::Unsure);
}

#[test]
fn what_changes_at_the_last_moment_stays() {
    let bench = other(&["navidrome"]);
    let before = everything(&bench, ALL);
    let last = |still: &dyn Fn() -> bool| {
        sort_on(
            &roomy(),
            &bench.order,
            &bench.folders(),
            &Tagger::inside(),
            today(),
            still,
            &mut Vec::new(),
        )
    };
    // A server came, or an admin said something.
    let result = last(&|| false);
    assert!(matches!(result, Err(Problem::Withdrawn)), "{result:?}");
    assert_eq!(everything(&bench, ALL), before);
}

/// Until Starr is asked for the last time, a change of an old file stops it
/// all; after that, the file is at least not lost.
#[test]
fn an_old_file_that_changes_meanwhile_is_not_replaced() {
    let mut stopped = 0;
    for at in 0.. {
        let bench = Rc::new(other(&["navidrome"]));
        let before = everything(&bench, ALL);
        let (mut disk, steps) = (roomy(), Rc::new(Cell::new(0)));
        let (asked, early) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
        // The last one: the others would have gone already.
        let path = bench.path("music").join(PLACE).join("02 - Second.flac");
        let (count, has_asked, is_early) =
            (Rc::clone(&steps), Rc::clone(&asked), Rc::clone(&early));
        disk.before = Box::new(move || {
            count.set(count.get() + 1);
            if count.get() == at + 1 && path.exists() {
                // Nothing the plan would show.
                retag_at(&path, |tags| tags.artist = Some("Somebody".to_owned()));
                is_early.set(!has_asked.get());
            }
            Ok(())
        });
        let result = sort_on(
            &disk,
            &bench.order,
            &bench.folders(),
            &Tagger::inside(),
            today(),
            &|| {
                asked.set(true);
                true
            },
            &mut Vec::new(),
        );
        if steps.get() <= at {
            break;
        }
        assert!(all_there(&bench, &before), "step {at}");
        if early.get() && result.is_err() {
            let changed = matches!(result, Err(Problem::StillWriting { .. }));
            assert!(changed, "step {at}: {result:?}");
            assert_eq!(bench.names(&format!("music/{PLACE}")).len(), 2);
            assert_eq!(bench.names("bin/starr-bin"), [""; 0]);
            stopped += 1;
        } else if early.get() {
            // Before anything was read, it is just another old file.
            assert!(stopped == 0, "step {at}: {result:?}");
        }
    }
    assert!(stopped > 5, "only {stopped} steps");
}
