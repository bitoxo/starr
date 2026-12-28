//! Reads and writes the tags of one audio file. Runs in the child process
//! only ([`crate::child`]): a file from a stranger may crash it.
//!
//! The names of the fields are those of `MusicBrainz` Picard, which
//! Navidrome, Jellyfin and Emby read. `lofty` maps them for each format.

use std::cell::Cell;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::picture::{Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, ItemValue, Tag, TagItem, TagType};
use serde::{Deserialize, Serialize};

use crate::{audio, whole};

/// Most characters kept of one value and most values of one field: a
/// hostile file must not flood whoever reads the answer.
const MAX_TEXT: usize = 1_000;
const MAX_VALUES: usize = 100;

/// The formats Starr sorts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Flac,
    Mp3,
    M4a,
    Vorbis,
    Opus,
}

impl Format {
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Flac => "flac",
            Self::Mp3 => "mp3",
            Self::M4a => "m4a",
            Self::Vorbis => "ogg",
            Self::Opus => "opus",
        }
    }
}

/// What a file is and says about itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFacts {
    pub format: Format,
    pub sound: Sound,
    pub tags: Tags,
    /// Size of the front cover inside the file.
    pub cover: Option<usize>,
    /// The file is known to have its end. Not every format says how long it
    /// should be: then one that is too short may be cut off.
    pub whole: bool,
    /// Of the audio, in kbit/s.
    pub bitrate: Option<u32>,
}

/// What writing tags must not change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sound {
    pub length_ms: u32,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub channels: Option<u8>,
}

/// The fields Starr writes. Reading gives them as they are in the file, so
/// IDs are text: nobody has checked them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tags {
    pub title: Option<String>,
    /// The credit as one line, and each artist as a value of its own.
    pub artist: Option<String>,
    pub artists: Vec<String>,
    pub artist_ids: Vec<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub album_artists: Vec<String>,
    pub album_artist_ids: Vec<String>,
    pub number: Option<u32>,
    pub total: Option<u32>,
    pub disc: Option<u32>,
    pub discs: Option<u32>,
    pub date: Option<String>,
    pub original_date: Option<String>,
    pub compilation: bool,
    pub types: Vec<String>,
    pub release_group: Option<String>,
    pub release: Option<String>,
    pub track: Option<String>,
    pub recording: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum TagError {
    #[error("not one of the formats Starr sorts")]
    Format,
    /// In the words of the library, which quotes nothing from the file.
    #[error("{0}")]
    Unreadable(String),
    #[error("cannot write: {0}")]
    Write(String),
    /// The disk is at fault, not the file.
    #[error("cannot read: {0}")]
    Disk(io::ErrorKind),
}

fn options() -> ParseOptions {
    ParseOptions::new()
}

/// Remembers that the disk failed: `lofty` would call the file damaged.
struct Watched<'a> {
    file: &'a mut File,
    failed: &'a Cell<Option<io::ErrorKind>>,
}

impl Read for Watched<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let result = self.file.read(bytes);
        if let Err(err) = &result
            && err.kind() != io::ErrorKind::Interrupted
        {
            self.failed.set(Some(err.kind()));
        }
        result
    }
}

impl Seek for Watched<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

fn parse(file: &mut File) -> Result<(Format, TaggedFile), TagError> {
    let failed = Cell::new(None);
    let bad = |err: &dyn std::fmt::Display| match failed.get() {
        Some(kind) => TagError::Disk(kind),
        None => TagError::Unreadable(err.to_string()),
    };
    file.rewind().map_err(|err| TagError::Disk(err.kind()))?;
    let watched = Watched {
        file,
        failed: &failed,
    };
    let probe = Probe::new(BufReader::new(watched))
        .guess_file_type()
        .map_err(|err| bad(&err))?;
    let format = match probe.file_type() {
        Some(FileType::Flac) => Format::Flac,
        Some(FileType::Mpeg) => Format::Mp3,
        Some(FileType::Mp4) => Format::M4a,
        Some(FileType::Vorbis) => Format::Vorbis,
        Some(FileType::Opus) => Format::Opus,
        _ => return Err(TagError::Format),
    };
    let tagged = probe.options(options()).read().map_err(|err| bad(&err))?;
    // `lofty` takes some errors for the end of the tags.
    match failed.get() {
        Some(kind) => Err(TagError::Disk(kind)),
        None => Ok((format, tagged)),
    }
}

/// Reads one file.
pub fn read(file: &mut File) -> Result<FileFacts, TagError> {
    let (format, tagged) = parse(file)?;
    let properties = tagged.properties();
    let sound = Sound {
        length_ms: u32::try_from(properties.duration().as_millis()).unwrap_or(u32::MAX),
        sample_rate: properties.sample_rate(),
        bit_depth: properties.bit_depth(),
        channels: properties.channels(),
    };
    if sound.length_ms == 0 {
        return Err(TagError::Unreadable("no audio in it".to_owned()));
    }
    let whole = match format {
        Format::Flac => whole::flac_is_whole(file),
        Format::Mp3 => whole::mp3_is_whole(file),
        _ => Ok(None),
    };
    let whole = match whole {
        Ok(None) => false,
        Ok(Some(true)) => true,
        Err(err) if err.kind() != io::ErrorKind::UnexpectedEof => {
            return Err(TagError::Disk(err.kind()));
        }
        _ => return Err(TagError::Unreadable("the end is missing".to_owned())),
    };
    let bitrate = properties.audio_bitrate();
    // Not `first_tag`: an old ID3v1 beside the real tag cuts its texts.
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    Ok(FileFacts {
        format,
        sound,
        tags: tag.map_or_default(fields),
        cover: tag.and_then(|tag| front_cover(tag).map(|picture| picture.data().len())),
        whole,
        bitrate,
    })
}

/// A checksum of everything in the file but its tags.
pub fn sum(file: &mut File) -> Result<String, TagError> {
    let (format, _) = parse(file)?;
    let sum = audio::sum(file, format).map_err(|err| TagError::Disk(err.kind()))?;
    Ok(spelled(&sum))
}

fn spelled(sum: &audio::Sum) -> String {
    use std::fmt::Write;
    sum.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Writes the fields and the cover (JPEG or PNG) into the file. Everything
/// else the tags hold stays, unless the new fields contradict it. Returns
/// what [`sum`] says of the file, before and after.
pub fn write(file: &mut File, tags: &Tags, cover: Option<&[u8]>) -> Result<String, TagError> {
    let write = |err: &dyn std::fmt::Display| TagError::Write(err.to_string());
    let (format, mut tagged) = parse(file)?;
    let before = audio::sum(file, format).map_err(|err| write(&err))?;
    let cover = cover
        .map(|mut bytes| {
            let mut picture = Picture::from_reader(&mut bytes).map_err(|err| write(&err))?;
            picture.set_pic_type(PictureType::CoverFront);
            Ok(picture)
        })
        .transpose()?;

    let primary = tagged.primary_tag_type();
    // Programs disagree on which tag counts when a file has several. The one
    // that cuts every text to 30 characters goes, as does ID3 in a FLAC.
    for kind in [TagType::Id3v1, TagType::Id3v2] {
        if kind != primary && tagged.remove(kind).is_some() {
            file.rewind().map_err(|err| write(&err))?;
            kind.remove_from(file, WriteOptions::new())
                .map_err(|err| write(&err))?;
        }
    }
    if tagged.tag(primary).is_none() {
        tagged.insert_tag(Tag::new(primary));
    }
    let kinds: Vec<TagType> = tagged.tags().iter().map(Tag::tag_type).collect();
    for kind in kinds {
        if let Some(tag) = tagged.tag_mut(kind) {
            change(tag, tags);
            if let Some(cover) = &cover
                && kind == primary
            {
                set_cover(tag, cover.clone());
            }
        }
    }
    file.rewind().map_err(|err| write(&err))?;
    tagged
        .save_to(file, WriteOptions::new())
        .map_err(|err| write(&err))?;
    if audio::sum(file, format).ok() != Some(before) {
        return Err(TagError::Write("the audio changed".to_owned()));
    }
    Ok(spelled(&before))
}

fn front_cover(tag: &Tag) -> Option<&Picture> {
    tag.get_picture_type(PictureType::CoverFront).or_else(|| {
        // MP4 knows no types.
        tag.pictures()
            .first()
            .filter(|_| tag.tag_type() == TagType::Mp4Ilst)
    })
}

fn set_cover(tag: &mut Tag, cover: Picture) {
    if tag.tag_type() == TagType::Mp4Ilst {
        while tag.picture_count() > 0 {
            tag.remove_picture(0);
        }
    } else {
        tag.remove_picture_type(PictureType::CoverFront);
    }
    tag.push_picture(cover);
}

fn fields(tag: &Tag) -> Tags {
    let all = |key| {
        tag.get_strings(key)
            .map(|text| text.trim_matches(['\0', ' ']))
            .filter(|text| !text.is_empty())
            .take(MAX_VALUES)
            .map(|text| text.chars().take(MAX_TEXT).collect::<String>())
            .collect::<Vec<_>>()
    };
    let one = |key| all(key).into_iter().next();
    // `3/12` where a format has no field for the total.
    let number = |key| {
        let text = one(key)?;
        text.split('/').next()?.trim().parse().ok()
    };
    Tags {
        title: one(ItemKey::TrackTitle),
        artist: one(ItemKey::TrackArtist),
        artists: all(ItemKey::TrackArtists),
        artist_ids: all(ItemKey::MusicBrainzArtistId),
        album: one(ItemKey::AlbumTitle),
        album_artist: one(ItemKey::AlbumArtist),
        album_artists: all(ItemKey::AlbumArtists),
        album_artist_ids: all(ItemKey::MusicBrainzReleaseArtistId),
        number: number(ItemKey::TrackNumber),
        total: number(ItemKey::TrackTotal),
        disc: number(ItemKey::DiscNumber),
        discs: number(ItemKey::DiscTotal),
        date: one(ItemKey::RecordingDate),
        original_date: one(ItemKey::OriginalReleaseDate),
        compilation: one(ItemKey::FlagCompilation).is_some_and(|flag| flag == "1"),
        types: all(ItemKey::MusicBrainzReleaseType),
        release_group: one(ItemKey::MusicBrainzReleaseGroupId),
        release: one(ItemKey::MusicBrainzReleaseId),
        track: one(ItemKey::MusicBrainzTrackId),
        recording: one(ItemKey::MusicBrainzRecordingId),
    }
}

/// Fields that describe one edition: wrong as soon as it is another one.
const OF_AN_EDITION: &[ItemKey] = &[
    ItemKey::Label,
    ItemKey::CatalogNumber,
    ItemKey::Barcode,
    ItemKey::ReleaseCountry,
    ItemKey::OriginalMediaType,
    ItemKey::SetSubtitle,
];

fn change(tag: &mut Tag, new: &Tags) {
    let old = fields(tag);
    if old.release.is_some() && old.release != new.release {
        for &key in OF_AN_EDITION {
            tag.remove_key(key);
        }
    }
    // A sort name belongs to the name it sorts.
    for (key, changed) in [
        (ItemKey::TrackTitleSortOrder, old.title != new.title),
        (ItemKey::AlbumTitleSortOrder, old.album != new.album),
        (ItemKey::TrackArtistSortOrder, old.artist != new.artist),
        (
            ItemKey::AlbumArtistSortOrder,
            old.album_artist != new.album_artist,
        ),
    ] {
        if changed {
            tag.remove_key(key);
        }
    }
    for key in [ItemKey::Year, ItemKey::ReleaseDate] {
        tag.remove_key(key);
    }

    let one = |text: &Option<String>| text.iter().cloned().collect::<Vec<_>>();
    let number = |n: Option<u32>| n.iter().map(u32::to_string).collect::<Vec<_>>();
    for (key, values) in [
        (ItemKey::TrackTitle, one(&new.title)),
        (ItemKey::TrackArtist, one(&new.artist)),
        (ItemKey::TrackArtists, new.artists.clone()),
        (ItemKey::MusicBrainzArtistId, new.artist_ids.clone()),
        (ItemKey::AlbumTitle, one(&new.album)),
        (ItemKey::AlbumArtist, one(&new.album_artist)),
        (ItemKey::AlbumArtists, new.album_artists.clone()),
        (
            ItemKey::MusicBrainzReleaseArtistId,
            new.album_artist_ids.clone(),
        ),
        (ItemKey::TrackNumber, number(new.number)),
        (ItemKey::TrackTotal, number(new.total)),
        (ItemKey::DiscNumber, number(new.disc)),
        (ItemKey::DiscTotal, number(new.discs)),
        (ItemKey::RecordingDate, one(&new.date)),
        (ItemKey::OriginalReleaseDate, one(&new.original_date)),
        (
            ItemKey::FlagCompilation,
            new.compilation
                .then(|| "1".to_owned())
                .into_iter()
                .collect(),
        ),
        (ItemKey::MusicBrainzReleaseType, new.types.clone()),
        (ItemKey::MusicBrainzReleaseGroupId, one(&new.release_group)),
        (ItemKey::MusicBrainzReleaseId, one(&new.release)),
        (ItemKey::MusicBrainzTrackId, one(&new.track)),
        (ItemKey::MusicBrainzRecordingId, one(&new.recording)),
    ] {
        tag.remove_key(key);
        for value in values {
            tag.push(TagItem::new(key, ItemValue::Text(value)));
        }
    }
}

#[cfg(test)]
#[path = "tags_tests.rs"]
mod tests;
