//! The `Library` capability: read what a consume service (Jellyfin, Emby,
//! Navidrome, Audiobookshelf) has in its libraries, and build "open in"
//! links to its web client.
//!
//! Rules every implementation follows:
//! - read only: nothing here writes to the service;
//! - items carry the service's provider IDs, which are the join to Starr's
//!   catalog (natural keys); the service's own IDs are a cache;
//! - every list carries completeness evidence: `complete` only when the
//!   service reported a total and Starr received exactly that many distinct
//!   items with the total unchanged across pages.

use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::time::Duration;

use uuid::Uuid;

use crate::adapters::{AdapterError, Listing, Probe};

/// What a library holds, as far as Starr cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LibraryContent {
    Movies,
    Series,
    Music,
    /// Books and audiobooks (Audiobookshelf `book` libraries; synced only
    /// for the audiobooks category).
    Books,
    /// Podcasts (Audiobookshelf `podcast` libraries).
    Podcasts,
    /// Mixed, home videos, collections, playlists, … (not synced).
    Other,
}

/// One library of the service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaLibrary {
    /// The service's ID of the library. Not durable: Jellyfin assigns a new
    /// one when a library is renamed (`capabilities.md`).
    pub id: String,
    /// The ID account grants name the library by: Emby's library `Guid`,
    /// Jellyfin's `ItemId` (then equal to `id`). `None` when the service did
    /// not report it: the library is still read for the inventory, but
    /// cannot be mapped or granted. Item queries always take `id`.
    pub grant_id: Option<String>,
    pub name: String,
    pub content: LibraryContent,
}

/// What kind of thing an item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemKind {
    Movie,
    Series,
    Season,
    Episode,
    /// A music album; keyed by its release-group MBID.
    Album,
    /// A podcast; keyed by its iTunes ID, else its normalised feed URL.
    Podcast,
    /// An audiobook; keyed by its ASIN, else its ISBN.
    Audiobook,
}

impl ItemKind {
    /// Stable name used in the database.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Series => "series",
            Self::Season => "season",
            Self::Episode => "episode",
            Self::Album => "album",
            Self::Podcast => "podcast",
            Self::Audiobook => "audiobook",
        }
    }
}

/// IDs of an item in public databases, as the service reports them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderIds {
    /// TMDB movie ID for movies, TMDB TV ID for series.
    pub tmdb: Option<u32>,
    pub tvdb: Option<u32>,
    /// `tt…`.
    pub imdb: Option<String>,
    /// `MusicBrainz` release-group MBID (albums).
    pub mb_release_group: Option<Uuid>,
    /// `MusicBrainz` MBID of the (album) artist.
    pub mb_artist: Option<Uuid>,
    /// Apple's podcast ID (podcasts).
    pub itunes_podcast: Option<u64>,
    /// SHA-256 (lower-case hex) of the podcast's normalised feed URL
    /// ([`normalize_feed_url`]). Never the URL itself: private feeds carry
    /// a per-subscriber secret in their path or query.
    pub feed_hash: Option<String>,
    /// Amazon's ASIN, upper case (audiobooks).
    pub asin: Option<String>,
    /// ISBN-13, digits only; ISBN-10s are converted ([`normalize_isbn`]).
    pub isbn: Option<String>,
}

impl ProviderIds {
    /// Read provider IDs from the service's `name → value` pairs. Names are
    /// compared case-insensitively (Emby writes `IMDB` for series and
    /// `Imdb` for movies); values that are empty or not of the expected
    /// shape are ignored, unknown providers too.
    pub fn from_pairs<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut ids = Self::default();
        let mut album_artist = None;
        for (name, value) in pairs {
            let value = value.trim();
            match name.to_ascii_lowercase().as_str() {
                "tmdb" => ids.tmdb = ids.tmdb.or_else(|| positive(value)),
                "tvdb" => ids.tvdb = ids.tvdb.or_else(|| positive(value)),
                "imdb" if is_imdb_id(value) => {
                    ids.imdb = ids.imdb.take().or_else(|| Some(value.to_owned()));
                }
                // Jellyfin/Emby provider names (Jellyfin `MetadataProvider`).
                "musicbrainzreleasegroup" => {
                    ids.mb_release_group = ids.mb_release_group.or_else(|| mbid(value));
                }
                "musicbrainzalbumartist" => album_artist = album_artist.or_else(|| mbid(value)),
                "musicbrainzartist" => ids.mb_artist = ids.mb_artist.or_else(|| mbid(value)),
                _ => {}
            }
        }
        // The album artist wins over a track artist.
        ids.mb_artist = album_artist.or(ids.mb_artist);
        ids
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tmdb.is_none()
            && self.tvdb.is_none()
            && self.imdb.is_none()
            && self.mb_release_group.is_none()
            && self.mb_artist.is_none()
            && self.itunes_podcast.is_none()
            && self.feed_hash.is_none()
            && self.asin.is_none()
            && self.isbn.is_none()
    }
}

/// A podcast feed URL in the form Starr compares and keys it by: `http`
/// and `https` count as one (the scheme is dropped), the host is lower
/// case, a trailing slash is dropped; path and query stay as they are.
/// `None` for anything but an absolute http(s) URL with a host.
#[must_use]
pub fn normalize_feed_url(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let lower = raw.get(..8).unwrap_or(raw).to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        raw.get(8..)?
    } else if lower.starts_with("http://") {
        raw.get(7..)?
    } else {
        return None;
    };
    if rest.chars().any(char::is_whitespace) {
        return None;
    }
    let split = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(split);
    // No credentials in a key, and a host is required.
    if host.is_empty() || host.contains('@') {
        return None;
    }
    let tail = tail.split('#').next().unwrap_or_default();
    let tail = tail.strip_suffix('/').unwrap_or(tail);
    Some(format!("{}{tail}", host.to_ascii_lowercase()))
}

/// An ISBN as ISBN-13 digits: hyphens and spaces are dropped, an ISBN-10
/// (last character may be `X`) becomes its `978` ISBN-13. `None` unless
/// the check digit fits.
#[must_use]
pub fn normalize_isbn(raw: &str) -> Option<String> {
    let chars: Vec<char> = raw
        .trim()
        .chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let digit = |c: char| c.to_digit(10);
    match chars.len() {
        13 => {
            let digits: Vec<u32> = chars.iter().copied().map(digit).collect::<Option<_>>()?;
            let body: [u32; 12] = digits.get(..12)?.try_into().ok()?;
            (isbn13_check(&body) == *digits.get(12)?).then(|| chars.iter().collect())
        }
        10 => {
            let mut sum = 0;
            for (i, c) in chars.iter().enumerate() {
                let value = match (i, c) {
                    (9, 'X') => 10,
                    _ => digit(*c)?,
                };
                sum += value * (10 - u32::try_from(i).ok()?);
            }
            if sum % 11 != 0 {
                return None;
            }
            let mut body = [9, 7, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            for (slot, c) in body.iter_mut().skip(3).zip(&chars) {
                *slot = digit(*c)?;
            }
            let mut out: String = body.iter().map(ToString::to_string).collect();
            out.push_str(&isbn13_check(&body).to_string());
            Some(out)
        }
        _ => None,
    }
}

fn isbn13_check(body: &[u32; 12]) -> u32 {
    let sum: u32 = body
        .iter()
        .enumerate()
        .map(|(i, d)| if i % 2 == 0 { *d } else { d * 3 })
        .sum();
    (10 - sum % 10) % 10
}

/// An ASIN: ten ASCII letters or digits, upper case.
#[must_use]
pub fn normalize_asin(raw: &str) -> Option<String> {
    let value = raw.trim().to_ascii_uppercase();
    (value.len() == 10 && value.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(value)
}

fn positive(value: &str) -> Option<u32> {
    value.parse().ok().filter(|id| *id > 0)
}

/// A `MusicBrainz` id: a UUID that is not nil.
fn mbid(value: &str) -> Option<Uuid> {
    Uuid::try_parse(value).ok().filter(|id| !id.is_nil())
}

fn is_imdb_id(value: &str) -> bool {
    value
        .strip_prefix("tt")
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// Episodes of one season that are present (have a file) in the service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeasonPresence {
    /// Season 0 holds the specials.
    pub number: u32,
    /// Distinct episode numbers present.
    pub episodes: u32,
}

/// What of an item is present, counted in its units (the season counts
/// generalised). On an incomplete listing the counts may be too low
/// (positive evidence only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnitCounts {
    /// A movie: the item itself, no smaller unit.
    Whole,
    /// A series: present episodes per season.
    Seasons(Vec<SeasonPresence>),
    /// An album: tracks present (the service's song count).
    Tracks(u32),
}

impl UnitCounts {
    /// Present episodes per season (empty for other kinds).
    #[must_use]
    pub fn seasons(&self) -> &[SeasonPresence] {
        match self {
            Self::Seasons(seasons) => seasons,
            Self::Whole | Self::Tracks(_) => &[],
        }
    }

    /// Tracks present, for albums.
    #[must_use]
    pub const fn tracks(&self) -> Option<u32> {
        match self {
            Self::Tracks(n) => Some(*n),
            Self::Whole | Self::Seasons(_) => None,
        }
    }
}

/// One item of a library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaItem {
    /// The service's ID of the item (for links); a cache, the provider IDs
    /// are the identity.
    pub remote_id: String,
    pub kind: ItemKind,
    pub provider_ids: ProviderIds,
    pub title: String,
    /// Albums: whom the service says it is by.
    pub artist: Option<String>,
    pub year: Option<u32>,
    /// What of it is present: episodes per season, or an album's tracks.
    pub units: UnitCounts,
    /// Albums: how long the tracks last together, if the service says so.
    /// It tells other files in the place of the old ones apart.
    pub play_time: Option<Duration>,
}

/// The natural key Starr keeps inventory under: the provider ID that
/// Starr's sources key the kind by (Radarr: TMDB movie, Sonarr: TVDB
/// series), falling back to TMDB TV and `IMDb`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InventoryKey(String);

impl InventoryKey {
    /// `None` for items without a usable provider ID, and for seasons and
    /// episodes (they are tracked inside their series).
    #[must_use]
    pub fn of(kind: ItemKind, ids: &ProviderIds) -> Option<Self> {
        let key = match kind {
            ItemKind::Movie => ids
                .tmdb
                .map(|id| format!("movie:tmdb:{id}"))
                .or_else(|| ids.imdb.as_ref().map(|id| format!("movie:imdb:{id}"))),
            ItemKind::Series => ids
                .tvdb
                .map(|id| format!("series:tvdb:{id}"))
                .or_else(|| ids.tmdb.map(|id| format!("series:tmdb:{id}")))
                .or_else(|| ids.imdb.as_ref().map(|id| format!("series:imdb:{id}"))),
            ItemKind::Album => ids.mb_release_group.map(|id| format!("album:mbrg:{id}")),
            ItemKind::Podcast => ids
                .itunes_podcast
                .map(|id| format!("podcast:itunes:{id}"))
                .or_else(|| {
                    ids.feed_hash
                        .as_ref()
                        .map(|hash| format!("podcast:feed:{hash}"))
                }),
            ItemKind::Audiobook => ids
                .asin
                .as_ref()
                .map(|asin| format!("audiobook:asin:{asin}"))
                .or_else(|| {
                    ids.isbn
                        .as_ref()
                        .map(|isbn| format!("audiobook:isbn:{isbn}"))
                }),
            ItemKind::Season | ItemKind::Episode => None,
        };
        key.map(Self)
    }

    /// A key read back from storage.
    #[must_use]
    pub fn from_stored(key: String) -> Self {
        Self(key)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for InventoryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Present episodes per season as a map, merging duplicates by maximum.
#[must_use]
pub fn seasons_map(seasons: &[SeasonPresence]) -> BTreeMap<u32, u32> {
    let mut map = BTreeMap::new();
    for s in seasons {
        let entry = map.entry(s.number).or_insert(0);
        *entry = (*entry).max(s.episodes);
    }
    map
}

/// Where an "open in" link points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemLink<'a> {
    /// The address members reach the service's web client at (the
    /// instance's public URL; never its internal base URL), without trailing
    /// slash.
    pub public_url: &'a str,
    /// The service's server ID, if it has one (Jellyfin, Emby).
    pub server_id: Option<&'a str>,
    pub remote_id: &'a str,
}

/// A consume service whose libraries Starr reads.
pub trait Library: Probe {
    /// The service's stable server ID, if it has one; part of the links.
    fn server_id(&self) -> impl Future<Output = Result<Option<String>, AdapterError>> + Send;

    /// All libraries of the service.
    fn libraries(&self)
    -> impl Future<Output = Result<Listing<MediaLibrary>, AdapterError>> + Send;

    /// Movies and series (seasons as counts inside their series) or albums
    /// (tracks as counts) of one library. `complete` only with proof.
    fn items(
        &self,
        library_id: &str,
    ) -> impl Future<Output = Result<Listing<MediaItem>, AdapterError>> + Send;

    /// URL of the item's page in the service's web client. Pure: the web
    /// process builds links from stored data without talking to the
    /// service.
    fn item_url(link: &ItemLink<'_>) -> String
    where
        Self: Sized;
}

/// Percent-encode a value for a URL query or fragment component (RFC 3986
/// unreserved characters stay as they are).
#[must_use]
pub fn encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out.push('%');
            out.push(char::from(HEX[usize::from(b >> 4)]));
            out.push(char::from(HEX[usize::from(b & 0xF)]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_ids_are_read_case_insensitively() {
        let ids = ProviderIds::from_pairs([
            ("Tmdb", "603"),
            ("IMDB", "tt0133093"),
            ("tvdb", " 81189 "),
            ("TvRage", "1"),
        ]);
        assert_eq!(
            ids,
            ProviderIds {
                tmdb: Some(603),
                tvdb: Some(81189),
                imdb: Some("tt0133093".into()),
                ..ProviderIds::default()
            }
        );
    }

    #[test]
    fn malformed_provider_ids_are_ignored() {
        let ids = ProviderIds::from_pairs([
            ("Tmdb", ""),
            ("Tvdb", "0"),
            ("Imdb", "0133093"),
            ("imdb", "tt"),
            ("Tmdb", "abc"),
        ]);
        assert!(ids.is_empty(), "{ids:?}");
        // The first usable value wins over later duplicates.
        let ids = ProviderIds::from_pairs([("Tmdb", "x"), ("tmdb", "7"), ("TMDB", "8")]);
        assert_eq!(ids.tmdb, Some(7));
    }

    #[test]
    fn inventory_keys_prefer_what_sources_key_by() {
        let all = ProviderIds {
            tmdb: Some(1399),
            tvdb: Some(121_361),
            imdb: Some("tt0944947".into()),
            ..ProviderIds::default()
        };
        let key = |kind, ids: &ProviderIds| InventoryKey::of(kind, ids).map(|k| k.to_string());
        assert_eq!(
            key(ItemKind::Series, &all).as_deref(),
            Some("series:tvdb:121361")
        );
        assert_eq!(
            key(ItemKind::Movie, &all).as_deref(),
            Some("movie:tmdb:1399")
        );
        let tmdb_only = ProviderIds {
            tvdb: None,
            ..all.clone()
        };
        assert_eq!(
            key(ItemKind::Series, &tmdb_only).as_deref(),
            Some("series:tmdb:1399")
        );
        let imdb_only = ProviderIds {
            imdb: Some("tt1".into()),
            ..ProviderIds::default()
        };
        assert_eq!(
            key(ItemKind::Movie, &imdb_only).as_deref(),
            Some("movie:imdb:tt1")
        );
        assert_eq!(key(ItemKind::Movie, &ProviderIds::default()), None);
        assert_eq!(key(ItemKind::Episode, &all), None);
    }

    const RELEASE_GROUP: &str = "1b022e01-4da6-387b-8658-8678046e4cef";
    const ARTIST: &str = "5b11f4ce-a62d-471e-81fc-a69a8278c7da";
    const OTHER_ARTIST: &str = "a74b1b7f-71a5-4011-9441-d0b5e4122711";

    fn uuid(s: &str) -> Uuid {
        Uuid::parse_str(s).unwrap()
    }

    #[test]
    fn music_provider_ids_are_read_and_album_artists_win() {
        let ids = ProviderIds::from_pairs([
            ("MusicBrainzArtist", OTHER_ARTIST),
            ("MusicBrainzReleaseGroup", RELEASE_GROUP),
            ("MusicBrainzAlbumArtist", ARTIST),
            ("MusicBrainzAlbum", "00000000-0000-0000-0000-000000000001"),
        ]);
        assert_eq!(ids.mb_release_group, Some(uuid(RELEASE_GROUP)));
        assert_eq!(ids.mb_artist, Some(uuid(ARTIST)));
        assert!(!ids.is_empty());

        let ids = ProviderIds::from_pairs([("musicbrainzartist", OTHER_ARTIST)]);
        assert_eq!(ids.mb_artist, Some(uuid(OTHER_ARTIST)));

        let ids = ProviderIds::from_pairs([
            ("MusicBrainzReleaseGroup", "not-a-uuid"),
            (
                "MusicBrainzReleaseGroup",
                "00000000-0000-0000-0000-000000000000",
            ),
            ("MusicBrainzAlbumArtist", ""),
        ]);
        assert!(ids.is_empty(), "{ids:?}");
    }

    #[test]
    fn albums_are_keyed_by_release_group() {
        let ids = ProviderIds {
            mb_release_group: Some(uuid(RELEASE_GROUP)),
            mb_artist: Some(uuid(ARTIST)),
            tmdb: Some(603),
            ..ProviderIds::default()
        };
        assert_eq!(
            InventoryKey::of(ItemKind::Album, &ids).map(|k| k.to_string()),
            Some(format!("album:mbrg:{RELEASE_GROUP}"))
        );
        let artist_only = ProviderIds {
            mb_artist: Some(uuid(ARTIST)),
            ..ProviderIds::default()
        };
        assert_eq!(InventoryKey::of(ItemKind::Album, &artist_only), None);
        // Video kinds never key by music ids.
        assert_eq!(InventoryKey::of(ItemKind::Movie, &artist_only), None);
        assert_eq!(ItemKind::Album.as_str(), "album");
    }

    #[test]
    fn podcasts_and_audiobooks_are_keyed_by_their_ids() {
        let key = |kind, ids: &ProviderIds| InventoryKey::of(kind, ids).map(|k| k.to_string());
        let podcast = ProviderIds {
            itunes_podcast: Some(1_000_000_001),
            feed_hash: Some("ab12".into()),
            ..ProviderIds::default()
        };
        assert_eq!(
            key(ItemKind::Podcast, &podcast).as_deref(),
            Some("podcast:itunes:1000000001")
        );
        let feed_only = ProviderIds {
            itunes_podcast: None,
            ..podcast.clone()
        };
        assert_eq!(
            key(ItemKind::Podcast, &feed_only).as_deref(),
            Some("podcast:feed:ab12")
        );
        let book = ProviderIds {
            asin: Some("B000000001".into()),
            isbn: Some("9780000000002".into()),
            ..ProviderIds::default()
        };
        assert_eq!(
            key(ItemKind::Audiobook, &book).as_deref(),
            Some("audiobook:asin:B000000001")
        );
        let isbn_only = ProviderIds {
            asin: None,
            ..book.clone()
        };
        assert_eq!(
            key(ItemKind::Audiobook, &isbn_only).as_deref(),
            Some("audiobook:isbn:9780000000002")
        );
        // Never by another kind's IDs, never by title.
        assert_eq!(key(ItemKind::Podcast, &book), None);
        assert_eq!(key(ItemKind::Audiobook, &podcast), None);
        assert_eq!(key(ItemKind::Movie, &podcast), None);
        assert!(!podcast.is_empty() && !book.is_empty());
        assert_eq!(ItemKind::Podcast.as_str(), "podcast");
        assert_eq!(ItemKind::Audiobook.as_str(), "audiobook");
    }

    #[test]
    fn feed_urls_are_normalised() {
        let n = normalize_feed_url;
        assert_eq!(
            n(" HTTPS://Feeds.Example.com/Show/feed.xml/ ").as_deref(),
            Some("feeds.example.com/Show/feed.xml")
        );
        assert_eq!(
            n("http://feeds.example.com/a"),
            n("https://feeds.example.com/a")
        );
        assert_eq!(
            n("https://feeds.example.com/a?id=7#top").as_deref(),
            Some("feeds.example.com/a?id=7")
        );
        assert_eq!(
            n("https://FEEDS.example.com").as_deref(),
            Some("feeds.example.com")
        );
        for bad in [
            "",
            "feeds.example.com/a",
            "ftp://x/a",
            "https://",
            "https://u:p@x/a",
            "https://x/a b",
        ] {
            assert_eq!(n(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn isbns_and_asins_are_normalised() {
        assert_eq!(
            normalize_isbn("978-0-306-40615-7").as_deref(),
            Some("9780306406157")
        );
        // ISBN-10 → ISBN-13 with a new check digit.
        assert_eq!(
            normalize_isbn("0-306-40615-2").as_deref(),
            Some("9780306406157")
        );
        assert_eq!(
            normalize_isbn("0 8044 2957 x").as_deref(),
            Some("9780804429573")
        );
        for bad in [
            "",
            "978-0-306-40615-8",
            "0-306-40615-3",
            "12345",
            "97803064061X7",
        ] {
            assert_eq!(normalize_isbn(bad), None, "{bad:?}");
        }
        assert_eq!(
            normalize_asin(" b000000001 ").as_deref(),
            Some("B000000001")
        );
        assert_eq!(normalize_asin("B00000001"), None);
        assert_eq!(normalize_asin("B00000000-"), None);
    }

    #[test]
    fn seasons_merge_by_maximum() {
        let map = seasons_map(&[
            SeasonPresence {
                number: 1,
                episodes: 3,
            },
            SeasonPresence {
                number: 1,
                episodes: 5,
            },
            SeasonPresence {
                number: 0,
                episodes: 1,
            },
        ]);
        assert_eq!(map, BTreeMap::from([(0, 1), (1, 5)]));
    }

    #[test]
    fn components_are_percent_encoded() {
        assert_eq!(encode_component("a1-._~"), "a1-._~");
        assert_eq!(encode_component("a b&c=d#"), "a%20b%26c%3Dd%23");
    }
}
