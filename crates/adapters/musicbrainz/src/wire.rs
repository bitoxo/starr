//! `MusicBrainz` `/ws/2` (JSON) and `ListenBrainz` response shapes and their
//! mapping to the core catalog types. Only the fields Starr reads are
//! declared; required ones are not optional, so a changed shape fails loudly
//! as `Unknown`. Unknown fields are ignored.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use starr_core::catalog::{
    AlbumFacts, CatalogEntry, CatalogRef, DatePrecision, LabelFacts, MediaKind, ReleaseType,
    SecondaryType, Track,
};
use uuid::Uuid;

/// An MBID in its canonical spelling (lower-case, hyphenated), or `None`
/// for anything that is not a UUID.
pub fn mbid(raw: &str) -> Option<Uuid> {
    Uuid::parse_str(raw.trim()).ok()
}

/// The canonical text of an MBID, as Starr's API and image proxy use it.
pub fn mbid_text(id: Uuid) -> String {
    id.hyphenated().to_string()
}

/// `MusicBrainz` dates may be partial: `2026` counts as 2026-01-01 and
/// `2026-11` as 2026-11-01; empty or malformed is `None`.
pub fn partial_date(raw: Option<&str>) -> Option<NaiveDate> {
    let raw = raw?.trim();
    let mut parts = raw.split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u32 = match parts.next() {
        Some(m) => m.parse().ok()?,
        None => 1,
    };
    let day: u32 = match parts.next() {
        Some(d) => d.get(..2).unwrap_or(d).parse().ok()?,
        None => 1,
    };
    if raw.len() < 4 {
        return None;
    }
    NaiveDate::from_ymd_opt(year, month, day)
}

/// How much of a partial date ([`partial_date`]) is known: `2026` a year,
/// `2026-11` a month, anything else the day (also an empty or malformed
/// date, which has nothing to show).
pub fn date_precision(raw: Option<&str>) -> DatePrecision {
    if partial_date(raw).is_none() {
        return DatePrecision::Day;
    }
    match raw.map(|r| r.trim().split('-').count()) {
        Some(1) => DatePrecision::Year,
        Some(2) => DatePrecision::Month,
        _ => DatePrecision::Day,
    }
}

/// A primary type as `MusicBrainz` and `ListenBrainz` spell it.
pub fn release_type(raw: Option<&str>) -> Option<ReleaseType> {
    let raw = raw?.trim();
    ReleaseType::ALL
        .into_iter()
        .find(|t| t.as_str().eq_ignore_ascii_case(raw))
}

/// A secondary type as `MusicBrainz` spells it (`Audio drama`, `DJ-mix`,
/// `Mixtape/Street`, `Field recording`); unknown names are dropped.
pub fn secondary_type(raw: &str) -> Option<SecondaryType> {
    let key: String = raw
        .trim()
        .chars()
        .take_while(|c| *c != '/')
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    SecondaryType::ALL
        .into_iter()
        .find(|t| t.as_str().replace('_', "") == key)
}

/// A secondary type as `MusicBrainz` names it in search queries (lower
/// case, as in its index).
pub fn secondary_type_name(secondary: SecondaryType) -> &'static str {
    match secondary {
        SecondaryType::Compilation => "compilation",
        SecondaryType::Soundtrack => "soundtrack",
        SecondaryType::Spokenword => "spokenword",
        SecondaryType::Interview => "interview",
        SecondaryType::Audiobook => "audiobook",
        SecondaryType::AudioDrama => "audio drama",
        SecondaryType::Live => "live",
        SecondaryType::Remix => "remix",
        SecondaryType::DjMix => "dj-mix",
        SecondaryType::Mixtape => "mixtape/street",
        SecondaryType::Demo => "demo",
        SecondaryType::FieldRecording => "field recording",
    }
}

/// `count` / `offset` of a search or browse page.
pub fn has_more(offset: u64, len: usize, count: u64) -> bool {
    offset.saturating_add(len as u64) < count
}

/// `GET /ws/2/artist?query=`.
#[derive(Debug, Deserialize)]
pub struct ArtistSearchWire {
    pub count: u64,
    pub offset: u64,
    pub artists: Vec<ArtistWire>,
}

/// An artist (search result or lookup).
#[derive(Debug, Deserialize)]
pub struct ArtistWire {
    pub id: String,
    pub name: String,
    #[serde(rename = "sort-name", default)]
    pub sort_name: Option<String>,
    #[serde(default)]
    pub disambiguation: Option<String>,
    /// With `inc=genres` (lookup only).
    #[serde(default)]
    pub genres: Vec<GenreWire>,
}

/// A genre with its vote count (`inc=genres`). Genres are tags:
/// supplementary data under CC BY-NC-SA.
#[derive(Debug, Deserialize)]
pub struct GenreWire {
    pub name: String,
    #[serde(default)]
    pub count: i64,
}

/// Genres to show at most per album or artist.
const GENRE_LIMIT: usize = 5;

/// Genre names, most voted first (ties by name), at most [`GENRE_LIMIT`].
pub fn genre_names(mut genres: Vec<GenreWire>) -> Vec<String> {
    genres.retain(|g| !g.name.trim().is_empty());
    genres.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    genres
        .into_iter()
        .take(GENRE_LIMIT)
        .map(|g| g.name.trim().to_owned())
        .collect()
}

impl ArtistWire {
    pub fn into_entry(self) -> Option<CatalogEntry> {
        let id = mbid(&self.id)?;
        Some(CatalogEntry {
            item: CatalogRef {
                kind: MediaKind::Artist,
                id: mbid_text(id),
            },
            original_title: self.sort_name.unwrap_or_else(|| self.name.clone()),
            title: self.name,
            original_language: String::new(),
            overview: self.disambiguation.unwrap_or_default(),
            release_date: None,
            poster: None,
            backdrop: None,
            genre_ids: Vec::new(),
            rating: None,
            vote_count: 0,
            album: None,
            scene: None,
            podcast: None,
            label: None,
        })
    }
}

/// `GET /ws/2/release-group?query=`, and the browse
/// (`?artist=`), which names `count` and `offset` after the entity.
#[derive(Debug, Deserialize)]
pub struct ReleaseGroupSearchWire {
    #[serde(alias = "release-group-count")]
    pub count: u64,
    #[serde(alias = "release-group-offset")]
    pub offset: u64,
    #[serde(rename = "release-groups")]
    pub release_groups: Vec<ReleaseGroupWire>,
}

/// A release-group search kept as sent (a genre lane), so the worker can
/// rank it and store it in the shape [`ReleaseGroupSearchWire`] reads.
#[derive(Debug, Deserialize, Serialize)]
pub struct RawSearchWire {
    pub count: u64,
    pub offset: u64,
    #[serde(rename = "release-groups")]
    pub release_groups: Vec<serde_json::Value>,
}

impl RawSearchWire {
    /// Most listened first (ties keep the search order); release groups
    /// without listens are dropped (a genre lane).
    pub fn rank_by(&mut self, listens: &std::collections::HashMap<String, u64>) {
        self.release_groups.retain(|rg| listens_of(rg, listens) > 0);
        self.order_by(listens);
        self.count = self.release_groups.len() as u64;
    }

    /// Most listened first; ties and release groups without listens keep
    /// the search order behind them. Nothing is dropped and the search's
    /// count stays (an album search page).
    pub fn order_by(&mut self, listens: &std::collections::HashMap<String, u64>) {
        // A stable sort: equal counts keep their order.
        self.release_groups
            .sort_by_cached_key(|rg| std::cmp::Reverse(listens_of(rg, listens)));
    }
}

/// The listens of a raw release group (0 when unknown).
fn listens_of(rg: &serde_json::Value, listens: &std::collections::HashMap<String, u64>) -> u64 {
    rg.get("id")
        .and_then(serde_json::Value::as_str)
        .and_then(|id| listens.get(id))
        .copied()
        .unwrap_or(0)
}

/// One entry of `POST /1/popularity/release-group` (`ListenBrainz`, seen
/// live 2026-11-07): counts are `null` or 0 when unknown. Also the fields
/// Starr reads of `GET /1/popularity/top-release-groups-for-artist/<mbid>`
/// (seen live 2026-12-10: an array of these with artist, release and
/// release-group objects beside them), and the compact form an artist's
/// listens are cached in.
#[derive(Debug, Deserialize, Serialize)]
pub struct PopularityWire {
    /// Required: an answer without it has changed shape and fails loudly.
    pub release_group_mbid: String,
    #[serde(default)]
    pub total_listen_count: Option<u64>,
}

/// The fields Starr reads of `ListenBrainz`'s similar artists (labs,
/// `GET /similar-artists/json`; seen live 2026-12-24 with `type`, `gender`
/// and `reference_mbid` beside them). An answer without a required one has
/// changed shape and fails loudly.
#[derive(Debug, Deserialize)]
pub struct SimilarArtistWire {
    pub artist_mbid: String,
    pub name: String,
    #[serde(default)]
    pub comment: Option<String>,
    pub score: f64,
}

/// The fields Starr reads of `POST /1/popularity/artist` (`ListenBrainz`,
/// seen live 2026-12-24): one object per artist asked for, counts `null`
/// for an unknown one.
#[derive(Debug, Deserialize)]
pub struct ArtistPopularityWire {
    pub artist_mbid: String,
    #[serde(default)]
    pub total_user_count: Option<u32>,
}

/// A release group (album): search result, browse result or lookup.
#[derive(Debug, Deserialize)]
pub struct ReleaseGroupWire {
    pub id: String,
    pub title: String,
    #[serde(rename = "primary-type", default)]
    pub primary_type: Option<String>,
    #[serde(rename = "secondary-types", default)]
    pub secondary_types: Vec<String>,
    #[serde(rename = "first-release-date", default)]
    pub first_release_date: Option<String>,
    #[serde(default)]
    pub disambiguation: Option<String>,
    #[serde(rename = "artist-credit", default)]
    pub artist_credit: Vec<CreditWire>,
    #[serde(default)]
    pub releases: Vec<ReleaseRefWire>,
    /// With `inc=genres` (lookup only).
    #[serde(default)]
    pub genres: Vec<GenreWire>,
}

/// One credited artist: the name as credited, then the join phrase
/// (`" & "`) to the next one.
#[derive(Debug, Deserialize)]
pub struct CreditWire {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub joinphrase: Option<String>,
    pub artist: CreditArtistWire,
}

#[derive(Debug, Deserialize)]
pub struct CreditArtistWire {
    pub id: String,
    pub name: String,
}

/// An entity a relation or a release points at, by its MBID.
#[derive(Debug, Deserialize)]
pub struct IdWire {
    pub id: String,
}

/// `GET /ws/2/url?resource=<url>&inc=…-rels`: one URL (one `resource`).
#[derive(Debug, Deserialize)]
pub struct UrlWire {
    pub resource: String,
    #[serde(default)]
    pub relations: Vec<UrlRelationWire>,
}

/// The same with several `resource`s: the URLs it knows, as a list.
#[derive(Debug, Deserialize)]
pub struct UrlListWire {
    #[serde(default)]
    pub urls: Vec<UrlWire>,
}

/// A URL's relation: its target under the key of the target's type.
#[derive(Debug, Deserialize)]
pub struct UrlRelationWire {
    #[serde(default)]
    pub artist: Option<IdWire>,
    #[serde(default)]
    pub release: Option<IdWire>,
    #[serde(default, rename = "release_group", alias = "release-group")]
    pub release_group: Option<IdWire>,
}

/// `GET /ws/2/release/<mbid>?inc=release-groups`.
#[derive(Debug, Deserialize)]
pub struct ReleaseGroupOfWire {
    #[serde(rename = "release-group")]
    pub release_group: IdWire,
}

/// `GET /ws/2/release?query=barcode:…`: the releases with their barcode
/// and release group.
#[derive(Debug, Deserialize)]
pub struct BarcodeSearchWire {
    #[serde(default)]
    pub releases: Vec<BarcodeReleaseWire>,
}

#[derive(Debug, Deserialize)]
pub struct BarcodeReleaseWire {
    #[serde(default)]
    pub barcode: Option<String>,
    #[serde(rename = "release-group", default)]
    pub release_group: Option<IdWire>,
}

/// `GET /ws/2/recording?query=` (seen live 2026-12-19): recordings with
/// every release they are on.
#[derive(Debug, Deserialize)]
pub struct RecordingSearchWire {
    pub recordings: Vec<RecordingWire>,
}

#[derive(Debug, Deserialize)]
pub struct RecordingWire {
    pub title: String,
    #[serde(rename = "artist-credit", default)]
    pub artist_credit: Vec<CreditWire>,
    #[serde(default)]
    pub releases: Vec<RecordingReleaseWire>,
}

/// A release a recording is on.
#[derive(Debug, Deserialize)]
pub struct RecordingReleaseWire {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub date: Option<String>,
    /// Missing where it is the recording's own.
    #[serde(rename = "artist-credit", default)]
    pub artist_credit: Vec<CreditWire>,
    #[serde(rename = "track-count", default)]
    pub track_count: Option<u32>,
    /// Its id, title and types only.
    #[serde(rename = "release-group")]
    pub release_group: ReleaseGroupWire,
}

/// A release of a release group, as listed with `inc=releases+media`.
#[derive(Debug, Deserialize)]
pub struct ReleaseRefWire {
    pub id: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub date: Option<String>,
    /// Track counts only.
    #[serde(default)]
    pub media: Vec<MediumWire>,
}

/// `GET /ws/2/release/<mbid>?inc=media+recordings+artist-credits+labels`.
#[derive(Debug, Deserialize)]
pub struct ReleaseWire {
    #[serde(default)]
    pub media: Vec<MediumWire>,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub country: Option<String>,
    #[serde(rename = "label-info", default)]
    pub label_info: Vec<LabelInfoWire>,
}

#[derive(Debug, Deserialize)]
pub struct MediumWire {
    #[serde(rename = "track-count", default)]
    pub track_count: u32,
    #[serde(default)]
    pub position: Option<u32>,
    #[serde(default)]
    pub title: Option<String>,
    /// With `inc=recordings`.
    #[serde(default)]
    pub tracks: Vec<TrackWire>,
}

/// A track of a medium; `length` in milliseconds.
#[derive(Debug, Deserialize)]
pub struct TrackWire {
    #[serde(default)]
    pub position: Option<u32>,
    pub title: String,
    #[serde(default)]
    pub length: Option<u64>,
    #[serde(rename = "artist-credit", default)]
    pub artist_credit: Vec<CreditWire>,
}

#[derive(Debug, Deserialize)]
pub struct LabelInfoWire {
    #[serde(default)]
    pub label: Option<LabelWire>,
}

/// A label as `label-info` names it.
#[derive(Debug, Deserialize)]
pub struct LabelWire {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
}

/// `GET /ws/2/label?query=` (seen live 2026-12-12: `count`, `offset`,
/// `labels[]` with an integer `score`).
#[derive(Debug, Deserialize)]
pub struct LabelSearchWire {
    pub count: u64,
    pub offset: u64,
    pub labels: Vec<LabelEntityWire>,
}

/// A label: search result or lookup (`GET /ws/2/label/<mbid>`, seen live
/// 2026-12-12). `type`, `country` and `life-span` may be missing or
/// `null`; `life-span.ended` is `null` in search results and a boolean in
/// lookups.
#[derive(Debug, Deserialize)]
pub struct LabelEntityWire {
    pub id: String,
    pub name: String,
    #[serde(rename = "sort-name", default)]
    pub sort_name: Option<String>,
    #[serde(default)]
    pub disambiguation: Option<String>,
    #[serde(rename = "type", default)]
    pub label_type: Option<String>,
    #[serde(default)]
    pub country: Option<String>,
    #[serde(rename = "life-span", default)]
    pub life_span: Option<LifeSpanWire>,
}

#[derive(Debug, Default, Deserialize)]
pub struct LifeSpanWire {
    #[serde(default)]
    pub begin: Option<String>,
    #[serde(default)]
    pub end: Option<String>,
    #[serde(default)]
    pub ended: Option<bool>,
}

/// Text that is there: trimmed, `None` when empty.
fn present(raw: Option<String>) -> Option<String> {
    raw.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

impl LabelEntityWire {
    /// The label entry with its facts (country, type, years active) in
    /// `label`.
    pub fn into_entry(self) -> Option<CatalogEntry> {
        let id = mbid(&self.id)?;
        let span = self.life_span.unwrap_or_default();
        let founded = partial_date(span.begin.as_deref());
        let dissolved = partial_date(span.end.as_deref());
        let facts = LabelFacts {
            label_type: present(self.label_type),
            country: present(self.country),
            founded: founded.map(|d| d.year()),
            dissolved: dissolved.map(|d| d.year()),
            ended: span.ended.unwrap_or(false) || dissolved.is_some(),
        };
        let entry = CatalogEntry {
            item: CatalogRef {
                kind: MediaKind::Label,
                id: mbid_text(id),
            },
            original_title: self.sort_name.unwrap_or_else(|| self.name.clone()),
            title: self.name,
            original_language: String::new(),
            overview: self.disambiguation.unwrap_or_default(),
            release_date: founded,
            poster: None,
            backdrop: None,
            genre_ids: Vec::new(),
            rating: None,
            vote_count: 0,
            album: None,
            scene: None,
            podcast: None,
            label: Some(facts),
        };
        Some(entry)
    }
}

/// `GET /ws/2/release?label=<mbid>&inc=release-groups+artist-credits`
/// (browse, seen live 2026-12-12): `release-count`, `release-offset` and
/// `releases[]`, each with its `release-group` (types, first release date
/// and, with `artist-credits`, the release group's own artist credit).
/// Releases come in the order they were added to `MusicBrainz`, oldest
/// first, so the newest are on the last pages.
#[derive(Debug, Deserialize)]
pub struct LabelReleasesWire {
    #[serde(rename = "release-count")]
    pub count: u64,
    pub releases: Vec<LabelReleaseWire>,
}

#[derive(Debug, Deserialize)]
pub struct LabelReleaseWire {
    #[serde(rename = "release-group")]
    pub release_group: ReleaseGroupWire,
}

impl ReleaseWire {
    /// The tracklist in disc and track order; a track's artist credit only
    /// where it differs from `album_credit`.
    pub fn tracks(&self, album_credit: &str) -> Vec<Track> {
        let mut out = Vec::new();
        for (index, medium) in self.media.iter().enumerate() {
            let disc = medium
                .position
                .unwrap_or_else(|| u32::try_from(index + 1).unwrap_or(u32::MAX));
            for (i, track) in medium.tracks.iter().enumerate() {
                let credit = credit_text(&track.artist_credit);
                out.push(Track {
                    disc,
                    disc_title: medium.title.clone().unwrap_or_default(),
                    position: track
                        .position
                        .unwrap_or_else(|| u32::try_from(i + 1).unwrap_or(u32::MAX)),
                    title: track.title.clone(),
                    length_seconds: track
                        .length
                        .and_then(|ms| u32::try_from(ms.div_ceil(1000)).ok())
                        .filter(|s| *s > 0),
                    artist_credit: (!credit.is_empty() && credit != album_credit).then_some(credit),
                });
            }
        }
        out.sort_by_key(|t| (t.disc, t.position));
        out
    }

    /// The first named label, with its MBID if it has a valid one.
    pub fn label(&self) -> Option<(String, Option<Uuid>)> {
        self.label_info
            .iter()
            .filter_map(|l| l.label.as_ref())
            .find(|l| !l.name.trim().is_empty())
            .map(|l| (l.name.trim().to_owned(), l.id.as_deref().and_then(mbid)))
    }
}

/// The credit as printed: credited names joined by their join phrases.
pub fn credit_text(credits: &[CreditWire]) -> String {
    let mut out = String::new();
    for c in credits {
        out.push_str(c.name.as_deref().unwrap_or(&c.artist.name));
        out.push_str(c.joinphrase.as_deref().unwrap_or_default());
    }
    out.trim().to_owned()
}

impl ReleaseGroupWire {
    /// The album entry; `of` is the artist whose list it is from. It stands
    /// under that one, and is credited as it says itself.
    pub fn into_entry(self, of: Option<(&str, Uuid)>) -> Option<CatalogEntry> {
        let id = mbid(&self.id)?;
        let date_precision = date_precision(self.first_release_date.as_deref());
        let mut artist_credit = credit_text(&self.artist_credit);
        let artist = match of {
            Some((name, artist)) => {
                if artist_credit.is_empty() {
                    name.clone_into(&mut artist_credit);
                }
                Some(artist)
            }
            None => self.artist_credit.first().and_then(|c| mbid(&c.artist.id)),
        };
        Some(CatalogEntry {
            item: CatalogRef {
                kind: MediaKind::Album,
                id: mbid_text(id),
            },
            original_title: self.title.clone(),
            title: self.title,
            original_language: String::new(),
            overview: self.disambiguation.unwrap_or_default(),
            release_date: partial_date(self.first_release_date.as_deref()),
            poster: Some(crate::cover_ref(id)),
            backdrop: None,
            genre_ids: Vec::new(),
            rating: None,
            vote_count: 0,
            album: Some(AlbumFacts {
                artist_credit,
                artist,
                primary_type: release_type(self.primary_type.as_deref()),
                secondary_types: self
                    .secondary_types
                    .iter()
                    .filter_map(|s| secondary_type(s))
                    .collect(),
                date_precision,
                track_count: None,
                ..AlbumFacts::default()
            }),
            scene: None,
            podcast: None,
            label: None,
        })
    }
}

/// The release that stands for a release group, for its track count and
/// tracklist: of the official ones (of all, if none is) the earliest with
/// the most common number of tracks. Of numbers equally common the smallest
/// counts: the larger one is usually the edition with bonus tracks, and an
/// album that waits for tracks nobody has is never complete.
pub fn counted_release(releases: &[ReleaseRefWire]) -> Option<&ReleaseRefWire> {
    let mut pool: Vec<&ReleaseRefWire> = releases
        .iter()
        .filter(|r| {
            r.status
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case("official"))
        })
        .collect();
    if pool.is_empty() {
        pool = releases.iter().collect();
    }
    // Number of tracks → releases. One without known tracks says nothing.
    let mut editions: BTreeMap<u32, usize> = BTreeMap::new();
    for tracks in pool.iter().map(|r| r.tracks()).filter(|n| *n > 0) {
        *editions.entry(tracks).or_default() += 1;
    }
    let usual = editions
        .into_iter()
        .min_by_key(|(_, releases)| Reverse(*releases))
        .map(|(tracks, _)| tracks);
    pool.into_iter()
        .filter(|r| usual.is_none_or(|n| r.tracks() == n))
        .min_by_key(|r| r.latest_date())
}

impl ReleaseRefWire {
    /// Its tracks on all media; 0 when unknown.
    fn tracks(&self) -> u32 {
        self.media.iter().map(|m| m.track_count).sum()
    }

    /// Its date for comparing, a vague one as its end: "1993" may well be
    /// later than 5 July 1993. Without a date it comes last.
    fn latest_date(&self) -> String {
        let mut date = self
            .date
            .clone()
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| "9999".to_owned());
        while date.len() < "1993-07-05".len() {
            date.push_str("-99");
        }
        date
    }
}

/// `GET /1/stats/sitewide/release-groups` (`ListenBrainz`). A 204 (not
/// computed yet) arrives as `None`.
#[derive(Debug, Deserialize)]
pub struct StatsWire {
    pub payload: StatsPayloadWire,
}

#[derive(Debug, Deserialize)]
pub struct StatsPayloadWire {
    pub offset: u64,
    pub total_release_group_count: u64,
    pub release_groups: Vec<StatsReleaseGroupWire>,
}

/// A release group in a `ListenBrainz` statistic; `release_group_mbid` and
/// `artist_mbids` "may not be present in all the responses".
#[derive(Debug, Deserialize)]
pub struct StatsReleaseGroupWire {
    #[serde(default)]
    pub artist_mbids: Vec<String>,
    pub artist_name: String,
    #[serde(default)]
    pub release_group_mbid: Option<String>,
    pub release_group_name: String,
}

impl StatsReleaseGroupWire {
    /// The album entry; `None` without a release-group MBID.
    pub fn into_entry(self) -> Option<CatalogEntry> {
        let id = mbid(self.release_group_mbid.as_deref()?)?;
        Some(lb_entry(
            id,
            self.release_group_name,
            self.artist_name,
            self.artist_mbids.first().and_then(|a| mbid(a)),
            None,
            None,
            Vec::new(),
        ))
    }
}

/// `GET /1/explore/fresh-releases/` (`ListenBrainz`).
#[derive(Debug, Deserialize)]
pub struct FreshWire {
    pub payload: FreshPayloadWire,
}

#[derive(Debug, Deserialize)]
pub struct FreshPayloadWire {
    pub releases: Vec<FreshReleaseWire>,
}

#[derive(Debug, Deserialize)]
pub struct FreshReleaseWire {
    pub artist_credit_name: String,
    #[serde(default)]
    pub artist_mbids: Vec<String>,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub release_group_mbid: Option<String>,
    #[serde(default)]
    pub release_group_primary_type: Option<String>,
    #[serde(default)]
    pub release_group_secondary_type: Option<String>,
    pub release_name: String,
}

impl FreshReleaseWire {
    /// The album entry; `None` without a release-group MBID.
    pub fn into_entry(self) -> Option<CatalogEntry> {
        let id = mbid(self.release_group_mbid.as_deref()?)?;
        Some(lb_entry(
            id,
            self.release_name,
            self.artist_credit_name,
            self.artist_mbids.first().and_then(|a| mbid(a)),
            partial_date(self.release_date.as_deref()),
            release_type(self.release_group_primary_type.as_deref()),
            self.release_group_secondary_type
                .as_deref()
                .and_then(secondary_type)
                .into_iter()
                .collect(),
        ))
    }
}

fn lb_entry(
    id: Uuid,
    title: String,
    artist_credit: String,
    artist: Option<Uuid>,
    release_date: Option<NaiveDate>,
    primary_type: Option<ReleaseType>,
    secondary_types: Vec<SecondaryType>,
) -> CatalogEntry {
    CatalogEntry {
        item: CatalogRef {
            kind: MediaKind::Album,
            id: mbid_text(id),
        },
        original_title: title.clone(),
        title,
        original_language: String::new(),
        overview: String::new(),
        release_date,
        poster: Some(crate::cover_ref(id)),
        backdrop: None,
        genre_ids: Vec::new(),
        rating: None,
        vote_count: 0,
        album: Some(AlbumFacts {
            artist_credit,
            artist,
            primary_type,
            secondary_types,
            track_count: None,
            ..AlbumFacts::default()
        }),
        scene: None,
        podcast: None,
        label: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_names_of_secondary_types_read_back_as_the_same_type() {
        for secondary in SecondaryType::ALL {
            assert_eq!(
                secondary_type(secondary_type_name(secondary)),
                Some(secondary)
            );
        }
    }

    #[test]
    fn an_albums_partial_date_keeps_what_is_known() {
        let entry = |date: Option<&str>| {
            ReleaseGroupWire {
                id: "b1a5e0b4-6c1c-4f69-bd6f-1f2a3b4c5d6e".to_owned(),
                title: "Placeholder".to_owned(),
                primary_type: Some("Album".to_owned()),
                secondary_types: Vec::new(),
                first_release_date: date.map(str::to_owned),
                disambiguation: None,
                artist_credit: Vec::new(),
                releases: Vec::new(),
                genres: Vec::new(),
            }
            .into_entry(None)
            .and_then(|e| e.album)
            .map(|a| a.date_precision)
        };
        assert_eq!(entry(Some("2027")), Some(DatePrecision::Year));
        assert_eq!(entry(Some("2027-03")), Some(DatePrecision::Month));
        assert_eq!(entry(Some("2027-03-14")), Some(DatePrecision::Day));
        for nothing in [None, Some(""), Some("20xx"), Some("2027-xx")] {
            assert_eq!(entry(nothing), Some(DatePrecision::Day), "{nothing:?}");
        }
    }

    #[test]
    fn partial_dates_count_as_their_first_day() {
        let d = |y, m, d| NaiveDate::from_ymd_opt(y, m, d);
        assert_eq!(partial_date(Some("2026")), d(2026, 1, 1));
        assert_eq!(partial_date(Some("2026-11")), d(2026, 11, 1));
        assert_eq!(partial_date(Some("2026-11-03")), d(2026, 11, 3));
        for bad in ["", "26", "2026-13", "2026-02-30", "x", "2026-xx"] {
            assert_eq!(partial_date(Some(bad)), None, "{bad:?}");
        }
        assert_eq!(partial_date(None), None);
    }

    #[test]
    fn types_are_read_as_musicbrainz_spells_them() {
        assert_eq!(release_type(Some("Album")), Some(ReleaseType::Album));
        assert_eq!(release_type(Some("EP")), Some(ReleaseType::Ep));
        assert_eq!(release_type(Some("Thing")), None);
        assert_eq!(
            secondary_type("Audio drama"),
            Some(SecondaryType::AudioDrama)
        );
        assert_eq!(secondary_type("DJ-mix"), Some(SecondaryType::DjMix));
        assert_eq!(
            secondary_type("Mixtape/Street"),
            Some(SecondaryType::Mixtape)
        );
        assert_eq!(
            secondary_type("Field recording"),
            Some(SecondaryType::FieldRecording)
        );
        assert_eq!(secondary_type("Live"), Some(SecondaryType::Live));
        assert_eq!(
            secondary_type("Spokenword"),
            Some(SecondaryType::Spokenword)
        );
        assert_eq!(secondary_type("Bootleg"), None);
    }

    #[test]
    fn mbids_are_canonical() {
        let id = mbid(" A74B1B7F-71A5-4011-9441-D0B5E4122711").unwrap();
        assert_eq!(mbid_text(id), "a74b1b7f-71a5-4011-9441-d0b5e4122711");
        assert_eq!(mbid("../etc"), None);
    }

    #[test]
    fn the_most_common_edition_stands_for_an_album() {
        let official = Some("Official");
        let counted = |releases: &[(&str, Option<&str>, &str, &[u32])]| {
            let releases: Vec<ReleaseRefWire> = releases
                .iter()
                .map(|(id, status, date, media)| {
                    serde_json::from_value(serde_json::json!({
                        "id": id, "status": status, "date": date,
                        "media": media.iter().map(|n| serde_json::json!({ "track-count": n }))
                            .collect::<Vec<_>>(),
                    }))
                    .unwrap()
                })
                .collect();
            counted_release(&releases).map(|r| r.id.clone())
        };
        // An odd edition known by its year alone does not decide, and of
        // the usual ones a full date goes before the bare year.
        assert_eq!(
            counted(&[
                ("odd", official, "1993", &[12]),
                ("year", official, "1993", &[11]),
                ("first", official, "1993-07-05", &[11]),
                ("later", official, "2006-01-01", &[11]),
                ("undated", official, "", &[11]),
                ("bootleg", Some("Bootleg"), "1990", &[11]),
            ])
            .as_deref(),
            Some("first")
        );
        // Discs count together: editions with a bonus disc are another size.
        assert_eq!(
            counted(&[
                ("deluxe", official, "1997-01-01", &[10, 8]),
                ("usual", official, "1997-09-22", &[10]),
                ("vinyl", official, "1997-09-23", &[5, 5]),
            ])
            .as_deref(),
            Some("usual")
        );
        // Equally common: the smaller one.
        assert_eq!(
            counted(&[
                ("bonus", official, "2011-08-08", &[16]),
                ("plain", official, "2011-08-12", &[12]),
            ])
            .as_deref(),
            Some("plain")
        );
        // Unknown tracks have no say, however many releases lack them.
        assert_eq!(
            counted(&[
                ("a", official, "1999", &[]),
                ("b", official, "1999", &[0]),
                ("c", official, "2001", &[9]),
            ])
            .as_deref(),
            Some("c")
        );
        // Nothing official, and no tracks at all: the earliest.
        assert_eq!(
            counted(&[("b", None, "1999", &[]), ("a", None, "", &[])]).as_deref(),
            Some("b")
        );
        assert_eq!(counted(&[]), None);
    }
}
