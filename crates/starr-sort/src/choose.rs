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
use crate::clues::{AudioFile, Clues, Likeness, compare_titles, same_name, telling_words};
use crate::report::MissingTrack;

/// Lengths this close are the same: encoders and catalogs round.
const SAME_LENGTH_MS: u32 = 3_000;
/// Further apart, it is another recording.
const OTHER_LENGTH_MS: u32 = 12_000;
/// Most candidates named when it is unclear.
const MAX_CANDIDATES: usize = 10;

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
    /// numbers and lengths of only some tracks.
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

/// A file much shorter or longer than its track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtherLength {
    pub path: String,
    pub length_ms: u32,
    pub track_ms: u32,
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
/// folder already: it wins if it has all the files. `chosen` is the admin's
/// word: only that edition counts, numbers are enough, and files that are no
/// track of it are left out. One that is no edition of the album is no word
/// at all.
#[must_use]
pub fn choose(
    files: &[AudioFile],
    album: &Album,
    preferred: Option<Uuid>,
    chosen: Option<Uuid>,
) -> Choice {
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
    let by_choice = |edition| Match::new(&clues, edition, &recordings, &versions, true);
    let chosen = with_tracks().find(|edition| Some(edition.id) == chosen);
    if let Some(found) = chosen.map(by_choice).filter(|m| !m.pairs.is_empty()) {
        return Choice::Fits(found.fit(Sure::Chosen));
    }

    let mut matches: Vec<Match> = with_tracks()
        .map(|edition| Match::new(&clues, edition, &recordings, &versions, false))
        .collect();
    // An edition must not win because the catalog knows more about it.
    let lengths = matches
        .iter()
        .filter(|m| m.homeless.is_empty())
        .all(|m| m.pairs.iter().all(|p| p.same_length.is_some()));
    matches.sort_by_cached_key(|m| Reverse(m.rank(&clues, lengths, preferred)));

    let is_foreign = |c: &Clues| c.release_group.is_some_and(|group| group != album.id);
    let telling = telling(files, &clues, album, &versions);
    // What speaks against an edition, whatever the others are.
    let doubt = |m: &Match| {
        if !m.homeless.is_empty() {
            return Some(
                match (m.tied, m.homeless.iter().any(|&file| telling[file])) {
                    (true, _) => Unclear::SeveralFilesPerTrack,
                    (false, false) => Unclear::TooLittle,
                    (false, true) => Unclear::NotAllFit,
                },
            );
        }
        let tracks: Vec<&Track> = m.edition.tracks().map(|(_, track)| track).collect();
        let foreign = |p: &Pair| {
            p.kind != Kind::Id
                && (is_foreign(&clues[p.file])
                    || other_names(&files[p.file], album, tracks[p.track], &versions))
        };
        m.doubt()
            .or_else(|| m.pairs.iter().any(foreign).then_some(Unclear::OtherNames))
    };
    let candidates = |reason: Unclear| -> Vec<Candidate> {
        let possible = others_first(&matches).filter_map(|m| {
            let found = by_choice(m.edition);
            let reason = doubt(m).unwrap_or(reason);
            (!found.pairs.is_empty()).then(|| found.candidate(files, reason))
        });
        possible.take(MAX_CANDIDATES).collect()
    };
    let unclear_about = |reason, lengths| Choice::Unclear {
        reason,
        candidates: candidates(reason),
        lengths,
    };
    let unclear = |reason| unclear_about(reason, Vec::new());
    let wrong = || wrong_album(files, &clues, candidates(Unclear::NotAllFit));

    // The files name another album. IDs do get merged, so the admin may know
    // better.
    let foreign = clues.iter().filter(|c| is_foreign(c)).count();
    if foreign * 2 > files.len() {
        return wrong();
    }
    let Some(best) = matches.first() else {
        return unclear(Unclear::NoEdition);
    };
    if let Some(reason) = doubt(best) {
        // Files that say themselves that they are of another album.
        let others = best
            .homeless
            .iter()
            .filter(|&&file| telling[file] && !names_album(&files[file], album, &versions));
        if reason == Unclear::NotAllFit && others.count() * 2 > files.len() {
            return wrong();
        }
        return unclear_about(reason, best.other_lengths(files));
    }
    let equal = |other: &&Match| other.quality(&clues, lengths) == best.quality(&clues, lengths);
    let mut rivals = matches[1..].iter().filter(equal);
    if let Some(rival) = rivals.clone().find(|m| m.count(Kind::Weak) > 0) {
        return unclear_about(Unclear::OtherLength, rival.other_lengths(files));
    }
    if preferred != Some(best.edition.id)
        && rivals.any(|other| !same_tracks(best.edition, other.edition))
    {
        return unclear(Unclear::SeveralEditions);
    }
    let sure = if best.count(Kind::Id) == best.pairs.len() {
        Sure::Ids
    } else if best.count(Kind::Number) > 0 {
        Sure::Numbers
    } else {
        Sure::Titles
    };
    if !album.complete && sure != Sure::Ids {
        return unclear(Unclear::EditionsMissing);
    }
    Choice::Fits(best.fit(sure))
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
                        track_ms: known,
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

    /// In the order of the tracks.
    fn other_lengths(&self, files: &[AudioFile]) -> Vec<OtherLength> {
        let mut weak: Vec<&Pair> = self.pairs.iter().collect();
        weak.retain(|p| p.kind == Kind::Weak);
        weak.sort_by_key(|p| p.track);
        weak.iter()
            .filter_map(|p| {
                Some(OtherLength {
                    path: files[p.file].path.clone(),
                    length_ms: files[p.file].facts.sound.length_ms,
                    track_ms: p.track_ms?,
                })
            })
            .collect()
    }

    fn fit(&self, sure: Sure) -> Fit {
        let mut tracks: Vec<_> = self.pairs.iter().map(|p| (p.file, p.track)).collect();
        tracks.sort_by_key(|&(_, track)| track);
        Fit {
            release: self.edition.id,
            sure,
            tracks,
            spare: self.spare.clone(),
            missing: self.missing.clone(),
        }
    }

    fn candidate(&self, files: &[AudioFile], reason: Unclear) -> Candidate {
        let tracks: Vec<(u32, &Track)> = self.edition.tracks().collect();
        let missing = self.missing.iter().map(|&at| MissingTrack {
            disc: tracks[at].0,
            position: tracks[at].1.position,
            title: tracks[at].1.title.clone(),
        });
        let mut left: Vec<usize> = self.spare.iter().chain(&self.homeless).copied().collect();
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
