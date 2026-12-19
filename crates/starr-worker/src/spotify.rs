//! Reads the extended streaming history a member requested from Spotify:
//! the ZIP as it came, or the JSON files out of it one after the other. No
//! database, no HTTP: a file goes in, plays come out.
//!
//! What a file is, is decided by its fields, not by its name. Of every
//! entry only the fields of [`Entry`] are looked at; address, country,
//! device and user name are skipped while reading.
//!
//! The file comes from a member and may be anything, so reading it takes
//! the same small amount of memory whatever it contains (see the limits
//! below). Nothing is unpacked to disk, and no name in an archive is used
//! for more than its ending. Errors never repeat what the file says.
//!
//! Blocking: call from `spawn_blocking`.

use std::cell::Cell;
use std::fs::File;
use std::io::{self, BufReader, ErrorKind, Read, Seek, SeekFrom};
use std::rc::Rc;

use chrono::{DateTime, NaiveDateTime, Utc};
use serde::de::{
    Deserialize, Deserializer, Error as _, IgnoredAny, MapAccess, SeqAccess, Visitor,
    value::MapAccessDeserializer,
};
use serde_json::Value;
use starr_core::plays::{LeftOut, MAX_NAME_CHARS, PlaySummary, play_time};
use zip::ZipArchive;
use zip::result::ZipError;

/// The most JSON that is read, counted while unpacking (an archive's own
/// word for it is not trusted). An entry has about 700 bytes, so this is
/// well over the million plays a history can hold.
const MAX_JSON_BYTES: u64 = 1024 * 1024 * 1024;

/// The most files in an archive, of any kind. Spotify's has a few dozen.
const MAX_ARCHIVE_FILES: usize = 1000;

/// The most that is read to list an archive's files: the list is kept in
/// memory. A thousand files with long names stay well below.
const MAX_ARCHIVE_LIST_BYTES: u64 = 4 * 1024 * 1024;

/// The largest single entry, which is kept in memory while it is read.
const MAX_ENTRY_BYTES: usize = 64 * 1024;

/// The largest JSON document that is no list of entries. It is only
/// skipped, but how deep it is nested costs memory.
const MAX_OTHER_BYTES: usize = 16 * 1024 * 1024;

/// Plays heard for less are counted separately.
const SHORT_PLAY_MS: u32 = 30_000;

/// A song somebody heard. Not `Debug`-printable with its names: what a
/// member listens to stays out of logs.
#[derive(Clone, PartialEq, Eq)]
pub struct SpotifyPlay {
    /// When it started.
    pub played_at: DateTime<Utc>,
    pub ms_heard: u32,
    /// As the file says; `None` when it does not.
    pub skipped: Option<bool>,
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
}

impl std::fmt::Debug for SpotifyPlay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SpotifyPlay(..)")
    }
}

/// Why a file is not imported.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// Spotify's "Account data", which covers only the last year.
    #[error("the file is Spotify's account data, not the extended history")]
    WrongPackage,
    /// Damaged, or something else altogether.
    #[error("the file is not a readable Spotify history")]
    Unreadable,
    #[error("the archive is encrypted")]
    Encrypted,
    #[error("the file holds too much")]
    TooLarge,
    /// An extended history in which every entry is left out.
    #[error("the history has nothing to import")]
    Empty,
    /// The receiver of the plays wanted no more.
    #[error("stopped")]
    Stopped,
    /// Starr could not read its own copy.
    #[error("reading the file failed: {0}")]
    Io(io::Error),
}

/// Read the whole file without importing anything.
pub fn check(file: File, now: DateTime<Utc>) -> Result<PlaySummary, ReadError> {
    let mut summary = PlaySummary::default();
    let left_out = read(file, now, &mut |play| {
        summary.plays += 1;
        summary.short_plays += u64::from(play.ms_heard < SHORT_PLAY_MS);
        let at = Some(play.played_at);
        summary.first_played_at = summary.first_played_at.min(at).or(at);
        summary.last_played_at = summary.last_played_at.max(at);
        true
    })?;
    if summary.plays == 0 {
        return Err(ReadError::Empty);
    }
    summary.left_out = left_out;
    Ok(summary)
}

/// Hand every play in the file to `on_play`, in the file's order, until it
/// returns false. The same file and `now` give the same plays. Plays handed
/// out before an error are the file's, but the file is not to be trusted.
pub fn read(
    file: File,
    now: DateTime<Utc>,
    on_play: &mut dyn FnMut(SpotifyPlay) -> bool,
) -> Result<LeftOut, ReadError> {
    read_within(file, now, on_play, MAX_JSON_BYTES)
}

fn read_within(
    mut file: File,
    now: DateTime<Utc>,
    on_play: &mut dyn FnMut(SpotifyPlay) -> bool,
    max_json_bytes: u64,
) -> Result<LeftOut, ReadError> {
    let limits = Limits {
        json_left: Cell::new(max_json_bytes),
        value_left: Cell::new(0),
        too_large: Cell::new(false),
    };
    let mut history = History {
        now,
        on_play,
        left_out: LeftOut::default(),
        extended: false,
        account_data: false,
        stopped: false,
    };
    let mut start = [0; 2];
    let is_zip = file.read_exact(&mut start).is_ok() && &start == b"PK";
    file.rewind().map_err(ReadError::Io)?;
    if is_zip {
        read_archive(file, &limits, &mut history)?;
    } else {
        read_json(file, &limits, &mut history)?;
    }
    if history.extended {
        Ok(history.left_out)
    } else if history.account_data {
        Err(ReadError::WrongPackage)
    } else {
        Err(ReadError::Unreadable)
    }
}

/// Our own disk failing, or damage in the file? Decompression reports the
/// latter with these kinds.
fn io_error(err: io::Error) -> ReadError {
    match err.kind() {
        ErrorKind::InvalidData
        | ErrorKind::InvalidInput
        | ErrorKind::UnexpectedEof
        | ErrorKind::Other => ReadError::Unreadable,
        _ => ReadError::Io(err),
    }
}

fn zip_error(err: ZipError) -> ReadError {
    match err {
        ZipError::Io(err) => io_error(err),
        ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => ReadError::Encrypted,
        _ => ReadError::Unreadable,
    }
}

/// Reads an archive, and only so much of it.
struct ArchiveFile {
    file: BufReader<File>,
    left: Rc<Cell<u64>>,
}

impl Read for ArchiveFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read(buf)?;
        let left = self.left.get().checked_sub(n as u64);
        self.left
            .set(left.ok_or_else(|| io::Error::other("the archive makes us read too much"))?);
        Ok(n)
    }
}

impl Seek for ArchiveFile {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

/// Whether the archive has the Zip64 form of the list of files. Ours never
/// needs it (over 65,535 files or 4 GiB), and with it an archive can claim
/// any number of files, for which `zip` reserves memory before it looks.
/// Without it the number has 16 bits.
fn has_zip64_list(file: &mut File) -> io::Result<bool> {
    /// Its place is told by a record right before the archive's last one,
    /// which has 22 bytes and a comment of up to 64 KiB.
    const TAIL: u64 = 20 + 22 + 0xFFFF + 4;
    let len = file.seek(SeekFrom::End(0))?;
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL)))?;
    let mut tail = Vec::new();
    file.take(TAIL).read_to_end(&mut tail)?;
    Ok(tail.windows(4).any(|bytes| bytes == b"PK\x06\x07"))
}

/// Read every JSON file in the archive. Everything else in it, archives
/// included, is passed over.
fn read_archive(
    mut file: File,
    limits: &Limits,
    history: &mut History<'_>,
) -> Result<(), ReadError> {
    if has_zip64_list(&mut file).map_err(ReadError::Io)? {
        tracing::warn!(
            "an upload of past plays was refused: its archive has a Zip64 list of files"
        );
        return Err(ReadError::Unreadable);
    }
    let len = file.metadata().map_err(ReadError::Io)?.len();
    let left = Rc::new(Cell::new(MAX_ARCHIVE_LIST_BYTES));
    let mut archive = ZipArchive::new(ArchiveFile {
        file: BufReader::new(file),
        left: Rc::clone(&left),
    })
    .map_err(zip_error)?;
    if archive.len() > MAX_ARCHIVE_FILES {
        return Err(ReadError::TooLarge);
    }
    // Each file is read once, so twice the archive is plenty. Files in a
    // hostile one can share the same bytes, which may unpack to nothing and
    // so never reach the limit on JSON.
    left.set(len * 2 + MAX_ARCHIVE_LIST_BYTES);
    for index in 0..archive.len() {
        let is_json = archive
            .name_for_index(index)
            .is_some_and(|name| name.is_ok_and(|name| is_json_name(&name)));
        if is_json {
            let entry = archive.by_index(index).map_err(zip_error)?;
            read_json(entry, limits, history)?;
        }
    }
    Ok(())
}

fn is_json_name(name: &str) -> bool {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    // "._name.json" is what macOS adds beside each file when it packs one.
    base.to_ascii_lowercase().ends_with(".json") && !base.starts_with("._")
}

/// Read one JSON file, or several written one after the other.
fn read_json(
    reader: impl Read,
    limits: &Limits,
    history: &mut History<'_>,
) -> Result<(), ReadError> {
    let mut source = Source {
        reader,
        limits,
        buffer: vec![0; 64 * 1024].into_boxed_slice(),
        at: 0,
        end: 0,
    };
    loop {
        let result = match source.next_value() {
            Ok(None) => return Ok(()),
            Ok(Some(b'[')) => {
                limits.value_left.set(MAX_ENTRY_BYTES);
                let mut json = serde_json::Deserializer::from_reader(&mut source);
                json.deserialize_seq(Document {
                    history: &mut *history,
                    limits,
                })
            }
            Ok(Some(_)) => {
                limits.value_left.set(MAX_OTHER_BYTES);
                let mut json = serde_json::Deserializer::from_reader(&mut source);
                IgnoredAny::deserialize(&mut json).map(|_| ())
            }
            Err(err) => Err(serde_json::Error::io(err)),
        };
        if let Err(err) = result {
            return Err(if history.stopped {
                ReadError::Stopped
            } else if limits.too_large.get() {
                ReadError::TooLarge
            } else if err.is_io() {
                io_error(err.into())
            } else {
                ReadError::Unreadable
            });
        }
    }
}

/// What may still be read.
struct Limits {
    /// Of all JSON together.
    json_left: Cell<u64>,
    /// Of the value being read; set anew for each.
    value_left: Cell<usize>,
    /// `json_left` was exceeded.
    too_large: Cell<bool>,
}

/// A buffered reader that keeps to the limits. The JSON parser reads it
/// byte by byte.
struct Source<'l, R> {
    reader: R,
    limits: &'l Limits,
    buffer: Box<[u8]>,
    at: usize,
    end: usize,
}

impl<R: Read> Source<'_, R> {
    /// False at the end.
    fn fill(&mut self) -> io::Result<bool> {
        if self.at < self.end {
            return Ok(true);
        }
        self.at = 0;
        self.end = 0;
        let read = loop {
            match self.reader.read(&mut self.buffer) {
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                other => break other?,
            }
        };
        let Some(left) = self.limits.json_left.get().checked_sub(read as u64) else {
            self.limits.too_large.set(true);
            return Err(io::Error::other("too much JSON"));
        };
        self.limits.json_left.set(left);
        self.end = read;
        Ok(read > 0)
    }

    /// The first byte of the next value, left in place; `None` at the end.
    fn next_value(&mut self) -> io::Result<Option<u8>> {
        while self.fill()? {
            match self.buffer[self.at] {
                // White space, and the byte order mark some programs write.
                b' ' | b'\t' | b'\r' | b'\n' | 0xEF | 0xBB | 0xBF => self.at += 1,
                byte => return Ok(Some(byte)),
            }
        }
        Ok(None)
    }
}

impl<R: Read> Read for Source<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.fill()? {
            return Ok(0);
        }
        let n = buf.len().min(self.end - self.at);
        let left = self.limits.value_left.get().checked_sub(n);
        self.limits
            .value_left
            .set(left.ok_or_else(|| io::Error::other("an entry is too long"))?);
        buf[..n].copy_from_slice(&self.buffer[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// What was read so far.
struct History<'p> {
    now: DateTime<Utc>,
    on_play: &'p mut dyn FnMut(SpotifyPlay) -> bool,
    left_out: LeftOut,
    /// There was an entry of the extended history …
    extended: bool,
    /// … or of the one-year history in the account data.
    account_data: bool,
    stopped: bool,
}

/// A JSON array: one file of a history, or something else.
struct Document<'h, 'p> {
    history: &'h mut History<'p>,
    limits: &'h Limits,
}

impl<'de> Visitor<'de> for Document<'_, '_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a list")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<(), A::Error> {
        let history = self.history;
        let mut extended = false;
        // Entries that could belong to any file, until it is clear to which.
        let mut strange = 0;
        while let Some(Element(entry)) = list.next_element()? {
            self.limits.value_left.set(MAX_ENTRY_BYTES);
            match entry {
                Some(entry) if entry.is_extended() => {
                    extended = true;
                    if !history.take(&entry) {
                        history.stopped = true;
                        return Err(A::Error::custom("stopped"));
                    }
                }
                Some(entry) if entry.is_account_data() => history.account_data = true,
                _ => strange += 1,
            }
        }
        if extended {
            history.extended = true;
            history.left_out.incomplete += strange;
        }
        Ok(())
    }
}

/// The fields Starr reads, whatever they hold. Those of the extended
/// history, and the two that give the account data away.
#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct Entry {
    /// When the stream ended.
    ts: Value,
    ms_played: Value,
    skipped: Value,
    master_metadata_track_name: Value,
    master_metadata_album_artist_name: Value,
    master_metadata_album_album_name: Value,
    spotify_track_uri: Value,
    incognito_mode: Value,
    #[serde(rename = "endTime")]
    account_end_time: Value,
    #[serde(rename = "msPlayed")]
    account_ms_played: Value,
}

impl Entry {
    fn is_extended(&self) -> bool {
        !self.ts.is_null() && !self.ms_played.is_null()
    }

    fn is_account_data(&self) -> bool {
        !self.account_end_time.is_null() && !self.account_ms_played.is_null()
    }

    /// Podcasts, audiobooks and videos have none of these.
    fn is_music(&self) -> bool {
        [
            &self.master_metadata_track_name,
            &self.master_metadata_album_artist_name,
            &self.spotify_track_uri,
        ]
        .iter()
        .any(|field| !field.is_null())
    }

    fn play(&self, ms_heard: u64, now: DateTime<Utc>) -> Option<SpotifyPlay> {
        let ms_heard = u32::try_from(ms_heard).ok()?;
        let ended = end_time(self.ts.as_str()?)?.timestamp_millis();
        let started = (ended - i64::from(ms_heard)).div_euclid(1000);
        Some(SpotifyPlay {
            played_at: play_time(started, now)?,
            ms_heard,
            skipped: self.skipped.as_bool(),
            artist: name(&self.master_metadata_album_artist_name)?,
            title: name(&self.master_metadata_track_name)?,
            album: name(&self.master_metadata_album_album_name),
        })
    }
}

/// ISO 8601 in UTC; older exports are said to leave out `T` and `Z`.
fn end_time(value: &str) -> Option<DateTime<Utc>> {
    let value = value.trim();
    DateTime::parse_from_rfc3339(value)
        .map(|at| at.with_timezone(&Utc))
        .or_else(|_| {
            let plain = value.trim_end_matches("UTC").trim_end();
            NaiveDateTime::parse_from_str(plain, "%Y-%m-%d %H:%M:%S%.f").map(|at| at.and_utc())
        })
        .ok()
}

/// Trimmed; `None` when empty or too long.
fn name(value: &Value) -> Option<String> {
    let value = value.as_str()?.trim();
    (!value.is_empty() && value.chars().count() <= MAX_NAME_CHARS).then(|| value.to_owned())
}

impl History<'_> {
    /// Count the entry or hand out its play. False to stop.
    fn take(&mut self, entry: &Entry) -> bool {
        if entry.incognito_mode == Value::Bool(true) {
            self.left_out.private_session += 1;
        } else if !entry.is_music() {
            self.left_out.not_music += 1;
        } else if entry.ms_played.as_u64() == Some(0) {
            self.left_out.not_heard += 1;
        } else if let Some(play) = entry
            .ms_played
            .as_u64()
            .and_then(|heard| entry.play(heard, self.now))
        {
            return (self.on_play)(play);
        } else {
            self.left_out.incomplete += 1;
        }
        true
    }
}

/// An element of an array: an object with the fields of [`Entry`], or
/// anything else (`None`), which other JSON files are full of.
struct Element(Option<Entry>);

impl<'de> Deserialize<'de> for Element {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct AnyElement;

        impl<'de> Visitor<'de> for AnyElement {
            type Value = Element;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("anything")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Element, A::Error> {
                Entry::deserialize(MapAccessDeserializer::new(map)).map(|e| Element(Some(e)))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Element, A::Error> {
                while list.next_element::<IgnoredAny>()?.is_some() {}
                Ok(Element(None))
            }
            fn visit_bool<E>(self, _: bool) -> Result<Element, E> {
                Ok(Element(None))
            }
            fn visit_i64<E>(self, _: i64) -> Result<Element, E> {
                Ok(Element(None))
            }
            fn visit_u64<E>(self, _: u64) -> Result<Element, E> {
                Ok(Element(None))
            }
            fn visit_f64<E>(self, _: f64) -> Result<Element, E> {
                Ok(Element(None))
            }
            fn visit_str<E>(self, _: &str) -> Result<Element, E> {
                Ok(Element(None))
            }
            fn visit_unit<E>(self) -> Result<Element, E> {
                Ok(Element(None))
            }
        }

        deserializer.deserialize_any(AnyElement)
    }
}

#[cfg(test)]
#[path = "spotify_tests.rs"]
pub(crate) mod tests;
