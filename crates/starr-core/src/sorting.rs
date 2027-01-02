//! What the sorter asks the admin about a delivery it cannot sort by itself,
//! and what it says of those it decided about.
//!
//! An answer is for one question, and a question is for one state of the
//! files: whatever changes since, the sorter asks anew. Old files go to the
//! bin only if the admin was shown all of their names.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::service_report::{InvalidReport, ReportStatus};

/// Most editions the admin can choose from.
pub const MAX_CANDIDATES: usize = 10;
/// Most names of a list that is only there to help; the rest is counted.
pub const MAX_FIRST_NAMES: usize = 20;
/// Most old files, and most bytes of all their names, that can be shown. Of
/// more, none are replaced: a list that is cut is no list to agree to.
pub const MAX_OLD_FILES: usize = 1_000;
pub const MAX_OLD_BYTES: usize = 100_000;
/// Longest path, in bytes: what file systems take.
pub const MAX_PATH: usize = 4_096;
/// Most files of a delivery that are remembered one by one; the rest is
/// counted. More than nearly every album has.
pub const MAX_DELIVERED_FILES: usize = 100;
/// Most kinds of decisions about one delivery.
const MAX_DECISIONS: usize = 6;
/// Longest value that only the sorter reads.
const MAX_OPAQUE: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Findings {
    /// The state of the files, in the sorter's words.
    pub basis: String,
    /// The admin had decided, but the files are not the same any more.
    pub changed: bool,
    /// Editions the admin may choose, the likeliest first.
    pub candidates: Vec<Candidate>,
    /// Set if the old files are in the way and may go.
    pub replacement: Option<Replacement>,
}

/// An edition, and what comes of choosing it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub edition: Uuid,
    /// When it came out, as far as the catalog says it. Not in questions of an
    /// older release.
    #[serde(default)]
    pub date: Option<String>,
    /// Tracks it has, and how many of them the files are.
    pub tracks: u32,
    pub fit: u32,
    /// Tracks without a file.
    pub missing: Names,
    /// Files that would stay in the incoming folder.
    pub left: Names,
    /// Why the sorter does not take it unasked, as a word.
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Names {
    pub count: u32,
    pub first: Vec<String>,
}

impl Names {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn check(&self) -> bool {
        self.first.len() <= MAX_FIRST_NAMES
            && usize::try_from(self.count).is_ok_and(|count| count >= self.first.len())
            && self.first.iter().all(|name| is_plain(name))
    }
}

/// An album as it lies in the music folder now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortedAlbum {
    pub edition: Uuid,
    /// Tracks the edition has.
    pub tracks: u32,
    /// Those without a file.
    pub missing: Names,
}

impl SortedAlbum {
    /// Refuses what cannot be: something was sorted, so one track is there.
    pub fn check(&self) -> Result<(), InvalidReport> {
        let good = self.missing.check() && self.missing.count < self.tracks;
        good.then_some(()).ok_or(InvalidReport::Findings)
    }
}

/// What the sorter can take back of an album.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holds {
    /// The state of the album's folder: another one after every change the
    /// sorter makes.
    pub run: Uuid,
    /// Old files went to the bin for those that are there now.
    #[serde(default)]
    pub replaced: bool,
    pub bin: Option<HeldBin>,
}

/// What went to the bin last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldBin {
    /// `2026-01-31`: they are deleted 30 days after it.
    pub day: String,
    pub files: Names,
    /// The same audio is in the folder, as another edition.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub same: bool,
}

/// What an album in the music folder can be, by the files there are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtherEditions {
    /// What it was sorted as, if it is known.
    pub there: Option<Uuid>,
    /// Some files would return from the bin: the day the first of them went
    /// there, as in [`HeldBin`].
    pub day: Option<String>,
    /// The likeliest first; the one that is there can be among them.
    pub editions: Vec<OtherEdition>,
}

/// An edition the files can get the names and tags of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtherEdition {
    pub edition: Uuid,
    /// Tracks it has, and how many of them there is a file for.
    pub tracks: u32,
    pub fit: u32,
    /// Tracks without a file.
    pub missing: Names,
    /// Files in the folder that are none of its tracks: they would go to the
    /// bin.
    pub left: Names,
    /// Files that would come into the folder: they were set aside, or an
    /// edition before had no track for them.
    pub added: u32,
    /// Files in the folder that would get another name, or another title,
    /// number or disc.
    pub renamed: u32,
    pub retitled: u32,
    /// The sorter's word for all of this: only this is carried out.
    pub plan: String,
}

impl OtherEditions {
    pub fn check(&self) -> Result<(), InvalidReport> {
        let edition = |edition: &OtherEdition| {
            edition.missing.check()
                && edition.left.check()
                && (1..=edition.tracks).contains(&edition.fit)
                && is_opaque(&edition.plan)
        };
        let good = self.editions.len() <= MAX_CANDIDATES
            && self.editions.iter().all(edition)
            && self.day.iter().all(|day| is_day(day));
        good.then_some(()).ok_or(InvalidReport::Findings)
    }
}

impl Holds {
    pub fn check(&self) -> Result<(), InvalidReport> {
        let whole = |bin: &HeldBin| is_day(&bin.day) && bin.files.check();
        let good = self.bin.iter().all(whole);
        good.then_some(()).ok_or(InvalidReport::Findings)
    }
}

/// What came of an admin's word that the sorter had to carry out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Corrected {
    pub outcome: CorrectionOutcome,
    /// `None` if nothing is noted for the album.
    pub holds: Option<Holds>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorrectionOutcome {
    Done {
        /// Files that returned from the bin.
        returned: u32,
        /// Files that could not be moved, and are where they were.
        kept: Names,
        /// What is there now, if it is known.
        album: Option<SortedAlbum>,
    },
    /// Nothing was moved; why, as a word.
    Refused(String),
}

/// What the sorter says of the editions the files of an album can be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Looked {
    /// Why it cannot say, as a word, instead.
    pub found: Result<OtherEditions, String>,
    /// As in [`Corrected`].
    pub holds: Option<Holds>,
}

impl Looked {
    pub fn check(&self) -> Result<(), InvalidReport> {
        match &self.found {
            Ok(found) => found.check()?,
            Err(code) => is_word(code).then_some(()).ok_or(InvalidReport::Findings)?,
        }
        self.holds.as_ref().map_or(Ok(()), Holds::check)
    }
}

impl Corrected {
    pub fn check(&self) -> Result<(), InvalidReport> {
        let good = match &self.outcome {
            CorrectionOutcome::Done { kept, album, .. } => {
                kept.check() && album.iter().all(|album| album.check().is_ok())
            }
            CorrectionOutcome::Refused(code) => is_word(code),
        };
        good.then_some(()).ok_or(InvalidReport::Findings)?;
        self.holds.as_ref().map_or(Ok(()), Holds::check)
    }
}

/// Old files that would go to the bin for the new ones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replacement {
    /// The sorter's permit: for exactly these files.
    pub token: String,
    pub edition: Uuid,
    /// Below the music folder.
    pub folder: String,
    /// All of them.
    pub files: Vec<String>,
}

impl Findings {
    /// Refuses what the admin could not be shown as it is.
    pub fn check(&self) -> Result<(), InvalidReport> {
        let candidate = |candidate: &Candidate| {
            candidate.missing.check()
                && candidate.left.check()
                && is_word(&candidate.reason)
                && candidate.date.as_deref().is_none_or(is_date)
        };
        let replacement = |old: &Replacement| {
            is_opaque(&old.token)
                && is_plain(&old.folder)
                && (1..=MAX_OLD_FILES).contains(&old.files.len())
                && old.files.iter().map(String::len).sum::<usize>() <= MAX_OLD_BYTES
                && old.files.iter().all(|name| is_plain(name))
        };
        let good = is_opaque(&self.basis)
            && self.candidates.len() <= MAX_CANDIDATES
            && self.candidates.iter().all(candidate)
            && self.replacement.iter().all(replacement);
        good.then_some(()).ok_or(InvalidReport::Findings)
    }
}

/// What the sorter decided by itself, or an admin for it. Numbers and names
/// only: whoever shows it has the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    /// Several editions fit, or not all are known: the likeliest was taken.
    SeveralEditions,
    /// The edition an admin chose for an earlier delivery was taken.
    EditionChosen,
    /// Files that are no track of the edition were set aside.
    FilesLeft,
    /// Of several files of one track the best was taken.
    SameTrack,
    /// A length the catalog does not know was believed, as another service
    /// brought the same.
    LengthsBelieved,
    /// Without titles, the tracks were told by number, order and length.
    ByNumber,
    /// Old files went to the bin for these: no track, no quality and nothing
    /// a member gave them on a music server was lost.
    ReplacedOld,
    /// The old files are the whole album and stayed; these were set aside.
    KeptOld,
    /// Sent back: a file is much shorter or longer than its track.
    OtherLength,
    /// Sent back: files name another artist or album.
    OtherNames,
    /// Sent back: the files do not say enough of what they are.
    TooLittle,
    /// Sent back: no edition has enough of the files.
    NotAllFit,
    /// Sent back: the files are another album.
    WrongAlbum,
    /// Sent back: files that end too early or cannot be read.
    Damaged,
    /// Sent back: no audio in it.
    NoAudio,
    /// Sent back: the same files were not wanted before.
    RejectedBefore,
    /// Sent back: better files are wanted, and these are not.
    NotBetter,
    /// An admin said which edition it is. Never by the sorter.
    AdminChose,
    /// An admin let the old files go for the new ones. Never by the sorter.
    AdminReplaced,
    /// An admin kept the old files instead of the new ones. Never by the
    /// sorter.
    AdminKeptOld,
}

impl DecisionKind {
    /// The report it comes with; `None` if it is not the sorter's.
    #[must_use]
    pub const fn status(self) -> Option<ReportStatus> {
        match self {
            Self::SeveralEditions
            | Self::EditionChosen
            | Self::FilesLeft
            | Self::SameTrack
            | Self::LengthsBelieved
            | Self::ByNumber
            | Self::ReplacedOld
            | Self::KeptOld => Some(ReportStatus::Sorted),
            Self::OtherLength
            | Self::OtherNames
            | Self::TooLittle
            | Self::NotAllFit
            | Self::WrongAlbum
            | Self::Damaged
            | Self::NoAudio
            | Self::RejectedBefore
            | Self::NotBetter => Some(ReportStatus::Returned),
            Self::AdminChose | Self::AdminReplaced | Self::AdminKeptOld => None,
        }
    }
}

/// A decision and what it rests on. What does not belong to its kind is
/// empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SorterDecision {
    pub kind: DecisionKind,
    /// Audio files that came.
    pub files: u32,
    /// The edition taken, or of a delivery sent back the one it fits best.
    pub edition: Option<DecidedEdition>,
    /// Editions that were in question too, the likeliest first.
    #[serde(default)]
    pub others: Vec<DecidedEdition>,
    /// The catalog named all editions.
    pub all_known: bool,
    /// Files that are no track of the edition.
    #[serde(default)]
    pub left: Names,
    /// Files that cannot be used.
    #[serde(default)]
    pub damaged: Names,
    #[serde(default)]
    pub lengths: Vec<DecidedLength>,
    #[serde(default)]
    pub doubles: Vec<DecidedDouble>,
    /// What the files say they are.
    pub named_artist: Option<String>,
    pub named_album: Option<String>,
    /// Audio files that were there before. A Starr from before it knows no
    /// such field, so it is only said where it says something.
    #[serde(default, skip_serializing_if = "Names::is_empty")]
    pub old: Names,
    /// Why the old files stayed, as a word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The admin whose decision it is, if it is one and the name was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecidedEdition {
    /// Its release ID at `MusicBrainz`.
    pub id: Uuid,
    /// `1997`, `1997-06` or `1997-06-16`.
    pub date: Option<String>,
    pub tracks: u32,
    /// Tracks a file was found for.
    pub fit: u32,
}

/// A file of another length than its track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecidedLength {
    pub file: String,
    pub track: String,
    pub recording: Uuid,
    pub length_ms: u32,
    pub track_ms: u32,
    /// The file is known to have its end; not every format tells.
    pub whole: bool,
}

/// The files of one track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecidedDouble {
    pub taken: String,
    pub left: Names,
}

impl SorterDecision {
    #[must_use]
    pub fn new(kind: DecisionKind, files: u32) -> Self {
        Self {
            kind,
            files,
            edition: None,
            others: Vec::new(),
            all_known: true,
            left: Names::default(),
            damaged: Names::default(),
            lengths: Vec::new(),
            doubles: Vec::new(),
            named_artist: None,
            named_album: None,
            old: Names::default(),
            reason: None,
            by: None,
        }
    }

    fn check(&self) -> bool {
        let edition = |edition: &DecidedEdition| {
            edition.fit <= edition.tracks && edition.date.as_deref().is_none_or(is_date)
        };
        let named = [&self.named_artist, &self.named_album];
        self.edition.iter().all(edition)
            && self.others.len() <= MAX_CANDIDATES
            && self.others.iter().all(edition)
            && self.left.check()
            && self.damaged.check()
            && self.old.check()
            && self.reason.as_deref().is_none_or(is_word)
            && self.lengths.len() <= MAX_DELIVERED_FILES
            && self
                .lengths
                .iter()
                .all(|length| is_plain(&length.file) && is_plain(&length.track))
            && self.doubles.len() <= MAX_DELIVERED_FILES
            && self
                .doubles
                .iter()
                .all(|double| is_plain(&double.taken) && double.left.check())
            && named.into_iter().flatten().all(|name| is_plain(name))
    }
}

/// Whether a delivery was set aside because the old files are the whole album.
#[must_use]
pub fn kept_old(decisions: &[SorterDecision]) -> bool {
    let mut kinds = decisions.iter().map(|decision| decision.kind);
    kinds.any(|kind| kind == DecisionKind::KeptOld)
}

/// Refuses decisions that do not belong to a report of this status, or
/// cannot be shown.
pub fn check_decisions(
    decisions: &[SorterDecision],
    status: ReportStatus,
) -> Result<(), InvalidReport> {
    let good = decisions.len() <= MAX_DECISIONS
        && decisions
            .iter()
            .all(|decision| decision.kind.status() == Some(status) && decision.check());
    good.then_some(()).ok_or(InvalidReport::Findings)
}

/// The audio files of a delivery as they came: once they are sorted, wrong
/// ones carry the tags of the right album.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivered {
    pub count: u32,
    /// The first [`MAX_DELIVERED_FILES`].
    pub files: Vec<DeliveredFile>,
    /// The admin put them there, and no service brought them.
    #[serde(default)]
    pub own: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveredFile {
    pub path: String,
    /// `flac`, `mp3`, …
    pub format: String,
    pub length_ms: u32,
    /// In kbit/s.
    pub bitrate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub sample_rate: Option<u32>,
    pub whole: bool,
    /// Its tags as read. No disc is not disc 1.
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub disc: Option<u32>,
    pub number: Option<u32>,
    /// A checksum of the file without its tags (SHA-256).
    pub audio: Option<String>,
    /// The track it was taken for.
    pub track: Option<DeliveredTrack>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveredTrack {
    /// `None` if the edition has only one.
    pub disc: Option<u32>,
    pub position: u32,
    pub title: String,
    pub length_ms: Option<u32>,
}

impl Delivered {
    /// Refuses what could not be shown as it is.
    pub fn check(&self) -> Result<(), InvalidReport> {
        let file = |file: &DeliveredFile| {
            let texts = [&file.title, &file.artist, &file.album, &file.album_artist];
            is_plain(&file.path)
                && is_word(&file.format.replace(|c: char| c.is_ascii_digit(), "_"))
                && texts.into_iter().flatten().all(|text| is_plain(text))
                && file.track.iter().all(|track| is_plain(&track.title))
                && file.audio.iter().all(|sum| is_opaque(sum))
        };
        let good = self.files.len() <= MAX_DELIVERED_FILES
            && usize::try_from(self.count).is_ok_and(|count| count >= self.files.len())
            && self.files.iter().all(file);
        good.then_some(()).ok_or(InvalidReport::Findings)
    }
}

fn is_day(text: &str) -> bool {
    text.len() == 10 && is_date(text)
}

/// `1997`, `1997-06` or `1997-06-16`.
fn is_date(text: &str) -> bool {
    [4, 7, 10].contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

fn is_opaque(text: &str) -> bool {
    (1..=MAX_OPAQUE).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_graphic())
}

fn is_word(text: &str) -> bool {
    (1..=40).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// One line in which nothing is hidden or turned around.
fn is_plain(text: &str) -> bool {
    (1..=MAX_PATH).contains(&text.len()) && !text.contains(hides)
}

fn hides(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// `text` as [`Findings::check`] takes it: what would hide something is seen.
#[must_use]
pub fn plain(text: &str) -> String {
    const SEEN: &str = "\u{fffd}";
    let text = text.replace(hides, SEEN);
    if text.is_empty() {
        SEEN.to_owned()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn findings() -> Findings {
        let names = |count, first: &[&str]| Names {
            count,
            first: first.iter().map(|&name| name.to_owned()).collect(),
        };
        Findings {
            basis: "a1".to_owned(),
            changed: false,
            candidates: vec![Candidate {
                edition: Uuid::from_u128(1),
                date: Some("1997-06".to_owned()),
                tracks: 12,
                fit: 11,
                missing: names(1, &["1-12 Last"]),
                left: names(30, &["13  - Bonus.flac"]),
                reason: "not_all_fit".to_owned(),
            }],
            replacement: Some(Replacement {
                token: "b2".to_owned(),
                edition: Uuid::from_u128(1),
                folder: "Artist/Album".to_owned(),
                files: vec!["01 - Old.mp3".to_owned()],
            }),
        }
    }

    #[test]
    fn a_decision_belongs_to_its_report_and_can_be_shown() {
        type Change = fn(&mut SorterDecision);
        use DecisionKind::{AdminChose, AdminKeptOld, AdminReplaced, FilesLeft, OtherLength};
        let check = |decision: SorterDecision, status| check_decisions(&[decision], status).is_ok();
        let of = |kind| SorterDecision::new(kind, 12);
        let (sorted, returned) = (ReportStatus::Sorted, ReportStatus::Returned);
        assert!(check(of(FilesLeft), sorted) && !check(of(FilesLeft), returned));
        assert!(check(of(OtherLength), returned) && !check(of(OtherLength), sorted));
        for admins in [AdminChose, AdminReplaced, AdminKeptOld] {
            assert!(!check(of(admins), sorted) && !check(of(admins), returned));
        }
        let edition = |date: &str, fit| {
            Some(DecidedEdition {
                id: Uuid::from_u128(1),
                date: Some(date.to_owned()),
                tracks: 12,
                fit,
            })
        };
        let hidden: [Change; 3] = [
            |d| d.named_album = Some("a\nb".to_owned()),
            |d| d.left.first = vec!["a\u{202e}b".to_owned()],
            |d| d.others = vec![d.edition.clone().unwrap(); MAX_CANDIDATES + 1],
        ];
        for change in hidden {
            let mut decision = of(FilesLeft);
            decision.edition = edition("1997-06", 11);
            assert!(check(decision.clone(), sorted));
            change(&mut decision);
            assert!(!check(decision, sorted));
        }
        for (date, fit) in [("<b>1", 3), ("1997", 13)] {
            let mut decision = of(FilesLeft);
            decision.edition = edition(date, fit);
            assert!(!check(decision, sorted), "{date} {fit}");
        }
    }

    #[test]
    fn a_delivery_names_as_many_files_as_it_has_at_most() {
        let file = DeliveredFile {
            path: "01 - One.mp3".to_owned(),
            format: "mp3".to_owned(),
            length_ms: 1,
            bitrate: None,
            bit_depth: None,
            sample_rate: None,
            whole: false,
            title: None,
            artist: None,
            album: None,
            album_artist: None,
            disc: None,
            number: None,
            audio: None,
            track: None,
        };
        let check = |count, files: Vec<DeliveredFile>| {
            let own = false;
            Delivered { count, files, own }.check().is_ok()
        };
        assert!(check(0, Vec::new()) && check(300, vec![file.clone(); MAX_DELIVERED_FILES]));
        assert!(!check(0, vec![file.clone()]));
        assert!(!check(300, vec![file.clone(); MAX_DELIVERED_FILES + 1]));
        let hidden = DeliveredFile {
            title: Some("a\u{200b}b".to_owned()),
            ..file
        };
        assert!(!check(1, vec![hidden]));
    }

    #[test]
    fn an_album_lacks_fewer_tracks_than_it_has() {
        let album = |tracks, count, first: &[&str]| {
            let first = first.iter().map(|&name| name.to_owned()).collect();
            SortedAlbum {
                edition: Uuid::from_u128(1),
                tracks,
                missing: Names { count, first },
            }
            .check()
            .is_ok()
        };
        assert!(album(10, 0, &[]) && album(18, 5, &["1-1 First"]));
        assert!(!album(0, 0, &[]) && !album(5, 5, &[]) && !album(5, 0, &["1-1 First"]));
        assert!(!album(5, 1, &["a\nb"]));
    }

    #[test]
    fn a_list_the_admin_agrees_to_is_whole_and_readable() {
        type Change = fn(&mut Findings);
        assert_eq!(findings().check(), Ok(()));
        let bad: [Change; 10] = [
            |f| f.replacement.as_mut().unwrap().files.clear(),
            |f| f.replacement.as_mut().unwrap().files = vec!["a".to_owned(); MAX_OLD_FILES + 1],
            |f| f.replacement.as_mut().unwrap().files = vec!["a".repeat(4_000); 26],
            |f| f.replacement.as_mut().unwrap().files[0] = "a\u{202e}b".to_owned(),
            |f| f.replacement.as_mut().unwrap().files[0] = "a\nb".to_owned(),
            |f| f.replacement.as_mut().unwrap().token.clear(),
            |f| f.candidates = vec![f.candidates[0].clone(); MAX_CANDIDATES + 1],
            |f| f.candidates[0].left.count = 0,
            |f| f.candidates[0].reason = "Two words".to_owned(),
            |f| f.candidates[0].date = Some("<b>1".to_owned()),
        ];
        for (at, change) in bad.into_iter().enumerate() {
            let mut found = findings();
            change(&mut found);
            assert_eq!(found.check(), Err(InvalidReport::Findings), "{at}");
        }
    }
}
