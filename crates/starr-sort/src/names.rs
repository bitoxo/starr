//! Names of folders and files that Linux, macOS and SMB shares all accept.

use unicode_normalization::UnicodeNormalization;

/// Most bytes of one name. File systems take 255; the rest is left for what
/// other programs append.
const MAX_NAME: usize = 200;

/// `Artist`, the folder all albums of a credit share.
#[must_use]
pub fn artist_folder(credit: &str, compilation: bool) -> String {
    if compilation {
        return "Various Artists".to_owned();
    }
    component(credit, "", "")
}

/// `Album (Year)`. `apart` tells two albums apart that would get the same
/// name.
#[must_use]
pub fn album_folder(title: &str, year: Option<u16>, apart: Option<&str>) -> String {
    let year = year.map_or_default(|y| format!(" ({y:04})"));
    let apart = apart.map_or_default(|a| format!(" [{a}]"));
    component(title, "", &format!("{year}{apart}"))
}

/// Where a track stands: the disc, how many there are, the position and how
/// many tracks the disc has.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub disc: u32,
    pub discs: u32,
    pub position: u32,
    pub tracks: u32,
}

/// `01 - Title.flac`, or `1-01 - Title.flac` when there are several discs.
#[must_use]
pub fn track_file(place: Place, title: &str, extension: &str) -> String {
    let digits = |n: u32| n.to_string().len();
    let track = format!(
        "{:0width$}",
        place.position,
        width = digits(place.tracks).max(2)
    );
    let number = if place.discs > 1 {
        format!(
            "{:0width$}-{track}",
            place.disc,
            width = digits(place.discs)
        )
    } else {
        track
    };
    component(title, &format!("{number} - "), &format!(".{extension}"))
}

/// Two names with the same key are the same file on a file system that
/// ignores case or Unicode form.
#[must_use]
pub fn key(name: &str) -> String {
    // Upper case first: it turns `ß` into `SS`, as some file systems do.
    name.nfc()
        .collect::<String>()
        .to_uppercase()
        .to_lowercase()
        .nfc()
        .collect()
}

/// Text for a tag or a name: composed Unicode, one line, no invisible
/// characters that reorder or hide what follows.
#[must_use]
pub fn clean(text: &str) -> String {
    let visible: String = text
        .nfc()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|&c| !c.is_control() && !is_invisible(c))
        .collect();
    visible.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text from outside for a report: nothing in it hides or turns around what
/// stands beside it.
#[must_use]
pub fn shown(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() || is_invisible(c) {
                '\u{fffd}'
            } else {
                c
            }
        })
        .collect()
}

fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}')
}

/// One name: `prefix`, as much of `text` as fits, `suffix`.
fn component(text: &str, prefix: &str, suffix: &str) -> String {
    let safe: String = clean(text)
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c => c,
        })
        .collect();
    let room = MAX_NAME.saturating_sub(prefix.len() + suffix.len());
    let mut name = safe.as_str();
    if name.len() > room {
        let end = (0..=room).rev().find(|&i| name.is_char_boundary(i));
        name = &name[..end.unwrap_or(0)];
    }
    // Windows drops dots and spaces at the end of a name.
    let name = if suffix.is_empty() {
        name.trim_end_matches([' ', '.'])
    } else {
        name.trim_end()
    };
    let name = if name.is_empty() { "_" } else { name };
    let mut whole = format!("{prefix}{name}{suffix}");
    // A dot at the start hides the folder, and `..` is another one.
    if whole.starts_with('.') {
        whole.replace_range(..1, "_");
    }
    if is_reserved(&whole) {
        whole.insert(0, '_');
    }
    whole
}

/// Names of devices, which Windows refuses with any extension.
fn is_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|device| {
            stem.strip_prefix(device).is_some_and(|n| {
                n.chars().count() == 1 && n != "0" && n.chars().all(char::is_numeric)
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE_DISC: Place = Place {
        disc: 1,
        discs: 1,
        position: 1,
        tracks: 12,
    };

    #[test]
    fn plain_names_stay_as_they_are() {
        assert_eq!(artist_folder("Portishead", false), "Portishead");
        assert_eq!(artist_folder("Whoever", true), "Various Artists");
        assert_eq!(album_folder("Third", Some(2008), None), "Third (2008)");
        assert_eq!(album_folder("Third", None, None), "Third");
        assert_eq!(
            album_folder("Weezer", Some(1994), Some("1a2b3c4d")),
            "Weezer (1994) [1a2b3c4d]"
        );
        assert_eq!(track_file(ONE_DISC, "Silence", "flac"), "01 - Silence.flac");
    }

    #[test]
    fn several_discs_and_many_tracks() {
        let place = |disc, discs, position, tracks| Place {
            disc,
            discs,
            position,
            tracks,
        };
        assert_eq!(track_file(place(2, 3, 4, 9), "A", "mp3"), "2-04 - A.mp3");
        assert_eq!(track_file(place(2, 12, 4, 9), "A", "mp3"), "02-04 - A.mp3");
        assert_eq!(track_file(place(1, 1, 4, 120), "A", "mp3"), "004 - A.mp3");
    }

    #[test]
    fn hostile_and_awkward_names() {
        for (name, expected) in [
            ("..", "_"),
            (".", "_"),
            ("../../etc", "_._.._etc"),
            ("/etc/passwd", "_etc_passwd"),
            ("...And Justice for All", "_..And Justice for All"),
            ("AC/DC", "AC_DC"),
            ("What?", "What_"),
            ("R.E.M.", "R.E.M"),
            ("  a \t b\n", "a b"),
            ("a\0b\u{202e}c\u{7}", "abc"),
            ("", "_"),
            ("con", "_con"),
            ("Aux.1", "_Aux.1"),
            ("COM1", "_COM1"),
            ("Com", "Com"),
            ("Bjo\u{308}rk", "Björk"),
        ] {
            assert_eq!(artist_folder(name, false), expected, "{name:?}");
        }
        assert_eq!(track_file(ONE_DISC, "...", "flac"), "01 - ....flac");
    }

    #[test]
    fn keys_ignore_case_and_unicode_form() {
        assert_eq!(key("BJO\u{308}RK"), key("björk"));
        assert_eq!(key("Straße"), key("STRASSE"));
        assert_ne!(key("Bjork"), key("Björk"));
    }

    /// Whatever a title contains, the name is one harmless component.
    #[test]
    fn every_name_is_one_safe_component() {
        const ALPHABET: &[&str] = &[
            ".", "..", "/", "\\", ":", "*", "?", "\"", "<", ">", "|", " ", "\0", "\n", "\u{7f}",
            "\u{202e}", "\u{feff}", "a", "Z", "é", "e\u{301}", "漢", "🎵", "ß", "CON", "nul",
            "LPT1", "\u{85}", "\u{3000}", "-", "_",
        ];
        let mut random = crate::testing::Random::new(7);
        for _ in 0..20_000 {
            let text: String = (0..random.below(120))
                .map(|_| ALPHABET[random.below(ALPHABET.len())])
                .collect();
            for name in [
                artist_folder(&text, false),
                album_folder(&text, Some(1999), None),
                album_folder(&text, None, Some("1a2b3c4d")),
                track_file(ONE_DISC, &text, "flac"),
            ] {
                assert!(!name.is_empty() && name.len() <= MAX_NAME + 1, "{name:?}");
                assert!(!name.starts_with(['.', ' ']), "{name:?}");
                assert!(!name.ends_with(['.', ' ']), "{name:?}");
                assert!(
                    !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']),
                    "{name:?}"
                );
                assert!(!name.chars().any(char::is_control), "{name:?}");
                assert!(!is_reserved(&name), "{name:?}");
                assert_eq!(std::path::Path::new(&name).components().count(), 1);
                assert_eq!(name, name.nfc().collect::<String>());
            }
        }
    }
}
