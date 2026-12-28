//! What the sorter asks the admin about a delivery it cannot sort by itself.
//!
//! An answer is for one question, and a question is for one state of the
//! files: whatever changes since, the sorter asks anew. Old files go to the
//! bin only if the admin was shown all of their names.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::service_report::InvalidReport;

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
            candidate.missing.check() && candidate.left.check() && is_word(&candidate.reason)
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
        let bad: [Change; 9] = [
            |f| f.replacement.as_mut().unwrap().files.clear(),
            |f| f.replacement.as_mut().unwrap().files = vec!["a".to_owned(); MAX_OLD_FILES + 1],
            |f| f.replacement.as_mut().unwrap().files = vec!["a".repeat(4_000); 26],
            |f| f.replacement.as_mut().unwrap().files[0] = "a\u{202e}b".to_owned(),
            |f| f.replacement.as_mut().unwrap().files[0] = "a\nb".to_owned(),
            |f| f.replacement.as_mut().unwrap().token.clear(),
            |f| f.candidates = vec![f.candidates[0].clone(); MAX_CANDIDATES + 1],
            |f| f.candidates[0].left.count = 0,
            |f| f.candidates[0].reason = "Two words".to_owned(),
        ];
        for (at, change) in bad.into_iter().enumerate() {
            let mut found = findings();
            change(&mut found);
            assert_eq!(found.check(), Err(InvalidReport::Findings), "{at}");
        }
    }
}
