use super::*;
use crate::choose::Sure;
use crate::tags::{FileFacts, Format, Sound};
use crate::testing::{Random, album, edition};

fn file(path: &str, tags: Tags) -> AudioFile {
    AudioFile {
        path: path.to_owned(),
        facts: FileFacts {
            format: Format::Mp3,
            sound: Sound {
                length_ms: 1000,
                sample_rate: None,
                bit_depth: None,
                channels: None,
            },
            tags,
            cover: None,
            whole: true,
            bitrate: None,
        },
    }
}

/// Files and fit of a delivery with every track.
fn whole(edition: &Edition) -> (Vec<AudioFile>, Fit) {
    let count = edition.tracks().count();
    let files = (0..count)
        .map(|n| file(&format!("{n}.mp3"), Tags::default()))
        .collect();
    let fit = Fit {
        release: edition.id,
        sure: Sure::Titles,
        tracks: (0..count).map(|n| (n, n)).collect(),
        spare: Vec::new(),
        missing: Vec::new(),
        decisions: Vec::new(),
    };
    (files, fit)
}

fn new_folder() -> Shelf {
    Shelf {
        folder: "A/B".to_owned(),
        ..Shelf::default()
    }
}

#[test]
fn every_step_is_listed() {
    let edition = edition(1, &[&["One", "Two"], &["Three"]]);
    let album = album(vec![edition.clone()]);
    let (files, fit) = whole(&edition);
    let plan = plan(&album, &edition, &fit, &files, &new_folder(), false, true).unwrap();
    assert!(plan.whole && plan.cover_file && plan.result.replaced.is_empty());
    let steps: Vec<_> = plan
        .files
        .iter()
        .map(|f| (f.file, f.name.as_str()))
        .collect();
    let expected = [
        (0, "1-01 - One.mp3"),
        (1, "1-02 - Two.mp3"),
        (2, "2-01 - Three.mp3"),
    ];
    assert_eq!(steps, expected);
    let tags = &plan.files[2].tags;
    assert_eq!((tags.number, tags.total), (Some(1), Some(1)));
    assert_eq!((tags.disc, tags.discs), (Some(2), Some(2)));
}

/// Something else in the folder has the name, in other letters.
#[test]
fn a_name_that_is_taken() {
    let edition = edition(1, &[&["One", "Two"]]);
    let album = album(vec![edition.clone()]);
    let (files, fit) = whole(&edition);
    let shelf = Shelf {
        exists: true,
        names: vec!["02 - TWO.mp3".to_owned(), "Folder.JPG".to_owned()],
        covers: vec!["Folder.JPG".to_owned()],
        ..new_folder()
    };
    let path = "A/B/02 - Two.mp3".to_owned();
    assert_eq!(
        plan(&album, &edition, &fit, &files, &shelf, false, true),
        Err(Problem::NameTaken { path })
    );
    let names = vec!["Folder.JPG".to_owned()];
    let shelf = Shelf { names, ..shelf };
    let plan = plan(&album, &edition, &fit, &files, &shelf, false, true).unwrap();
    assert!(!plan.whole && !plan.cover_file);
}

/// Whatever the titles are, no two files get the same name, also where case
/// does not count.
#[test]
fn names_never_collide() {
    const PARTS: &[&str] = &[
        "a", "A", "é", "e\u{301}", "/", ".", " ", "ß", "SS", "\0", "漢",
    ];
    let mut random = Random::new(5);
    for _ in 0..500 {
        let titles: Vec<String> = (0..=random.below(30))
            .map(|_| {
                (0..random.below(90))
                    .map(|_| PARTS[random.below(PARTS.len())])
                    .collect()
            })
            .collect();
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        let (first, second) = titles.split_at(titles.len() / 2);
        let edition = edition(1, &[first, second]);
        let album = album(vec![edition.clone()]);
        let (files, fit) = whole(&edition);
        let plan = plan(&album, &edition, &fit, &files, &new_folder(), false, false).unwrap();
        let names: HashSet<String> = plan.files.iter().map(|f| key(&f.name)).collect();
        assert_eq!(names.len(), files.len());
        assert!(plan.files.iter().all(|f| !f.name.contains(['/', '\0'])));
    }
}

#[test]
fn a_track_has_a_disc_only_where_there_are_several() {
    for (edition, disc) in [
        (edition(1, &[&["One", "Two"]]), None),
        (edition(1, &[&["One"], &["Two"]]), Some(2)),
    ] {
        let tracks: Vec<_> = edition.tracks().collect();
        let missing = missing(&edition, &tracks, &HashSet::from([0]));
        assert_eq!((missing.len(), missing[0].disc), (1, disc));
    }
}
