//! Which edition a delivery is, and which file is which track.
//!
//! A file belongs to a track because an ID says so or because at least two
//! of title, number and length agree. Length alone never decides: that is
//! how two tracks get swapped. A clearly different length always leaves a
//! doubt, whatever else agrees.

use std::cmp::{Ordering, Reverse};
use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::album::credit_line;
use crate::album::{Album, Credit, Edition, Track};
use crate::clues::{AudioFile, Clues, Likeness, compare_titles, same_name, telling_words};
use crate::report::MissingTrack;
use crate::tags::Format;

/// Lengths this close are the same: encoders and catalogs round.
const SAME_LENGTH_MS: u32 = 3_000;
/// Further apart, it is another recording.
const OTHER_LENGTH_MS: u32 = 12_000;
/// Most candidates named when it is unclear, and most rivals of the one that
/// was taken.
const MAX_CANDIDATES: usize = 10;
/// Of files that no edition has all of, so many have to fit one that is not
/// whole with them. A guess, to be tested on real deliveries.
const ENOUGH: (usize, usize) = (3, 4);
/// Fewer files without a title say nothing, whatever their lengths are.
const MIN_BY_NUMBER: usize = 3;

/// In which quality music is wanted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Quality {
    #[default]
    Best,
    Lossless,
    /// To save space.
    Compact,
}

/// The length a recording had in a delivery of another service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeardLength {
    pub recording: Uuid,
    pub length_ms: u32,
}

/// What besides the files and the album decides.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wishes {
    /// The admin's word on these very files: only that edition counts,
    /// numbers are enough, and files that are no track of it are left out.
    pub chosen: Option<Uuid>,
    /// What the admin chose for an earlier delivery: no other edition is
    /// taken, but the files have to fit it as they would have to any other.
    pub wanted: Option<Uuid>,
    pub quality: Quality,
    /// Believed against the catalog.
    pub heard: Vec<HeardLength>,
}

/// What a delivery turned out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Fits(Fit),
    Unclear {
        reason: Unclear,
        /// Best first.
        candidates: Vec<Candidate>,
        /// Files that are a track but for their length.
        lengths: Vec<OtherLength>,
    },
    /// Most files name another album or titles of no edition.
    WrongAlbum {
        /// What the files say they are.
        album: Option<String>,
        artist: Option<String>,
        release_group: Option<Uuid>,
        /// As for [`Choice::Unclear`]: the files may still be this album.
        candidates: Vec<Candidate>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fit {
    pub release: Uuid,
    pub sure: Sure,
    /// File and track, each as its place in the lists given.
    pub tracks: Vec<(usize, usize)>,
    /// Files of a track that a better fitting file already is.
    pub spare: Vec<usize>,
    /// Places of the tracks without a file. The album is incomplete then.
    pub missing: Vec<usize>,
    /// What was not clear from the files alone.
    pub decisions: Vec<Decision>,
}

/// Something the files left open, and what else there was. Paths are those
/// of the delivered files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Decision {
    /// Others with different tracks fit as well, or may.
    Edition {
        /// Best first.
        rivals: Vec<Rival>,
        all_known: bool,
    },
    /// The edition the admin chose earlier.
    AsChosen,
    /// Files that are no track of the edition.
    FilesLeft { left: Vec<String> },
    /// Several files were the same track.
    SameTrack { tracks: Vec<Doubles> },
    /// Not the length the catalog says, but another service had it too.
    LengthsBelieved { lengths: Vec<OtherLength> },
    /// Without titles, by number, order and length.
    ByNumber,
    /// Old files went to the bin for these without a question. `there`: the
    /// edition they were, if they agreed on one.
    ReplacedOld {
        there: Option<Rival>,
        old: Vec<String>,
    },
}

/// Another edition that was in question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rival {
    pub release: Uuid,
    pub tracks: usize,
    pub fit: usize,
}

/// The files of one track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doubles {
    pub taken: String,
    pub left: Vec<String>,
}

/// What the choice rests on, from the best to the least.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sure {
    /// `MusicBrainz` IDs in every file.
    Ids,
    /// Titles, with number or length.
    Titles,
    /// Number and length of every track, without titles.
    Numbers,
    /// The admin named the edition.
    Chosen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unclear {
    /// The album came without a single edition to compare with.
    NoEdition,
    /// The files say too little: no titles, or names like `audio_1`, and
    /// numbers and lengths that several editions have; or one of them could
    /// be several tracks.
    TooLittle,
    /// No edition has enough of the files.
    NotAllFit,
    /// Titles and numbers agree, but a file is much shorter or longer than
    /// its track: another version, or cut off.
    OtherLength,
    /// The files name another artist or another album.
    OtherNames,
}

/// A file much shorter or longer than its track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtherLength {
    pub path: String,
    pub length_ms: u32,
    pub track_ms: u32,
    /// The title of the track, and its recording.
    pub track: String,
    pub recording: Uuid,
    /// The file is known to have its end.
    pub whole: bool,
}

/// An edition the admin may choose, and what comes of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub release: Uuid,
    /// Tracks it has, and how many of them the files are.
    pub tracks: usize,
    pub fit: usize,
    /// Tracks without a file.
    pub missing: Vec<MissingTrack>,
    /// Paths of the files that would stay where they are.
    pub left: Vec<String>,
    /// Why it is not taken unasked.
    pub reason: Unclear,
}

/// Finds the edition. `preferred` is the one whose tracks lie in the music
/// folder already: it wins if it has all the files. An edition in `wishes`
/// that is none of the album is no word at all.
///
/// Otherwise the likeliest edition wins: that most files fit, then with the
/// fewest tracks missing, official, and the earliest. The same files give the
/// same answer, in whatever order they and the editions come.
#[must_use]
pub fn choose(
    files: &[AudioFile],
    album: &Album,
    preferred: Option<Uuid>,
    wishes: &Wishes,
) -> Choice {
    in_case(files, album, preferred, wishes, |case| {
        case.chosen().unwrap_or_else(|| case.decide(preferred))
    })
}

/// Every edition an admin may choose for the files, as [`choose`] would take
/// it then: the same ones, in the same order, as if it were
/// [`Choice::Unclear`].
#[must_use]
pub fn editions(files: &[AudioFile], album: &Album, wishes: &Wishes) -> Vec<Fit> {
    in_case(files, album, None, wishes, |case| {
        let found = case.possible();
        found
            .map(|(_, m)| m.fit(Sure::Chosen, Vec::new()))
            .collect()
    })
}

fn in_case<T>(
    files: &[AudioFile],
    album: &Album,
    preferred: Option<Uuid>,
    wishes: &Wishes,
    then: impl FnOnce(&Case) -> T,
) -> T {
    let clues: Vec<Clues> = files.iter().map(|file| clues_of(file, album)).collect();
    let versions = album.versions();
    // A recording is as long in the editions that do not say so.
    let recordings: HashMap<Uuid, u32> = album
        .editions
        .iter()
        .flat_map(Edition::tracks)
        .filter_map(|(_, track)| Some((track.recording, track.length_ms?)))
        .collect();
    let with_tracks = || {
        let editions = album.editions.iter();
        editions.filter(|edition| edition.tracks().next().is_some())
    };
    let facts = Known {
        files,
        clues: &clues,
        recordings: &recordings,
        versions: &versions,
        wishes,
    };
    let find = |id: Option<Uuid>| with_tracks().find(|edition| Some(edition.id) == id);
    let wanted = find(wishes.wanted);

    let mut matches: Vec<Match> = with_tracks()
        .map(|edition| Match::new(&facts, edition, false))
        .collect();
    // An edition must not win because the catalog knows more about it.
    let lengths = matches
        .iter()
        .filter(|m| m.homeless.is_empty())
        .all(|m| m.pairs.iter().all(|p| p.same_length.is_some()));
    matches.sort_by_cached_key(|m| {
        let is_wanted = wanted.is_some_and(|edition| edition.id == m.edition.id);
        Reverse((is_wanted, m.rank(&clues, lengths, preferred)))
    });

    let case = Case {
        known: facts,
        album,
        matches: &matches,
        wanted,
        telling: telling(files, &clues, album, &versions),
        lengths,
    };
    then(&case)
}

/// The files, and every edition compared with them, the likeliest first.
struct Case<'a> {
    known: Known<'a>,
    album: &'a Album,
    matches: &'a [Match<'a>],
    /// The admin chose it earlier.
    wanted: Option<&'a Edition>,
    /// For each file whether it says anything.
    telling: Vec<bool>,
    /// Every edition in question knows its lengths.
    lengths: bool,
}

impl Case<'_> {
    /// The admin's word, if any file is a track of that edition.
    fn chosen(&self) -> Option<Choice> {
        let chosen = self.known.wishes.chosen?;
        let m = self.matches.iter().find(|m| m.edition.id == chosen)?;
        let found = Match::new(&self.known, m.edition, true);
        (!found.pairs.is_empty()).then(|| Choice::Fits(found.fit(Sure::Chosen, Vec::new())))
    }

    fn decide(&self, preferred: Option<Uuid>) -> Choice {
        let (files, clues) = (self.known.files, self.known.clues);
        // The files name another album. IDs do get merged, so the admin may
        // know better.
        let foreign = clues.iter().filter(|c| self.is_foreign(c)).count();
        if foreign * 2 > files.len() {
            return self.wrong();
        }
        let Some(best) = self.matches.first() else {
            return self.unclear(Unclear::NoEdition, Vec::new());
        };
        if let Some(reason) = self.doubt(best) {
            // Files that say themselves that they are of another album, and
            // of no edition of this one.
            let others = best.homeless.iter().filter(|&file| {
                self.telling[*file]
                    && !names_album(&files[*file], self.album, self.known.versions)
                    && self.matches.iter().all(|m| m.homeless.contains(file))
            });
            if reason == Unclear::NotAllFit && others.count() * 2 > files.len() {
                return self.wrong();
            }
            return self.unclear(reason, best.other_lengths(files));
        }
        let quality = best.quality(clues, self.lengths);
        let as_good = |other: &&Match| other.quality(clues, self.lengths) == quality;
        let rivals = || self.matches[1..].iter().filter(as_good);
        if let Some(rival) = rivals().find(|m| m.count(Kind::Weak) > 0) {
            return self.unclear(Unclear::OtherLength, rival.other_lengths(files));
        }
        let sure = if best.count(Kind::Id) == best.pairs.len() {
            Sure::Ids
        } else if best.count(Kind::Number) > 0 {
            Sure::Numbers
        } else {
            Sure::Titles
        };
        let mut decisions = Vec::new();
        if self.wanted.is_some() {
            decisions.push(Decision::AsChosen);
        } else {
            let is_there = preferred == Some(best.edition.id);
            let others = rivals().filter(|m| !is_there && !same_tracks(best.edition, m.edition));
            let rivals: Vec<Rival> = others.take(MAX_CANDIDATES).map(Match::rival).collect();
            let all_known = self.album.complete || is_there || sure == Sure::Ids;
            if !rivals.is_empty() || !all_known {
                decisions.push(Decision::Edition { rivals, all_known });
            }
        }
        decisions.extend(best.decisions(files));
        Choice::Fits(best.fit(sure, decisions))
    }

    fn is_foreign(&self, clues: &Clues) -> bool {
        clues
            .release_group
            .is_some_and(|group| group != self.album.id)
    }

    /// Whether no edition with other tracks has all the files too; beside one
    /// that is whole with them, only another whole one counts.
    fn is_only(&self, m: &Match) -> bool {
        let is_rival = |other: &&Match| {
            other.homeless.is_empty() && (!m.missing.is_empty() || other.missing.is_empty())
        };
        let mut rivals = self.matches.iter().filter(is_rival);
        self.wanted
            .is_some_and(|edition| edition.id == m.edition.id)
            || (self.album.complete || m.missing.is_empty())
                && rivals.all(|other| same_tracks(m.edition, other.edition))
    }

    /// What speaks against an edition.
    fn doubt(&self, m: &Match) -> Option<Unclear> {
        let Known {
            files,
            clues,
            versions,
            ..
        } = self.known;
        let fitting = files.len() - m.homeless.len();
        if m.tied {
            return Some(Unclear::TooLittle);
        }
        if !m.missing.is_empty() && fitting * ENOUGH.1 < files.len() * ENOUGH.0 {
            let says = m.homeless.iter().any(|&file| self.telling[file]);
            return Some(if says {
                Unclear::NotAllFit
            } else {
                Unclear::TooLittle
            });
        }
        let tracks: Vec<&Track> = m.edition.tracks().map(|(_, track)| track).collect();
        let foreign = |p: &Pair| {
            p.kind != Kind::Id
                && (self.is_foreign(&clues[p.file])
                    || other_names(&files[p.file], self.album, tracks[p.track], versions))
        };
        m.doubt(|| self.is_only(m))
            .or_else(|| m.pairs.iter().any(foreign).then_some(Unclear::OtherNames))
    }

    /// What the admin may choose; `reason` is that of an edition nothing
    /// speaks against.
    fn candidates(&self, reason: Unclear) -> Vec<Candidate> {
        let possible = self.possible().map(|(m, found)| {
            let reason = self.doubt(m).unwrap_or(reason);
            found.candidate(self.known.files, reason)
        });
        possible.collect()
    }

    /// Editions any file is a track of, and what they are once chosen.
    fn possible(&self) -> impl Iterator<Item = (&Match<'_>, Match<'_>)> {
        others_first(self.matches)
            .map(|m| (m, Match::new(&self.known, m.edition, true)))
            .filter(|(_, found)| !found.pairs.is_empty())
            .take(MAX_CANDIDATES)
    }

    fn unclear(&self, reason: Unclear, lengths: Vec<OtherLength>) -> Choice {
        Choice::Unclear {
            reason,
            candidates: self.candidates(reason),
            lengths,
        }
    }

    fn wrong(&self) -> Choice {
        let candidates = self.candidates(Unclear::NotAllFit);
        wrong_album(self.known.files, self.known.clues, candidates)
    }
}

/// Editions with other tracks first: which of the same it is matters less.
fn others_first<'a>(matches: &'a [Match<'a>]) -> impl Iterator<Item = &'a Match<'a>> {
    let (mut others, mut same) = (Vec::<&Match>::new(), Vec::new());
    for m in matches {
        if others.iter().any(|o| same_tracks(o.edition, m.edition)) {
            same.push(m);
        } else {
            others.push(m);
        }
        if others.len() == MAX_CANDIDATES {
            break;
        }
    }
    others.into_iter().chain(same)
}

fn wrong_album(files: &[AudioFile], clues: &[Clues], candidates: Vec<Candidate>) -> Choice {
    let first = |field: fn(&AudioFile) -> &Option<String>| {
        files.iter().find_map(|file| field(file).clone())
    };
    Choice::WrongAlbum {
        album: first(|f| &f.facts.tags.album),
        artist: first(|f| &f.facts.tags.album_artist).or(first(|f| &f.facts.tags.artist)),
        release_group: clues.iter().find_map(|c| c.release_group),
        candidates,
    }
}

/// For each file whether it says anything: that it is of another album, or a
/// title. One that several files have but for a number is none, nor is one
/// that most of them have.
fn telling(files: &[AudioFile], clues: &[Clues], album: &Album, versions: &[&str]) -> Vec<bool> {
    let mut titles: HashMap<String, Vec<&str>> = HashMap::new();
    for title in clues.iter().filter_map(|clue| clue.title.as_deref()) {
        titles.entry(telling_words(title)).or_default().push(title);
    }
    let tells = |title: &str| {
        let alike = &titles[&telling_words(title)];
        !telling_words(title).is_empty()
            && alike.iter().all(|other| *other == title)
            && (alike.len() == 1 || alike.len() * 2 <= files.len())
    };
    let title = |clue: &Clues| clue.title.as_deref().is_some_and(tells);
    clues
        .iter()
        .zip(files)
        .map(|(clue, file)| title(clue) || other_album(file, album, versions))
        .collect()
}

/// Of `Artist - Title` only the title counts.
fn clues_of(file: &AudioFile, album: &Album) -> Clues {
    let mut clues = Clues::new(file);
    if let Some((name, title)) = clues.title.as_deref().and_then(|t| t.split_once(" - "))
        && is_on_album(name, album)
        && !title.trim().is_empty()
    {
        clues.title = Some(title.trim().to_owned());
    }
    clues
}

/// Whether a file names another artist or another album: a tribute has the
/// same titles.
fn other_names(file: &AudioFile, album: &Album, track: &Track, versions: &[&str]) -> bool {
    let tags = &file.facts.tags;
    let other_artist = tags.album_artist.is_none()
        && tags.artist.as_ref().is_some_and(|name| {
            !is_one_of(name, &album.artists) && !is_one_of(name, &track.artists)
        });
    other_artist || other_album(file, album, versions)
}

/// Whether a file names another album, or one by another artist.
fn other_album(file: &AudioFile, album: &Album, versions: &[&str]) -> bool {
    let tags = &file.facts.tags;
    let (artist, title) = (tags.album_artist.as_deref(), tags.album.as_deref());
    artist.is_some_and(|name| !is_one_of(name, &album.artists))
        || title.is_some_and(|title| !same_name(title, &album.title, versions))
}

/// Whether the tags of a file name this very album. Its titles may be in
/// another language. Without an album artist the artist has to be on it: many
/// albums are called `Live`.
fn names_album(file: &AudioFile, album: &Album, versions: &[&str]) -> bool {
    let tags = &file.facts.tags;
    let artist = tags.artist.as_deref();
    tags.album.is_some()
        && !other_album(file, album, versions)
        && (tags.album_artist.is_some() || artist.is_none_or(|name| is_on_album(name, album)))
}

/// Whether the album or a track of it is by the artist.
fn is_on_album(name: &str, album: &Album) -> bool {
    let discs = album.editions.iter().flat_map(|edition| &edition.discs);
    is_one_of(name, &album.artists)
        || discs
            .flatten()
            .any(|track| !track.artists.is_empty() && is_one_of(name, &track.artists))
}

fn is_one_of(name: &str, credit: &[Credit]) -> bool {
    same_name(name, &credit_line(credit), &[])
        || credit
            .iter()
            .any(|artist| same_name(name, &artist.name, &[]))
}

/// Why a file is a track; a later one beats an earlier one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// Something contradicts: another length, or another title that the
    /// admin's choice outweighs.
    Weak,
    /// Only the title is known to agree.
    Little,
    /// Number and length, no title known.
    Number,
    Title,
    Id,
}

#[derive(Debug, Clone, Copy)]
struct Pair {
    file: usize,
    track: usize,
    kind: Kind,
    /// How much agrees, to choose between pairs of one kind.
    points: u8,
    /// `None`: the catalog knows no length.
    same_length: Option<bool>,
    track_ms: Option<u32>,
    /// Another length than the catalog's, but believed.
    believed: bool,
}

/// What every edition is compared with.
#[derive(Clone, Copy)]
struct Known<'a> {
    files: &'a [AudioFile],
    clues: &'a [Clues],
    recordings: &'a HashMap<Uuid, u32>,
    versions: &'a [&'a str],
    wishes: &'a Wishes,
}

struct Match<'a> {
    edition: &'a Edition,
    pairs: Vec<Pair>,
    missing: Vec<usize>,
    /// With its track, as a place in the edition.
    spare: Vec<(usize, usize)>,
    /// Files that are no track of this edition.
    homeless: Vec<usize>,
    /// Some of them because they could be several tracks.
    tied: bool,
}

/// How well an edition fits; the bigger the better.
type Fitness = (Reverse<usize>, usize, Reverse<usize>, Reverse<usize>);

impl<'a> Match<'a> {
    fn new(known: &Known, edition: &'a Edition, chosen: bool) -> Self {
        let &Known {
            files,
            clues,
            recordings,
            versions,
            wishes,
        } = known;
        let tracks: Vec<(u32, &Track)> = edition.tracks().collect();
        let discs = edition.discs.len();
        // Counted through all discs: a number no single disc has says so.
        let longest = edition.discs.iter().map(Vec::len).max().unwrap_or(0);
        let through = clues.iter().any(|clue| {
            let number = clue.number.and_then(|n| usize::try_from(n).ok());
            clue.disc.unwrap_or(1) == 1 && number.is_some_and(|n| n > longest && n <= tracks.len())
        });
        let mut possible = Vec::new();
        for (file, clue) in clues.iter().enumerate() {
            for (at, &(disc, track)) in tracks.iter().enumerate() {
                let place = Placed {
                    disc,
                    discs,
                    in_all: at + 1,
                    through,
                };
                let known = track
                    .length_ms
                    .or_else(|| recordings.get(&track.recording).copied());
                let mut apart = known.map(|ms| ms.abs_diff(clue.length_ms));
                // One that is too short and may be cut off says nothing.
                let ends = files[file].facts.whole || known.is_some_and(|ms| ms < clue.length_ms);
                let believed = ends
                    && apart.is_some_and(|ms| ms > OTHER_LENGTH_MS)
                    && wishes.heard.iter().any(|heard| {
                        heard.recording == track.recording
                            && heard.length_ms.abs_diff(clue.length_ms) <= SAME_LENGTH_MS
                    });
                if believed {
                    apart = Some(0);
                }
                if let Some((kind, points)) = judge(clue, place, track, apart, versions, chosen) {
                    possible.push(Pair {
                        file,
                        track: at,
                        kind,
                        points,
                        same_length: apart.map(|ms| ms <= SAME_LENGTH_MS),
                        track_ms: known,
                        believed,
                    });
                }
            }
        }
        let better = |file: usize| {
            (
                worth(&files[file], wishes.quality),
                Reverse(&files[file].path),
            )
        };
        let (mut pairs, tied) = pair_up(possible.clone(), &better);
        take_the_better(&mut pairs, &possible, &better);
        let paired: HashSet<usize> = pairs.iter().map(|p| p.file).collect();
        let taken: HashSet<usize> = pairs.iter().map(|p| p.track).collect();
        let (mut spare, mut homeless) = (Vec::new(), Vec::new());
        for file in (0..clues.len()).filter(|file| !paired.contains(file)) {
            let mut of = possible.iter().filter(|p| p.file == file);
            match of.find(|p| p.kind != Kind::Little && taken.contains(&p.track)) {
                Some(pair) => spare.push((file, pair.track)),
                None => homeless.push(file),
            }
        }
        Self {
            edition,
            missing: (0..tracks.len()).filter(|t| !taken.contains(t)).collect(),
            pairs,
            spare,
            homeless,
            tied,
        }
    }

    fn count(&self, kind: Kind) -> usize {
        self.pairs.iter().filter(|p| p.kind == kind).count()
    }

    /// `lengths`: every edition in question knows them.
    fn quality(&self, clues: &[Clues], lengths: bool) -> Fitness {
        let named = clues
            .iter()
            .filter(|c| c.release == Some(self.edition.id))
            .count();
        (
            Reverse(self.homeless.len()),
            named,
            // A file of another length is not really that track.
            Reverse(if lengths { self.count(Kind::Weak) } else { 0 }),
            Reverse(self.missing.len()),
        )
    }

    /// The order of the candidates, the same in every run.
    fn rank(&self, clues: &[Clues], lengths: bool, preferred: Option<Uuid>) -> impl Ord + use<> {
        let edition = self.edition;
        let date = edition
            .date
            .map_or((u16::MAX, 0, 0), crate::album::ReleaseDate::order);
        let points = |p: &Pair| {
            let by_id = if p.kind == Kind::Id { 10 } else { 0 };
            by_id + usize::from(p.points) + usize::from(lengths && p.same_length == Some(true))
        };
        (
            preferred == Some(edition.id) && self.homeless.is_empty(),
            self.quality(clues, lengths),
            Reverse(self.count(Kind::Little)),
            edition.official,
            // Titles and numbers as in the files.
            self.pairs.iter().map(points).sum::<usize>(),
            // Rather the CD than the four sides of the vinyl.
            Reverse(edition.discs.len()),
            Reverse(date),
            Reverse(edition.id),
        )
    }

    /// What speaks against taking this edition although enough files have a
    /// track. `is_only`: no other could be meant.
    fn doubt(&self, is_only: impl Fn() -> bool) -> Option<Unclear> {
        let files = self.pairs.len();
        if self.count(Kind::Weak) > 0 || self.is_other_throughout() {
            return Some(Unclear::OtherLength);
        }
        if self.count(Kind::Little) > 0 {
            return Some(Unclear::TooLittle);
        }
        let by_number = self.count(Kind::Number) > files / 4;
        let enough = files >= MIN_BY_NUMBER
            && (self.missing.is_empty() || self.homeless.is_empty())
            && is_only();
        (by_number && !enough).then_some(Unclear::TooLittle)
    }

    /// Two services with the previews of a shop bring the same lengths too:
    /// only for less than half of the album is the catalog said to be wrong.
    fn is_other_throughout(&self) -> bool {
        self.pairs.iter().filter(|p| p.believed).count() * 2 >= self.pairs.len().max(1)
    }

    fn rival(&self) -> Rival {
        Rival {
            release: self.edition.id,
            tracks: self.edition.tracks().count(),
            fit: self.pairs.len(),
        }
    }

    /// What was decided about single files.
    fn decisions(&self, files: &[AudioFile]) -> Vec<Decision> {
        let path = |file: usize| files[file].path.clone();
        let mut pairs: Vec<&Pair> = self.pairs.iter().collect();
        pairs.sort_by_key(|p| p.track);
        let doubles = |p: &&Pair| {
            let left = self.spare.iter().filter(|(_, track)| *track == p.track);
            let left: Vec<String> = left.map(|&(file, _)| path(file)).collect();
            let taken = path(p.file);
            (!left.is_empty()).then_some(Doubles { taken, left })
        };
        let tracks: Vec<Doubles> = pairs.iter().filter_map(doubles).collect();
        let left: Vec<String> = self.homeless.iter().copied().map(path).collect();
        let lengths = self.lengths(files, |p| p.believed);
        let by_number = self.count(Kind::Number) > self.pairs.len() / 4;
        [
            by_number.then_some(Decision::ByNumber),
            (!tracks.is_empty()).then_some(Decision::SameTrack { tracks }),
            (!lengths.is_empty()).then_some(Decision::LengthsBelieved { lengths }),
            (!left.is_empty()).then_some(Decision::FilesLeft { left }),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    fn other_lengths(&self, files: &[AudioFile]) -> Vec<OtherLength> {
        let throughout = self.is_other_throughout();
        self.lengths(files, |p| p.kind == Kind::Weak || throughout && p.believed)
    }

    /// In the order of the tracks.
    fn lengths(&self, files: &[AudioFile], which: impl Fn(&Pair) -> bool) -> Vec<OtherLength> {
        let tracks: Vec<&Track> = self.edition.tracks().map(|(_, track)| track).collect();
        let mut found: Vec<&Pair> = self.pairs.iter().filter(|p| which(p)).collect();
        found.sort_by_key(|p| p.track);
        found
            .iter()
            .filter_map(|p| {
                Some(OtherLength {
                    path: files[p.file].path.clone(),
                    length_ms: files[p.file].facts.sound.length_ms,
                    track_ms: p.track_ms?,
                    track: tracks[p.track].title.clone(),
                    recording: tracks[p.track].recording,
                    whole: files[p.file].facts.whole,
                })
            })
            .collect()
    }

    fn fit(&self, sure: Sure, decisions: Vec<Decision>) -> Fit {
        let mut tracks: Vec<_> = self.pairs.iter().map(|p| (p.file, p.track)).collect();
        tracks.sort_by_key(|&(_, track)| track);
        Fit {
            release: self.edition.id,
            sure,
            tracks,
            spare: self.spare.iter().map(|&(file, _)| file).collect(),
            missing: self.missing.clone(),
            decisions,
        }
    }

    fn candidate(&self, files: &[AudioFile], reason: Unclear) -> Candidate {
        let tracks: Vec<(u32, &Track)> = self.edition.tracks().collect();
        let missing = self
            .missing
            .iter()
            .map(|&at| MissingTrack::new(self.edition, tracks[at].0, tracks[at].1));
        let spare = self.spare.iter().map(|(file, _)| file);
        let mut left: Vec<usize> = spare.chain(&self.homeless).copied().collect();
        left.sort_unstable();
        Candidate {
            release: self.edition.id,
            tracks: tracks.len(),
            fit: self.pairs.len(),
            missing: missing.collect(),
            left: left.iter().map(|&file| files[file].path.clone()).collect(),
            reason,
        }
    }
}

/// How good a file is for whoever wants this quality; the bigger the better.
fn worth(file: &AudioFile, quality: Quality) -> (bool, i64, i64, i64) {
    let sound = &file.facts.sound;
    // Of M4A, only the lossless kind says a depth.
    let lossless = file.facts.format == Format::Flac
        || file.facts.format == Format::M4a && sound.bit_depth.is_some();
    let bitrate = i64::from(file.facts.bitrate.unwrap_or(0));
    let depth = i64::from(sound.bit_depth.unwrap_or(0));
    let rate = i64::from(sound.sample_rate.unwrap_or(0));
    match (quality, lossless) {
        (Quality::Compact, true) => (false, -depth, -rate, -bitrate),
        (Quality::Compact, false) => (true, 0, 0, bitrate),
        (_, true) => (true, depth, rate, bitrate),
        (_, false) => (false, 0, 0, bitrate),
    }
}

/// Whether the worst of the `new` files is worse than the worst of the `old`
/// ones. How well something is packed says nothing, nor does a small
/// difference in the bitrate.
pub(crate) fn is_worse(new: &[&AudioFile], old: &[AudioFile], quality: Quality) -> bool {
    let worst =
        |files: &mut dyn Iterator<Item = &AudioFile>| files.map(|file| worth(file, quality)).min();
    let (Some(new), Some(old)) = (worst(&mut new.iter().copied()), worst(&mut old.iter())) else {
        return false;
    };
    // Depth and rate are only told of lossless files.
    let (sound, packed) = ((new.0, new.1, new.2), (new.1, new.2) != (0, 0));
    match sound.cmp(&(old.0, old.1, old.2)) {
        Ordering::Equal => !packed && new.3 * 10 < old.3 * 9,
        order => order == Ordering::Less,
    }
}

/// Of the files that are one track and nothing else, takes the one of the
/// right length, then the better one: names say more or less, but all of
/// them say enough.
fn take_the_better<B: Ord>(pairs: &mut [Pair], possible: &[Pair], better: &impl Fn(usize) -> B) {
    let paired: HashSet<usize> = pairs.iter().map(|p| p.file).collect();
    let is_only = |file: usize, track: usize| {
        let mut of = possible.iter().filter(|p| p.file == file);
        of.all(|p| p.track == track)
    };
    for pair in pairs.iter_mut().filter(|p| p.kind >= Kind::Number) {
        let rivals = possible.iter().filter(|p| {
            p.track == pair.track
                && p.kind >= Kind::Number
                && !paired.contains(&p.file)
                && is_only(p.file, p.track)
        });
        let rank = |p: &Pair| (p.same_length == Some(true), better(p.file));
        if let Some(best) = rivals.max_by_key(|p| rank(p))
            && rank(best) > rank(pair)
        {
            *pair = *best;
        }
    }
}

/// Gives every file its track, the surest pairs first. Of files that are
/// equally surely one track the better one is taken; one that could be
/// several tracks stays open.
fn pair_up<B: Ord>(mut possible: Vec<Pair>, better: &impl Fn(usize) -> B) -> (Vec<Pair>, bool) {
    let rank = |p: &Pair| (p.kind, p.points, p.same_length == Some(true));
    possible.sort_by_key(|p| Reverse(rank(p)));
    let (mut files, mut tracks) = (HashSet::new(), HashSet::new());
    let (mut pairs, mut tied) = (Vec::new(), false);
    for group in possible.chunk_by(|a, b| rank(a) == rank(b)) {
        let mut open: Vec<Pair> = group.to_vec();
        open.retain(|p| !files.contains(&p.file) && !tracks.contains(&p.track));
        for pair in &open {
            let of_track = || open.iter().filter(|p| p.track == pair.track);
            let is_clear = of_track().all(|p| {
                open.iter()
                    .all(|other| other.file != p.file || other.track == p.track)
            });
            if !is_clear {
                tied = true;
            } else if !tracks.contains(&pair.track)
                && let Some(best) = of_track().max_by_key(|p| better(p.file))
            {
                pairs.push(*best);
                tracks.insert(pair.track);
            }
        }
        // Closed for the less sure pairs too.
        for pair in open {
            files.insert(pair.file);
            tracks.insert(pair.track);
        }
    }
    (pairs, tied)
}

#[derive(Clone, Copy)]
struct Placed {
    disc: u32,
    discs: usize,
    /// Position counted over all discs, and whether these files do that.
    in_all: usize,
    through: bool,
}

/// `apart`: how far the lengths are from each other, if both are known.
fn judge(
    clue: &Clues,
    place: Placed,
    track: &Track,
    apart: Option<u32>,
    versions: &[&str],
    chosen: bool,
) -> Option<(Kind, u8)> {
    let title = clue
        .title
        .as_deref()
        .map(|title| compare_titles(title, &track.title, versions));
    let numbered = same_number(clue, place, track) == Some(true);
    let same_length = apart.is_some_and(|ms| ms <= SAME_LENGTH_MS);
    let other_length = apart.is_some_and(|ms| ms > OTHER_LENGTH_MS);
    let points = match title {
        Some(Likeness::Same) => 6,
        Some(Likeness::Similar) => 3,
        _ => 0,
    } + 2 * u8::from(numbered);

    let by_id = clue.track == Some(track.id) || clue.recording == Some(track.recording);
    let kind = match title {
        // The ID says which track it should be, not that all of it is there.
        Some(Likeness::Different) if by_id && other_length => return None,
        _ if by_id && other_length => Kind::Weak,
        _ if by_id => Kind::Id,
        Some(Likeness::Same) if other_length => Kind::Weak,
        Some(Likeness::Same) if numbered || apart.is_some() => Kind::Title,
        Some(Likeness::Same) => Kind::Little,
        Some(Likeness::Similar) if same_length || (numbered && !other_length) => Kind::Title,
        None if numbered && same_length => Kind::Number,
        None if numbered && chosen && !other_length => Kind::Number,
        // Another song, or this one in another language: the admin knows.
        Some(Likeness::Different) if numbered && same_length && chosen => Kind::Weak,
        _ => return None,
    };
    Some((kind, points))
}

/// `None`: the file says nothing that could be compared.
fn same_number(clue: &Clues, place: Placed, track: &Track) -> Option<bool> {
    let number = clue.number?;
    let in_all = usize::try_from(number).ok() == Some(place.in_all);
    let on_disc = number == track.position;
    match clue.disc {
        Some(1) if place.through => Some(in_all),
        Some(disc) => Some(disc == place.disc && on_disc),
        // `203` for the third track of disc 2.
        None if place.discs > 1 && number == place.disc * 100 + track.position => Some(true),
        None if place.through => Some(in_all),
        // Which disc is not known.
        None if place.discs > 1 && on_disc => None,
        None => Some(on_disc),
    }
}

/// The same songs in the same order, however they are spread over discs.
fn same_tracks(a: &Edition, b: &Edition) -> bool {
    let (mut a, mut b) = (a.tracks(), b.tracks());
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some((_, a)), Some((_, b))) => {
                let apart = a.length_ms.zip(b.length_ms).map(|(a, b)| a.abs_diff(b));
                let same = a.recording == b.recording
                    || (compare_titles(&a.title, &b.title, &[]) != Likeness::Different
                        && apart.is_none_or(|ms| ms <= OTHER_LENGTH_MS));
                if !same {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

#[cfg(test)]
#[path = "choose_tests.rs"]
mod tests;
