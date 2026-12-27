//! The editions of an album with all their tracks: what files are compared
//! with, to tell which edition they are.

use uuid::Uuid;

/// The editions of one album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editions {
    /// The album's artists.
    pub artists: Vec<Credit>,
    pub editions: Vec<Edition>,
    /// These are all there are.
    pub complete: bool,
}

/// One edition (`MusicBrainz`: release).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edition {
    pub id: Uuid,
    pub title: String,
    /// As far as it is known: `1997`, `1997-06` or `1997-06-16`.
    pub date: Option<String>,
    /// ISO 3166-1 code (or `MusicBrainz`'s `XW` for worldwide).
    pub country: Option<String>,
    /// `Official`, `Promotion`, `Bootleg`, … as `MusicBrainz` spells it.
    pub status: Option<String>,
    /// EAN or UPC, as `MusicBrainz` has it.
    pub barcode: Option<String>,
    pub media: Vec<Medium>,
}

/// A disc of an edition, or whatever else its tracks are on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Medium {
    /// 1-based.
    pub position: u32,
    /// `CD`, `Digital Media`, `DVD-Video`, … as `MusicBrainz` spells it.
    pub format: Option<String>,
    pub tracks: Vec<EditionTrack>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditionTrack {
    /// The track on this edition.
    pub id: Uuid,
    /// The recording, the same on every edition it is on.
    pub recording: Option<Uuid>,
    /// 1-based position on its medium.
    pub position: u32,
    pub title: String,
    pub length_ms: Option<u32>,
    /// Empty where they are the album's.
    pub artists: Vec<Credit>,
}

/// One artist of a credit, in the credit's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credit {
    pub id: Uuid,
    /// As credited here.
    pub name: String,
    /// What stands between this artist and the next (` & `, ` feat. `).
    pub join: String,
}

impl Edition {
    #[must_use]
    pub fn tracks(&self) -> usize {
        self.media.iter().map(|m| m.tracks.len()).sum()
    }

    fn official(&self) -> bool {
        self.status
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("official"))
    }

    /// Its date for comparing, a vague one as its end and none as the last.
    fn latest_date(&self) -> String {
        let mut date = self.date.clone().unwrap_or_else(|| "9999".to_owned());
        while date.len() < "1993-07-05".len() {
            date.push_str("-99");
        }
        date
    }
}

impl Editions {
    /// Put those first that the album most likely is: with as many tracks as
    /// it should have, then official ones, then the earliest.
    pub fn sort(&mut self, tracks: Option<u32>) {
        let expected = tracks.and_then(|n| usize::try_from(n).ok());
        self.editions.sort_by_cached_key(|e| {
            (
                expected.is_some_and(|n| n != e.tracks()),
                !e.official(),
                e.latest_date(),
            )
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_likeliest_edition_comes_first() {
        let edition = |id: u128, status: &str, date: Option<&str>, tracks: u32| Edition {
            id: Uuid::from_u128(id),
            title: "Album".to_owned(),
            date: date.map(str::to_owned),
            country: None,
            status: Some(status.to_owned()),
            barcode: None,
            media: vec![Medium {
                position: 1,
                format: None,
                tracks: (1..=tracks)
                    .map(|position| EditionTrack {
                        id: Uuid::from_u128(position.into()),
                        recording: None,
                        position,
                        title: "Track".to_owned(),
                        length_ms: None,
                        artists: Vec::new(),
                    })
                    .collect(),
            }],
        };
        let mut found = Editions {
            artists: Vec::new(),
            complete: true,
            editions: vec![
                edition(1, "Official", None, 2),
                edition(2, "Official", Some("1993"), 2),
                edition(3, "Official", Some("1993-07"), 2),
                edition(4, "Official", Some("1993-07-05"), 2),
                edition(5, "Bootleg", Some("1990"), 2),
                edition(6, "Official", Some("1993-07-01"), 3),
            ],
        };
        let mut ids = |tracks| {
            found.sort(tracks);
            found
                .editions
                .iter()
                .map(|e| e.id.as_u128())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(Some(2)), [4, 3, 2, 1, 5, 6]);
        assert_eq!(ids(Some(3))[0], 6);
        assert_eq!(ids(None), [6, 4, 3, 2, 1, 5]);
    }
}
