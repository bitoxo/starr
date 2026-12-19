#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Write};
use std::sync::atomic::{AtomicU32, Ordering};

use chrono::TimeDelta;
use serde_json::json;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::*;

fn now() -> DateTime<Utc> {
    "2026-11-01T12:00:00Z".parse().unwrap()
}

/// An open file with `bytes` that is gone when closed.
fn file(bytes: &[u8]) -> File {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("starr-spotify-{}-{n}", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let file = File::open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    file
}

/// An archive of files with name and content.
pub(crate) fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(content).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// An entry with every field Spotify writes, invented throughout.
pub(crate) fn entry(ended: &str, ms: u64, title: &str) -> Value {
    json!({
        "ts": ended,
        "username": "nobody",
        "platform": "Placeholder OS 1.0",
        "ms_played": ms,
        "conn_country": "ZZ",
        "ip_addr": "192.0.2.1",
        "user_agent_decrypted": null,
        "master_metadata_track_name": title,
        "master_metadata_album_artist_name": "The Placeholders",
        "master_metadata_album_album_name": "Lorem Ipsum",
        "spotify_track_uri": "spotify:track:0000000000000000000000",
        "episode_name": null,
        "episode_show_name": null,
        "spotify_episode_uri": null,
        "audiobook_title": null,
        "audiobook_uri": null,
        "reason_start": "trackdone",
        "reason_end": "trackdone",
        "shuffle": false,
        "skipped": false,
        "offline": false,
        "offline_timestamp": 1_600_000_000,
        "incognito_mode": false
    })
}

/// [`entry`] with other values in some fields.
fn entry_with(changes: &Value) -> Value {
    let mut entry = entry("2020-05-01T10:00:00Z", 200_000, "Blank Page");
    for (key, value) in changes.as_object().unwrap() {
        entry[key] = value.clone();
    }
    entry
}

fn podcast() -> Value {
    entry_with(&json!({
        "master_metadata_track_name": null,
        "master_metadata_album_artist_name": null,
        "master_metadata_album_album_name": null,
        "spotify_track_uri": null,
        "episode_name": "Episode 1",
        "episode_show_name": "Sample Talk",
        "spotify_episode_uri": "spotify:episode:0"
    }))
}

fn account_data() -> Value {
    json!([{ "endTime": "2026-01-01 10:00", "artistName": "The Placeholders",
             "trackName": "Blank Page", "msPlayed": 200_000 }])
}

fn bytes(value: &Value) -> Vec<u8> {
    value.to_string().into_bytes()
}

fn plays(content: &[u8]) -> Result<(Vec<SpotifyPlay>, LeftOut), ReadError> {
    let mut plays = Vec::new();
    let left_out = read(file(content), now(), &mut |play| {
        plays.push(play);
        true
    })?;
    Ok((plays, left_out))
}

fn error(content: &[u8]) -> ReadError {
    check(file(content), now()).unwrap_err()
}

macro_rules! assert_error {
    ($content:expr, $error:pat) => {
        let error = error($content);
        assert!(matches!(error, $error), "{error:?}");
    };
}

#[test]
fn a_play_starts_where_the_stream_ended_minus_what_was_heard() {
    let one = entry("2020-05-01T10:03:20Z", 200_500, "  Blank Page ");
    let (plays, left_out) = plays(&bytes(&json!([one]))).unwrap();
    assert_eq!(left_out, LeftOut::default());
    assert_eq!(
        plays,
        [SpotifyPlay {
            played_at: "2020-05-01T09:59:59Z".parse().unwrap(),
            ms_heard: 200_500,
            skipped: Some(false),
            artist: "The Placeholders".into(),
            title: "Blank Page".into(),
            album: Some("Lorem Ipsum".into()),
        }]
    );
    assert!(!format!("{plays:?}").contains("Blank"));
}

#[test]
fn the_archive_is_read_by_what_is_in_its_files() {
    let first = json!([entry("2012-01-01T00:10:00Z", 60_000, "Track 1"), podcast()]);
    let second = json!([entry("2026-10-01T00:00:00Z", 29_999, "Track 2")]);
    let old_name = json!([entry("2019-01-01T00:00:00Z", 30_000, "Track 3")]);
    let zip = archive(&[
        ("Spotify Extended Streaming History/ReadMe.pdf", b"%PDF-1.7"),
        (
            "Spotify Extended Streaming History/Streaming_History_Audio_2012_0.json",
            &bytes(&first),
        ),
        ("../../etc/renamed.JSON", &bytes(&second)),
        ("endsong_0.json", &bytes(&old_name)),
        // None of these is read: not JSON by name, or not part of the export.
        ("nested.zip", &archive(&[("a.json", b"broken")])),
        ("__MACOSX/._endsong_0.json", b"\0\x05\x16\x07"),
        ("Other.json", br#"{"some": ["thing", {"else": 1}]}"#),
        (
            "Numbers.json",
            br#"[1, -1, 0.5, "a", null, true, [[]], {}]"#,
        ),
        ("Empty.json", b"[]"),
        // Beside the real thing the one-year history is ignored.
        ("StreamingHistory_music_0.json", &bytes(&account_data())),
    ]);
    assert_eq!(
        check(file(&zip), now()).unwrap(),
        PlaySummary {
            plays: 3,
            short_plays: 1,
            first_played_at: Some("2012-01-01T00:09:00Z".parse().unwrap()),
            last_played_at: Some("2026-09-30T23:59:30Z".parse().unwrap()),
            left_out: LeftOut {
                not_music: 1,
                ..LeftOut::default()
            },
        }
    );
}

#[test]
fn loose_files_come_one_after_the_other() {
    let file_with = |title| bytes(&json!([entry("2020-05-01T10:00:00Z", 60_000, title)]));
    for between in ["", "\n", "\r\n \u{feff}"] {
        let both = [file_with("A"), between.into(), file_with("B")].concat();
        let (plays, _) = plays(&both).unwrap();
        let titles: Vec<_> = plays.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["A", "B"]);
    }
}

#[test]
fn every_entry_left_out_is_counted_under_one_reason() {
    let long = "x".repeat(501);
    let entries = json!([
        entry_with(&json!({ "incognito_mode": true, "ms_played": 0 })),
        podcast(),
        entry_with(&json!({ "ms_played": 0 })),
        // Incomplete: time, artist or title unusable.
        entry_with(&json!({ "ts": "yesterday" })),
        entry_with(&json!({ "ts": 1_588_327_200 })),
        entry_with(&json!({ "ts": "1970-01-01T00:00:00Z" })),
        entry_with(&json!({ "ts": "2036-01-01T00:00:00Z" })),
        entry_with(&json!({ "ts": null })),
        entry_with(&json!({ "ms_played": -5 })),
        entry_with(&json!({ "ms_played": "200" })),
        entry_with(&json!({ "ms_played": 5_000_000_000_u64 })),
        entry_with(&json!({ "master_metadata_track_name": " " })),
        entry_with(&json!({ "master_metadata_track_name": null })),
        entry_with(&json!({ "master_metadata_album_artist_name": null })),
        entry_with(&json!({ "master_metadata_album_artist_name": long })),
        {},
        "not an object",
    ]);
    let (plays, left_out) = plays(&bytes(&entries)).unwrap();
    assert_eq!(plays.len(), 0);
    assert_eq!(
        left_out,
        LeftOut {
            private_session: 1,
            not_music: 1,
            not_heard: 1,
            incomplete: 14,
        }
    );
    assert_error!(&bytes(&entries), ReadError::Empty);
}

#[test]
fn missing_and_unknown_fields_are_no_obstacle() {
    let long = "x".repeat(501);
    let entries = json!([
        { "ts": "2020-05-01T10:00:00Z", "ms_played": 1000,
          "master_metadata_track_name": "A", "master_metadata_album_artist_name": "B" },
        { "ts": "2020-05-01 10:00:00", "ms_played": 1000, "something_new": [{ "a": [1] }],
          "master_metadata_track_name": "A", "master_metadata_album_artist_name": "B",
          "master_metadata_album_album_name": long, "incognito_mode": null },
        { "ts": "2020-05-01 10:00:00 UTC", "ms_played": 1000,
          "master_metadata_track_name": "A", "master_metadata_album_artist_name": "B",
          "master_metadata_album_album_name": 7 },
    ]);
    let (plays, left_out) = plays(&bytes(&entries)).unwrap();
    assert_eq!(left_out, LeftOut::default());
    assert_eq!(plays.len(), 3);
    for play in plays {
        assert_eq!(play.album, None);
        assert_eq!(play.played_at.to_rfc3339(), "2020-05-01T09:59:59+00:00");
    }
}

#[test]
fn the_account_data_package_is_told_apart() {
    let history = bytes(&account_data());
    let podcasts = json!([{ "endTime": "2026-01-01 10:00", "podcastName": "Sample Talk",
                            "episodeName": "Episode 1", "msPlayed": 5 }]);
    let zip = archive(&[
        (
            "Spotify Account Data/Userdata.json",
            br#"{"username": "nobody"}"#,
        ),
        (
            "Spotify Account Data/StreamingHistory_music_0.json",
            &history,
        ),
    ]);
    let loose = [br#"{"username": "nobody"}"#.to_vec(), history.clone()].concat();
    for content in [zip, loose, history, bytes(&podcasts)] {
        assert_error!(&content, ReadError::WrongPackage);
    }
}

#[test]
fn anything_else_is_unreadable() {
    let good = bytes(&json!([entry("2020-05-01T10:00:00Z", 60_000, "A")]));
    let zip = archive(&[("endsong_0.json", &good)]);
    let mut damaged = archive(&[("endsong_0.json", &good.repeat(50))]);
    let middle = damaged.len() / 3;
    damaged[middle..middle + 8].fill(0xFF);
    for content in [
        &b""[..],
        b"PK",
        b"PK\x03\x04 and then nothing of the kind",
        b"%PDF-1.7",
        b"[",
        b"[]",
        b"{}",
        b"null",
        br#"[{"name": "x"}]"#,
        &good[..good.len() - 1],
        &[&good[..], b"garbage"].concat(),
        &zip[..zip.len() - 1],
        &zip[..zip.len() / 2],
        &damaged,
        &archive(&[]),
        &archive(&[("picture.png", b"x")]),
        &archive(&[("endsong_0.json", &good[..good.len() / 2])]),
        &archive(&[("nested.zip", &zip)]),
    ] {
        assert_error!(content, ReadError::Unreadable);
    }
}

#[test]
fn an_encrypted_archive_is_refused() {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("endsong_0.json", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"[]").unwrap();
    let mut zip = zip.finish().unwrap().into_inner();
    // Bit 0 of the flags, in the file's own header and in the list.
    zip[6] |= 1;
    let list = zip.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    zip[list + 8] |= 1;
    assert_error!(&zip, ReadError::Encrypted);
}

#[test]
fn unpacked_size_is_counted_not_believed() {
    let good = bytes(&json!([entry("2020-05-01T10:00:00Z", 60_000, "A")]));
    let mut content = good.clone();
    content.extend(std::iter::repeat_n(b' ', 3_000_000));
    let mut zip = archive(&[("endsong_0.json", &content)]);
    assert!(zip.len() < 10_000);
    let read = |content: &[u8]| read_within(file(content), now(), &mut |_| true, 2_000_000);
    for content in [&zip, &content] {
        let result = read(content);
        assert!(matches!(result, Err(ReadError::TooLarge)), "{result:?}");
    }
    // An archive that claims a tiny size gets no further.
    for (signature, offset) in [(b"PK\x03\x04", 22), (b"PK\x01\x02", 24)] {
        let header = zip.windows(4).position(|w| w == signature).unwrap();
        zip[header + offset..header + offset + 4].copy_from_slice(&9_u32.to_le_bytes());
    }
    assert!(read(&zip).is_err());
    // The limit is for all files together.
    let half = vec![b' '; 1_100_000];
    let result = read(&archive(&[("a.json", &half), ("b.json", &half)]));
    assert!(matches!(result, Err(ReadError::TooLarge)), "{result:?}");
}

#[test]
fn skipped_is_what_the_file_says_and_never_a_guess() {
    let mut without = entry("2020-05-01T10:00:00Z", 4_000, "Blank Page");
    without.as_object_mut().unwrap().remove("skipped");
    let file = json!([
        entry_with(&json!({ "skipped": true })),
        entry_with(&json!({ "skipped": false, "ms_played": 4_000 })),
        entry_with(&json!({ "skipped": null, "ms_played": 4_000 })),
        entry_with(&json!({ "skipped": "trackdone" })),
        without
    ]);
    let (plays, _) = plays(&bytes(&file)).unwrap();
    let skipped: Vec<_> = plays.iter().map(|play| play.skipped).collect();
    assert_eq!(skipped, [Some(true), Some(false), None, None, None]);
}

#[test]
fn files_sharing_their_bytes_are_not_read_over_and_over() {
    const FILES: u16 = 500;
    // 300 kB that unpack to nothing but one space.
    let mut data = [0_u8, 0, 0, 0xFF, 0xFF].repeat(60_000);
    data.extend([1, 1, 0, 0xFE, 0xFF, b' ']);
    let int = |n: usize| u32::try_from(n).unwrap().to_le_bytes();
    // Flags, method 8, time, date; CRC-32 of a space, sizes; name's length.
    let mut header = vec![0x14, 0, 0, 0, 8, 0, 0, 0, 0x21, 0];
    header.extend(0xE96C_CF45_u32.to_le_bytes());
    header.extend([int(data.len()), int(1)].concat());
    header.extend([8, 0, 0, 0]);
    let mut zip = [&b"PK\x03\x04"[..], &header, b"000.json", &data].concat();
    let list = zip.len();
    for i in 0..FILES {
        zip.extend(b"PK\x01\x02\x14\0");
        zip.extend(&header);
        zip.extend([0; 14]);
        zip.extend(format!("{i:03}.json").as_bytes());
    }
    let end = [int(zip.len() - list), int(list)].concat();
    zip.extend(b"PK\x05\x06\0\0\0\0");
    zip.extend([FILES.to_le_bytes(); 2].concat());
    zip.extend(end);
    zip.extend([0, 0]);

    let mut archive = ZipArchive::new(Cursor::new(&zip)).unwrap();
    assert_eq!(archive.len(), usize::from(FILES));
    let content = io::read_to_string(archive.by_index(7).unwrap()).unwrap();
    assert_eq!(content, " ", "each is a good file");
    let limits = Limits {
        json_left: Cell::new(MAX_JSON_BYTES),
        value_left: Cell::new(0),
        too_large: Cell::new(false),
    };
    let mut on_play = |_| true;
    let mut history = History {
        now: now(),
        on_play: &mut on_play,
        left_out: LeftOut::default(),
        extended: false,
        account_data: false,
        stopped: false,
    };
    let result = read_archive(file(&zip), &limits, &mut history);
    assert!(matches!(result, Err(ReadError::Unreadable)), "{result:?}");
}

#[test]
fn one_huge_value_is_not_kept_in_memory() {
    let mut huge = entry("2020-05-01T10:00:00Z", 60_000, "A");
    huge["master_metadata_track_name"] = json!("x".repeat(MAX_ENTRY_BYTES));
    assert_error!(&bytes(&json!([huge])), ReadError::Unreadable);
    // An unknown field is skipped, but counts too.
    let mut huge = entry("2020-05-01T10:00:00Z", 60_000, "A");
    huge["other"] = json!("x".repeat(MAX_ENTRY_BYTES));
    assert_error!(&bytes(&json!([huge])), ReadError::Unreadable);
    assert_error!(&vec![b'['; 2 * MAX_ENTRY_BYTES], ReadError::Unreadable);
    let nested = [br#"{"a":"#.to_vec(), vec![b'['; MAX_OTHER_BYTES]].concat();
    assert_error!(&nested, ReadError::Unreadable);
}

#[test]
fn an_archive_with_too_many_files_is_refused() {
    let names: Vec<String> = (0..=MAX_ARCHIVE_FILES)
        .map(|i| format!("{i}.txt"))
        .collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
    assert_error!(&archive(&files), ReadError::TooLarge);
    // Few files, but a list that would fill the memory.
    let names: Vec<String> = (0..100)
        .map(|i| format!("{i}{}", "x".repeat(60_000)))
        .collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
    assert_error!(&archive(&files), ReadError::Unreadable);
}

#[test]
fn an_archive_claiming_countless_files_is_refused_before_reserving_memory() {
    // A Zip64 list that claims 2^40 files, as `zip` would believe it.
    let mut zip = b"PK\x03\x04".to_vec();
    let at = zip.len() as u64;
    let count = 1_u64 << 40;
    zip.extend(b"PK\x06\x06");
    zip.extend(44_u64.to_le_bytes());
    zip.extend([45, 0, 45, 0]);
    zip.extend([0; 8]);
    for value in [count, count, count * 46, 0] {
        zip.extend(value.to_le_bytes());
    }
    zip.extend(b"PK\x06\x07");
    zip.extend(0_u32.to_le_bytes());
    zip.extend(at.to_le_bytes());
    zip.extend(1_u32.to_le_bytes());
    zip.extend(b"PK\x05\x06");
    zip.extend([0; 4]);
    zip.extend([0xFF; 12]);
    zip.extend([0; 2]);
    assert!(has_zip64_list(&mut file(&zip)).unwrap());
    // With the longest comment behind it, too.
    let end = zip.len();
    zip[end - 2..].fill(0xFF);
    zip.extend(vec![b' '; 0xFFFF]);
    assert!(has_zip64_list(&mut file(&zip)).unwrap());
    assert_error!(&zip, ReadError::Unreadable);
}

#[test]
fn reading_stops_when_the_receiver_wants_no_more() {
    let entries: Vec<Value> = (0..5)
        .map(|i| {
            let ended = now() - TimeDelta::days(i);
            entry(&ended.to_rfc3339(), 60_000, "A")
        })
        .collect();
    let mut seen = 0;
    let result = read(file(&bytes(&json!(entries))), now(), &mut |_| {
        seen += 1;
        seen < 2
    });
    assert!(matches!(result, Err(ReadError::Stopped)), "{result:?}");
    assert_eq!(seen, 2);
}
