//! What the sorter is told about an album. Plain values: whoever orders an
//! album fills them from its catalog.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// `MusicBrainz`'s artist "Various Artists".
pub const VARIOUS_ARTISTS: Uuid = Uuid::from_u128(0x89ad_4ac3_39f7_470e_9419_5650_9f54_6377);

/// An album (`MusicBrainz`: release group) with the editions it may be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Album {
    /// Release group ID.
    pub id: Uuid,
    pub title: String,
    pub artists: Vec<Credit>,
    /// Primary type first, then the secondary ones, as `MusicBrainz` spells
    /// them (`Album`, `Live`).
    pub types: Vec<String>,
    /// When the first edition came out: the year in the folder's name.
    pub first_release: Option<ReleaseDate>,
    /// Complete tracklists only; discs without audio (a DVD) left out.
    pub editions: Vec<Edition>,
    /// Whether these are all. If not, what is taken is told as a decision.
    pub complete: bool,
}

impl Album {
    /// One of which nothing is known.
    #[must_use]
    pub const fn unknown(id: Uuid) -> Self {
        Self {
            id,
            title: String::new(),
            artists: Vec::new(),
            types: Vec::new(),
            first_release: None,
            editions: Vec::new(),
            complete: false,
        }
    }
}

/// One edition (`MusicBrainz`: release).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edition {
    /// Release ID.
    pub id: Uuid,
    pub date: Option<ReleaseDate>,
    /// Status "Official"; preferred when nothing else decides.
    pub official: bool,
    /// The discs in their order; the first one is disc 1.
    pub discs: Vec<Vec<Track>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    /// ID of this track on this edition (`MusicBrainz`: track).
    pub id: Uuid,
    pub recording: Uuid,
    /// 1-based position on its disc.
    pub position: u32,
    pub title: String,
    pub length_ms: Option<u32>,
    /// Empty means: the album's artists.
    pub artists: Vec<Credit>,
}

/// One artist of a credit, in the credit's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credit {
    pub id: Uuid,
    pub name: String,
    /// What stands between this artist and the next (` & `, ` feat. `).
    pub join: String,
}

/// The credit as one line.
#[must_use]
pub fn credit_line(artists: &[Credit]) -> String {
    artists
        .iter()
        .flat_map(|artist| [artist.name.as_str(), artist.join.as_str()])
        .collect()
}

impl Album {
    /// Words that all titles of this album may say or omit.
    pub(crate) fn versions(&self) -> Vec<&'static str> {
        [("Live", "live"), ("Remix", "remix"), ("Demo", "demo")]
            .into_iter()
            .filter(|(kind, _)| self.types.iter().any(|t| t == kind))
            .map(|(_, word)| word)
            .collect()
    }

    /// By various artists: gets the compilation flag and a shared folder.
    #[must_use]
    pub fn is_compilation(&self) -> bool {
        self.artists.iter().any(|a| a.id == VARIOUS_ARTISTS)
    }
}

impl Edition {
    /// Every track with its 1-based disc number, in order.
    pub fn tracks(&self) -> impl Iterator<Item = (u32, &Track)> {
        (1..)
            .zip(&self.discs)
            .flat_map(|(disc, tracks)| tracks.iter().map(move |track| (disc, track)))
    }
}

/// A date of which only the year or the month may be known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ReleaseDate {
    year: u16,
    month: Option<u8>,
    day: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not a date like 1997, 1997-06 or 1997-06-16")]
pub struct NotADate;

impl ReleaseDate {
    #[must_use]
    pub fn year(self) -> u16 {
        self.year
    }

    /// Sorts a less exact date behind the exact ones of the same year.
    #[must_use]
    pub(crate) fn order(self) -> (u16, u8, u8) {
        (self.year, self.month.unwrap_or(13), self.day.unwrap_or(32))
    }
}

impl FromStr for ReleaseDate {
    type Err = NotADate;

    fn from_str(text: &str) -> Result<Self, NotADate> {
        fn number(text: &str, digits: usize) -> Result<u16, NotADate> {
            if text.len() != digits || !text.bytes().all(|b| b.is_ascii_digit()) {
                return Err(NotADate);
            }
            text.parse().map_err(|_| NotADate)
        }
        let part = |text: Option<&str>, most: u8| {
            text.map(|text| {
                u8::try_from(number(text, 2)?)
                    .ok()
                    .filter(|n| (1..=most).contains(n))
                    .ok_or(NotADate)
            })
            .transpose()
        };
        let mut parts = text.split('-');
        let year = number(parts.next().unwrap_or_default(), 4)?;
        let (month, day) = (part(parts.next(), 12)?, part(parts.next(), 31)?);
        if year == 0 || parts.next().is_some() {
            return Err(NotADate);
        }
        Ok(Self { year, month, day })
    }
}

impl fmt::Display for ReleaseDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}", self.year)?;
        for part in [self.month, self.day].into_iter().flatten() {
            write!(f, "-{part:02}")?;
        }
        Ok(())
    }
}

impl TryFrom<String> for ReleaseDate {
    type Error = NotADate;

    fn try_from(text: String) -> Result<Self, NotADate> {
        text.parse()
    }
}

impl From<ReleaseDate> for String {
    fn from(date: ReleaseDate) -> Self {
        date.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_keep_what_is_known() {
        for text in ["1997", "1997-06", "1997-06-16"] {
            assert_eq!(text.parse::<ReleaseDate>().unwrap().to_string(), text);
        }
        for text in [
            "",
            "97",
            "0000",
            "1997-13",
            "1997-6",
            "1997-06-16-1",
            "+997",
        ] {
            assert_eq!(text.parse::<ReleaseDate>(), Err(NotADate), "{text}");
        }
    }
}
