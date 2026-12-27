//! Whether an album a music server lists without its `MusicBrainz` ID is
//! one Starr ordered. Pure logic.
//!
//! What fits in every respect, and in both directions with nothing else in
//! the running, Starr confirms itself ([`Fit::Clear`]). With the same artist
//! and the same title but for the version it is a suggestion for an admin.
//! Anything unknown counts as different: a wrong "it is here" is worse than
//! a question.

use uuid::Uuid;

use crate::album_notes::{same_but_for_version, says_version};
use crate::catalog::SecondaryType;
use crate::matching::{names_nobody, spelling};

/// An album somebody waits for, as the catalog describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderedAlbum {
    pub artist: String,
    pub artist_id: Option<Uuid>,
    pub title: String,
    pub secondary_types: Vec<SecondaryType>,
    /// Of its first release.
    pub year: Option<u32>,
    pub tracks: Option<u32>,
    /// Starr may confirm it without asking: no admin refused or took back a
    /// match of it, and no server has a part of it under its ID.
    pub unasked: bool,
    /// It is here already: matched with nothing, it only puts in doubt that
    /// an album is another order's.
    pub settled: bool,
}

/// An album as a music server lists it, without its release group.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListedAlbum {
    pub artist: Option<String>,
    pub artist_id: Option<Uuid>,
    pub title: String,
    /// What the server says, which may be the year of an edition.
    pub year: Option<u32>,
    pub tracks: Option<u32>,
}

/// In what an ordered and a listed album differ, or may differ because one
/// side does not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Difference {
    /// Another wording of the title ("Deluxe Edition"), or the catalog
    /// knows it as a live, remix or demo album and the title does not say so.
    Version,
    Year,
    Tracks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// The one album for the one order: Starr confirms it.
    Clear,
    /// For an admin to decide.
    Unclear,
}

/// Which listed album may be which order (positions in the slices).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    pub order: usize,
    pub album: usize,
    pub fit: Fit,
}

impl ListedAlbum {
    /// Whether `other` looks the same in everything the server says: most
    /// likely the same files, retagged or moved, under a new ID.
    #[must_use]
    pub fn looks_like(&self, other: &Self) -> bool {
        let artist = |a: &Self| a.artist.as_deref().map(spelling);
        self.year == other.year
            && self.tracks == other.tracks
            && spelling(&self.title) == spelling(&other.title)
            && artist(self) == artist(other)
    }
}

/// An artist: the ID, if known, and the spelling of the name.
type Artist = (Option<Uuid>, Option<String>);

/// Whether both are the same artist: by ID if both have one, else by the
/// spelling of the name.
fn same_artist(a: &Artist, b: &Artist) -> bool {
    match (a.0, b.0) {
        (Some(a), Some(b)) => a == b,
        _ => a.1.is_some() && a.1 == b.1,
    }
}

#[must_use]
pub fn differences(order: &OrderedAlbum, album: &ListedAlbum) -> Vec<Difference> {
    let known = |a: Option<u32>, b: Option<u32>| a.is_some() && a == b;
    let unsaid = order.secondary_types.iter().any(|t| {
        matches!(
            t,
            SecondaryType::Live | SecondaryType::Remix | SecondaryType::DjMix | SecondaryType::Demo
        )
    }) && !says_version(&order.title);
    [
        (
            unsaid || spelling(&order.title) != spelling(&album.title),
            Difference::Version,
        ),
        (!known(order.year, album.year), Difference::Year),
        (!known(order.tracks, album.tracks), Difference::Tracks),
    ]
    .into_iter()
    .filter_map(|(differs, what)| differs.then_some(what))
    .collect()
}

/// Whether nothing both sides say speaks against `album` being `order`, so
/// that it puts another match in doubt.
fn in_the_running(order: &OrderedAlbum, album: &ListedAlbum) -> bool {
    let apart = |a: Option<u32>, b: Option<u32>| a.zip(b).is_some_and(|(a, b)| a != b);
    spelling(&order.title) == spelling(&album.title)
        && !apart(order.year, album.year)
        && !apart(order.tracks, album.tracks)
}

/// The pairs of `orders` and `albums` of one server that may belong
/// together. `complete`: the server listed all it has; without that nothing
/// is clear, as another album may fit as well.
#[must_use]
pub fn find(orders: &[OrderedAlbum], albums: &[ListedAlbum], complete: bool) -> Vec<Found> {
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let artists: Vec<Artist> = albums
        .iter()
        .map(|a| (a.artist_id, a.artist.as_deref().map(spelling)))
        .collect();
    for (o, order) in orders.iter().enumerate() {
        let artist = (order.artist_id, Some(spelling(&order.artist)));
        pairs.extend(
            albums
                .iter()
                .enumerate()
                .filter(|(a, album)| {
                    same_artist(&artist, &artists[*a])
                        && same_but_for_version(&order.title, &album.title)
                })
                .map(|(a, _)| (o, a)),
        );
    }
    let rival = |&&(o, a): &&(usize, usize)| in_the_running(&orders[o], &albums[a]);
    pairs
        .iter()
        .filter(|(o, _)| !orders[*o].settled)
        .map(|&(o, a)| {
            let alone = |same: &dyn Fn(&(usize, usize)) -> bool| {
                pairs.iter().filter(|p| same(p)).filter(rival).count() == 1
            };
            let clear = complete
                && orders[o].unasked
                // Compilations "by" nobody share artist and title too easily.
                && !names_nobody(&orders[o].artist)
                && differences(&orders[o], &albums[a]).is_empty()
                && alone(&|p| p.0 == o)
                && alone(&|p| p.1 == a);
            Found {
                order: o,
                album: a,
                fit: if clear { Fit::Clear } else { Fit::Unclear },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: Uuid = Uuid::from_u128(1);

    fn order(title: &str, year: u32, tracks: u32) -> OrderedAlbum {
        OrderedAlbum {
            artist: "The Lanterns".to_owned(),
            artist_id: Some(ID),
            title: title.to_owned(),
            secondary_types: Vec::new(),
            year: Some(year),
            tracks: Some(tracks),
            unasked: true,
            settled: false,
        }
    }

    fn album(title: &str, year: u32, tracks: u32) -> ListedAlbum {
        ListedAlbum {
            artist: Some("The Lanterns".to_owned()),
            artist_id: None,
            title: title.to_owned(),
            year: Some(year),
            tracks: Some(tracks),
        }
    }

    fn found(orders: &[OrderedAlbum], albums: &[ListedAlbum]) -> Vec<(usize, usize, bool)> {
        find(orders, albums, true)
            .into_iter()
            .map(|f| (f.order, f.album, f.fit == Fit::Clear))
            .collect()
    }

    /// `Some(true)`: clear, `Some(false)`: a suggestion, `None`: neither.
    fn one(order: &OrderedAlbum, album: &ListedAlbum) -> Option<bool> {
        let found = found(std::slice::from_ref(order), std::slice::from_ref(album));
        found.first().map(|f| f.2)
    }

    #[test]
    fn an_album_that_agrees_in_everything_is_clear() {
        let night = order("Night Harbour", 1997, 12);
        assert_eq!(one(&night, &album("Night Harbour", 1997, 12)), Some(true));
        for (ordered, listed) in [
            ("Night Harbour", "NIGHT HARBOUR"),
            ("Don’t Look Back…", "Don't look back"),
            ("Night‐Harbour: Two", "Night-Harbour - Two"),
            ("Night & Day", "Night and Day"),
            ("Night Harbour (Deluxe)", "Night Harbour [deluxe]"),
            ("静かな港", "静かな港"),
            ("ТИХАЯ ГАВАНЬ", "Тихая гавань"),
            ("÷", "÷"),
            ("???", "???"),
        ] {
            assert_eq!(
                one(&order(ordered, 1997, 12), &album(listed, 1997, 12)),
                Some(true),
                "{ordered} / {listed}"
            );
        }
    }

    #[test]
    fn what_differs_or_is_not_known_is_asked() {
        let night = order("Night Harbour", 1997, 12);
        for (listed, what) in [
            (album("Night Harbour", 2017, 12), Difference::Year),
            (album("Night Harbour", 1997, 11), Difference::Tracks),
            (album("Night Harbour (Live)", 1997, 12), Difference::Version),
            (
                album("Night Harbour (Deluxe Edition)", 1997, 12),
                Difference::Version,
            ),
            (
                album("Night Harbour - Remixes", 1997, 12),
                Difference::Version,
            ),
            (
                ListedAlbum {
                    year: None,
                    ..album("Night Harbour", 1997, 12)
                },
                Difference::Year,
            ),
            (
                ListedAlbum {
                    tracks: None,
                    ..album("Night Harbour", 1997, 12)
                },
                Difference::Tracks,
            ),
        ] {
            assert_eq!(one(&night, &listed), Some(false), "{listed:?}");
            assert_eq!(differences(&night, &listed), [what], "{listed:?}");
        }
        // Unknown on both sides is not the same.
        let mut unknown = night.clone();
        unknown.year = None;
        let listed = ListedAlbum {
            year: None,
            ..album("Night Harbour", 1997, 12)
        };
        assert_eq!(one(&unknown, &listed), Some(false));
        let asked = OrderedAlbum {
            unasked: false,
            ..night.clone()
        };
        let same = album("Night Harbour", 1997, 12);
        assert_eq!(one(&asked, &same), Some(false));
        assert_eq!(find(&[night], &[same], false)[0].fit, Fit::Unclear);
    }

    /// Only the catalog knows that it is a live album: its studio namesake
    /// would look the same.
    #[test]
    fn a_live_album_whose_title_does_not_say_so_is_asked() {
        let mut live = order("Night Harbour", 1997, 12);
        live.secondary_types = vec![SecondaryType::Live];
        assert_eq!(one(&live, &album("Night Harbour", 1997, 12)), Some(false));
        live.title = "Night Harbour (Live)".to_owned();
        assert_eq!(
            one(&live, &album("Night Harbour (Live)", 1997, 12)),
            Some(true)
        );
        assert_eq!(one(&live, &album("Night Harbour", 1997, 12)), Some(false));
    }

    #[test]
    fn another_title_or_artist_is_nothing_at_all() {
        let night = order("Night Harbour", 1997, 12);
        for title in [
            "Night Harbours",
            "Night",
            "Night Harbour at Dawn",
            "ナイト",
            "",
        ] {
            assert_eq!(one(&night, &album(title, 1997, 12)), None, "{title}");
        }
        let first = order("Night Harbour (Part 1)", 1997, 12);
        assert_eq!(
            one(&first, &album("Night Harbour (Part 2)", 1997, 12)),
            None
        );
        assert_eq!(one(&order("÷", 1997, 12), &album("×", 1997, 12)), None);

        let by = |name: Option<&str>, id: Option<u128>| ListedAlbum {
            artist: name.map(str::to_owned),
            artist_id: id.map(Uuid::from_u128),
            ..album("Night Harbour", 1997, 12)
        };
        for (listed, expected) in [
            (by(Some("the lanterns"), None), Some(true)),
            // The ID decides where there is one, whatever the name.
            (by(Some("Lanterns, The"), Some(1)), Some(true)),
            (by(Some("The Lanterns"), Some(2)), None),
            (by(Some("The Lanterns & Friends"), None), None),
            (by(Some("Various Artists"), None), None),
            (by(None, None), None),
        ] {
            assert_eq!(one(&night, &listed), expected, "{listed:?}");
        }
    }

    #[test]
    fn a_compilation_by_nobody_is_asked() {
        let hits = OrderedAlbum {
            artist: "Various Artists".to_owned(),
            ..order("Summer Hits", 1997, 12)
        };
        let listed = ListedAlbum {
            artist: Some("Various Artists".to_owned()),
            ..album("Summer Hits", 1997, 12)
        };
        assert_eq!(one(&hits, &listed), Some(false));
    }

    #[test]
    fn two_editions_on_the_server_are_told_apart_or_asked() {
        let night = [order("Night Harbour", 1997, 12)];
        // The other one is another edition by all it says.
        let editions = [
            album("Night Harbour", 1997, 12),
            album("Night Harbour", 2017, 19),
            album("Night Harbour (Deluxe Edition)", 1997, 12),
        ];
        assert_eq!(
            found(&night, &editions),
            [(0, 0, true), (0, 1, false), (0, 2, false)]
        );
        // Twice the same, or one that does not say its year.
        for other in [
            album("night harbour", 1997, 12),
            ListedAlbum {
                year: None,
                ..album("Night Harbour", 1997, 12)
            },
        ] {
            let twice = [album("Night Harbour", 1997, 12), other];
            assert_eq!(found(&night, &twice), [(0, 0, false), (0, 1, false)]);
        }
    }

    /// Self-titled albums: several orders of one title.
    #[test]
    fn two_orders_of_one_title_are_told_apart_or_asked() {
        let listed = [album("The Lanterns", 1994, 10)];
        let apart = [
            order("The Lanterns", 1994, 10),
            order("The Lanterns", 2001, 10),
        ];
        assert_eq!(found(&apart, &listed), [(0, 0, true), (1, 0, false)]);
        let mut unknown = order("The Lanterns", 1994, 10);
        unknown.tracks = None;
        for other in [order("The Lanterns", 1994, 10), unknown] {
            let orders = [order("The Lanterns", 1994, 10), other];
            assert_eq!(found(&orders, &listed), [(0, 0, false), (1, 0, false)]);
        }
    }

    #[test]
    fn the_same_files_are_known_again() {
        let before = album("Night Harbour (Live)", 1998, 9);
        assert!(before.looks_like(&album("night harbour [live]", 1998, 9)));
        assert!(!before.looks_like(&album("Night Harbour", 1998, 9)));
        assert!(!before.looks_like(&album("Night Harbour (Live)", 1998, 8)));
        assert!(!before.looks_like(&album("Night Harbour (Live)", 1999, 9)));
    }

    /// Two of the same name, and one of them is here: whose the other copy
    /// is, nobody can tell.
    #[test]
    fn an_order_that_is_here_already_puts_others_in_doubt() {
        let mut here = order("Night Harbour", 1997, 12);
        here.settled = true;
        let night = order("Night Harbour", 1997, 12);
        let copy = album("Night Harbour", 1997, 12);
        assert_eq!(
            found(&[here.clone(), night], std::slice::from_ref(&copy)),
            [(1, 0, false)]
        );
        assert_eq!(found(&[here.clone()], std::slice::from_ref(&copy)), []);
        let other = order("Night Harbour", 2017, 12);
        let listed = album("Night Harbour", 2017, 12);
        assert_eq!(found(&[here, other], &[listed]), [(1, 0, true)]);
    }

    #[test]
    fn a_demo_the_title_hides_is_asked_about() {
        let mut demo = order("Night Harbour", 1997, 12);
        demo.secondary_types = vec![SecondaryType::Demo];
        assert_eq!(one(&demo, &album("Night Harbour", 1997, 12)), Some(false));
    }
}
