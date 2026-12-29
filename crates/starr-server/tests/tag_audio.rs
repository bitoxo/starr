//! `starr tag-audio`, the child process of the sorter, run as the real
//! binary.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use starr_sort::album::{Album, Credit, Edition, Track};
use starr_sort::choose::Wishes;
use starr_sort::report::{BadFile, BadReason};
use starr_sort::{Folders, Order, Problem, Tagger, confirm, set_up, sort};
use uuid::Uuid;

const STARR: &str = env!("CARGO_BIN_EXE_starr");
/// Four seconds each.
const TONES: [&str; 4] = ["tone.flac", "tone.mp3", "tone.m4a", "tone.ogg"];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../starr-audio/tests/fixtures")
        .join(name)
}

fn read(file: File) -> Output {
    Command::new(STARR)
        .args(["tag-audio", "read"])
        .env_clear()
        // Neither would let any other command start.
        .env("STARR_DATA_DIR", "/dev/null/nowhere")
        .env("STARR_PORT", "not a port")
        .stdin(Stdio::from(file))
        .output()
        .unwrap()
}

#[test]
fn reads_one_file() {
    let output = read(File::open(fixture("tone.mp3")).unwrap());
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let facts: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(facts["format"], "mp3");
    assert_eq!(output.stderr, b"");

    let output = read(File::open("/dev/null").unwrap());
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert_eq!(output.stdout, b"");
}

/// From the delivery to the finished album, with the limits the child gets.
#[test]
fn sorts_an_album_with_the_real_child() {
    let dir = std::env::temp_dir().join(format!("starr-tag-audio-{}", Uuid::new_v4()));
    let folders = Folders {
        incoming: dir.join("incoming"),
        music: dir.join("music"),
        bin: dir.join("bin"),
    };
    let delivered = folders.incoming.join("1");
    fs::create_dir_all(&delivered).unwrap();
    fs::create_dir_all(&folders.music).unwrap();
    fs::create_dir_all(&folders.bin).unwrap();
    set_up(&folders).unwrap();
    let mut tracks = Vec::new();
    for (position, tone) in (1_u32..).zip(TONES) {
        // The MP3 says its title in a tag; the others only in their names.
        let title = match position {
            2 => "Tone".to_owned(),
            _ => format!("Tone {position}x"),
        };
        let name = format!("0{position} - {}", tone.replace("tone", &title));
        fs::copy(fixture(tone), delivered.join(name)).unwrap();
        tracks.push(Track {
            id: Uuid::from_u128(u128::from(position)),
            recording: Uuid::from_u128(100 + u128::from(position)),
            position,
            title,
            length_ms: None,
            artists: Vec::new(),
        });
    }
    let mut order = Order {
        rejected: Vec::new(),
        only: None,
        instead: None,
        decide: None,
        id: Uuid::from_u128(1),
        folder: "1".to_owned(),
        delivery: String::new(),
        album: Album {
            complete: true,
            id: Uuid::from_u128(2),
            title: "Tones".to_owned(),
            artists: vec![Credit {
                id: Uuid::from_u128(3),
                name: "Nobody".to_owned(),
                join: String::new(),
            }],
            types: vec!["Album".to_owned()],
            first_release: "2020-02".parse().ok(),
            editions: vec![Edition {
                id: Uuid::from_u128(4),
                date: None,
                official: true,
                discs: vec![tracks],
            }],
        },
        wishes: Wishes::default(),
        cover: Some(fs::read(cover()).unwrap()),
        replace: None,
        look: None,
    };
    let tagger = Tagger::new(STARR.into());
    let today = "2026-12-27".parse().unwrap();
    let sorted = sort(&order, &folders, &tagger, today, &|| true, &mut Vec::new()).unwrap();
    assert_eq!(
        (sorted.there, sorted.folder.as_str()),
        (4, "Nobody/Tones (2020)")
    );
    let album = folders.music.join(&sorted.folder);
    let output = read(File::open(album.join("03 - Tone 3x.m4a")).unwrap());
    let facts: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        facts["tags"]["release"],
        order.album.editions[0].id.to_string()
    );
    assert!(album.join("cover.png").exists());

    confirm(&folders, order.id).unwrap();

    // A file that is no audio is named; the child tells no more.
    order.album.id = Uuid::from_u128(5);
    fs::create_dir_all(&delivered).unwrap();
    fs::write(delivered.join("1.mp3"), "<!doctype html>").unwrap();
    let files = vec![BadFile {
        path: "1.mp3".to_owned(),
        reason: BadReason::Damaged,
    }];
    let result = sort(&order, &folders, &tagger, today, &|| true, &mut Vec::new());
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(result, Err(Problem::Unreadable { files }));
}

fn cover() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../starr-sort/tests/fixtures/cover.png")
}
