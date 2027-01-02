//! EXPERIMENTAL: what came for an album and what was decided about it without
//! asking, as numbers and names. The web has the words. The sorter reports it
//! ([`super::acquisition`]); only admins read it.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use starr_core::sorting::{
    DecidedDouble, DecidedEdition, DecidedLength, DecisionKind, Delivered, DeliveredFile,
    DeliveredTrack, SorterDecision,
};
use starr_db::acquisition_sorting::PastDelivery;
use utoipa::ToSchema;
use uuid::Uuid;

use super::sorting::NamesDto;

/// A delivery as it came, and what was decided about it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SorterDelivery {
    acquisition_id: i64,
    /// Counted for this album; negative when it came for another order for
    /// the same album, which is one with this since.
    delivery: i64,
    /// The service that brought it, by its name then; absent for files an
    /// admin put there, and when only decisions are left.
    service: Option<String>,
    brought_at: Option<DateTime<Utc>>,
    /// When the sorter said last what became of it: for files it sorted, when
    /// they were in place.
    settled_at: Option<DateTime<Utc>>,
    /// Absent for old deliveries of an album with many.
    delivered: Option<DeliveredDto>,
    /// Files like these are not taken for this album again: by the word of
    /// an admin (`wrong`, `poor`, `put_back`), or for 30 days by the rules of
    /// the sorter (`wrong_album`, `incomplete`).
    refused: Option<String>,
    /// Where the files are: `music`, `bin`, or not known.
    place: Option<String>,
    /// In the order they were made.
    decisions: Vec<DatedDecision>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DatedDecision {
    at: DateTime<Utc>,
    /// The admin's username, with the kinds `admin_…`; absent
    /// if it was not kept.
    by: Option<String>,
    #[serde(flatten)]
    decision: SorterDecisionDto,
}

impl From<PastDelivery> for SorterDelivery {
    fn from(past: PastDelivery) -> Self {
        let decisions = past.decisions.into_iter();
        Self {
            acquisition_id: past.acquisition_id,
            delivery: past.delivery,
            service: past.service,
            brought_at: past.brought_at,
            settled_at: past.settled_at,
            delivered: past.delivered.map(Into::into),
            refused: past.refused,
            place: past.place,
            decisions: decisions
                .map(|(mut decision, at)| DatedDecision {
                    at,
                    by: decision.by.take(),
                    decision: decision.into(),
                })
                .collect(),
        }
    }
}

/// What was decided. With `sorted`: `several_editions` (they fit, or not all
/// are known: the likeliest was taken), `edition_chosen` (the one an admin
/// chose earlier), `files_left` (files that are no track of it were set
/// aside), `same_track` (the best of several files of a track was taken),
/// `lengths_believed` (another service brought the same length),
/// `by_number` (no titles; number, order and length fit one edition only),
/// `replaced_old` (old files went to the bin for these, as nothing was lost),
/// `kept_old` (the old files are the whole album and stay; what came was set
/// aside).
/// With `returned`, why the files went back: `other_length`, `other_names`,
/// `too_little`, `not_all_fit`, `wrong_album`, `damaged`, `no_audio`,
/// `rejected_before` (the same files were not wanted for this album),
/// `not_better` (better files than those there are wanted).
/// `admin_chose` (the edition), `admin_replaced` (the old files could go for
/// the new ones: `old`) and `admin_kept_old` (they stay instead of the new
/// ones: `old`) are an admin's word (`by`) and never the sorter's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = SorterDecisionKind)]
pub enum DecisionKindDto {
    SeveralEditions,
    EditionChosen,
    FilesLeft,
    SameTrack,
    LengthsBelieved,
    ByNumber,
    ReplacedOld,
    KeptOld,
    OtherLength,
    OtherNames,
    TooLittle,
    NotAllFit,
    WrongAlbum,
    Damaged,
    NoAudio,
    RejectedBefore,
    NotBetter,
    AdminChose,
    AdminReplaced,
    AdminKeptOld,
}

/// A decision and what it rests on. What does not belong to its kind is
/// empty.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = SorterDecision)]
pub struct SorterDecisionDto {
    kind: DecisionKindDto,
    /// Audio files that came.
    files: u32,
    /// The edition taken; of files sent back, the one they fit best.
    edition: Option<DecidedEditionDto>,
    /// Editions that were in question too, the likeliest first; at most 10.
    /// With `replaced_old` and `kept_old`, that of the old files.
    #[serde(default)]
    others: Vec<DecidedEditionDto>,
    /// `false`: there may be editions that nobody compared.
    #[serde(default = "yes")]
    all_known: bool,
    /// Files that are no track of the edition.
    #[serde(default)]
    left: NamesDto,
    /// Files that cannot be used.
    #[serde(default)]
    damaged: NamesDto,
    /// Files of another length than their track; at most 100.
    #[serde(default)]
    lengths: Vec<DecidedLengthDto>,
    /// Tracks that came more than once; at most 100.
    #[serde(default)]
    doubles: Vec<DecidedDoubleDto>,
    /// What the files say they are.
    named_artist: Option<String>,
    named_album: Option<String>,
    /// The old audio files.
    #[serde(default)]
    old: NamesDto,
    /// With `kept_old`, why the new files did not take their place:
    /// `incomplete` (they lack tracks), `other_tracks` (they lack one the old
    /// files have), `worse` (a lower quality), `no_better` (the same edition
    /// and quality), `unsure` (which file is which), `members_lose` (stars,
    /// play counts or playlist entries on a music server), `not_allowed` (an
    /// admin had a word on this album, or there is no music server).
    reason: Option<String>,
}

const fn yes() -> bool {
    true
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = DecidedEdition)]
pub struct DecidedEditionDto {
    /// Its release ID at `MusicBrainz`.
    #[schema(value_type = String)]
    id: Uuid,
    /// `1997`, `1997-06` or `1997-06-16`.
    date: Option<String>,
    tracks: u32,
    /// Tracks a file was found for.
    fit: u32,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = DecidedLength)]
pub struct DecidedLengthDto {
    file: String,
    /// The title of the track.
    track: String,
    /// Its recording ID at `MusicBrainz`.
    #[schema(value_type = String)]
    recording: Uuid,
    length_ms: u32,
    /// As the catalog has it.
    track_ms: u32,
    /// The file is known to have its end. `false`: it may be cut off.
    whole: bool,
}

/// The files of one track.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = DecidedDouble)]
pub struct DecidedDoubleDto {
    taken: String,
    left: NamesDto,
}

/// The audio files of a delivery as they came.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = DeliveredFiles)]
pub struct DeliveredDto {
    count: u32,
    /// The first 100.
    files: Vec<DeliveredFileDto>,
    /// An admin put them there, and no service brought them.
    #[serde(default)]
    own: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = DeliveredFile)]
pub struct DeliveredFileDto {
    path: String,
    /// `flac`, `mp3`, `m4a`, `ogg` or `opus`.
    format: String,
    length_ms: u32,
    /// In kbit/s.
    bitrate: Option<u32>,
    bit_depth: Option<u8>,
    sample_rate: Option<u32>,
    /// It is known to have its end; not every format tells.
    whole: bool,
    /// Its tags as read, this and the next five. Without a disc is not disc 1.
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    album_artist: Option<String>,
    disc: Option<u32>,
    number: Option<u32>,
    /// SHA-256 of the file without its tags.
    audio: Option<String>,
    /// The track it was taken for.
    track: Option<DeliveredTrackDto>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = DeliveredTrack)]
pub struct DeliveredTrackDto {
    /// Absent if the edition has only one.
    disc: Option<u32>,
    position: u32,
    title: String,
    length_ms: Option<u32>,
}

impl From<DecisionKindDto> for DecisionKind {
    fn from(kind: DecisionKindDto) -> Self {
        match kind {
            DecisionKindDto::SeveralEditions => Self::SeveralEditions,
            DecisionKindDto::EditionChosen => Self::EditionChosen,
            DecisionKindDto::FilesLeft => Self::FilesLeft,
            DecisionKindDto::SameTrack => Self::SameTrack,
            DecisionKindDto::LengthsBelieved => Self::LengthsBelieved,
            DecisionKindDto::ByNumber => Self::ByNumber,
            DecisionKindDto::ReplacedOld => Self::ReplacedOld,
            DecisionKindDto::KeptOld => Self::KeptOld,
            DecisionKindDto::OtherLength => Self::OtherLength,
            DecisionKindDto::OtherNames => Self::OtherNames,
            DecisionKindDto::TooLittle => Self::TooLittle,
            DecisionKindDto::NotAllFit => Self::NotAllFit,
            DecisionKindDto::WrongAlbum => Self::WrongAlbum,
            DecisionKindDto::Damaged => Self::Damaged,
            DecisionKindDto::NoAudio => Self::NoAudio,
            DecisionKindDto::RejectedBefore => Self::RejectedBefore,
            DecisionKindDto::NotBetter => Self::NotBetter,
            DecisionKindDto::AdminChose => Self::AdminChose,
            DecisionKindDto::AdminReplaced => Self::AdminReplaced,
            DecisionKindDto::AdminKeptOld => Self::AdminKeptOld,
        }
    }
}

impl From<DecisionKind> for DecisionKindDto {
    fn from(kind: DecisionKind) -> Self {
        match kind {
            DecisionKind::SeveralEditions => Self::SeveralEditions,
            DecisionKind::EditionChosen => Self::EditionChosen,
            DecisionKind::FilesLeft => Self::FilesLeft,
            DecisionKind::SameTrack => Self::SameTrack,
            DecisionKind::LengthsBelieved => Self::LengthsBelieved,
            DecisionKind::ByNumber => Self::ByNumber,
            DecisionKind::ReplacedOld => Self::ReplacedOld,
            DecisionKind::KeptOld => Self::KeptOld,
            DecisionKind::OtherLength => Self::OtherLength,
            DecisionKind::OtherNames => Self::OtherNames,
            DecisionKind::TooLittle => Self::TooLittle,
            DecisionKind::NotAllFit => Self::NotAllFit,
            DecisionKind::WrongAlbum => Self::WrongAlbum,
            DecisionKind::Damaged => Self::Damaged,
            DecisionKind::NoAudio => Self::NoAudio,
            DecisionKind::RejectedBefore => Self::RejectedBefore,
            DecisionKind::NotBetter => Self::NotBetter,
            DecisionKind::AdminChose => Self::AdminChose,
            DecisionKind::AdminReplaced => Self::AdminReplaced,
            DecisionKind::AdminKeptOld => Self::AdminKeptOld,
        }
    }
}

impl From<DecidedEditionDto> for DecidedEdition {
    fn from(edition: DecidedEditionDto) -> Self {
        Self {
            id: edition.id,
            date: edition.date,
            tracks: edition.tracks,
            fit: edition.fit,
        }
    }
}

impl From<DecidedEdition> for DecidedEditionDto {
    fn from(edition: DecidedEdition) -> Self {
        Self {
            id: edition.id,
            date: edition.date,
            tracks: edition.tracks,
            fit: edition.fit,
        }
    }
}

impl From<DecidedLengthDto> for DecidedLength {
    fn from(length: DecidedLengthDto) -> Self {
        Self {
            file: length.file,
            track: length.track,
            recording: length.recording,
            length_ms: length.length_ms,
            track_ms: length.track_ms,
            whole: length.whole,
        }
    }
}

impl From<DecidedLength> for DecidedLengthDto {
    fn from(length: DecidedLength) -> Self {
        Self {
            file: length.file,
            track: length.track,
            recording: length.recording,
            length_ms: length.length_ms,
            track_ms: length.track_ms,
            whole: length.whole,
        }
    }
}

impl From<DecidedDoubleDto> for DecidedDouble {
    fn from(double: DecidedDoubleDto) -> Self {
        Self {
            taken: double.taken,
            left: double.left.into(),
        }
    }
}

impl From<DecidedDouble> for DecidedDoubleDto {
    fn from(double: DecidedDouble) -> Self {
        Self {
            taken: double.taken,
            left: double.left.into(),
        }
    }
}

impl From<DeliveredTrackDto> for DeliveredTrack {
    fn from(track: DeliveredTrackDto) -> Self {
        Self {
            disc: track.disc,
            position: track.position,
            title: track.title,
            length_ms: track.length_ms,
        }
    }
}

impl From<DeliveredTrack> for DeliveredTrackDto {
    fn from(track: DeliveredTrack) -> Self {
        Self {
            disc: track.disc,
            position: track.position,
            title: track.title,
            length_ms: track.length_ms,
        }
    }
}

impl From<DeliveredFileDto> for DeliveredFile {
    fn from(file: DeliveredFileDto) -> Self {
        Self {
            path: file.path,
            format: file.format,
            length_ms: file.length_ms,
            bitrate: file.bitrate,
            bit_depth: file.bit_depth,
            sample_rate: file.sample_rate,
            whole: file.whole,
            title: file.title,
            artist: file.artist,
            album: file.album,
            album_artist: file.album_artist,
            disc: file.disc,
            number: file.number,
            audio: file.audio,
            track: file.track.map(Into::into),
        }
    }
}

impl From<DeliveredFile> for DeliveredFileDto {
    fn from(file: DeliveredFile) -> Self {
        Self {
            path: file.path,
            format: file.format,
            length_ms: file.length_ms,
            bitrate: file.bitrate,
            bit_depth: file.bit_depth,
            sample_rate: file.sample_rate,
            whole: file.whole,
            title: file.title,
            artist: file.artist,
            album: file.album,
            album_artist: file.album_artist,
            disc: file.disc,
            number: file.number,
            audio: file.audio,
            track: file.track.map(Into::into),
        }
    }
}

impl From<DeliveredDto> for Delivered {
    fn from(delivered: DeliveredDto) -> Self {
        Self {
            count: delivered.count,
            files: delivered.files.into_iter().map(Into::into).collect(),
            own: delivered.own,
        }
    }
}

impl From<Delivered> for DeliveredDto {
    fn from(delivered: Delivered) -> Self {
        Self {
            count: delivered.count,
            files: delivered.files.into_iter().map(Into::into).collect(),
            own: delivered.own,
        }
    }
}

impl From<SorterDecisionDto> for SorterDecision {
    fn from(decision: SorterDecisionDto) -> Self {
        Self {
            kind: decision.kind.into(),
            files: decision.files,
            edition: decision.edition.map(Into::into),
            others: decision.others.into_iter().map(Into::into).collect(),
            all_known: decision.all_known,
            left: decision.left.into(),
            damaged: decision.damaged.into(),
            lengths: decision.lengths.into_iter().map(Into::into).collect(),
            doubles: decision.doubles.into_iter().map(Into::into).collect(),
            named_artist: decision.named_artist,
            named_album: decision.named_album,
            old: decision.old.into(),
            reason: decision.reason,
            by: None,
        }
    }
}

impl From<SorterDecision> for SorterDecisionDto {
    fn from(decision: SorterDecision) -> Self {
        Self {
            kind: decision.kind.into(),
            files: decision.files,
            edition: decision.edition.map(Into::into),
            others: decision.others.into_iter().map(Into::into).collect(),
            all_known: decision.all_known,
            left: decision.left.into(),
            damaged: decision.damaged.into(),
            lengths: decision.lengths.into_iter().map(Into::into).collect(),
            doubles: decision.doubles.into_iter().map(Into::into).collect(),
            named_artist: decision.named_artist,
            named_album: decision.named_album,
            old: decision.old.into(),
            reason: decision.reason,
        }
    }
}
