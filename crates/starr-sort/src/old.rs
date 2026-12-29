//! Whether old files go for new ones without a question, or stay without one.
//!
//! They go only where nothing is lost: no track, no quality, and nothing a
//! member gave them on any music server. What each kind of server knows a
//! file by was measured; whatever was not measured counts as a loss. They
//! stay if they are the whole album. In every other case an admin is asked.

use std::collections::{HashMap, HashSet};
use std::slice::from_ref;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::album::Edition;
use crate::choose::{Decision, Fit, Quality, Rival, Sure, is_worse};
use crate::clues::{AudioFile, Clues};
use crate::note::Note;
use crate::plan::{PlannedFile, Shelf, on_shelf, track_of};
use crate::report::Sorted;
use crate::run::Order;
use crate::tags::{Format, Tags};

/// Two files of one recording differ by less.
const SAME_LENGTH_MS: u32 = 3_000;
/// A file that differs more from its track is not all of it.
const OTHER_LENGTH_MS: u32 = 12_000;

/// Why old files that are the whole album stayed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhyKept {
    /// The new files lack tracks of their edition.
    Incomplete,
    /// The new edition lacks a recording the old files have.
    OtherTracks,
    /// A new file is of lower quality than the one it would replace.
    Worse,
    /// The same edition in the same quality.
    NoBetter,
    /// It is not certain enough what the new files are, or which old file each
    /// stands for.
    Unsure,
    /// Members would lose stars, play counts or playlist entries on a music
    /// server, or nobody knows.
    MembersLose,
    /// An admin had a word on this album before, or there is no music server
    /// to judge by.
    NotAllowed,
}

/// The delivery that did not take the place of the old files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// The edition it is.
    pub release: Uuid,
    pub tracks: usize,
    pub fit: usize,
    /// The old audio files; paths below their folder.
    pub old: Vec<String>,
    pub why: WhyKept,
}

/// The old files and those that came.
pub(crate) struct Old<'a> {
    pub order: &'a Order,
    /// [`Order::decide`].
    pub servers: &'a [String],
    pub fit: &'a Fit,
    pub files: &'a [AudioFile],
    pub shelf: &'a Shelf,
    /// Both are the same edition.
    pub same_edition: bool,
}

impl Old<'_> {
    /// Why the old files may not go without a question for a complete album;
    /// `None`: they may.
    /// `planned`: the new files, with all old ones gone. `stamps`: of the old
    /// files.
    pub fn why_not(
        &self,
        planned: &[PlannedFile],
        note: Option<&Note>,
        stamps: &[(String, String)],
    ) -> Option<WhyKept> {
        // An admin took something back here, or chose the edition.
        let wishes = &self.order.wishes;
        let had_a_word = note.is_some_and(|note| note.last.is_some())
            || wishes.chosen.is_some()
            || wishes.wanted.is_some();
        if self.servers.is_empty() || had_a_word {
            return Some(WhyKept::NotAllowed);
        }
        // Other recordings can have the same titles, as mono and stereo do:
        // where another edition may be meant, only the files can say which.
        let named = planned.iter().all(|file| self.names_recording(file));
        let is_clear = |decision: &Decision| named && matches!(decision, Decision::Edition { .. });
        if self.fit.sure == Sure::Numbers || !self.fit.decisions.iter().all(is_clear) {
            return Some(WhyKept::Unsure);
        }
        let pairs = match self.pairs(planned) {
            Ok(pairs) => pairs,
            Err(why) => return Some(why),
        };
        if !named && planned.iter().any(|file| self.has_a_double(file, planned)) {
            return Some(WhyKept::Unsure);
        }
        // By both: small files wanted never cost lossless ones.
        let qualities = [self.order.wishes.quality, Quality::Best];
        let worse = |new: &AudioFile, old: &AudioFile| {
            qualities
                .iter()
                .any(|&quality| is_worse(&[new], from_ref(old), quality))
        };
        if pairs.iter().any(|pair| worse(pair.new, pair.old)) {
            return Some(WhyKept::Worse);
        }
        if self.same_edition && !pairs.iter().any(|pair| worse(pair.old, pair.new)) {
            return Some(WhyKept::NoBetter);
        }
        let is_safe = |pair: &Pair| {
            let known = Known::of(pair, note, stamps);
            let mut servers = self.servers.iter();
            pair.is_measured() && servers.all(|server| known.loses_nothing(server))
        };
        (self.order.album.is_compilation() || !pairs.iter().all(is_safe))
            .then_some(WhyKept::MembersLose)
    }

    /// Every old file with the new one of the same recording.
    fn pairs<'p>(&'p self, planned: &'p [PlannedFile]) -> Result<Vec<Pair<'p>>, WhyKept> {
        let mut new = HashMap::new();
        for file in planned {
            if self.contradicts(file) {
                return Err(WhyKept::Unsure);
            }
            if new.insert(file.tags.recording.clone(), file).is_some() {
                return Err(WhyKept::Unsure);
            }
        }
        let mut paired = HashSet::new();
        let mut pairs = Vec::new();
        for old in &self.shelf.files {
            let recording = Clues::new(old).recording.ok_or(WhyKept::Unsure)?;
            let recording = Some(recording.to_string());
            let planned = *new.get(&recording).ok_or(WhyKept::OtherTracks)?;
            let new = self.files.get(planned.file).ok_or(WhyKept::Unsure)?;
            let (now, before) = (new.facts.sound.length_ms, old.facts.sound.length_ms);
            if !paired.insert(recording)
                || now.abs_diff(before) > SAME_LENGTH_MS
                || !new.facts.whole
                || new.facts.sound.channels != old.facts.sound.channels
            {
                return Err(WhyKept::Unsure);
            }
            pairs.push(Pair { old, new, planned });
        }
        Ok(pairs)
    }

    /// A new file says itself which recording it is.
    fn names_recording(&self, planned: &PlannedFile) -> bool {
        let file = self.files.get(planned.file);
        file.is_some_and(|file| Clues::new(file).recording.is_some())
    }

    /// Another edition has another recording in the same place that is as
    /// long, or whose length nobody knows.
    fn has_a_double(&self, file: &PlannedFile, planned: &[PlannedFile]) -> bool {
        let Some(new) = self.files.get(file.file) else {
            return true;
        };
        let length = new.facts.sound.length_ms;
        let mut tracks = self.order.album.editions.iter().flat_map(Edition::tracks);
        tracks.any(|(_, track)| {
            let recording = Some(track.recording.to_string());
            Some(track.position) == file.tags.number
                && !planned.iter().any(|file| file.tags.recording == recording)
                && track
                    .length_ms
                    .is_none_or(|ms| ms.abs_diff(length) <= SAME_LENGTH_MS)
        })
    }

    /// A new file says that it is something else than what it was taken for.
    fn contradicts(&self, planned: &PlannedFile) -> bool {
        let Some(file) = self.files.get(planned.file) else {
            return true;
        };
        let (says, taken) = (Clues::new(file), &planned.tags);
        [
            (says.recording, &taken.recording),
            (says.track, &taken.track),
            (says.release, &taken.release),
        ]
        .into_iter()
        .any(|(says, taken)| says.is_some_and(|id| taken.as_deref() != Some(&*id.to_string())))
    }

    /// No admin wants another edition.
    fn is_wanted(&self, release: Uuid) -> bool {
        let wishes = &self.order.wishes;
        let mut asked = wishes.chosen.iter().chain(&wishes.wanted);
        asked.all(|&wanted| wanted == release)
    }

    /// The album as the old files are it, if nothing is missing.
    pub fn whole(&self) -> Option<Sorted> {
        let release = self.shelf.release()?;
        let mut editions = self.order.album.editions.iter();
        let edition = editions.find(|edition| edition.id == release)?;
        let tracks: Vec<_> = edition.tracks().collect();
        let is_a_track = |file: &AudioFile| {
            let length = file.facts.sound.length_ms;
            track_of(file, &tracks).is_some_and(|at| {
                let expected = tracks[at].1.length_ms;
                expected.is_none_or(|ms| ms.abs_diff(length) <= OTHER_LENGTH_MS)
            })
        };
        let mut files = self.shelf.files.iter();
        if !self.is_wanted(release) || !files.all(|file| file.facts.whole && is_a_track(file)) {
            return None;
        }
        Some(on_shelf(self.shelf, edition)).filter(|album| album.missing.is_empty())
    }

    /// What is told once they went.
    pub fn replaced(&self) -> Decision {
        let fit = self.shelf.files.len();
        let there = self.shelf.release().map(|release| {
            let mut editions = self.order.album.editions.iter();
            let known = editions.find(|edition| edition.id == release);
            Rival {
                release,
                tracks: known.map_or(fit, |edition| edition.tracks().count()),
                fit,
            }
        });
        Decision::ReplacedOld {
            there,
            old: self.shelf.files.iter().map(|f| f.path.clone()).collect(),
        }
    }
}

/// An old file and the new one of the same recording.
struct Pair<'a> {
    old: &'a AudioFile,
    new: &'a AudioFile,
    planned: &'a PlannedFile,
}

impl Pair<'_> {
    /// Whether anybody ever looked at what servers make of files like these.
    fn is_measured(&self) -> bool {
        let is_known = |file: &AudioFile| matches!(file.facts.format, Format::Flac | Format::Mp3);
        let (old, new) = (&self.old.facts.tags, &self.planned.tags);
        is_known(self.old)
            && is_known(self.new)
            && new.discs == Some(1)
            && old.album_artist == new.album_artist
            && old.number == new.number
    }
}

/// By what a server can know a new file as the old one.
struct Known {
    /// Folder, name and extension.
    path: bool,
    /// Album artist, album, disc, number and title.
    names: bool,
    /// `MusicBrainz`'s ID of the track on its edition.
    id: bool,
}

impl Known {
    fn of(pair: &Pair, note: Option<&Note>, stamps: &[(String, String)]) -> Self {
        let (old, new) = (&pair.old.facts.tags, &pair.planned.tags);
        let path = &pair.old.path;
        // A server may keep to what a file said when it saw it first.
        let before = match note.filter(|note| note.placed.iter().any(|f| f.name == *path)) {
            None => true,
            Some(note) => stamps
                .iter()
                .find(|(name, _)| name == path)
                .and_then(|(name, stamp)| note.placed(name, stamp))
                .and_then(|file| file.came.as_ref())
                .is_some_and(|came| same_names(&came.tags, new)),
        };
        Self {
            path: *path == pair.planned.name,
            names: same_names(old, new) && before,
            id: old.track.is_some() && old.track == new.track && old.release == new.release,
        }
    }

    /// Whether all stars, play counts and playlist entries stay on this kind
    /// of server.
    fn loses_nothing(&self, server: &str) -> bool {
        match server {
            "navidrome" => self.path || self.id,
            "jellyfin" => self.path,
            "emby" => self.path && self.names,
            _ => false,
        }
    }
}

fn same_names(old: &Tags, new: &Tags) -> bool {
    // No disc is not disc 1.
    old.album_artist == new.album_artist
        && old.album == new.album
        && old.disc == new.disc
        && old.number == new.number
        && old.title == new.title
}
