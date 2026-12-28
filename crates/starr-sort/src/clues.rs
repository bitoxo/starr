//! What a file says about which track it is: its tags, else its name.

use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::names::clean;
use crate::tags::FileFacts;

/// One audio file of a folder, by its path below that folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioFile {
    /// With `/` between folders.
    pub path: String,
    pub facts: FileFacts,
}

#[derive(Debug)]
pub struct Clues {
    pub track: Option<Uuid>,
    pub recording: Option<Uuid>,
    pub release: Option<Uuid>,
    pub release_group: Option<Uuid>,
    pub disc: Option<u32>,
    pub number: Option<u32>,
    pub title: Option<String>,
    pub length_ms: u32,
}

impl Clues {
    pub fn new(file: &AudioFile) -> Self {
        let tags = &file.facts.tags;
        let id = |text: &Option<String>| text.as_deref().and_then(|t| Uuid::try_parse(t).ok());
        let name = Name::parse(&file.path);
        let known = |n: Option<u32>| n.filter(|&n| n > 0);
        let title = tags.title.clone().filter(|title| !is_placeholder(title));
        // With a number in the tags, the one in the name may count
        // differently: the disc then comes from the folder only.
        let (disc, number) = match known(tags.number) {
            Some(number) => (known(tags.disc).or(name.folder_disc), Some(number)),
            None => (
                known(tags.disc).or(name.disc).or(name.folder_disc),
                name.number,
            ),
        };
        Self {
            track: id(&tags.track),
            recording: id(&tags.recording),
            release: id(&tags.release),
            release_group: id(&tags.release_group),
            disc,
            number,
            title: title.or(name.title),
            length_ms: file.facts.sound.length_ms,
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Name {
    folder_disc: Option<u32>,
    disc: Option<u32>,
    number: Option<u32>,
    title: Option<String>,
}

impl Name {
    /// Knows `01 - Title`, `1-01 Title`, `Artist - Album - 01 - Title`,
    /// `Track 01`, and discs in folders of their own.
    fn parse(path: &str) -> Self {
        let mut folders: Vec<&str> = path.split('/').collect();
        let file = folders.pop().unwrap_or_default();
        let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem).trim();
        let mut name = Self {
            folder_disc: folders.iter().rev().find_map(|folder| disc_folder(folder)),
            ..Self::default()
        };
        let mut rest = stem;
        if let Some((number, after)) = leading_number(stem) {
            name.number = Some(number);
            rest = after;
            if let Some((second, after)) = after
                .strip_prefix(['-', '.'])
                .and_then(leading_number)
                .filter(|(_, after)| !after.starts_with(char::is_alphanumeric))
            {
                (name.disc, name.number) = (Some(number), Some(second));
                rest = after;
            } else if after.starts_with(char::is_alphanumeric) {
                // `2nd Movement`
                name.number = None;
                rest = stem;
            }
        } else if let Some((at, number)) = stem.split(" - ").enumerate().find_map(|(at, part)| {
            let (number, after) = leading_number(part.trim())?;
            after.is_empty().then_some((at, number))
        }) {
            name.number = Some(number);
            rest = stem.splitn(at + 2, " - ").nth(at + 1).unwrap_or_default();
        } else if is_placeholder(stem) {
            name.number = stem
                .trim_start_matches(|c: char| !c.is_ascii_digit())
                .parse()
                .ok();
            rest = "";
        }
        let title = rest.trim_matches([' ', '-', '.', '_', ')', ']']);
        name.title = (!title.is_empty()).then(|| clean(title));
        name.number = name.number.filter(|&n| n > 0);
        name
    }
}

/// Up to three digits at the start, and what follows them.
fn leading_number(text: &str) -> Option<(u32, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    if end == 0 || end > 3 {
        return None;
    }
    Some((text[..end].parse().ok()?, &text[end..]))
}

/// `CD1`, `Disc 2`, `disk_3`.
fn disc_folder(folder: &str) -> Option<u32> {
    let folder = folder.trim().to_lowercase();
    let rest = ["disc", "disk", "cd"]
        .iter()
        .find_map(|word| folder.strip_prefix(word))?;
    let (number, after) = leading_number(rest.trim_start_matches([' ', '-', '_', '.']))?;
    (!after.starts_with(char::is_alphanumeric) && number > 0).then_some(number)
}

/// `Track 01`: what programs write when they know no title.
fn is_placeholder(title: &str) -> bool {
    let title = title.trim().to_lowercase();
    ["track", "titel", "piste", "audiotrack"]
        .iter()
        .any(|word| {
            title
                .strip_prefix(word)
                .map(|rest| rest.trim_start_matches([' ', '_', '-']))
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Likeness {
    Same,
    /// One adds something harmless (`Numb`, `Numb (Album Version)`), or they
    /// differ by a letter or two.
    Similar,
    Different,
}

/// `versions` are words like `live` that the whole album is, so that a title
/// may say or omit them.
pub fn compare_titles(a: &str, b: &str, versions: &[&str]) -> Likeness {
    let whole = compare_whole(a, b, versions);
    // `A / B`, two songs in one track, is often only called `A`. The length
    // tells whether the other one is there.
    let first = |title: &str| title.split_once(" / ").map(|(first, _)| first.to_owned());
    match (whole, first(a), first(b)) {
        (Likeness::Different, Some(a), None) if compare_whole(&a, b, versions) != whole => {
            Likeness::Similar
        }
        (Likeness::Different, None, Some(b)) if compare_whole(a, &b, versions) != whole => {
            Likeness::Similar
        }
        _ => whole,
    }
}

fn compare_whole(a: &str, b: &str, versions: &[&str]) -> Likeness {
    let (plain_a, plain_b) = (plain(a), plain(b));
    if plain_a.is_empty() || plain_b.is_empty() {
        // Nothing but punctuation.
        return if clean(a).to_lowercase() == clean(b).to_lowercase() {
            Likeness::Same
        } else {
            Likeness::Different
        };
    }
    if plain_a == plain_b {
        return Likeness::Same;
    }
    let (short, long) = if plain_a.len() < plain_b.len() {
        (plain_a, plain_b)
    } else {
        (plain_b, plain_a)
    };
    let words = |title: &str| title.split(' ').map(str::to_owned).collect::<Vec<_>>();
    let (short_words, mut extra) = (words(&short), words(&long));
    let contained = short_words.iter().all(|word| {
        let at = extra.iter().position(|other| other == word);
        at.map(|at| extra.remove(at)).is_some()
    });
    if contained {
        return if extra.iter().all(|word| is_harmless(word))
            || extra.iter().any(|word| versions.contains(&word.as_str()))
        {
            Likeness::Similar
        } else {
            Likeness::Different
        };
    }
    // `Part 1` and `Part 2` differ by one character too.
    let digits = |title: &str| {
        title
            .chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
    };
    let letters = long.chars().count();
    if short.replace(' ', "") == long.replace(' ', "")
        || (short_words.len() == words(&long).len()
            && digits(&short) == digits(&long)
            && letters >= 5
            && distance(&short, &long) <= (letters / 6).max(1))
    {
        Likeness::Similar
    } else {
        Likeness::Different
    }
}

/// Whether two names of an album can mean the same one: generous, for a
/// first look before the tags inside decide.
pub fn related(a: &str, b: &str) -> bool {
    let (one, other) = (plain(a), plain(b));
    if one.is_empty() || other.is_empty() {
        return compare_titles(a, b, &[]) != Likeness::Different;
    }
    one.contains(&other) || other.contains(&one) || compare_titles(a, b, &[]) != Likeness::Different
}

/// Whether two names of an album or an artist mean the same one. `Tribute`
/// or `Instrumental` on one side only make it another.
pub fn same_name(a: &str, b: &str, versions: &[&str]) -> bool {
    let (one, other) = (plain(a), plain(b));
    let words = |name: &str| name.split(' ').map(str::to_owned).collect::<Vec<_>>();
    let (one, other) = (words(&one), words(&other));
    // `Disc 2`, but not `Album 2`.
    let is_neutral = |all: &[String], at: usize| {
        let word = all[at].as_str();
        NEUTRAL.contains(&word)
            || is_harmless(word)
            || (at > 0
                && matches!(all[at - 1].as_str(), "disc" | "disk" | "cd")
                && word.parse::<u8>().is_ok())
    };
    // `Live 1999` and `Live 2001` are two.
    let has_other_year = |all: &[String], known: &[String]| {
        all.iter()
            .any(|word| is_year(word) && !known.contains(word))
    };
    let adds_nothing = |all: &[String], known: &[String]| {
        (0..all.len()).all(|at| known.contains(&all[at]) || is_neutral(all, at))
    };
    compare_titles(a, b, versions) != Likeness::Different
        || (one
            .iter()
            .any(|word| !word.is_empty() && other.contains(word))
            && !(has_other_year(&one, &other) && has_other_year(&other, &one))
            && adds_nothing(&one, &other)
            && adds_nothing(&other, &one))
}

/// What programs call a file they know nothing about.
const GENERIC: &[&str] = &[
    "audio",
    "download",
    "file",
    "new",
    "recording",
    "side",
    "song",
    "track",
    "unbekannt",
    "unknown",
    "untitled",
];

/// What a title says, without words that have digits: nothing of `audio_1x`
/// or `Side a`.
pub fn telling_words(title: &str) -> String {
    let title = plain(title);
    // One sign of more than a byte may be a whole word.
    let words = title
        .split(' ')
        .filter(|word| word.len() > 1 && !word.contains(|c: char| c.is_ascii_digit()))
        .filter(|word| !GENERIC.contains(word));
    words.collect::<Vec<_>>().join(" ")
}

/// Words that do not make another album or artist.
const NEUTRAL: &[&str] = &[
    "24bit",
    "320",
    "and",
    "anniversary",
    "cd",
    "deluxe",
    "disc",
    "disk",
    "edition",
    "expanded",
    "flac",
    "limited",
    "mp3",
    "reissue",
    "special",
    "the",
    "web",
];

fn is_harmless(word: &str) -> bool {
    HARMLESS.contains(&word) || is_year(word)
}

fn is_year(word: &str) -> bool {
    word.len() == 4 && word.parse::<u16>().is_ok()
}

/// What shops add to a title that is still the same recording. Anything else
/// may be another one: live, instrumental, mono, in Spanish.
const HARMLESS: &[&str] = &[
    "album",
    "bonus",
    "digital",
    "digitally",
    "explicit",
    "hidden",
    "original",
    "remaster",
    "remastered",
    "track",
    "version",
];

/// Letters and digits only, without accents, case and guests.
fn plain(title: &str) -> String {
    let title = without_guests(&title.nfkc().collect::<String>().to_lowercase());
    let letters: String = title
        .nfkd()
        .filter(|c| !matches!(c, '\u{300}'..='\u{36f}' | '\'' | '’' | '‘' | '`' | '´'))
        .flat_map(|c| match c {
            '&' => " and ".chars().collect::<Vec<_>>(),
            c if c.is_alphanumeric() => vec![c],
            _ => vec![' '],
        })
        .collect();
    letters.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `Song (feat. X) [Live]` is `Song [Live]`.
fn without_guests(title: &str) -> String {
    const GUESTS: [&str; 5] = ["feat. ", "feat ", "ft. ", "ft ", "featuring "];
    let mut title = title.to_owned();
    for guests in GUESTS {
        for (open, close) in [("(", ')'), ("[", ']')] {
            if let Some(start) = title.find(&format!("{open}{guests}")) {
                let end = title[start..]
                    .find(close)
                    .map_or(title.len(), |end| start + end + 1);
                title.replace_range(start..end, "");
            }
        }
        if let Some(start) = title.find(&format!(" {guests}")) {
            title.truncate(start);
        }
    }
    title
}

/// Letters to change, add or drop to get from one to the other.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().take(200).collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().take(200).enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, &y) in b.iter().enumerate() {
            let change = diagonal + usize::from(x != y);
            diagonal = row[j + 1];
            row[j + 1] = change.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_tell_disc_number_and_title() {
        let cases = [
            ("01 - Airbag.flac", None, None, Some(1), Some("Airbag")),
            ("01.flac", None, None, Some(1), None),
            ("1-02 Airbag.flac", None, Some(1), Some(2), Some("Airbag")),
            ("CD2/03. Airbag.mp3", Some(2), None, Some(3), Some("Airbag")),
            ("X/Disc 1/a.mp3", Some(1), None, None, Some("a")),
            (
                "Radiohead - OK Computer - 04 - Exit Music.ogg",
                None,
                None,
                Some(4),
                Some("Exit Music"),
            ),
            ("Track 07.mp3", None, None, Some(7), None),
            ("1979.mp3", None, None, None, Some("1979")),
            ("2nd Movement.mp3", None, None, None, Some("2nd Movement")),
            ("Airbag.mp3", None, None, None, Some("Airbag")),
        ];
        for (path, folder_disc, disc, number, title) in cases {
            let expected = Name {
                folder_disc,
                disc,
                number,
                title: title.map(str::to_owned),
            };
            assert_eq!(Name::parse(path), expected, "{path}");
        }
    }

    #[test]
    fn titles_alike() {
        use Likeness::{Different, Same, Similar};
        for (a, b, expected) in [
            ("Don't Panic", "Don’t Panic", Same),
            ("WOTW _ POTP", "WOTW / POTP", Same),
            ("Björk & I", "bjork and i", Same),
            ("Song (feat. Somebody)", "Song", Same),
            ("Song (feat. Somebody) [Live]", "Song [Live]", Same),
            ("Song (Instrumental)", "Song", Different),
            ("Song (Piano Version)", "Song", Different),
            (
                "A Rather Long Song Title (Live)",
                "A Rather Long Song Title",
                Different,
            ),
            ("Song Part 1", "Song Part 2", Different),
            ("One Song (Hidden Track)", "One Song / Another", Similar),
            ("Another", "One Song / Another", Different),
            ("One Song (Live)", "One Song / Another", Different),
            ("Every One", "Everyone", Similar),
            ("Song (2011 Remaster)", "Song", Similar),
            ("Numb (Album Version)", "Numb", Similar),
            ("Colour My Heart", "Color My Heart", Similar),
            ("Èkó", "Eko", Same),
            ("بنی آدم", "بنی آدم", Same),
            ("Intro", "Outro", Different),
            ("Numb", "Faint", Different),
            ("!!!", "!!!", Same),
            ("!!!", "???", Different),
            ("...", "Dots", Different),
        ] {
            assert_eq!(compare_titles(a, b, &[]), expected, "{a} / {b}");
            assert_eq!(compare_titles(b, a, &[]), expected, "{b} / {a}");
        }
        for (a, b, expected) in [
            ("The Album (1999) [FLAC]", "The Album", true),
            ("The Album (Deluxe Edition)", "Album", true),
            ("The Album [Disc 2]", "The Album", true),
            ("The Album 2", "The Album", false),
            ("Sensation 2001", "Sensation 2003", false),
            ("The Who", "The Band", false),
        ] {
            assert_eq!(same_name(a, b, &[]), expected, "{a} / {b}");
            assert_eq!(same_name(b, a, &[]), expected, "{b} / {a}");
        }
        // All of a live album is live, whether the title says so or not.
        assert_eq!(
            compare_titles("Song (Live at X)", "Song", &["live"]),
            Similar
        );
    }
}
