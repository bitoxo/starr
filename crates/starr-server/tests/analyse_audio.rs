//! `starr analyse-audio`, run as the real binary with an empty environment.
#![allow(clippy::unwrap_used)]

use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../starr-audio/tests/fixtures")
        .join(name)
}

fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_starr"));
    command.arg("analyse-audio").env_clear();
    command
}

fn piped(input: &[u8]) -> Output {
    let mut child = command()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The child may stop reading early, which breaks the pipe.
    let _ = child.stdin.take().unwrap().write_all(input);
    child.wait_with_output().unwrap()
}

#[test]
fn prints_one_json_object() {
    let output = piped(&std::fs::read(fixture("tone.mp3")).unwrap());
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["analysis"]["key"]["tonic"], 9, "{json}");
    assert_eq!(json["vector"]["pooled"].as_array().unwrap().len(), 1506);
    assert_eq!(output.stderr, b"", "{output:?}");
}

/// Every process prepares the model anew.
#[test]
fn every_process_gives_the_same_answer() {
    let tone = std::fs::read(fixture("tone.flac")).unwrap();
    let first = piped(&tone);
    assert_eq!(first.status.code(), Some(0), "{first:?}");
    for _ in 0..3 {
        assert_eq!(piped(&tone).stdout, first.stdout);
    }
}

/// No configuration, database or key: a data directory that cannot exist
/// and an invalid port would stop every other command.
#[test]
fn loads_no_configuration_and_writes_no_file() {
    let dir = std::env::temp_dir().join(format!("starr-analyse-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let output = command()
        .current_dir(&dir)
        .env("STARR_DATA_DIR", "/dev/null/nowhere")
        .env("STARR_PORT", "not a port")
        .stdin(File::open(fixture("tone.flac")).unwrap())
        .output()
        .unwrap();
    let left = std::fs::read_dir(&dir).unwrap().count();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(left, 0);
}

#[test]
fn unreadable_audio_has_its_own_exit_code() {
    for input in [&b""[..], b"<!doctype html><title>Not found</title>"] {
        let output = piped(input);
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        assert_eq!(output.stdout, b"", "{output:?}");
        let message = String::from_utf8(output.stderr).unwrap();
        assert!(message.starts_with("unreadable audio: "), "{message}");
    }
}

/// A redirected file can be searched, a pipe cannot.
#[test]
fn an_mp4_with_its_index_at_the_end_works_as_a_file() {
    let path = fixture("tone-index-last.m4a");
    let output = command()
        .stdin(File::open(&path).unwrap())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(piped(&std::fs::read(path).unwrap()).status.code(), Some(4));
}
