//! Which track of a library a heard song is ([`TrackIndex`]). Pure logic.
//!
//! The steps, the first that finds a track decides ([`Method`]):
//! 1. the same `MusicBrainz` recording;
//! 2. the same release and track number, if the title or the length agrees
//!    (a player does not say which disc it was);
//! 3. the same release group and title, unless the lengths differ;
//! 4. the same artist and title, unless the lengths differ. Uncertain.
//!
//! **Versions.** A title is compared without what does not change the
//! recording: guests and notes such as "Remastered 2011", "Explicit" or
//! "Deluxe Edition". Everything else stays part of the title, so a live take,
//! remix, edit, acoustic, instrumental or sped-up version only ever matches
//! one that is called the same. Where the title is silent but the album is
//! not ("Live in …"), step 4 takes the album's word. Guests count as
//! artists: a song with one guest is not the one with another.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use uuid::Uuid;

use crate::listening::reading;
use crate::plays::Song;
use crate::tracks::Track;

/// Raised with every change to the rules, so that songs matched under
/// earlier ones are matched again.
pub const RULES: u32 = 1;

/// How a song was recognised.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Method {
    /// The same recording ID.
    Recording,
    /// The same release ID and track number.
    ReleaseTrack,
    /// The same release group ID and title.
    ReleaseGroupTitle,
    /// The same artist and title. Uncertain: it can be another recording of
    /// the same song that does not say so.
    Names,
}

impl Method {
    pub const ALL: [Self; 4] = [
        Self::Recording,
        Self::ReleaseTrack,
        Self::ReleaseGroupTitle,
        Self::Names,
    ];

    /// Stable number used in the database.
    #[must_use]
    pub const fn number(self) -> u8 {
        match self {
            Self::Recording => 1,
            Self::ReleaseTrack => 2,
            Self::ReleaseGroupTitle => 3,
            Self::Names => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    /// The ID the track was added with.
    pub track: i64,
    pub method: Method,
}

/// Lengths that differ by no more can belong to one recording: another
/// release has a longer pause at the end or was encoded differently.
const SIMILAR_MS: u32 = 10_000;

/// Lengths that differ by no more are those of one file, whatever it is
/// called by now.
const SAME_FILE_MS: u32 = 1_000;

/// The tracks of one server, arranged for finding songs.
#[derive(Default)]
pub struct TrackIndex {
    tracks: Vec<Indexed>,
    by_recording: HashMap<Uuid, Vec<usize>>,
    by_release: HashMap<(Uuid, u32), Vec<usize>>,
    by_title: HashMap<String, Vec<usize>>,
}

/// Names no track: what a household owns stays out of logs.
impl std::fmt::Debug for TrackIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TrackIndex(..)")
    }
}

struct Indexed {
    id: i64,
    path: String,
    compilation: bool,
    /// The artist of the album, which some players name instead of the
    /// track's own.
    album_artist: Credit,
    described: Described,
}

impl TrackIndex {
    pub fn add(&mut self, id: i64, track: &Track) {
        let position = self.tracks.len();
        let (title, described) = Described::of(&track.song);
        if let Some(recording) = described.recording {
            self.by_recording
                .entry(recording)
                .or_default()
                .push(position);
        }
        if let (Some(release), Some(number)) = (described.release, described.track_number) {
            self.by_release
                .entry((release, number))
                .or_default()
                .push(position);
        }
        self.by_title.entry(title).or_default().push(position);
        self.tracks.push(Indexed {
            id,
            path: track.path.clone(),
            compilation: track.compilation,
            album_artist: Credit::of(track.album_artist.as_deref().unwrap_or_default(), &[]),
            described,
        });
    }

    /// The track `song` is. Which one, when several fit, does not depend on
    /// the order they were added in.
    #[must_use]
    pub fn find(&self, song: &Song) -> Option<Match> {
        let (title, song) = Described::of(song);
        let same_title = positions(&self.by_title, &title);

        let recording = song
            .recording
            .map_or(&[][..], |id| positions(&self.by_recording, &id));
        let release = match (song.release, song.track_number) {
            (Some(release), Some(number)) => positions(&self.by_release, &(release, number)),
            _ => &[],
        };
        let on_release = |position: &usize| {
            let track = self.described(*position);
            song.title == track.title || song.closer_than(track, SAME_FILE_MS)
        };
        let of_group = |position: &usize| {
            let track = self.described(*position);
            song.group.is_some() && song.group == track.group && song.similar_length(track)
        };
        let by_names = |position: &usize| {
            let track = &self.tracks[*position];
            song.similar_length(&track.described)
                && song.same_take(&track.described)
                && (!song.needs_album || song.same_album(&track.described))
                && (song.credit.fits(
                    &song.guests,
                    &track.described.credit,
                    &track.described.guests,
                ) || song.credit.fits(
                    &song.guests,
                    &track.album_artist,
                    &track.described.guests,
                ))
        };
        self.best(&song, recording.iter())
            .map(|track| (track, Method::Recording))
            .or_else(|| {
                let fitting = release.iter().filter(|p| on_release(p));
                Some((self.best(&song, fitting)?, Method::ReleaseTrack))
            })
            .or_else(|| {
                let fitting = same_title.iter().filter(|p| of_group(p));
                Some((self.best(&song, fitting)?, Method::ReleaseGroupTitle))
            })
            .or_else(|| {
                let fitting = same_title.iter().filter(|p| by_names(p));
                Some((self.best(&song, fitting)?, Method::Names))
            })
            .map(|(track, method)| Match { track, method })
    }

    fn described(&self, position: usize) -> &Described {
        &self.tracks[position].described
    }

    /// The one closest to how the song was described: the same release, the
    /// same album, the same wording, the same length, rather not from a
    /// compilation. What is left is decided by the path.
    fn best<'a>(&self, song: &Described, fitting: impl Iterator<Item = &'a usize>) -> Option<i64> {
        let rank = |position: &&usize| {
            let track = &self.tracks[**position];
            let described = &track.described;
            let same = |a: Option<Uuid>, b: Option<Uuid>| a.is_some() && a == b;
            let distance = match (song.duration_ms, described.duration_ms) {
                (Some(a), Some(b)) => a.abs_diff(b) / SAME_FILE_MS,
                _ => 0,
            };
            (
                song.title != described.title,
                !same(song.release, described.release),
                !same(song.group, described.group),
                song.album.is_none() || song.album != described.album,
                (
                    song.wording != described.wording,
                    !song.artists().eq(described.artists()),
                    song.track_number != described.track_number,
                ),
                distance,
                track.compilation,
                track.path.as_str(),
                track.id,
            )
        };
        fitting
            .min_by(|a, b| rank(a).cmp(&rank(b)))
            .map(|position| self.tracks[*position].id)
    }
}

fn positions<'a, K: Hash + Eq>(map: &'a HashMap<K, Vec<usize>>, key: &K) -> &'a [usize] {
    map.get(key).map_or(&[], Vec::as_slice)
}

/// What is compared of a song or track, besides the title.
struct Described {
    /// Hashes of the title as it is compared and as it is written.
    title: u64,
    wording: u64,
    credit: Credit,
    /// Guests the title names.
    guests: Vec<String>,
    album: Option<String>,
    /// What the notes of the title and the album say about the version.
    takes: u8,
    /// The title alone names no song.
    needs_album: bool,
    track_number: Option<u32>,
    duration_ms: Option<u32>,
    recording: Option<Uuid>,
    release: Option<Uuid>,
    group: Option<Uuid>,
}

impl Described {
    /// With the title as it is compared.
    fn of(song: &Song) -> (String, Self) {
        let id = |mbid: &Option<String>| Uuid::parse_str(mbid.as_deref()?).ok();
        let title = Title::of(&song.title);
        let album = song.album.as_deref().map(|album| Title::of(album).key);
        let hash = |text: &str| {
            let mut hasher = DefaultHasher::new();
            text.hash(&mut hasher);
            hasher.finish()
        };
        let described = Self {
            title: hash(&title.key),
            wording: hash(&spelling(&song.title)),
            credit: Credit::of(&song.artist, &song.artist_names),
            guests: title.guests,
            takes: title.takes | album_takes(album.as_deref().unwrap_or_default()),
            needs_album: is_on_many_albums(&title.key),
            album,
            track_number: song.track_number,
            duration_ms: song.duration_ms,
            recording: id(&song.recording_mbid),
            release: id(&song.release_mbid),
            group: id(&song.release_group_mbid),
        };
        (title.key, described)
    }

    /// With the guests the title names.
    fn artists(&self) -> impl Iterator<Item = &String> {
        self.credit.names.iter().chain(&self.guests)
    }

    fn closer_than(&self, other: &Self, ms: u32) -> bool {
        match (self.duration_ms, other.duration_ms) {
            (Some(a), Some(b)) => a.abs_diff(b) <= ms,
            _ => false,
        }
    }

    /// Not known to differ.
    fn similar_length(&self, other: &Self) -> bool {
        self.duration_ms.is_none()
            || other.duration_ms.is_none()
            || self.closer_than(other, SIMILAR_MS)
    }

    fn same_take(&self, other: &Self) -> bool {
        self.takes == other.takes || self.same_album(other)
    }

    fn same_album(&self, other: &Self) -> bool {
        self.album.is_some() && self.album == other.album
    }
}

/// Credits that name nobody, by their [`spelling`].
const NOBODY: [&str; 7] = [
    "",
    "unknown",
    "unknown artist",
    "various",
    "various artists",
    "verschiedene interpreten",
    "va",
];

/// Whom a song is by.
struct Credit {
    /// The whole credit, however it would be divided.
    whole: String,
    /// The single artists, the first one leading. Empty when the credit
    /// names nobody.
    names: Vec<String>,
}

impl Credit {
    fn of(artist: &str, names: &[Option<String>]) -> Self {
        let whole = spelling(artist);
        if NOBODY.contains(&whole.as_str()) {
            return Self {
                whole,
                names: Vec::new(),
            };
        }
        let listed: Vec<String> = names.iter().flatten().flat_map(|n| artists(n)).collect();
        Self {
            whole,
            names: if listed.is_empty() {
                artists(artist)
            } else {
                listed
            },
        }
    }

    /// Whether both can be one credit: the same leading artist, and neither
    /// names a guest the other, which names some as well, does not know.
    fn fits(&self, guests: &[String], other: &Self, other_guests: &[String]) -> bool {
        fn within(a: &[&String], b: &[&String]) -> bool {
            a.iter().all(|name| b.contains(name))
        }
        fn all<'a>(names: &'a [String], guests: &'a [String]) -> Vec<&'a String> {
            names.iter().chain(guests).collect()
        }
        if self.names.is_empty() || other.names.is_empty() {
            return false;
        }
        let same = self.whole == other.whole;
        let (a, b) = if same {
            (all(&[], guests), all(&[], other_guests))
        } else {
            (all(&self.names, guests), all(&other.names, other_guests))
        };
        let (a_in_b, b_in_a) = (within(&a, &b), within(&b, &a));
        (a_in_b && b_in_a) || ((a_in_b || b_in_a) && (same || self.names[0] == other.names[0]))
    }
}

/// Who a song is by, and what it shares with every other copy of itself: the
/// album and the sampler it is also on, a remaster. A live take or a remix
/// is another song.
#[derive(Clone, PartialEq, Eq)]
pub struct SongIdentity {
    /// Every credited artist once, guests included, the leading one first; as
    /// names are compared, not as they are written. Empty when the credit
    /// names nobody ("Various Artists").
    pub artists: Vec<String>,
    /// Equal for two copies of one song, if they are also of
    /// [`SongIdentity::similar_length`]: "Allegro" is many movements.
    pub key: String,
    pub duration_ms: Option<u32>,
}

/// Names no song, like [`Song`].
impl std::fmt::Debug for SongIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SongIdentity(..)")
    }
}

impl SongIdentity {
    #[must_use]
    pub fn of(song: &Song) -> Self {
        let (title, described) = Described::of(song);
        let mut artists: Vec<String> = Vec::new();
        for artist in described.artists() {
            if !artists.contains(artist) {
                artists.push(artist.clone());
            }
        }
        let leading = described.credit.names.first();
        let leading = leading.unwrap_or(&described.credit.whole);
        let album = described.album.as_deref().filter(|_| described.needs_album);
        let (takes, album) = (described.takes, album.unwrap_or_default());
        Self {
            key: format!("{leading}\n{title}\n{takes}\n{album}"),
            artists,
            duration_ms: song.duration_ms,
        }
    }

    /// Whether the lengths can be those of one recording, or one is unknown.
    #[must_use]
    pub fn similar_length(&self, other: &Self) -> bool {
        self.duration_ms
            .zip(other.duration_ms)
            .is_none_or(|(a, b)| a.abs_diff(b) <= SIMILAR_MS)
    }
}

/// The leading artist of a credit, by its [`spelling`]; `None` when it names
/// nobody ("Various Artists").
pub(crate) fn leading_artist(credit: &str) -> Option<String> {
    Credit::of(credit, &[]).names.into_iter().next()
}

/// Whether a credit names nobody ("Various Artists").
pub(crate) fn names_nobody(credit: &str) -> bool {
    NOBODY.contains(&spelling(credit).as_str())
}

/// The single artists of a credit such as "A, B & C feat. D".
fn artists(credit: &str) -> Vec<String> {
    credit_sides(credit).into_iter().flatten().collect()
}

/// The single artists of a credit, each once, as [`SongIdentity::artists`]
/// compares names. Those before a "feat." and those after it are apart: "A &
/// B feat. C" is `[[a, b], [c]]`. Whether "A & B" are two artists or one
/// called that, the credit alone does not tell.
#[must_use]
pub fn credit_sides(credit: &str) -> Vec<Vec<String>> {
    let credit = reading(credit);
    let mut sides: Vec<Vec<String>> = vec![Vec::new()];
    let mut name: Vec<&str> = Vec::new();
    let end = |name: &mut Vec<&str>, sides: &mut Vec<Vec<String>>| {
        let words = match name.as_slice() {
            ["the", rest @ ..] if !rest.is_empty() => rest,
            words => words,
        };
        let spelled = spelling(&words.join(" "));
        if !spelled.is_empty()
            && !sides.iter().flatten().any(|known| *known == spelled)
            && let Some(side) = sides.last_mut()
        {
            side.push(spelled);
        }
        name.clear();
    };
    for word in credit.split(' ') {
        let guests = is_feat(word) || word == "ft";
        let between = guests
            || matches!(
                word,
                "&" | "+" | "/" | "•" | "·" | "×" | "x" | "and" | "vs" | "vs."
            );
        if between && !name.is_empty() {
            end(&mut name, &mut sides);
            if guests {
                sides.push(Vec::new());
            }
        } else if let Some(last) = word.strip_suffix([',', ';']) {
            name.push(last);
            end(&mut name, &mut sides);
        } else {
            name.push(word);
        }
    }
    end(&mut name, &mut sides);
    sides.retain(|side| !side.is_empty());
    sides
}

/// The credit as written up to a "feat." with somebody behind it: "A & B" of
/// "A & B feat. C", but all of "Little Feat". `None` when it names nobody
/// ("Various Artists").
#[must_use]
pub fn without_guests(credit: &str) -> Option<&str> {
    let credit = credit.trim();
    let mut lead = credit;
    let mut at = 0;
    for word in credit.split(char::is_whitespace) {
        let guests = credit[at + word.len()..].trim_start();
        let next = guests.split(char::is_whitespace).next().unwrap_or("");
        if at > 0 && marks_guests(word) && !next.is_empty() && !marks_guests(next) {
            lead = credit[..at].trim_end_matches([' ', ',', ';']).trim_end();
            break;
        }
        at += word.len();
        at += credit[at..].chars().next().map_or(0, char::len_utf8);
    }
    (!NOBODY.contains(&spelling(lead).as_str())).then_some(lead)
}

/// Whether guests may follow `word` in a credit.
fn marks_guests(word: &str) -> bool {
    let bare = word.trim_start_matches(['(', '[']).to_lowercase();
    is_feat(&bare) || bare == "ft"
}

/// "ft" alone is not enough in the middle of a title: "6 ft under".
fn is_feat(word: &str) -> bool {
    matches!(word, "feat" | "feat." | "ft." | "featuring")
}

/// A title taken apart.
#[derive(Default)]
pub(crate) struct Title {
    /// The title with the notes that tell recordings apart.
    pub(crate) key: String,
    /// The title without any note: the same for every version of a song.
    pub(crate) base: String,
    guests: Vec<String>,
    /// [`takes`] of those notes.
    takes: u8,
}

impl Title {
    pub(crate) fn of(title: &str) -> Self {
        let text: String = reading(title)
            .chars()
            .map(|c| match c {
                '（' | '【' | '［' => '(',
                '）' | '】' | '］' => ')',
                c => c,
            })
            .collect();
        let mut parsed = Self::default();
        let mut key = String::with_capacity(text.len());
        let mut base = String::with_capacity(text.len());
        let mut rest = text.as_str();
        loop {
            let found = bracketed(rest);
            let run = found.map_or(rest, |(before, ..)| before);
            for (i, part) in run.split(" - ").enumerate() {
                let part = if i == 0 {
                    Some(part)
                } else {
                    parsed.note(part)
                };
                // "Title feat. Guest"
                if let Some(part) = part.map(|part| parsed.without_guests(part)) {
                    key.push_str(part);
                    key.push(' ');
                    if i == 0 {
                        base.push_str(part);
                        base.push(' ');
                    }
                }
            }
            let Some((_, note, after)) = found else { break };
            if let Some(note) = parsed.note(note) {
                key.push_str(note);
                key.push(' ');
            }
            rest = after;
        }
        parsed.key = spelling(&key);
        if parsed.key.is_empty() {
            // Nothing but notes: that is the title, then.
            parsed.key = spelling(&text);
        }
        parsed.base = spelling(&base);
        if parsed.base.is_empty() {
            parsed.base.clone_from(&parsed.key);
        }
        parsed
    }

    /// `part` up to a "feat.", whose guests are taken in.
    fn without_guests<'a>(&mut self, part: &'a str) -> &'a str {
        let mut at = 0;
        for word in part.split(' ') {
            let guests = part[at + word.len()..].trim();
            if at > 0 && is_feat(word) && !guests.is_empty() {
                self.guests.extend(artists(guests));
                return &part[..at];
            }
            at += word.len() + 1;
        }
        part
    }

    /// Take a note in: `None` if it does not tell recordings apart, else
    /// what stays in the title.
    fn note<'a>(&mut self, note: &'a str) -> Option<&'a str> {
        let note = note.trim();
        let (first, others) = note.split_once(' ').unwrap_or((note, ""));
        if is_feat(first) || first == "ft" {
            self.guests.extend(artists(others));
            return None;
        }
        let spelled = spelling(note);
        // "(with Guest)", but not "(with Orchestra)".
        let ensemble = |word: &str| {
            matches!(
                word,
                "orchestra" | "orchester" | "strings" | "choir" | "chor" | "piano" | "band"
            )
        };
        if first == "with" && !spelled.split(' ').any(ensemble) {
            self.guests.extend(artists(others));
            return None;
        }
        if keeps_recording(&spelled) {
            return None;
        }
        self.takes |= takes(&spelled);
        Some(note)
    }
}

/// The first note in round or square brackets, with what is before and after.
fn bracketed(text: &str) -> Option<(&str, &str, &str)> {
    let open = text.find(['(', '['])?;
    let mut depth = 0;
    for (at, c) in text[open..].char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            let close = open + at;
            return Some((&text[..open], &text[open + 1..close], &text[close + 1..]));
        }
    }
    None
}

/// Whether a note (by its [`spelling`]) only speaks about the edition:
/// "2011 remaster", "album version", "explicit". Only words known for that
/// count, so a note nobody thought of keeps two songs apart.
fn keeps_recording(note: &str) -> bool {
    let number = |word: &str| {
        let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && matches!(&word[digits.len()..], "" | "st" | "nd" | "rd" | "th")
    };
    let says = |word: &str| {
        word.starts_with("remaster")
            || matches!(
                word,
                "explicit"
                    | "mono"
                    | "stereo"
                    | "deluxe"
                    | "anniversary"
                    | "bonus"
                    | "original"
                    | "album"
            )
    };
    let beside = |word: &str| {
        number(word)
            || matches!(
                word,
                "version" | "edition" | "digital" | "digitally" | "track" | "in" | "en" | "the"
            )
    };
    note == "original mix"
        || (note.split(' ').any(says) && note.split(' ').all(|word| says(word) || beside(word)))
}

/// What an album's name is compared as, whatever its edition. Albums come in
/// more editions than songs: "Expanded Edition", "Super Deluxe".
pub(crate) fn album_key(name: &str) -> String {
    let says = |word: &&str| {
        matches!(
            *word,
            "expanded" | "special" | "limited" | "super" | "collectors"
        )
    };
    let beside = |word: &&str| matches!(*word, "edition" | "version" | "tracks");
    let is_edition = |note: &str| {
        let spelled = spelling(note);
        let rest: Vec<&str> = spelled
            .split(' ')
            .filter(|word| !says(word) && !beside(word))
            .collect();
        if rest.is_empty() {
            spelled.split(' ').any(|word| says(&word))
        } else {
            keeps_recording(&rest.join(" "))
        }
    };
    let mut kept = String::with_capacity(name.len());
    let mut rest = name;
    while let Some((before, note, after)) = bracketed(rest) {
        kept.push_str(before);
        if !is_edition(note) {
            kept.push_str(&rest[before.len()..rest.len() - after.len()]);
        }
        rest = after;
    }
    kept.push_str(rest);
    let title = match kept.rsplit_once(" - ") {
        Some((title, note)) if is_edition(note) => title,
        _ => &kept,
    };
    // A name that is nothing but a note stays what it is.
    Title::of(if title.trim().is_empty() { name } else { title }).key
}

/// Titles (by their [`spelling`]) an artist uses again and again.
pub(crate) fn is_on_many_albums(title: &str) -> bool {
    matches!(
        title,
        "intro" | "introduction" | "outro" | "interlude" | "skit" | "prelude" | "untitled"
    )
}

/// [`takes`] of an album's name, where "live" and "cover" can be ordinary
/// words: "Long Live …", "Under Cover".
pub(crate) fn album_takes(album: &str) -> u8 {
    let words: Vec<&str> = album.split(' ').collect();
    let says = |(i, word): (usize, &&str)| match *word {
        "live" => {
            let place = words.get(i + 1).is_none_or(|next| {
                matches!(*next, "at" | "in" | "from" | "on")
                    || next.bytes().all(|b| b.is_ascii_digit())
            });
            place && (i == 0 || words[i - 1] != "long")
        }
        "cover" => false,
        _ => true,
    };
    words
        .iter()
        .enumerate()
        .filter(|one| says(*one))
        .fold(0, |all, (_, word)| all | takes(word))
}

/// What kinds of other recordings a note (by its [`spelling`]) speaks of,
/// one bit each.
fn takes(text: &str) -> u8 {
    text.split(' ')
        .map(|word| match word {
            "live" | "unplugged" | "concert" | "konzert" | "vivo" | "session" | "sessions" => 1,
            "remix" | "remixes" | "remixed" | "mixes" => 2,
            "acoustic" | "akustik" => 4,
            "instrumental" | "instrumentals" | "karaoke" => 8,
            "demo" | "demos" => 16,
            "sped" | "slowed" | "nightcore" => 32,
            "cover" | "covers" | "tribute" => 64,
            _ => 0,
        })
        .fold(0, |all, one| all | one)
}

/// A name without what people write differently: its [`reading`] without
/// punctuation. Signs that can be a name's point (`#`, `+`, `$`) stay, and a
/// name of nothing but punctuation stays as it is. Accents count.
pub(crate) fn spelling(name: &str) -> String {
    let read = reading(name);
    let mut spelled = String::with_capacity(read.len());
    for c in read.chars() {
        match c {
            '\'' | '.' | '…' => {}
            '&' => spelled.push_str(" and "),
            ',' | '!' | '?' | '"' | '-' | '/' | ':' | ';' | '(' | ')' | '[' | ']' | '{' | '}'
            | '_' | '~' | '|' | '\\' | '¿' | '¡' | '«' | '»' | '、' | '。' | '・' | '「' | '」'
            | '『' | '』' | '！' | '？' | '，' | '：' | '（' | '）' | '【' | '】' | '［' | '］'
            | '〜' | '～' => spelled.push(' '),
            c => spelled.push(c),
        }
    }
    let spelled = spelled.split_whitespace().collect::<Vec<_>>().join(" ");
    if spelled.is_empty() { read } else { spelled }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracks::tests::track;

    #[allow(clippy::unnecessary_wraps)] // what the fields take
    fn some(value: &str) -> Option<String> {
        Some(value.to_owned())
    }

    #[allow(clippy::unnecessary_wraps)]
    fn mbid(n: u32) -> Option<String> {
        Some(format!("00000000-0000-4000-8000-{n:012}"))
    }

    /// As Spotify describes a song: one artist, no length, no IDs.
    fn heard(artist: &str, title: &str) -> Song {
        Song {
            artist: artist.into(),
            title: title.into(),
            album: None,
            track_number: None,
            duration_ms: None,
            recording_mbid: None,
            release_mbid: None,
            release_group_mbid: None,
            artist_names: Vec::new(),
            artist_mbids: Vec::new(),
        }
    }

    fn owned(artist: &str, title: &str) -> Track {
        let mut track = track("a", "1.flac", title);
        track.song.artist = artist.into();
        track.song.artist_names = Vec::new();
        track.album_artist = None;
        track
    }

    /// The number of the track found, counted from 0, whatever the order the
    /// tracks come in.
    fn find(song: &Song, tracks: &[Track]) -> Option<(usize, Method)> {
        let build = |reverse: bool| {
            let mut index = TrackIndex::default();
            let mut numbered: Vec<_> = tracks.iter().enumerate().collect();
            if reverse {
                numbered.reverse();
            }
            for (number, track) in numbered {
                index.add(i64::try_from(number).unwrap(), track);
            }
            index.find(song)
        };
        let found = build(false);
        assert_eq!(found, build(true), "the order decides");
        found.map(|m| (usize::try_from(m.track).unwrap(), m.method))
    }

    fn same_names(a: (&str, &str), b: (&str, &str)) -> bool {
        let found = find(&heard(a.0, a.1), &[owned(b.0, b.1)]);
        assert!(found.is_none_or(|f| f == (0, Method::Names)));
        let back = find(&heard(b.0, b.1), &[owned(a.0, a.1)]);
        assert_eq!(found, back, "{a:?} {b:?} one way only");
        found.is_some()
    }

    fn same_title(a: &str, b: &str) -> bool {
        same_names(("The Placeholders", a), ("The Placeholders", b))
    }

    #[test]
    fn copies_of_a_song_share_its_identity_and_every_artist_counts() {
        let key = |song: &Song| SongIdentity::of(song).key;
        let on = |album: &str, title: &str| Song {
            album: some(album),
            ..heard("The Placeholders", title)
        };
        let song = on("Lorem", "Blank Page");
        for copy in [
            on("Best of Lorem", "Blank Page - Remastered 2011"),
            on("Lorem", "Blank page (feat. Ipsum)"),
            heard("Placeholders, Ipsum", "Blank Page"),
        ] {
            assert_eq!(key(&copy), key(&song), "{}", copy.title);
        }
        for other in [
            on("Lorem", "Blank Page (Live)"),
            on("Live in Nowhere", "Blank Page"),
            heard("Ipsum", "Blank Page"),
        ] {
            assert_ne!(key(&other), key(&song), "{}", other.title);
        }
        assert_ne!(key(&on("Lorem", "Intro")), key(&on("Ipsum", "Intro")));

        let artists = |artist: &str, title: &str| SongIdentity::of(&heard(artist, title)).artists;
        assert_eq!(
            artists("Lorem, Ipsum", "Page (feat. Dolor & Lorem)"),
            ["lorem", "ipsum", "dolor"]
        );
        assert_eq!(artists("Various Artists", "Page"), Vec::<String>::new());
        let listed = Song {
            artist_names: vec![some("Lorem"), None, some("Ipsum")],
            ..heard("Lorem Ipsum Duo", "Page")
        };
        assert_eq!(SongIdentity::of(&listed).artists, ["lorem", "ipsum"]);
        assert_eq!(
            credit_sides("Lorem & The Ipsum feat. Dolor, Lorem"),
            [vec!["lorem", "ipsum"], vec!["dolor"]]
        );

        let long = |duration_ms| {
            SongIdentity::of(&Song {
                duration_ms,
                ..heard("Lorem", "Allegro")
            })
        };
        let minutes = |n: u32| long(Some(n * 60_000));
        assert!(minutes(3).similar_length(&long(Some(190_000))));
        assert!(minutes(3).similar_length(&long(None)));
        assert!(!minutes(3).similar_length(&minutes(9)));
    }

    #[test]
    fn the_steps_come_in_order() {
        let mut song = heard("The Placeholders", "Blank");
        song.track_number = Some(3);
        song.duration_ms = Some(200_000);
        song.recording_mbid = mbid(1);
        song.release_mbid = mbid(2);
        song.release_group_mbid = mbid(3);

        // Another title and length: the ID is enough.
        let mut recording = owned("Someone", "Other");
        recording.song.recording_mbid = mbid(1);
        recording.song.duration_ms = Some(1_000);
        let mut release = owned("The Placeholders", "Blank");
        release.song.release_mbid = mbid(2);
        release.song.track_number = Some(3);
        let mut group = owned("The Placeholders", "Blank");
        group.song.release_group_mbid = mbid(3);
        let names = owned("The Placeholders", "Blank");

        let mut tracks = vec![names, group, release, recording];
        for method in Method::ALL {
            assert_eq!(find(&song, &tracks), Some((tracks.len() - 1, method)));
            tracks.pop();
        }
        assert_eq!(find(&song, &tracks), None);
    }

    #[test]
    fn a_track_number_needs_a_second_witness() {
        let mut song = heard("The Placeholders", "Blank");
        song.release_mbid = mbid(2);
        song.track_number = Some(3);
        song.duration_ms = Some(200_000);
        let on_disc = |disc, title: &str, ms| {
            let mut track = owned("The Placeholders", title);
            track.song.release_mbid = mbid(2);
            track.song.track_number = Some(3);
            track.song.duration_ms = Some(ms);
            track.disc_number = Some(disc);
            track
        };
        // Track 3 of the other disc.
        assert_eq!(find(&song, &[on_disc(2, "Other", 190_000)]), None);
        // Retagged since: the file is as long as it was.
        let retagged = on_disc(1, "Blnak", 200_300);
        let found = Some((0, Method::ReleaseTrack));
        assert_eq!(find(&song, std::slice::from_ref(&retagged)), found);
        let both = [on_disc(1, "Blank", 230_000), retagged];
        assert_eq!(find(&song, &both), found, "the title says more");
        song.track_number = None;
        assert_eq!(find(&song, &both[1..]), None);
    }

    #[test]
    fn a_release_group_needs_the_title_and_no_other_length() {
        let mut song = heard("A", "Blank");
        song.release_group_mbid = mbid(3);
        let mut track = owned("B", "Blank (2011 Remaster)");
        track.song.release_group_mbid = mbid(3);
        let found = Some((0, Method::ReleaseGroupTitle));
        assert_eq!(find(&song, std::slice::from_ref(&track)), found);
        song.duration_ms = Some(320_000);
        assert_eq!(find(&song, std::slice::from_ref(&track)), None);
        song.duration_ms = None;
        track.song.title = "Blank (Live)".into();
        assert_eq!(find(&song, &[track]), None);
    }

    #[test]
    fn the_same_title_by_somebody_else_is_another_song() {
        assert!(!same_names(
            ("The Placeholders", "Intro"),
            ("Sample Trio", "Intro")
        ));
        assert!(!same_names(("A", "Intro"), ("AB", "Intro")));
    }

    /// An artist has an "Intro" on many an album.
    #[test]
    fn a_title_many_albums_have_needs_the_album() {
        let mut track = owned("A", "Intro");
        track.song.album = some("Lorem");
        let mut song = heard("A", "Intro");
        assert_eq!(find(&song, std::slice::from_ref(&track)), None);
        song.album = some("Ipsum");
        assert_eq!(find(&song, std::slice::from_ref(&track)), None);
        song.album = some("Lorem (Deluxe Edition)");
        assert!(find(&song, &[track]).is_some());
    }

    #[test]
    fn lengths_may_differ_a_little() {
        let mut song = heard("A", "Blank");
        let track = owned("A", "Blank"); // 200 s
        for (ms, fits) in [
            (190_000, true),
            (210_000, true),
            (189_999, false),
            (320_000, false),
        ] {
            song.duration_ms = Some(ms);
            assert_eq!(
                find(&song, std::slice::from_ref(&track)).is_some(),
                fits,
                "{ms}"
            );
        }
        let mut unknown = track;
        unknown.song.duration_ms = None;
        assert!(find(&song, &[unknown]).is_some());
    }

    #[test]
    fn a_credit_loses_its_guests_and_nothing_else() {
        for (credit, lead) in [
            ("Blank", Some("Blank")),
            (" Blank & Page ", Some("Blank & Page")),
            ("Blank feat. Guest", Some("Blank")),
            ("Blank, Page Feat. Guest & Other", Some("Blank, Page")),
            ("Blank (ft. Guest)", Some("Blank")),
            ("Blank\u{3000}featuring Guest", Some("Blank")),
            ("Blank, ft Guest", Some("Blank")),
            ("Feat. Blank", Some("Feat. Blank")),
            ("Defeat", Some("Defeat")),
            ("Little Feat", Some("Little Feat")),
            ("Little Feat feat. Guest", Some("Little Feat")),
            ("Various Artists", None),
            ("Various Artists feat. Guest", None),
            ("  ", None),
        ] {
            assert_eq!(without_guests(credit), lead, "{credit}");
        }
    }

    #[test]
    fn spelling_does_not_matter() {
        for (a, b) in [
            ("Don't Stop", "DON’T  STOP"),
            ("Don't Stop", "Dont Stop"),
            ("Blank, Blank & Blank", "Blank Blank and Blank"),
            ("Re-Blank", "Re Blank"),
            ("Blank - Pt. 2", "Blank (Pt 2)"),
            ("Blank...", "Blank"),
            ("Ça Va", "ça va"),
            ("空白の歌", "空白の歌"),
            ("Пустая песня", "ПУСТАЯ ПЕСНЯ"),
            ("空白（Live）", "空白 (Live)"),
            ("???", "???"),
        ] {
            assert!(same_title(a, b), "{a} = {b}");
        }
        for (a, b) in [
            ("Blank", "Blank 2"),
            ("Blank Pt. 1", "Blank Pt. 2"),
            ("???", "!!!"),
            ("空白の歌", "空白の夢"),
            ("がら", "から"),
            ("Blank#", "Blank"),
        ] {
            assert!(!same_title(a, b), "{a} ≠ {b}");
        }
    }

    #[test]
    fn notes_that_keep_the_recording_do_not_matter() {
        for note in [
            "Blank - Remastered 2011",
            "Blank - 2011 Remaster",
            "Blank (Remastered)",
            "Blank [2009 Digital Remaster]",
            "Blank - Remastered in 2015",
            "Blank (Album Version)",
            "Blank (Original Mix)",
            "Blank [Explicit]",
            "Blank - Mono Version",
            "Blank (Bonus Track)",
            "Blank (50th Anniversary Edition) - Remastered",
            "Blank – Remastered",
            "Blank (feat. Sample Trio)",
            "Blank (ft Sample Trio) [Remastered 2011]",
            "Blank feat. Sample Trio",
            "Blank - Featuring Sample Trio",
        ] {
            assert!(same_title(note, "Blank"), "{note}");
        }
        assert!(same_title("Blank (with Sample Trio)", "Blank"));
        assert!(same_title("Blank (Live) - 2011 Remaster", "Blank - Live"));
        assert!(same_title(
            "Blank feat. Sample Trio (Dummy Remix) [Remastered]",
            "Blank (feat. Sample Trio) - Dummy Remix"
        ));
    }

    #[test]
    fn editions_of_an_album_share_their_key() {
        for name in [
            "Lorem (Deluxe Edition)",
            "Lorem (Expanded Edition)",
            "Lorem [Special Edition]",
            "Lorem (Super Deluxe)",
            "Lorem (Limited Deluxe Edition) [2011 Remaster]",
            "Lorem - Collector's Edition",
            "Lorem (20th Anniversary Edition)",
            "Lorem (Bonus Tracks Version)",
        ] {
            assert_eq!(album_key(name), album_key("Lorem"), "{name}");
        }
        for name in [
            "Lorem (Live)",
            "Lorem (Acoustic Version)",
            "Lorem (Someone's Version)",
            "Lorem (Edition)",
            "Lorem (Tracks)",
            "Lorem Limited",
        ] {
            assert_ne!(album_key(name), album_key("Lorem"), "{name}");
        }
        assert_ne!(album_key("(Deluxe)"), album_key("(Limited)"));
    }

    #[test]
    fn versions_of_a_song_share_their_base() {
        for title in [
            "Blank Page",
            "Blank Page - Live at Night",
            "Blank Page (Someone Remix) [feat. Guest]",
            "Blank Page feat. Guest - Remastered 2011",
        ] {
            assert_eq!(Title::of(title).base, "blank page", "{title}");
        }
        assert_eq!(Title::of("(Not) Blank").base, "blank");
        assert_eq!(Title::of("(Live)").base, "live");
    }

    #[test]
    fn another_version_is_another_recording() {
        let versions = [
            "Blank",
            "Blank - Live",
            "Blank (Live at the Sample Hall)",
            "Blank (Sample Remix)",
            "Blank (2018 Mix)",
            "Blank (Radio Edit)",
            "Blank (Extended Version)",
            "Blank - Acoustic",
            "Blank (Instrumental)",
            "Blank - Sped Up",
            "Blank - Slowed + Reverb",
            "Blank (Demo)",
            "Blank (Cover)",
            "Blank (Version)",
            "Blank (Sample's Version)",
            "Blank (2011)",
        ];
        for (i, a) in versions.iter().enumerate() {
            for b in &versions[i + 1..] {
                assert!(!same_title(a, b), "{a} ≠ {b}");
            }
        }
        // Nor does a guest before the note hide it.
        for note in ["(Extended Mix)", "(Live)", "[Sample Remix]", "- Radio Edit"] {
            let title = format!("Blank feat. Sample Trio {note}");
            assert!(!same_title(&title, "Blank"), "{title}");
            let dashed = format!("Blank {note}");
            assert!(same_title(&title, &dashed), "{title}");
        }
        assert!(!same_title("Blank (with Orchestra)", "Blank"));
        // A title can consist of such words.
        assert!(!same_title("Remastered", "Explicit"));
        assert!(!same_title("6 ft under", "6"));
        assert!(same_title("(Remastered)", "Remastered"));
    }

    #[test]
    fn an_album_can_say_that_it_is_another_version() {
        let mut live = owned("The Placeholders", "Blank");
        live.song.album = some("Live at the Sample Hall");
        let mut song = heard("The Placeholders", "Blank");
        assert_eq!(find(&song, std::slice::from_ref(&live)), None);
        song.album = some("Lorem");
        assert_eq!(find(&song, std::slice::from_ref(&live)), None);
        for album in ["LIVE at the Sample Hall", "Sample Unplugged"] {
            song.album = some(album);
            assert!(
                find(&song, std::slice::from_ref(&live)).is_some(),
                "{album}"
            );
        }
        // Other words of an album's name say nothing.
        let mut studio = owned("The Placeholders", "Blank");
        for album in ["Long Live the Samples", "Live Through Lorem", "Under Cover"] {
            studio.song.album = some(album);
            let found = find(
                &heard("The Placeholders", "Blank"),
                std::slice::from_ref(&studio),
            );
            assert!(found.is_some(), "{album}");
        }
        for album in [
            "Lorem (Live)",
            "Lorem Live",
            "Live in Lorem",
            "Lorem Live 1999",
        ] {
            studio.song.album = some(album);
            let found = find(
                &heard("The Placeholders", "Blank"),
                std::slice::from_ref(&studio),
            );
            assert_eq!(found, None, "{album}");
        }
        // Said by the title here, by the album there.
        let mut named = heard("The Placeholders", "Blank (Live)");
        named.album = some("B-Sides");
        live.song.title = "Blank (Live)".into();
        assert!(find(&named, std::slice::from_ref(&live)).is_some());
        // A word of the title itself says nothing about the version.
        live.song.title = "Live Blank".into();
        let studio = heard("The Placeholders", "Live Blank");
        assert_eq!(find(&studio, &[live]), None);
    }

    #[test]
    fn guests_may_be_missing_but_not_be_others() {
        let blank = |artist| (artist, "Blank");
        for (a, b) in [
            (blank("A"), blank("A feat. B")),
            (blank("A, B"), blank("A & B")),
            (blank("A, B"), blank("B / A")),
            (blank("A, B"), blank("A, B, C")),
            (blank("The A"), blank("A")),
            (blank("Earth, Wind & Fire"), blank("Earth Wind and Fire")),
            (("A", "Blank (feat. B)"), blank("A feat. B")),
            (("A & B", "Blank (feat. B)"), blank("A")),
            (blank("空白"), blank("空白 feat. 見本")),
        ] {
            assert!(same_names(a, b), "{a:?} = {b:?}");
        }
        for (a, b) in [
            (blank("A feat. B"), blank("A feat. C")),
            (("A", "Blank (feat. B)"), ("A", "Blank (feat. C)")),
            (blank("B"), blank("A feat. B")),
            (blank("[Unknown Artist]"), blank("[Unknown Artist]")),
            (blank("Various Artists"), blank("Various Artists")),
        ] {
            assert!(!same_names(a, b), "{a:?} ≠ {b:?}");
        }
        // Single artists count where the server lists them.
        let mut track = owned("A und B", "Blank");
        track.song.artist_names = vec![some("A"), None, some("B")];
        assert!(find(&heard("A", "Blank"), &[track]).is_some());
        // Spotify names the artist of the album.
        let mut track = owned("B feat. A", "Blank");
        track.album_artist = some("A");
        assert!(find(&heard("A", "Blank"), std::slice::from_ref(&track)).is_some());
        track.album_artist = some("Various Artists");
        assert!(find(&heard("Various Artists", "Blank"), &[track]).is_none());
    }

    #[test]
    fn of_several_tracks_the_one_heard_is_taken() {
        let on = |album: &str, path: &str| {
            let mut track = owned("A", "Blank");
            track.song.album = some(album);
            track.path = path.into();
            track
        };
        let compilation = Track {
            compilation: true,
            ..on("Best Of", "0.flac")
        };
        let tracks = [on("Blank", "2.flac"), on("Lorem", "1.flac"), compilation];
        let mut song = heard("A", "Blank");
        for (album, expected) in [
            (None, 1), // no compilation, then by path
            (some("Nowhere"), 1),
            (some("blank"), 0),
            (some("Lorem (Deluxe Edition)"), 1),
            (some("Best Of"), 2),
        ] {
            song.album = album;
            assert_eq!(find(&song, &tracks), Some((expected, Method::Names)));
        }
        // The same choice when an ID found them.
        song.recording_mbid = mbid(1);
        song.release_mbid = mbid(2);
        song.album = None;
        let mut tagged = tracks;
        for track in &mut tagged {
            track.song.recording_mbid = mbid(1);
        }
        tagged[2].song.release_mbid = mbid(2);
        assert_eq!(find(&song, &tagged), Some((2, Method::Recording)));
        // The length, where nothing else tells.
        let mut close = [on("X", "1.flac"), on("Y", "2.flac")];
        close[0].song.duration_ms = Some(207_000);
        let mut song = heard("A", "Blank");
        song.duration_ms = Some(200_500);
        assert_eq!(find(&song, &close), Some((1, Method::Names)));
        // The exact spelling, the exact artists.
        let mut close = [on("X", "1.flac"), on("X", "2.flac"), on("X", "3.flac")];
        close[1].song.title = "Blank - Remastered".into();
        close[2].song.artist = "A feat. B".into();
        assert_eq!(
            find(&heard("A", "Blank - Remastered"), &close).unwrap().0,
            1
        );
        assert_eq!(find(&heard("A, B", "Blank"), &close).unwrap().0, 2);
        assert_eq!(find(&heard("A", "Blank"), &close).unwrap().0, 0);
    }
}
