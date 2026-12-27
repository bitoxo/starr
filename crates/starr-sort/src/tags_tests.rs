use std::fs::OpenOptions;
use std::io::Write;

use lofty::tag::TagExt;

use super::*;
use crate::testing::{TempDir, cover, fixture, flac};

const TONES: &[(&str, Format)] = &[
    ("tone.flac", Format::Flac),
    ("tone.mp3", Format::Mp3),
    ("tone.m4a", Format::M4a),
    ("tone-index-first.m4a", Format::M4a),
    ("tone.ogg", Format::Vorbis),
    ("tone.opus", Format::Opus),
];

fn open(dir: &TempDir, bytes: &[u8]) -> File {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(dir.path().join("file"))
        .unwrap();
    file.write_all(bytes).unwrap();
    file
}

fn bytes(file: &mut File) -> Vec<u8> {
    let mut bytes = Vec::new();
    file.rewind().unwrap();
    file.read_to_end(&mut bytes).unwrap();
    bytes
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|part| part == needle.as_bytes())
}

fn all(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|&text| text.to_owned()).collect()
}

fn example() -> Tags {
    Tags {
        title: Some("Ünder / Över; it’s 漢字".to_owned()),
        artist: Some("First & Second feat. Third".to_owned()),
        artists: all(&["First", "Second", "Third"]),
        artist_ids: all(&["aaaa-1", "aaaa-2", "aaaa-3"]),
        album: Some("The Album".to_owned()),
        album_artist: Some("First & Second".to_owned()),
        album_artists: all(&["First", "Second"]),
        album_artist_ids: all(&["aaaa-1", "aaaa-2"]),
        number: Some(3),
        total: Some(12),
        disc: Some(1),
        discs: Some(2),
        date: Some("1997-06".to_owned()),
        original_date: Some("1997".to_owned()),
        compilation: true,
        types: all(&["album", "live"]),
        release_group: Some("group-id".to_owned()),
        release: Some("release-id".to_owned()),
        track: Some("track-id".to_owned()),
        recording: Some("recording-id".to_owned()),
    }
}

#[test]
fn every_format_gives_back_what_was_written() {
    let dir = TempDir::new();
    for &(name, format) in TONES {
        let mut file = open(&dir, &fixture(name));
        let before = read(&mut file).unwrap();
        assert_eq!(before.format, format, "{name}");
        assert_eq!(before.tags.title, None, "{name}");
        assert!((900..1200).contains(&before.sound.length_ms), "{before:?}");

        // Twice: the second time, there is something to replace.
        for _ in 0..2 {
            write(&mut file, &example(), Some(&cover())).unwrap();
            let after = read(&mut file).unwrap();
            assert_eq!(after.tags, example(), "{name}");
            assert_eq!(after.sound, before.sound, "{name}");
            assert_eq!(after.cover, Some(cover().len()), "{name}");
        }
        // And without any value nothing is left.
        write(&mut file, &Tags::default(), None).unwrap();
        assert_eq!(read(&mut file).unwrap().tags, Tags::default(), "{name}");
    }
}

/// The names Picard uses and the servers look for, found in the raw bytes.
#[test]
fn fields_have_the_names_servers_read() {
    let dir = TempDir::new();
    let comments = [
        "MUSICBRAINZ_RELEASEGROUPID=group-id",
        "MUSICBRAINZ_ALBUMID=release-id",
        "MUSICBRAINZ_RELEASETRACKID=track-id",
        "MUSICBRAINZ_TRACKID=recording-id",
        "MUSICBRAINZ_ARTISTID=aaaa-3",
        "MUSICBRAINZ_ALBUMARTISTID=aaaa-2",
        "ARTISTS=Third",
        "ALBUMARTISTS=Second",
        "COMPILATION=1",
        "RELEASETYPE=live",
        "DATE=1997-06",
        "ORIGINALDATE=1997",
    ];
    let frames = [
        "MusicBrainz Release Group Id\0group-id",
        "MusicBrainz Album Id\0release-id",
        "MusicBrainz Release Track Id\0track-id",
        "http://musicbrainz.org\0recording-id",
        "MusicBrainz Artist Id\0aaaa-1\0aaaa-2\0aaaa-3",
        "MusicBrainz Album Artist Id\0aaaa-1\0aaaa-2",
        "ARTISTS\0First\0Second\0Third",
        "TCMP",
        "TDOR",
    ];
    let atoms = [
        "MusicBrainz Release Group Id",
        "MusicBrainz Album Id",
        "MusicBrainz Release Track Id",
        "MusicBrainz Track Id",
        "MusicBrainz Artist Id",
        "MusicBrainz Album Artist Id",
        "com.apple.iTunes",
        "ARTISTS",
        "cpil",
    ];
    for (name, wanted) in [
        ("tone.flac", &comments[..]),
        ("tone.opus", &comments),
        ("tone.ogg", &comments),
        ("tone.mp3", &frames),
        ("tone.m4a", &atoms),
    ] {
        let mut file = open(&dir, &fixture(name));
        write(&mut file, &example(), None).unwrap();
        let bytes = bytes(&mut file);
        for text in wanted {
            assert!(contains(&bytes, text), "{name}: {text}");
        }
    }
}

/// `ReplayGain`, lyrics, ISRC and fields nobody knows stay; what described
/// another edition or another name goes.
#[test]
fn other_fields_stay_unless_they_contradict() {
    let dir = TempDir::new();
    for &(name, _) in TONES {
        let mut file = open(&dir, &fixture(name));
        let kept = [
            (ItemKey::ReplayGainTrackGain, "-6.50 dB"),
            (ItemKey::Isrc, "GBAYE9700001"),
            (ItemKey::Genre, "Alternative"),
        ];
        let stale = [
            (ItemKey::MusicBrainzReleaseId, "another-release"),
            (ItemKey::Label, "Another Label"),
            (ItemKey::CatalogNumber, "ANOTHER 1"),
            (ItemKey::TrackArtist, "Old Name"),
            (ItemKey::TrackArtistSortOrder, "Name, Old"),
        ];
        let (_, tagged) = parse(&mut file).unwrap();
        let mut tag = Tag::new(tagged.primary_tag_type());
        for (key, value) in kept.iter().chain(&stale) {
            tag.push(TagItem::new(*key, ItemValue::Text((*value).to_owned())));
        }
        file.rewind().unwrap();
        tag.save_to(&mut file, WriteOptions::new()).unwrap();

        write(&mut file, &example(), None).unwrap();
        let (_, tagged) = parse(&mut file).unwrap();
        let tag = tagged.primary_tag().unwrap();
        for (key, value) in kept {
            assert_eq!(tag.get_string(key), Some(value), "{name}: {key:?}");
        }
        for (key, value) in stale {
            assert_ne!(tag.get_string(key), Some(value), "{name}: {key:?}");
        }
    }
}

/// A field `lofty` has no name for, and lyrics with their language.
#[test]
fn unknown_fields_stay() {
    use lofty::TextEncoding;
    use lofty::id3::v2::{ExtendedTextFrame, Frame, Id3v2Tag, UnsynchronizedTextFrame};
    use lofty::ogg::tag::VorbisComments;

    let dir = TempDir::new();
    let mut file = open(&dir, &fixture("tone.flac"));
    let mut comments = VorbisComments::default();
    comments.push("MY_OWN_FIELD".to_owned(), "mine".to_owned());
    comments.push("LYRICS".to_owned(), "la la".to_owned());
    file.rewind().unwrap();
    comments.save_to(&mut file, WriteOptions::new()).unwrap();
    write(&mut file, &example(), None).unwrap();
    let raw = bytes(&mut file);
    assert!(contains(&raw, "MY_OWN_FIELD=mine") && contains(&raw, "LYRICS=la la"));

    let mut file = open(&dir, &fixture("tone.mp3"));
    let mut frames = Id3v2Tag::default();
    frames.insert(Frame::UserText(ExtendedTextFrame::new(
        TextEncoding::UTF8,
        "MY_OWN_FIELD",
        "mine",
    )));
    frames.insert(Frame::UnsynchronizedText(UnsynchronizedTextFrame::new(
        TextEncoding::UTF8,
        *b"deu",
        "",
        "la la",
    )));
    file.rewind().unwrap();
    frames.save_to(&mut file, WriteOptions::new()).unwrap();
    write(&mut file, &example(), None).unwrap();
    let raw = bytes(&mut file);
    assert!(contains(&raw, "MY_OWN_FIELD\0mine") && contains(&raw, "deu\0la la"));
}

/// The old tag at the end of an MP3 would still name another artist.
#[test]
fn an_old_id3v1_goes() {
    let dir = TempDir::new();
    let mut mp3 = fixture("tone.mp3");
    let mut old = b"TAGOld title".to_vec();
    old.resize(128, 0);
    mp3.extend(old);
    let mut file = open(&dir, &mp3);
    file.rewind().unwrap();
    TagType::Id3v2
        .remove_from(&mut file, WriteOptions::new())
        .unwrap();
    assert_eq!(
        read(&mut file).unwrap().tags.title,
        Some("Old title".to_owned())
    );
    write(&mut file, &example(), None).unwrap();
    assert!(!contains(&bytes(&mut file), "TAGOld title"));
    assert_eq!(read(&mut file).unwrap().tags, example());
}

#[test]
fn generated_flac_has_the_length_it_says() {
    let dir = TempDir::new();
    let mut file = open(&dir, &flac(215_000));
    assert_eq!(read(&mut file).unwrap().sound.length_ms, 215_000);
    write(&mut file, &example(), Some(&cover())).unwrap();
    let facts = read(&mut file).unwrap();
    assert_eq!(facts.sound.length_ms, 215_000);
    assert_eq!(facts.tags, example());
}

/// Cut or filled with rubbish: an error or an answer, never a hang. (What
/// crashes the process is the parent's business.)
#[test]
fn damaged_files_end_in_an_answer() {
    let dir = TempDir::new();
    for text in [
        &b""[..],
        b"<!doctype html>",
        &[0; 5000],
        b"fLaC",
        b"ID3\x04",
    ] {
        let mut file = open(&dir, text);
        assert!(read(&mut file).is_err(), "{text:?}");
    }
    let mut random = crate::testing::Random::new(3);
    for &(name, _) in TONES {
        let whole = fixture(name);
        for _ in 0..60 {
            let mut bytes = whole.clone();
            bytes.truncate(random.below(whole.len()));
            for _ in 0..random.below(4) {
                if let Some(at) = bytes.len().checked_sub(1) {
                    bytes[random.below(at + 1)] = 0xff;
                }
            }
            let mut file = open(&dir, &bytes);
            if read(&mut file).is_ok() {
                let _ = write(&mut file, &example(), Some(&cover()));
            }
        }
    }
}

/// A file that cannot be read is not damaged: reading a folder fails.
#[test]
fn a_disk_that_fails_is_not_the_files_fault() {
    let dir = TempDir::new();
    let mut folder = File::open(dir.path()).unwrap();
    let result = read(&mut folder);
    assert!(matches!(result, Err(TagError::Disk(_))), "{result:?}");
}
