//! Which edition a delivery is, and which file is which track.
//!
//! A file belongs to a track because an ID says so or because at least two
//! of title, number and length agree. Length alone never decides: that is
//! how two tracks get swapped. A clearly different length always leaves a
//! doubt, whatever else agrees.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::album::credit_line;
use crate::album::{Album, Credit, Edition, Track};
use crate::clues::{AudioFile, Clues, Likeness, compare_titles, same_name};

/// Lengths this close are the same: encoders and catalogs round.
const SAME_LENGTH_MS: u32 = 3_000;
/// Further apart, it is another recording.
const OTHER_LENGTH_MS: u32 = 12_000;
/// Most candidates named when it is unclear.
const MAX_CANDIDATES: usize = 5;

/// What a delivery turned out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Fits(Fit),
    Unclear {
        reason: Unclear,
        /// Best first.
        candidates: Vec<Candidate>,
    },
    /// Most files are tracks of no edition.
    WrongAlbum {
        /// What the files say they are.
        album: Option<String>,
        artist: Option<String>,
        release_group: Option<Uuid>,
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
    /// The files say too little: no titles, and numbers and lengths of only
    /// some tracks.
    TooLittle,
    /// No edition has all of the files.
    NotAllFit,
    /// Titles and numbers agree, but a file is much shorter or longer than
    /// its track: another version, or cut off.
    OtherLength,
    /// The files name another artist or another album.
    OtherNames,
    /// Several files are the same track, none better than the other.
    SeveralFilesPerTrack,
    /// Editions with different tracks fit equally well.
    SeveralEditions,
    /// One fits by its titles, but not all editions are known: another may
    /// fit better.
    EditionsMissing,
}

/// An edition the admin may choose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub release: Uuid,
    pub tracks: usize,
    pub missing: usize,
    /// Paths of the files that are no track of it.
    pub without_track: Vec<String>,
}

/// Finds the edition. `preferred` is the one whose tracks lie in the music
/// folder already: it wins if it has all the files. `chosen` is the admin's
/// word: only that edition counts, and numbers are enough.
#[must_use]
pub fn choose(
    files: &[AudioFile],
    album: &Album,
    preferred: Option<Uuid>,
    chosen: Option<Uuid>,
) -> Choice {
    let clues: Vec<Clues> = files.iter().map(Clues::new).collect();
    let versions = album.versions();
    // A recording is as long in the editions that do not say so.
    let recordings: HashMap<Uuid, u32> = album
        .editions
        .iter()
        .flat_map(Edition::tracks)
        .filter_map(|(_, track)| Some((track.recording, track.length_ms?)))
        .collect();
    let mut matches: Vec<Match> = album
        .editions
        .iter()
        .filter(|edition| chosen.is_none_or(|id| edition.id == id))
        .filter(|edition| edition.tracks().next().is_some())
        .map(|edition| Match::new(&clues, edition, &recordings, &versions, chosen.is_some()))
        .collect();
    // An edition must not win because the catalog knows more about it.
    let lengths = matches
        .iter()
        .filter(|m| m.homeless.is_empty())
        .all(|m| m.pairs.iter().all(|p| p.same_length.is_some()));
    matches.sort_by_cached_key(|m| Reverse(m.rank(&clues, lengths, preferred)));

    // The files name another album. IDs do get merged, so the admin may know
    // better.
    let is_foreign = |c: &Clues| c.release_group.is_some_and(|group| group != album.id);
    let foreign = clues.iter().filter(|c| is_foreign(c)).count();
    if chosen.is_none() && foreign * 2 > files.len() {
        return wrong(files, &clues);
    }

    let candidates = || {
        matches
            .iter()
            .take(MAX_CANDIDATES)
            .map(|m| m.candidate(files))
            .collect()
    };
    let unclear = |reason| Choice::Unclear {
        reason,
        candidates: candidates(),
    };
    let Some(best) = matches.first() else {
        return unclear(Unclear::NoEdition);
    };
    if !best.homeless.is_empty() {
        if best.tied {
            return unclear(Unclear::SeveralFilesPerTrack);
        }
        let known = clues.iter().any(|c| c.title.is_some());
        return if !known {
            unclear(Unclear::TooLittle)
        } else if best.pairs.len() * 2 < files.len() {
            wrong(files, &clues)
        } else {
            unclear(Unclear::NotAllFit)
        };
    }
    if chosen.is_none() {
        if let Some(reason) = best.doubt() {
            return unclear(reason);
        }
        let tracks: Vec<&Track> = best.edition.tracks().map(|(_, track)| track).collect();
        let foreign = |p: &Pair| {
            p.kind != Kind::Id
                && (is_foreign(&clues[p.file])
                    || other_names(&files[p.file], album, tracks[p.track], &versions))
        };
        if best.pairs.iter().any(foreign) {
            return unclear(Unclear::OtherNames);
        }
        let equal =
            |other: &&Match| other.quality(&clues, lengths) == best.quality(&clues, lengths);
        let mut rivals = matches[1..].iter().filter(equal);
        if rivals.clone().any(|m| m.count(Kind::Weak) > 0) {
            return unclear(Unclear::OtherLength);
        }
        if preferred != Some(best.edition.id)
            && rivals.any(|other| !same_tracks(best.edition, other.edition))
        {
            return unclear(Unclear::SeveralEditions);
        }
    }
    let sure = if chosen.is_some() {
        Sure::Chosen
    } else if best.count(Kind::Id) == best.pairs.len() {
        Sure::Ids
    } else if best.count(Kind::Number) > 0 {
        Sure::Numbers
    } else {
        Sure::Titles
    };
    if !album.complete && matches!(sure, Sure::Titles | Sure::Numbers) {
        return unclear(Unclear::EditionsMissing);
    }
    let mut tracks: Vec<_> = best.pairs.iter().map(|p| (p.file, p.track)).collect();
    tracks.sort_by_key(|&(_, track)| track);
    Choice::Fits(Fit {
        release: best.edition.id,
        sure,
        tracks,
        spare: best.spare.clone(),
        missing: best.missing.clone(),
    })
}

/// Whether a file names another artist or another album: a tribute has the
/// same titles.
fn other_names(file: &AudioFile, album: &Album, track: &Track, versions: &[&str]) -> bool {
    let tags = &file.facts.tags;
    let is_one_of = |name: &str, credit: &[Credit]| {
        same_name(name, &credit_line(credit), &[])
            || credit
                .iter()
                .any(|artist| same_name(name, &artist.name, &[]))
    };
    let other_artist = match (&tags.album_artist, &tags.artist) {
        (Some(name), _) => !is_one_of(name, &album.artists),
        (None, Some(name)) => !is_one_of(name, &album.artists) && !is_one_of(name, &track.artists),
        (None, None) => false,
    };
    let title = tags.album.as_deref();
    other_artist || title.is_some_and(|title| !same_name(title, &album.title, versions))
}

fn wrong(files: &[AudioFile], clues: &[Clues]) -> Choice {
    let first = |field: fn(&AudioFile) -> &Option<String>| {
        files.iter().find_map(|file| field(file).clone())
    };
    Choice::WrongAlbum {
        album: first(|f| &f.facts.tags.album),
        artist: first(|f| &f.facts.tags.album_artist).or(first(|f| &f.facts.tags.artist)),
        release_group: clues.iter().find_map(|c| c.release_group),
    }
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
}

struct Match<'a> {
    edition: &'a Edition,
    pairs: Vec<Pair>,
    missing: Vec<usize>,
    spare: Vec<usize>,
    /// Files that are no track of this edition.
    homeless: Vec<usize>,
    /// Some of them because two files or two tracks were equally good.
    tied: bool,
}

/// How well an edition fits; the bigger the better.
type Quality = (Reverse<usize>, usize, Reverse<usize>, Reverse<usize>, usize);

impl<'a> Match<'a> {
    fn new(
        clues: &[Clues],
        edition: &'a Edition,
        recordings: &HashMap<Uuid, u32>,
        versions: &[&str],
        chosen: bool,
    ) -> Self {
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
                let apart = known.map(|ms| ms.abs_diff(clue.length_ms));
                if let Some((kind, points)) = judge(clue, place, track, apart, versions, chosen) {
                    possible.push(Pair {
                        file,
                        track: at,
                        kind,
                        points,
                        same_length: apart.map(|ms| ms <= SAME_LENGTH_MS),
                    });
                }
            }
        }
        let (pairs, tied) = pair_up(possible.clone());
        let files: HashSet<usize> = pairs.iter().map(|p| p.file).collect();
        let taken: HashSet<usize> = pairs.iter().map(|p| p.track).collect();
        let (spare, homeless) = (0..clues.len())
            .filter(|file| !files.contains(file))
            .partition(|&file| {
                possible
                    .iter()
                    .any(|p| p.file == file && p.kind >= Kind::Title && taken.contains(&p.track))
            });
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
    fn quality(&self, clues: &[Clues], lengths: bool) -> Quality {
        let named = clues
            .iter()
            .filter(|c| c.release == Some(self.edition.id))
            .count();
        let points = |p: &Pair| {
            let by_id = if p.kind == Kind::Id { 10 } else { 0 };
            by_id + usize::from(p.points) + usize::from(lengths && p.same_length == Some(true))
        };
        (
            Reverse(self.homeless.len()),
            named,
            Reverse(self.missing.len()),
            Reverse(if lengths { self.count(Kind::Weak) } else { 0 }),
            self.pairs.iter().map(points).sum(),
        )
    }

    /// The order of the candidates, the same in every run.
    fn rank(&self, clues: &[Clues], lengths: bool, preferred: Option<Uuid>) -> impl Ord + use<> {
        let edition = self.edition;
        let date = edition
            .date
            .map_or((u16::MAX, 0, 0), crate::album::ReleaseDate::order);
        (
            preferred == Some(edition.id) && self.homeless.is_empty(),
            self.quality(clues, lengths),
            Reverse(self.count(Kind::Little)),
            // Rather the CD than the four sides of the vinyl.
            Reverse(edition.discs.len()),
            edition.official,
            Reverse(date),
            Reverse(edition.id),
        )
    }

    /// What speaks against taking this edition although every file has a
    /// track.
    fn doubt(&self) -> Option<Unclear> {
        let files = self.pairs.len();
        if self.count(Kind::Weak) > 0 {
            return Some(Unclear::OtherLength);
        }
        if self.count(Kind::Little) > 0 {
            return Some(Unclear::TooLittle);
        }
        let by_number = self.count(Kind::Number);
        let whole = files >= 3 && self.missing.is_empty();
        (by_number > files / 4 && !whole).then_some(Unclear::TooLittle)
    }

    fn candidate(&self, files: &[AudioFile]) -> Candidate {
        Candidate {
            release: self.edition.id,
            tracks: self.pairs.len() + self.missing.len(),
            missing: self.missing.len(),
            without_track: self
                .homeless
                .iter()
                .map(|&file| files[file].path.clone())
                .collect(),
        }
    }
}

/// Gives every file its track, the surest pairs first. Two files for one
/// track, or two tracks for one file, that are equally good stay open.
fn pair_up(mut possible: Vec<Pair>) -> (Vec<Pair>, bool) {
    let rank = |p: &Pair| (p.kind, p.points, p.same_length == Some(true));
    possible.sort_by_key(|p| Reverse(rank(p)));
    let (mut files, mut tracks) = (HashSet::new(), HashSet::new());
    let (mut pairs, mut tied) = (Vec::new(), false);
    for group in possible.chunk_by(|a, b| rank(a) == rank(b)) {
        let mut open: Vec<Pair> = group.to_vec();
        loop {
            open.retain(|p| !files.contains(&p.file) && !tracks.contains(&p.track));
            let alone = open.iter().find(|p| {
                open.iter()
                    .all(|q| (q.file == p.file) == (q.track == p.track))
            });
            let Some(&pair) = alone else { break };
            files.insert(pair.file);
            tracks.insert(pair.track);
            pairs.push(pair);
        }
        // Closed for the less sure pairs too.
        for pair in open {
            files.insert(pair.file);
            tracks.insert(pair.track);
            tied = true;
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
        Some(Likeness::Same) if other_length && numbered => Kind::Weak,
        Some(Likeness::Same) if other_length => return None,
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
