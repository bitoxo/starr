//! Generated material for the tests.

use std::fs;
use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::album::{Album, Credit, Edition, Track};

/// Numbers that look random and are the same in every run.
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Below `most`, which is at least 1.
    pub fn below(&mut self, most: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % most
    }
}

/// A folder of its own that goes with the test.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        Self::inside(&std::env::temp_dir()).unwrap()
    }

    pub fn inside(folder: &Path) -> std::io::Result<Self> {
        let path = folder.join(format!("starr-sort-{}", Uuid::new_v4()));
        fs::create_dir(&path)?;
        Ok(Self(path.canonicalize()?))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// One of the tiny generated files in `tests/fixtures`.
pub fn fixture(name: &str) -> Vec<u8> {
    fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name),
    )
    .unwrap()
}

/// A FLAC without tags that says it is `length_ms` long. The headers of the
/// file and of its last frame are valid; there is no audio to decode.
pub fn flac(length_ms: u32) -> Vec<u8> {
    flac_of(length_ms, 0)
}

/// Another recording of it: other audio, as far as a checksum can tell.
pub fn flac_of(length_ms: u32, recording: u8) -> Vec<u8> {
    const BLOCK: u64 = 4096;
    let samples = u64::from(length_ms) * 8; // at 8 kHz
    // 20 bits rate, 3 bits channels - 1, 5 bits depth - 1, 36 bits samples
    let packed = (8_000_u64 << 44) | (15 << 36) | samples;
    let mut bytes = b"fLaC\x80\x00\x00\x22".to_vec();
    bytes.extend([0x10, 0, 0x10, 0, 0, 0, 0, 0, 0, 0]);
    bytes.extend(packed.to_be_bytes());
    bytes.extend([0; 16]);
    // The number of the last frame, written like a character.
    let number = u32::try_from((samples - 1) / BLOCK).unwrap();
    let number = char::from_u32(number).unwrap().to_string();
    let mut frame = vec![0xff, 0xf8, 0xc4, 0x08];
    frame.extend(number.as_bytes());
    frame.push(crate::whole::crc8(&frame));
    bytes.extend(frame);
    bytes.extend([recording; 8]);
    bytes
}

/// A PNG of one pixel.
pub fn cover() -> Vec<u8> {
    fixture("cover.png")
}

/// An ID made of a number.
pub fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// An edition with `titles` per disc. Track `t` of disc `d` has the
/// recording 1000 d + t, whatever the edition, and a length of its own.
pub fn edition(number: u128, discs: &[&[&str]]) -> Edition {
    let track = |disc: u128, position: usize, title: &str| {
        let position = u32::try_from(position).unwrap();
        Track {
            id: id(number * 1_000_000 + disc * 1000 + u128::from(position)),
            recording: id(disc * 1000 + u128::from(position)),
            position,
            title: title.to_owned(),
            length_ms: Some(length(title)),
            artists: Vec::new(),
        }
    };
    Edition {
        id: id(number),
        date: Some("2001-02-03".parse().unwrap()),
        official: true,
        discs: (1..)
            .zip(discs)
            .map(|(disc, titles)| {
                (1..)
                    .zip(titles.iter())
                    .map(|(position, title)| track(disc, position, title))
                    .collect()
            })
            .collect(),
    }
}

/// Between two and seven minutes, by the title.
pub fn length(title: &str) -> u32 {
    let sum = title
        .bytes()
        .fold(7_u32, |sum, b| (sum * 31 + u32::from(b)) % 300);
    120_000 + sum * 1000
}

pub fn artist(number: u128, name: &str, join: &str) -> Credit {
    Credit {
        id: id(number),
        name: name.to_owned(),
        join: join.to_owned(),
    }
}

pub fn album(editions: Vec<Edition>) -> Album {
    Album {
        id: id(9000),
        title: "The Album".to_owned(),
        artists: vec![artist(1, "The Band", "")],
        types: vec!["Album".to_owned()],
        first_release: Some("1999".parse().unwrap()),
        editions,
        complete: true,
    }
}

pub const SIX: &[&str] = &[
    "One",
    "Second",
    "Third Man",
    "Fourth",
    "Five Alive",
    "Sixth",
];
