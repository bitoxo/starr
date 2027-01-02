//! Albums a member misses that `MusicBrainz` does not have yet: what a note
//! may say, which titles are alike, and when to look again. Pure logic.
//!
//! A title never decides alone. [`similar`] is asked generously: a member
//! looks at what comes of it and says whether it is their album. [`alike`]
//! is stricter: what comes of it is suggested to an admin.

use chrono::{DateTime, Datelike, NaiveDate, TimeDelta, Utc};

use crate::catalog::{DatePrecision, ReleaseType};
use crate::matching::{Title, album_key, album_takes, spelling};

/// Albums a member may miss at once.
pub const MAX_WAITING: u32 = 10;

/// Characters a title may have.
pub const MAX_TITLE: usize = 200;

/// Tracks an album may have.
const MAX_TRACKS: u32 = 999;

/// How long a note is looked up daily; weekly after that.
const DAILY_FOR: TimeDelta = TimeDelta::days(30);

/// What an admin may say to those who miss an album, in characters.
pub const MAX_REASON: usize = 500;

/// When to look for an album noted at `created` again, after a look at
/// `now`.
#[must_use]
pub fn next_check(created: DateTime<Utc>, now: DateTime<Utc>) -> DateTime<Utc> {
    now + if now - created < DAILY_FOR {
        TimeDelta::days(1)
    } else {
        TimeDelta::days(7)
    }
}

/// When an album came out, as precisely as somebody knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Released {
    pub date: NaiveDate,
    pub precision: DatePrecision,
}

impl Released {
    /// `YYYY`, `YYYY-MM` or `YYYY-MM-DD`, from 1900 on.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (precision, full) = match text.len() {
            4 => (DatePrecision::Year, format!("{text}-01-01")),
            7 => (DatePrecision::Month, format!("{text}-01")),
            10 => (DatePrecision::Day, text.to_owned()),
            _ => return None,
        };
        let digits = full
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_digit() || (matches!(i, 4 | 7) && b == b'-'));
        let date = NaiveDate::parse_from_str(&full, "%Y-%m-%d").ok()?;
        (digits && date.year() >= 1900).then_some(Self { date, precision })
    }

    /// Whether it may still come out after `today`: of "2027" or "March 2027"
    /// only the whole year or month tells.
    #[must_use]
    pub fn still_to_come(&self, today: NaiveDate) -> bool {
        match self.precision {
            DatePrecision::Year => self.date.year() >= today.year(),
            DatePrecision::Month => {
                (self.date.year(), self.date.month()) >= (today.year(), today.month())
            }
            DatePrecision::Day => self.date > today,
        }
    }
}

impl std::fmt::Display for Released {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let format = match self.precision {
            DatePrecision::Year => "%Y",
            DatePrecision::Month => "%Y-%m",
            DatePrecision::Day => "%Y-%m-%d",
        };
        write!(f, "{}", self.date.format(format))
    }
}

/// What somebody typed about an album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typed {
    pub title: String,
    pub release_type: Option<ReleaseType>,
    pub released: Option<Released>,
    pub track_count: Option<u32>,
    pub barcode: Option<String>,
}

/// Why something typed is not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Empty, too long, or not a title (a link).
    Title,
    Released,
    TrackCount,
    Barcode,
}

impl Typed {
    /// The typed facts, tidied: white space and what is not printable goes,
    /// a barcode loses its spaces and hyphens.
    pub fn check(
        title: &str,
        release_type: Option<ReleaseType>,
        released: Option<&str>,
        track_count: Option<u32>,
        barcode: Option<&str>,
    ) -> Result<Self, Refused> {
        let title = line(title);
        let lower = title.to_lowercase();
        if title.is_empty()
            || title.chars().count() > MAX_TITLE
            || lower.contains("://")
            || lower.starts_with("www.")
        {
            return Err(Refused::Title);
        }
        let filled = |text: &&str| !text.trim().is_empty();
        let released = released
            .filter(filled)
            .map(|text| Released::parse(text.trim()).ok_or(Refused::Released))
            .transpose()?;
        if track_count.is_some_and(|n| !(1..=MAX_TRACKS).contains(&n)) {
            return Err(Refused::TrackCount);
        }
        let barcode = barcode
            .filter(filled)
            .map(|text| {
                let code: String = text
                    .chars()
                    .filter(|c| !c.is_whitespace() && *c != '-')
                    .collect();
                let valid = (8..=14).contains(&code.len())
                    && code.bytes().all(|b| b.is_ascii_digit())
                    && code.bytes().any(|b| b != b'0');
                valid.then_some(code).ok_or(Refused::Barcode)
            })
            .transpose()?;
        Ok(Self {
            title,
            release_type,
            released,
            track_count,
            barcode,
        })
    }
}

/// `text` as one line of printable characters.
#[must_use]
pub fn line(text: &str) -> String {
    let printable: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        // Marks that turn the direction of what follows, or that nobody sees.
        .filter(|c| {
            !matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        })
        .collect();
    printable.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether a member may mean the album called `b` when they say `a`: the
/// same title in another edition or version ("Deluxe", "Live"), with a
/// typing error, or with more words behind it. Never another part or volume.
#[must_use]
pub fn similar(a: &str, b: &str) -> bool {
    let (a, b) = (Compared::of(a), Compared::of(b));
    if a.parts != b.parts {
        return false;
    }
    a.base == b.base
        || a.numbers() == b.numbers()
            && (nearly(&a.key, &b.key) || begins(&a.key, &b.key) || begins(&b.key, &a.key))
}

/// Whether `a` and `b` can be the title of one album, for an admin to
/// confirm: the same but for the edition or a typing error. A live or remix
/// album is not its studio album.
#[must_use]
pub fn alike(a: &str, b: &str) -> bool {
    let (a, b) = (Compared::of(a), Compared::of(b));
    a.takes == b.takes && a.numbers() == b.numbers() && nearly(&a.key, &b.key)
}

/// Whether both are the title of one album, whatever version of it: the
/// same without the notes ("Deluxe Edition", "Live"). Never another part.
pub(crate) fn same_but_for_version(a: &str, b: &str) -> bool {
    let (a, b) = (Compared::of(a), Compared::of(b));
    a.parts == b.parts && (a.base == b.base || a.key == b.key)
}

/// Whether `title` speaks of a live, remix or other version.
pub(crate) fn says_version(title: &str) -> bool {
    album_takes(&spelling(title)) != 0
}

/// A title as words to compare.
struct Compared {
    /// Without what only names the edition.
    key: Vec<String>,
    /// Without any note.
    base: Vec<String>,
    /// The parts and volumes named: "Pt. 2", "Vol. III".
    parts: Vec<String>,
    /// Live, remix, demo, …
    takes: u8,
}

impl Compared {
    fn of(title: &str) -> Self {
        let key = words(&album_key(title));
        let parts = key
            .windows(2)
            .filter(|pair| counts(&pair[0]) && is_number(&pair[1]))
            .map(|pair| pair.join(" "))
            .collect();
        Self {
            base: words(&Title::of(title).base),
            parts,
            takes: album_takes(&spelling(title)),
            key,
        }
    }

    fn numbers(&self) -> Vec<&String> {
        self.key.iter().filter(|word| is_number(word)).collect()
    }
}

fn is_number(word: &str) -> bool {
    word.bytes().all(|b| b.is_ascii_digit())
}

/// Whether the number after `word` says which of several albums it is.
fn counts(word: &str) -> bool {
    matches!(word, "part" | "volume" | "chapter" | "book" | "act")
}

/// The words of a spelled title, with one way to write parts, volumes and
/// their numbers.
fn words(spelled: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in spelled.split(' ').filter(|w| !w.is_empty()) {
        // "pt.1" is spelled "pt1".
        let digits = word.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        let (name, number) = word.split_at(word.len() - digits.len());
        let long = match name {
            "pt" | "part" | "teil" => "part",
            "vol" | "volume" => "volume",
            name => name,
        };
        if counts(long) && (number.is_empty() || is_number(number)) {
            words.push(long.to_owned());
            if !number.is_empty() {
                words.push(plain_number(number));
            }
            continue;
        }
        let after_part = words.last().is_some_and(|last| counts(last));
        words.push(if is_number(word) {
            plain_number(word)
        } else {
            roman(word, after_part).map_or_else(|| word.to_owned(), |n| n.to_string())
        });
    }
    words
}

fn plain_number(digits: &str) -> String {
    let plain = digits.trim_start_matches('0');
    if plain.is_empty() { "0" } else { plain }.to_owned()
}

/// A Roman number up to twelve; a single letter only where a number is due.
fn roman(word: &str, due: bool) -> Option<u8> {
    const NUMBERS: [&str; 12] = [
        "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii",
    ];
    let at = NUMBERS.iter().position(|n| *n == word)?;
    (due || word.len() > 1)
        .then(|| u8::try_from(at + 1).ok())
        .flatten()
}

/// Whether `a` starts with all of `b`'s words and goes on.
fn begins(a: &[String], b: &[String]) -> bool {
    !b.is_empty() && a.len() > b.len() && a.starts_with(b)
}

/// Whether two titles are the same but for a typing error: one letter, in a
/// long title two. In a short one any letter makes another title.
fn nearly(a: &[String], b: &[String]) -> bool {
    if a == b {
        return true;
    }
    let letters = |words: &[String]| words.concat().chars().collect::<Vec<char>>();
    let (a, b) = (letters(a), letters(b));
    let allowed = match a.len().min(b.len()) {
        0..5 => 0,
        5..12 => 1,
        _ => 2,
    };
    a.len().abs_diff(b.len()) <= allowed && distance(&a, &b) <= allowed
}

/// Letters to add, drop or change to turn `a` into `b`.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut before = i;
        let mut left = i + 1;
        row[0] = left;
        for (y, cell) in b.iter().zip(row.iter_mut().skip(1)) {
            let changed = before + usize::from(x != y);
            before = *cell;
            left = changed.min(before + 1).min(left + 1);
            *cell = left;
        }
    }
    row.last().copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn a_month_or_year_is_still_to_come_until_it_is_over() {
        let today = NaiveDate::from_ymd_opt(2027, 3, 2).unwrap();
        for (release, to_come) in [
            ("2027-03-03", true),
            ("2027-03-02", false),
            ("2027-03", true),
            ("2027-02", false),
            ("2027", true),
            ("2026", false),
        ] {
            let released = Released::parse(release).unwrap();
            assert_eq!(released.still_to_come(today), to_come, "{release}");
        }
    }

    #[test]
    fn a_member_sees_other_editions_and_versions() {
        for (a, b) in [
            ("Night Harbour", "night harbour"),
            ("Night Harbour", "Night Harbour (Deluxe Edition)"),
            ("Night Harbour", "Night Harbour (Live)"),
            ("Night Harbour", "Night Harbour: The Long Way Home"),
            ("Nihgt Harbour", "Night Harbour"),
            ("Night Harbour Vol. 2", "Night Harbour, Volume II"),
            ("Night Harbour, Pt. 1", "Night Harbour (Part I)"),
            ("静かな港", "静かな港（デラックス）"),
        ] {
            assert!(similar(a, b), "{a} / {b}");
            assert!(similar(b, a), "{b} / {a}");
        }
    }

    #[test]
    fn parts_volumes_and_other_scripts_are_other_albums() {
        for (a, b) in [
            ("Night Harbour, Pt. 1", "Night Harbour, Pt. 2"),
            ("Night Harbour (Pt. 1)", "Night Harbour (Pt. 2)"),
            ("Night Harbour Pt.1", "Night Harbour Pt.2"),
            ("Night Harbour Part I", "Night Harbour Part II"),
            ("Night Harbour Vol. 2", "Night Harbour Vol. 3"),
            ("Night Harbour 2", "Night Harbour 3"),
            ("Night Harbour", "Day Harbour"),
            ("静かな港", "明るい港"),
            ("静かな港", "Shizukana Minato"),
            ("Тихая гавань", "静かな港"),
            ("!!!", "???"),
            ("Moon", "Noon"),
        ] {
            assert!(!similar(a, b), "{a} / {b}");
            assert!(!similar(b, a), "{b} / {a}");
            assert!(!alike(a, b), "{a} / {b}");
        }
    }

    #[test]
    fn an_admin_is_asked_only_about_the_same_version() {
        for (a, b) in [
            ("Night Harbour", "Night Harbour (Deluxe Edition)"),
            ("Night Harbour", "Night Harbour - Remastered 2011"),
            ("Night Harbour (Live)", "Night Harbour (Live)"),
            ("Nihgt Harbour", "Night Harbour"),
            ("Night Harbour Pt. 2", "Night Harbour, Part II"),
            ("静かな港", "静かな港"),
        ] {
            assert!(alike(a, b), "{a} / {b}");
        }
        for (a, b) in [
            ("Night Harbour", "Night Harbour (Live)"),
            ("Night Harbour", "Live at Night Harbour"),
            ("Night Harbour", "Night Harbour (Remixes)"),
            ("Night Harbour", "Night Harbour: The Long Way Home"),
            ("Night Harbour", "Night Harbour 2"),
            ("Night Harbour (Live 2019)", "Night Harbour (Live 2020)"),
        ] {
            assert!(!alike(a, b), "{a} / {b}");
        }
    }

    #[test]
    fn daily_for_a_month_then_weekly() {
        let created = Utc.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap();
        let after = |days| {
            let now = created + TimeDelta::days(days);
            (next_check(created, now) - now).num_days()
        };
        assert_eq!((after(0), after(29), after(30), after(400)), (1, 1, 7, 7));
    }

    #[test]
    fn what_is_typed_is_tidied_and_checked() {
        let typed = Typed::check(
            "  Night\n Harbour \u{202e}",
            Some(ReleaseType::Ep),
            Some(" 2026-11 "),
            Some(5),
            Some("0 000000-000017"),
        )
        .unwrap();
        assert_eq!(typed.title, "Night Harbour");
        assert_eq!(typed.released.unwrap().to_string(), "2026-11");
        assert_eq!(typed.barcode.as_deref(), Some("0000000000017"));
        let title = |t: &str| Typed::check(t, None, None, None, None).map(|t| t.title);
        // Shown as text, so markup is a title like any other.
        assert_eq!(title("<b>Night</b>").as_deref(), Ok("<b>Night</b>"));
        assert_eq!(title(&"a".repeat(200)).map(|t| t.len()), Ok(200));
        for bad in ["", " \n ", "https://example.com/x", "www.example.com"] {
            assert_eq!(title(bad), Err(Refused::Title), "{bad}");
        }
        assert_eq!(title(&"a".repeat(201)), Err(Refused::Title));
        // Empty fields of a form are nothing.
        assert!(Typed::check("A", None, Some(""), None, Some(" ")).is_ok());
        let released = |r| Typed::check("A", None, Some(r), None, None).map(|_| ());
        for bad in ["26", "2026-13", "2026-02-30", "+026", "1899", "soon"] {
            assert_eq!(released(bad), Err(Refused::Released), "{bad}");
        }
        for bad in ["1234567", "000000000000", "12345678901a", "123456789012345"] {
            let barcode = Typed::check("A", None, None, None, Some(bad));
            assert_eq!(barcode, Err(Refused::Barcode), "{bad}");
        }
        for bad in [0, 1000] {
            let tracks = Typed::check("A", None, None, Some(bad), None);
            assert_eq!(tracks, Err(Refused::TrackCount));
        }
    }
}
