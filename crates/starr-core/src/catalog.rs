//! The `Catalog` capability: browsing, searching and describing titles of a
//! metadata service. Pure types and the trait; TMDB implements it in
//! `crates/adapters/tmdb`.
//!
//! Kept small and service-neutral so a music or adult catalog can implement
//! it later: titles are addressed by [`CatalogRef`] (kind plus the catalog's
//! own id as text), lists by [`ListKind`] with a page cursor, and relevance
//! is a value passed per call instead of adapter state.

use std::future::Future;

use chrono::NaiveDate;

use crate::adapters::{AdapterError, Probe};

/// What kind of title an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MediaKind {
    Movie,
    Series,
    /// A music artist (followed, never requested).
    Artist,
    /// A music album: a `MusicBrainz` release group, the unit of a music
    /// request.
    Album,
    /// An adult scene (`StashDB`), the unit of an adult request.
    Scene,
    /// An adult performer (followed, never requested).
    Performer,
    /// An adult studio (followed, never requested).
    Studio,
    /// A podcast (iTunes), the unit of a podcast request.
    Podcast,
    /// A music label (`MusicBrainz`): followed, never requested. Its page
    /// lists its recent albums ([`label_albums`]).
    Label,
}

impl MediaKind {
    pub const ALL: [Self; 9] = [
        Self::Movie,
        Self::Series,
        Self::Artist,
        Self::Album,
        Self::Scene,
        Self::Performer,
        Self::Studio,
        Self::Podcast,
        Self::Label,
    ];

    /// Stable name used in the database and the API.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Series => "series",
            Self::Artist => "artist",
            Self::Album => "album",
            Self::Scene => "scene",
            Self::Performer => "performer",
            Self::Studio => "studio",
            Self::Podcast => "podcast",
            Self::Label => "label",
        }
    }
}

/// A title in one catalog: its kind and the catalog's own id (TMDB: the
/// numeric id as text).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CatalogRef {
    pub kind: MediaKind,
    pub id: String,
}

/// Separator of a season ref's id: `<series id>/season/<number>`.
const SEASON_SEPARATOR: &str = "/season/";

impl CatalogRef {
    /// The ref of one season of `series`: its [`Catalog::details`]
    /// answers the season with its episodes as the only child, without
    /// a trait method of its own. Those details describe the season,
    /// not the series: never record them as the series' catalog item.
    #[must_use]
    pub fn season(series: &str, number: u32) -> Self {
        Self {
            kind: MediaKind::Series,
            id: format!("{series}{SEASON_SEPARATOR}{number}"),
        }
    }

    /// The series id and season number of a season ref; `None` for any
    /// other ref.
    #[must_use]
    pub fn season_parts(&self) -> Option<(&str, u32)> {
        if self.kind != MediaKind::Series {
            return None;
        }
        let (series, number) = self.id.split_once(SEASON_SEPARATOR)?;
        let number = number.parse().ok()?;
        (!series.is_empty()).then_some((series, number))
    }
}

/// An identifier of the same title in another system (natural
/// keys).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ExternalId {
    /// TMDB id; movie or TV id by the title's kind.
    Tmdb(u64),
    /// TVDB series id.
    Tvdb(u64),
    Imdb(String),
    /// `MusicBrainz` artist MBID.
    MbArtist(uuid::Uuid),
    /// `MusicBrainz` release-group MBID (an album).
    MbReleaseGroup(uuid::Uuid),
    /// `MusicBrainz` label MBID.
    MbLabel(uuid::Uuid),
    StashScene(uuid::Uuid),
    StashPerformer(uuid::Uuid),
    StashStudio(uuid::Uuid),
    /// Apple's podcast ID (iTunes `collectionId`).
    ItunesPodcast(u64),
    /// A podcast's feed, as the SHA-256 (lower-case hex) of its normalised
    /// URL ([`crate::library::normalize_feed_url`]): the key inventory
    /// uses too, never the URL itself.
    PodcastFeed(String),
}

/// A title as it appears in lists and search results. Text fields are in
/// the requested language with the English fallback already applied.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogEntry {
    pub item: CatalogRef,
    pub title: String,
    pub original_title: String,
    /// ISO 639-1 code as the catalog reports it (TMDB also uses `xx`, `cn`).
    pub original_language: String,
    pub overview: String,
    /// Movies: primary release; series: first air date.
    pub release_date: Option<NaiveDate>,
    /// Image path for the image proxy (TMDB: `/abc….jpg`).
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub genre_ids: Vec<u64>,
    /// Average rating 0–10 and the number of votes behind it.
    pub rating: Option<f32>,
    pub vote_count: u64,
    /// Albums only: what the music catalog says beyond the common fields.
    pub album: Option<AlbumFacts>,
    /// Scenes only: what the adult catalog says beyond the common
    /// fields.
    pub scene: Option<SceneFacts>,
    /// Podcasts only: what the podcast directory says beyond the common
    /// fields.
    pub podcast: Option<PodcastFacts>,
    /// Labels only: what the music catalog says beyond the common fields
    /// (search results carry it; `release_date` is the founding year).
    pub label: Option<LabelFacts>,
}

/// What a podcast directory (iTunes) knows about a podcast beyond
/// [`CatalogEntry`]. `release_date` of the entry is the newest episode's
/// date.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PodcastFacts {
    /// Who makes it, as the directory prints it.
    pub author: String,
    /// Genre names, primary first; the directory's own "Podcasts" left
    /// out.
    pub genres: Vec<String>,
    /// Episodes the directory counts, if it says.
    pub episode_count: Option<u32>,
    /// The podcast's page in the directory (Apple Podcasts), https only.
    pub store_url: Option<String>,
    /// The directory marks it explicit.
    pub explicit: bool,
    /// The feed's key: SHA-256 (lower-case hex) of its normalised URL, as
    /// inventory keys feed-only podcasts; never the URL. Charts carry no
    /// feed.
    pub feed_hash: Option<String>,
}

/// A named title another entry points at: a scene's studio or performers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedRef {
    pub item: CatalogRef,
    pub name: String,
    /// Image path for the image proxy, like [`CatalogEntry::poster`]: a
    /// performer's portrait or a studio's logo. Filled by a scene's
    /// details only (never lists or search).
    pub image: Option<String>,
}

/// What an adult catalog knows about a scene beyond [`CatalogEntry`]: its
/// studio, performers and running time, plus its description on the scene
/// page. Identifying and display fields only (the description; no tags or
/// fingerprints).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SceneFacts {
    /// Running time in seconds, if the catalog knows it.
    pub duration_seconds: Option<u32>,
    pub studio: Option<NamedRef>,
    pub performers: Vec<NamedRef>,
    /// The scene's description as plain text, from the scene's details
    /// only (never lists or search). Free text that may name performers
    /// and describe content: treated like a title by the privacy model
    /// (gate only; never logged, audited, notified or stored outside the
    /// adult catalog cache).
    pub details: Option<String>,
}

/// The primary type of a `MusicBrainz` release group.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseType {
    Album,
    Single,
    Ep,
    Broadcast,
    Other,
}

impl ReleaseType {
    pub const ALL: [Self; 5] = [
        Self::Album,
        Self::Single,
        Self::Ep,
        Self::Broadcast,
        Self::Other,
    ];

    /// Stable name used in stored settings and the API.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Album => "album",
            Self::Single => "single",
            Self::Ep => "ep",
            Self::Broadcast => "broadcast",
            Self::Other => "other",
        }
    }
}

/// A secondary type of a `MusicBrainz` release group.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SecondaryType {
    Compilation,
    Soundtrack,
    Spokenword,
    Interview,
    Audiobook,
    AudioDrama,
    Live,
    Remix,
    DjMix,
    Mixtape,
    Demo,
    FieldRecording,
}

impl SecondaryType {
    pub const ALL: [Self; 12] = [
        Self::Compilation,
        Self::Soundtrack,
        Self::Spokenword,
        Self::Interview,
        Self::Audiobook,
        Self::AudioDrama,
        Self::Live,
        Self::Remix,
        Self::DjMix,
        Self::Mixtape,
        Self::Demo,
        Self::FieldRecording,
    ];

    /// Stable name used in stored settings and the API.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Compilation => "compilation",
            Self::Soundtrack => "soundtrack",
            Self::Spokenword => "spokenword",
            Self::Interview => "interview",
            Self::Audiobook => "audiobook",
            Self::AudioDrama => "audio_drama",
            Self::Live => "live",
            Self::Remix => "remix",
            Self::DjMix => "dj_mix",
            Self::Mixtape => "mixtape",
            Self::Demo => "demo",
            Self::FieldRecording => "field_recording",
        }
    }
}

/// How much of a release date the catalog knows. `MusicBrainz` dates may
/// be a year or a month alone; [`CatalogEntry::release_date`] holds them
/// as their first day, and this says that the day (or month) is not known.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum DatePrecision {
    #[default]
    Day,
    Month,
    Year,
}

/// What a music catalog knows about an album beyond [`CatalogEntry`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AlbumFacts {
    /// The artist credit as the catalog prints it (e.g. `A & B`).
    pub artist_credit: String,
    /// The first credited artist, for the artist page.
    pub artist: Option<uuid::Uuid>,
    pub primary_type: Option<ReleaseType>,
    pub secondary_types: Vec<SecondaryType>,
    /// How much of the entry's release date is known.
    pub date_precision: DatePrecision,
    /// Tracks of the release the album is counted by; details only.
    pub track_count: Option<u32>,
    /// The tracklist of that release, in disc and track order; details
    /// only.
    pub tracks: Vec<Track>,
    /// Which release the tracklist and track count are of; details only.
    pub tracklist_release: Option<TracklistRelease>,
    /// The first label of that release; details only.
    pub label: Option<String>,
    /// That label's id in the catalog (`MusicBrainz`: its MBID), for the
    /// label page; details only.
    pub label_id: Option<uuid::Uuid>,
    /// Genre names, most voted first; details only. `MusicBrainz` genres
    /// are supplementary data under CC BY-NC-SA.
    pub genres: Vec<String>,
    /// How often it was played (`ListenBrainz` listens); artist pages only,
    /// `None` when unknown.
    pub listens: Option<u64>,
}

/// One track of an album's tracklist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    /// 1-based disc (medium) number.
    pub disc: u32,
    /// The disc's own title; empty without one.
    pub disc_title: String,
    /// 1-based position on the disc.
    pub position: u32,
    pub title: String,
    pub length_seconds: Option<u32>,
    /// The track's artist credit, only where it differs from the album's.
    pub artist_credit: Option<String>,
}

/// The release an album's tracklist is read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TracklistRelease {
    pub date: Option<NaiveDate>,
    /// ISO 3166-1 code (or `MusicBrainz`'s `XW` for worldwide).
    pub country: Option<String>,
    /// Releases of the album in all; more than one means the tracklist is
    /// that of one of them.
    pub release_count: u32,
}

/// A season of a series. Specials are season 0 and flagged (TMDB lists them
/// like any other season).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Season {
    pub number: u32,
    pub name: String,
    pub episode_count: u32,
    pub air_date: Option<NaiveDate>,
    pub is_special: bool,
    pub poster: Option<String>,
    /// The season's episodes: only in the details of a season ref
    /// ([`CatalogRef::season`]), empty in the series' details.
    pub episodes: Vec<Episode>,
}

/// An episode of a season.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Episode {
    pub number: u32,
    pub name: String,
    pub air_date: Option<NaiveDate>,
    pub runtime_minutes: Option<u32>,
}

/// A trailer on a video site (the first `YouTube` trailer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trailer {
    /// e.g. `YouTube`.
    pub site: String,
    /// The site's video key (`YouTube`: the `v=` value).
    pub key: String,
    pub name: String,
}

/// An age rating in one country.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certification {
    /// ISO 3166-1 code.
    pub country: String,
    pub rating: String,
}

/// How a provider offers a title.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OfferKind {
    /// Included in a subscription.
    Flatrate,
    Free,
    Ads,
    Rent,
    Buy,
}

/// A title is offered by a watch provider in a region. Provider data comes
/// from `JustWatch` and must credit it where shown (TMDB terms).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WatchOffer {
    pub region: String,
    pub provider_id: u64,
    pub kind: OfferKind,
    /// The provider's name and logo as the title's offers name them.
    pub provider_name: String,
    pub logo: Option<String>,
}

/// A person in the cast (shown, not browsed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastMember {
    pub name: String,
    pub character: String,
    /// Portrait image path for the image proxy.
    pub profile: Option<String>,
}

/// What a crew member did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrewRole {
    Director,
    /// Created the series.
    Creator,
    Writer,
}

/// A person in the crew, by role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewMember {
    pub name: String,
    pub role: CrewRole,
}

/// A date in one country (ISO 3166-1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionalDate {
    pub country: String,
    pub date: NaiveDate,
}

/// The next episode of a running series.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextEpisode {
    pub season: u32,
    pub episode: u32,
    pub name: String,
    pub air_date: Option<NaiveDate>,
}

/// What a catalog says about a series as a whole.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeriesFacts {
    /// The catalog's status text (TMDB: `Returning Series`, `Ended`,
    /// `Canceled`, `In Production`, `Planned`, `Pilot`).
    pub status: String,
    pub season_count: Option<u32>,
    pub next_episode: Option<NextEpisode>,
    pub networks: Vec<String>,
}

/// What a music catalog knows about a label beyond [`CatalogEntry`]
/// (whose title is the label's name and overview its disambiguation).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LabelFacts {
    /// The catalog's type name as it spells it (`MusicBrainz`: `Original
    /// Production`, `Imprint`, `Reissue Production`, ...).
    pub label_type: Option<String>,
    /// ISO 3166-1 code (or `MusicBrainz`'s `XW` for worldwide).
    pub country: Option<String>,
    /// Years active: the first year, and the last one once it ended.
    pub founded: Option<i32>,
    pub dissolved: Option<i32>,
    /// It ended, even where the catalog knows no year for it.
    pub ended: bool,
}

/// Facts of a movie or series (or a label) for the detail view; empty for
/// catalogs that have none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TitleFacts {
    pub runtime_minutes: Option<u32>,
    pub tagline: String,
    /// Top billed cast, at most [`CAST_LIMIT`].
    pub cast: Vec<CastMember>,
    /// Directors (movies), creators (series) and writers.
    pub crew: Vec<CrewMember>,
    pub series: Option<SeriesFacts>,
    /// Movies: the earliest digital release per country.
    pub digital_releases: Vec<RegionalDate>,
    pub production_companies: Vec<String>,
    /// Labels only.
    pub label: Option<LabelFacts>,
}

/// How many cast members the detail view shows.
pub const CAST_LIMIT: usize = 12;

/// What a title is made of: the seasons of a series or the albums of an
/// artist.
#[derive(Debug, Clone, PartialEq)]
pub enum Child {
    Season(Season),
    /// An album in an artist's discography; its `item` is the album's ref.
    Album(Box<CatalogEntry>),
    /// A scene of a performer or studio page; its `item` is the scene's
    /// ref.
    Scene(Box<CatalogEntry>),
}

/// Everything the detail view needs, plus the IDs the source
/// adapters key on.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogDetails {
    pub entry: CatalogEntry,
    pub external_ids: Vec<ExternalId>,
    pub genres: Vec<Genre>,
    pub trailer: Option<Trailer>,
    pub certifications: Vec<Certification>,
    pub watch_offers: Vec<WatchOffer>,
    /// Seasons of a series, albums of an artist; empty for movies and
    /// albums.
    pub children: Vec<Child>,
    /// Runtime, cast, crew and series facts (TMDB); empty elsewhere.
    pub facts: TitleFacts,
}

impl CatalogDetails {
    /// The seasons among the children (series only).
    pub fn seasons(&self) -> impl Iterator<Item = &Season> {
        self.children.iter().filter_map(|child| match child {
            Child::Season(season) => Some(season),
            Child::Album(_) | Child::Scene(_) => None,
        })
    }

    /// The albums among the children (an artist's discography).
    pub fn albums(&self) -> impl Iterator<Item = &CatalogEntry> {
        self.children.iter().filter_map(|child| match child {
            Child::Album(album) => Some(&**album),
            Child::Season(_) | Child::Scene(_) => None,
        })
    }

    /// The scenes among the children (a performer's or studio's scenes).
    pub fn scenes(&self) -> impl Iterator<Item = &CatalogEntry> {
        self.children.iter().filter_map(|child| match child {
            Child::Scene(scene) => Some(&**scene),
            Child::Season(_) | Child::Album(_) => None,
        })
    }
}

/// The browse lists a catalog can serve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListKind {
    /// The catalog's own weekly trend, filtered by original language only.
    Trending,
    Popular,
    /// First releases in the release region, from today on.
    Upcoming,
    /// Recent titles on the configured providers in the provider region.
    OnServices,
    /// Highest rated with a minimum number of votes.
    TopRated,
    /// Recent and announced releases (music).
    FreshReleases,
    /// Newest releases first (adult scenes by date; movies and series
    /// released up to today: the "release date" sort of a category page's
    /// grid).
    New,
    /// Series with an episode airing in the coming days.
    OnTheAir,
}

impl ListKind {
    pub const ALL: [Self; 8] = [
        Self::Trending,
        Self::Popular,
        Self::Upcoming,
        Self::OnServices,
        Self::TopRated,
        Self::FreshReleases,
        Self::New,
        Self::OnTheAir,
    ];

    /// Stable name used in the database and the API.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trending => "trending",
            Self::Popular => "popular",
            Self::Upcoming => "upcoming",
            Self::OnServices => "on_services",
            Self::TopRated => "top_rated",
            Self::FreshReleases => "fresh_releases",
            Self::New => "new",
            Self::OnTheAir => "on_the_air",
        }
    }
}

/// Which titles are relevant for a category. Applied to browse lists,
/// never to search. Empty lists mean "no restriction".
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Relevance {
    /// Original languages (ISO 639-1 as the catalog lists them); any of them.
    pub original_languages: Vec<String>,
    /// Region (ISO 3166-1) for watch providers.
    pub provider_region: Option<String>,
    /// Watch provider ids in `provider_region`; any of them.
    pub providers: Vec<u64>,
    /// Region (ISO 3166-1) whose release dates count for "Upcoming".
    pub release_region: Option<String>,
    /// Genres to hide (series default: Talk, News, Soap, Reality).
    pub excluded_genres: Vec<u64>,
    /// Music: primary release types shown by default and followed;
    /// empty means every type.
    pub release_types: Vec<ReleaseType>,
    /// Music: albums with any of these secondary types are left out.
    pub excluded_secondary_types: Vec<SecondaryType>,
    /// Podcasts: the storefront country (ISO 3166-1, upper case) whose
    /// charts and search results are shown. Left out of the stored JSON
    /// when unset, so other catalogs' relevances stay as they were.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
}

impl Relevance {
    /// Where a music catalog's relevance starts: albums and EPs, no
    /// secondary types.
    #[must_use]
    pub fn music_default() -> Self {
        Self {
            release_types: vec![ReleaseType::Album, ReleaseType::Ep],
            excluded_secondary_types: SecondaryType::ALL.to_vec(),
            ..Self::default()
        }
    }

    /// Where a podcast catalog's relevance starts: the United States
    /// storefront (Apple's largest chart).
    #[must_use]
    pub fn podcast_default() -> Self {
        Self {
            country: Some(PODCAST_DEFAULT_COUNTRY.to_owned()),
            ..Self::default()
        }
    }

    /// Whether an album of these types is relevant. Music only: movie and
    /// series relevances have no release types and admit every album.
    #[must_use]
    pub fn admits_album(&self, primary: Option<ReleaseType>, secondary: &[SecondaryType]) -> bool {
        let type_ok = self.release_types.is_empty()
            || primary.is_some_and(|p| self.release_types.contains(&p));
        type_ok
            && !secondary
                .iter()
                .any(|s| self.excluded_secondary_types.contains(s))
    }
}

impl Relevance {
    /// Whether an album on a label's page (and, for a label follow, a new
    /// one) counts as the label's own record: its primary type is one of
    /// the category's release types (none set: any), it has no secondary
    /// type at all (compilation, live, remix, DJ-mix, ...: label pages are
    /// for new records, not samplers and reissue noise, whatever the
    /// category excludes otherwise), and it is not credited to "Various
    /// Artists".
    #[must_use]
    pub fn admits_label_album(&self, album: &AlbumFacts) -> bool {
        album.secondary_types.is_empty()
            && album.artist != Some(VARIOUS_ARTISTS)
            && self.admits_album(album.primary_type, &[])
    }
}

/// `MusicBrainz`'s special artist "Various Artists", credited on
/// compilations of many artists.
pub const VARIOUS_ARTISTS: uuid::Uuid = uuid::uuid!("89ad4ac3-39f7-470e-963a-56509c546377");

/// A label's albums as its page shows them: the ones `relevance` counts as
/// the label's own ([`Relevance::admits_label_album`]; entries without
/// album facts never), each release group once (a label lists every
/// release, so a record comes once per edition), newest first by first
/// release, undated last.
#[must_use]
pub fn label_albums(
    relevance: &Relevance,
    albums: impl IntoIterator<Item = CatalogEntry>,
) -> Vec<CatalogEntry> {
    let mut seen = std::collections::HashSet::new();
    let mut found: Vec<CatalogEntry> = albums
        .into_iter()
        .filter(|a| {
            a.album
                .as_ref()
                .is_some_and(|facts| relevance.admits_label_album(facts))
        })
        .filter(|a| seen.insert(a.item.id.clone()))
        .collect();
    // Stable: equal dates keep the catalog's order.
    found.sort_by_key(|a| std::cmp::Reverse(a.release_date));
    found
}

/// The storefront a podcast catalog uses when its relevance names none.
pub const PODCAST_DEFAULT_COUNTRY: &str = "US";

/// A genre as the catalog keys it: TMDB by numeric id, `MusicBrainz` by
/// name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum GenreRef {
    Id(u64),
    Name(String),
}

/// Narrows a browse list.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ListFilter {
    /// Titles in the subscription of this watch provider in the relevance's
    /// provider region ("On \<provider\>": TMDB cannot prove exclusivity).
    Provider(u64),
    Genre(GenreRef),
}

/// A browse request: one list of one kind, one page.
#[derive(Debug, Clone)]
pub struct ListQuery<'a> {
    pub kind: MediaKind,
    pub list: ListKind,
    /// 1-based page cursor from [`Page::next`] (start with 1).
    pub page: u32,
    /// BCP 47 tag, e.g. `en-US`.
    pub language: &'a str,
    pub relevance: &'a Relevance,
    /// Narrows the list; a catalog that cannot apply it to this list
    /// answers an empty page.
    pub filter: Option<ListFilter>,
}

/// A search request across the given kinds (no people).
#[derive(Debug, Clone, Copy)]
pub struct SearchQuery<'a> {
    pub text: &'a str,
    pub kinds: &'a [MediaKind],
    pub page: u32,
    pub language: &'a str,
}

/// A song a music catalog found by its title. Songs are only a way to an
/// album: they are no [`MediaKind`], have no id here and are never
/// requested or stored.
#[derive(Debug, Clone, PartialEq)]
pub struct SongHit {
    pub title: String,
    /// The artist credit as the catalog prints it.
    pub artist: String,
    /// The albums, EPs and singles the song is on, best first: the artist's
    /// own before samplers. Never empty.
    pub releases: Vec<CatalogEntry>,
}

/// What makes two search hits the same song: the title without its trailing
/// additions (`(Live)`, `[Remastered]`, `(feat. …)`) and the artist's name,
/// both without case and punctuation. Only for grouping one catalog's own
/// hits, never for matching titles between catalogs.
#[must_use]
pub fn song_key(title: &str, artist: &str) -> (String, String) {
    let mut base = title.trim();
    while let Some(open) = match base.chars().last() {
        Some(')') => base.rfind('('),
        Some(']') => base.rfind('['),
        _ => None,
    } {
        let shorter = base.get(..open).unwrap_or_default().trim_end();
        if shorter.is_empty() {
            break;
        }
        base = shorter;
    }
    (plain(base), plain(artist))
}

/// `text` in lower case with single spaces for everything but letters and
/// digits; text without any of them stays as it is.
fn plain(text: &str) -> String {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        text.trim().to_owned()
    } else {
        words.join(" ")
    }
}

/// One page of a list. `next` is `None` at the end of the list, which
/// includes the catalog's page cap: running into it is not an error.
#[derive(Debug, Clone, PartialEq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<u32>,
}

impl<T> Page<T> {
    /// A page with nothing on it and nothing after it.
    #[must_use]
    pub fn end() -> Self {
        Self {
            items: Vec::new(),
            next: None,
        }
    }
}

/// A genre of one media kind.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Genre {
    pub kind: MediaKind,
    /// The catalog's numeric id; 0 where the catalog keys genres by name
    /// (`MusicBrainz`).
    pub id: u64,
    pub name: String,
}

/// A language movie and series data (titles, overviews, posters) can be
/// read in: the instance's content language, set by an admin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentLanguage {
    /// BCP 47 tag as TMDB takes it, e.g. `de-DE`.
    pub code: &'static str,
    /// Name in the language itself.
    pub name: &'static str,
}

/// The content language until an admin chooses another.
pub const DEFAULT_CONTENT_LANGUAGE: ContentLanguage = ContentLanguage {
    code: "en-US",
    name: "English",
};

/// The content languages offered: TMDB primary translations, English
/// first. `de-CH` is left out on purpose (TMDB answers it in English).
pub const CONTENT_LANGUAGES: &[ContentLanguage] = &[
    DEFAULT_CONTENT_LANGUAGE,
    ContentLanguage {
        code: "cs-CZ",
        name: "Čeština",
    },
    ContentLanguage {
        code: "da-DK",
        name: "Dansk",
    },
    ContentLanguage {
        code: "de-DE",
        name: "Deutsch",
    },
    ContentLanguage {
        code: "es-ES",
        name: "Español (España)",
    },
    ContentLanguage {
        code: "es-MX",
        name: "Español (México)",
    },
    ContentLanguage {
        code: "fr-FR",
        name: "Français",
    },
    ContentLanguage {
        code: "it-IT",
        name: "Italiano",
    },
    ContentLanguage {
        code: "hu-HU",
        name: "Magyar",
    },
    ContentLanguage {
        code: "nl-NL",
        name: "Nederlands",
    },
    ContentLanguage {
        code: "no-NO",
        name: "Norsk",
    },
    ContentLanguage {
        code: "pl-PL",
        name: "Polski",
    },
    ContentLanguage {
        code: "pt-BR",
        name: "Português (Brasil)",
    },
    ContentLanguage {
        code: "pt-PT",
        name: "Português (Portugal)",
    },
    ContentLanguage {
        code: "fi-FI",
        name: "Suomi",
    },
    ContentLanguage {
        code: "sv-SE",
        name: "Svenska",
    },
    ContentLanguage {
        code: "tr-TR",
        name: "Türkçe",
    },
    ContentLanguage {
        code: "ru-RU",
        name: "Русский",
    },
    ContentLanguage {
        code: "uk-UA",
        name: "Українська",
    },
    ContentLanguage {
        code: "ja-JP",
        name: "日本語",
    },
    ContentLanguage {
        code: "ko-KR",
        name: "한국어",
    },
    ContentLanguage {
        code: "zh-CN",
        name: "简体中文",
    },
    ContentLanguage {
        code: "zh-TW",
        name: "繁體中文",
    },
];

/// Whether titles of `kind` are read in the instance's content language:
/// movies and series (TMDB). Music, adult and podcast catalogs are read
/// as they come.
#[must_use]
pub const fn reads_content_language(kind: MediaKind) -> bool {
    matches!(kind, MediaKind::Movie | MediaKind::Series)
}

/// The offered content language `code` (exact match), if any.
#[must_use]
pub fn content_language(code: &str) -> Option<&'static ContentLanguage> {
    CONTENT_LANGUAGES.iter().find(|l| l.code == code)
}

/// A language the catalog knows (validate against this list, not ISO).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Language {
    pub code: String,
    pub english_name: String,
    /// Name in the language itself; may be empty.
    pub native_name: String,
}

/// A country or region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    /// ISO 3166-1 code.
    pub code: String,
    pub english_name: String,
    pub native_name: String,
}

/// Image sizes the catalog's image host serves, per image type.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImageSizes {
    pub poster: Vec<String>,
    pub backdrop: Vec<String>,
    pub logo: Vec<String>,
    pub profile: Vec<String>,
    pub still: Vec<String>,
}

impl ImageSizes {
    /// Whether any image type is served in `size`.
    #[must_use]
    pub fn contains(&self, size: &str) -> bool {
        [
            &self.poster,
            &self.backdrop,
            &self.logo,
            &self.profile,
            &self.still,
        ]
        .into_iter()
        .any(|sizes| sizes.iter().any(|s| s == size))
    }
}

/// Reference data for configuring relevance and rendering images.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CatalogConfiguration {
    pub image_sizes: ImageSizes,
    pub languages: Vec<Language>,
    pub countries: Vec<Region>,
    /// Regions with watch-provider data.
    pub provider_regions: Vec<Region>,
    pub genres: Vec<Genre>,
}

/// A watch provider in one region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchProvider {
    pub id: u64,
    pub name: String,
    pub logo: Option<String>,
}

/// A metadata catalog (capability `metadata`).
pub trait Catalog: Probe {
    /// Reference data: image sizes, languages, countries, provider regions,
    /// genres.
    fn configuration(
        &self,
    ) -> impl Future<Output = Result<CatalogConfiguration, AdapterError>> + Send;

    /// Watch providers of `kind` in `region`, in the region's display order.
    fn providers(
        &self,
        kind: MediaKind,
        region: &str,
    ) -> impl Future<Output = Result<Vec<WatchProvider>, AdapterError>> + Send;

    /// Search titles of the requested kinds; relevance does not apply.
    fn search(
        &self,
        query: &SearchQuery<'_>,
    ) -> impl Future<Output = Result<Page<CatalogEntry>, AdapterError>> + Send;

    /// One browse list page, filtered by the query's relevance.
    fn list(
        &self,
        query: &ListQuery<'_>,
    ) -> impl Future<Output = Result<Page<CatalogEntry>, AdapterError>> + Send;

    /// Details of one title. Unknown ids are [`AdapterError::NotFound`].
    fn details(
        &self,
        item: &CatalogRef,
        language: &str,
    ) -> impl Future<Output = Result<CatalogDetails, AdapterError>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_is_one_song_whatever_its_version_is_called() {
        let key = song_key("Harbor Lights", "The Placeholders");
        for (title, artist) in [
            ("Harbor Lights (Live at the Pier)", "The Placeholders"),
            ("Harbor Lights [2011 Remaster]", "THE PLACEHOLDERS"),
            (
                "Harbor Lights (feat. Someone) (Radio Edit)",
                "The Placeholders",
            ),
            ("harbor  lights!", "The Placeholders "),
        ] {
            assert_eq!(song_key(title, artist), key, "{title}");
        }
        for (title, artist) in [
            ("Harbor Lights", "Another Band"),
            ("Harbor Lights Reprise", "The Placeholders"),
            ("(Harbor) Lights Out", "The Placeholders"),
        ] {
            assert_ne!(song_key(title, artist), key, "{title}");
        }
        // Nothing but an addition or punctuation stays a title of its own.
        assert_eq!(song_key("(Untitled)", "A").0, "untitled");
        assert_ne!(song_key("???", "A"), song_key("!!!", "A"));
        // An unmatched bracket ends the trimming.
        assert_eq!(song_key("Odd)", "A").0, "odd");
    }

    #[test]
    fn content_languages_are_unique_and_offer_english_and_german() {
        assert_eq!(CONTENT_LANGUAGES.first(), Some(&DEFAULT_CONTENT_LANGUAGE));
        assert_eq!(content_language("de-DE").map(|l| l.name), Some("Deutsch"));
        assert_eq!(content_language("de"), None);
        assert_eq!(content_language("de-CH"), None);
        assert!(reads_content_language(MediaKind::Series));
        assert!(!reads_content_language(MediaKind::Artist));
        assert!(!reads_content_language(MediaKind::Podcast));
        let mut codes: Vec<_> = CONTENT_LANGUAGES.iter().map(|l| l.code).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), CONTENT_LANGUAGES.len());
    }

    #[test]
    fn image_sizes_match_any_type() {
        let sizes = ImageSizes {
            poster: vec!["w92".into(), "original".into()],
            still: vec!["w300".into()],
            ..ImageSizes::default()
        };
        assert!(sizes.contains("w92"));
        assert!(sizes.contains("w300"));
        assert!(!sizes.contains("w93"));
        assert!(!sizes.contains(""));
    }

    #[test]
    fn names_are_stable_and_unique() {
        let lists: Vec<_> = ListKind::ALL.iter().map(|l| l.as_str()).collect();
        let mut unique = lists.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(lists.len(), unique.len());
        assert_eq!(MediaKind::Series.as_str(), "series");
        assert_eq!(ListKind::FreshReleases.as_str(), "fresh_releases");
        let kinds: Vec<_> = MediaKind::ALL.iter().map(|k| k.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "movie",
                "series",
                "artist",
                "album",
                "scene",
                "performer",
                "studio",
                "podcast",
                "label"
            ]
        );
        assert_eq!(ListKind::New.as_str(), "new");
        assert_eq!(ListKind::OnTheAir.as_str(), "on_the_air");
    }

    #[test]
    fn season_refs_round_trip_and_nothing_else_is_one() {
        let season = CatalogRef::season("1399", 2);
        assert_eq!(season.kind, MediaKind::Series);
        assert_eq!(season.season_parts(), Some(("1399", 2)));
        for id in ["1399", "/season/2", "1399/season/x", "1399/season/"] {
            let r = CatalogRef {
                kind: MediaKind::Series,
                id: id.into(),
            };
            assert_eq!(r.season_parts(), None, "{id}");
        }
        let movie = CatalogRef {
            kind: MediaKind::Movie,
            id: "1399/season/2".into(),
        };
        assert_eq!(movie.season_parts(), None);
    }

    fn entry(kind: MediaKind, id: &str) -> CatalogEntry {
        CatalogEntry {
            item: CatalogRef {
                kind,
                id: id.into(),
            },
            title: String::new(),
            original_title: String::new(),
            original_language: String::new(),
            overview: String::new(),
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
        }
    }

    #[test]
    fn music_default_admits_albums_and_eps_without_secondary_types() {
        let r = Relevance::music_default();
        assert!(r.admits_album(Some(ReleaseType::Album), &[]));
        assert!(r.admits_album(Some(ReleaseType::Ep), &[]));
        assert!(!r.admits_album(Some(ReleaseType::Single), &[]));
        assert!(!r.admits_album(None, &[]));
        assert!(!r.admits_album(Some(ReleaseType::Album), &[SecondaryType::Live]));
        // No restriction at all: everything.
        assert!(Relevance::default().admits_album(None, &[SecondaryType::Live]));
    }

    fn album(id: &str, date: Option<(i32, u32, u32)>, facts: AlbumFacts) -> CatalogEntry {
        CatalogEntry {
            release_date: date.and_then(|(y, m, d)| NaiveDate::from_ymd_opt(y, m, d)),
            album: Some(facts),
            ..entry(MediaKind::Album, id)
        }
    }

    fn facts(primary: Option<ReleaseType>, secondary: &[SecondaryType]) -> AlbumFacts {
        AlbumFacts {
            artist_credit: "Artist A".into(),
            artist: Some(uuid::Uuid::from_u128(1)),
            primary_type: primary,
            secondary_types: secondary.to_vec(),
            ..AlbumFacts::default()
        }
    }

    #[test]
    fn a_label_counts_its_own_records_of_the_category_types() {
        let r = Relevance::music_default();
        let plain = facts(Some(ReleaseType::Album), &[]);
        assert!(r.admits_label_album(&plain));
        assert!(r.admits_label_album(&facts(Some(ReleaseType::Ep), &[])));
        // Not a type of the category.
        assert!(!r.admits_label_album(&facts(Some(ReleaseType::Single), &[])));
        assert!(!r.admits_label_album(&facts(None, &[])));
        // Any secondary type is noise on a label page, whatever the category excludes.
        let lenient = Relevance {
            excluded_secondary_types: Vec::new(),
            ..Relevance::music_default()
        };
        for secondary in SecondaryType::ALL {
            assert!(
                !lenient.admits_label_album(&facts(Some(ReleaseType::Album), &[secondary])),
                "{secondary:?}"
            );
        }
        // Samplers credited to Various Artists, whatever their types.
        let sampler = AlbumFacts {
            artist_credit: "Various Artists".into(),
            artist: Some(VARIOUS_ARTISTS),
            ..plain.clone()
        };
        assert!(!r.admits_label_album(&sampler));
        // Singles once the admin ticks them.
        let singles = Relevance {
            release_types: vec![ReleaseType::Single],
            ..Relevance::music_default()
        };
        assert!(singles.admits_label_album(&facts(Some(ReleaseType::Single), &[])));
        // No release types: every primary type, still no secondary types.
        assert!(Relevance::default().admits_label_album(&facts(None, &[])));
        assert!(!Relevance::default().admits_label_album(&facts(None, &[SecondaryType::Live])));
    }

    #[test]
    fn label_albums_are_filtered_once_each_and_newest_first() {
        let r = Relevance::music_default();
        let plain = || facts(Some(ReleaseType::Album), &[]);
        let albums = vec![
            album("old", Some((2001, 5, 1)), plain()),
            album("undated", None, plain()),
            album(
                "live",
                Some((2026, 1, 1)),
                facts(Some(ReleaseType::Album), &[SecondaryType::Live]),
            ),
            album("new", Some((2026, 11, 6)), plain()),
            // The same release group from a second release on the label.
            album("old", Some((2001, 5, 1)), plain()),
            album("mid", Some((2015, 3, 1)), facts(Some(ReleaseType::Ep), &[])),
            entry(MediaKind::Album, "no-facts"),
        ];
        let ids: Vec<String> = label_albums(&r, albums)
            .into_iter()
            .map(|a| a.item.id)
            .collect();
        assert_eq!(ids, ["new", "mid", "old", "undated"]);
    }

    #[test]
    fn music_names_are_stable_and_match_serde() {
        for t in ReleaseType::ALL {
            let json = serde_json::to_string(&t).unwrap();
            assert_eq!(json, format!("\"{}\"", t.as_str()));
        }
        for t in SecondaryType::ALL {
            let json = serde_json::to_string(&t).unwrap();
            assert_eq!(json, format!("\"{}\"", t.as_str()));
        }
    }

    #[test]
    fn relevance_reads_movie_and_music_json() {
        let tmdb: Relevance = serde_json::from_str(r#"{"originalLanguages":["en"]}"#).unwrap();
        assert_eq!(tmdb.release_types, []);
        let music: Relevance = serde_json::from_str(
            r#"{"releaseTypes":["album","ep"],"excludedSecondaryTypes":["live"]}"#,
        )
        .unwrap();
        assert_eq!(music.release_types, [ReleaseType::Album, ReleaseType::Ep]);
        assert_eq!(music.excluded_secondary_types, [SecondaryType::Live]);
        // Older stored relevances have no country; newer ones keep it.
        assert_eq!(music.country, None);
        let podcasts: Relevance = serde_json::from_str(r#"{"country":"DE"}"#).unwrap();
        assert_eq!(podcasts.country.as_deref(), Some("DE"));
        assert_eq!(
            serde_json::to_value(Relevance::podcast_default()).unwrap()["country"],
            "US"
        );
    }

    #[test]
    fn seasons_are_the_season_children() {
        let season = |number| Season {
            number,
            name: format!("Season {number}"),
            episode_count: 8,
            air_date: None,
            is_special: number == 0,
            poster: None,
            episodes: Vec::new(),
        };
        let details = CatalogDetails {
            entry: entry(MediaKind::Series, "1396"),
            external_ids: Vec::new(),
            genres: Vec::new(),
            trailer: None,
            certifications: Vec::new(),
            watch_offers: Vec::new(),
            children: vec![
                Child::Season(season(0)),
                Child::Album(Box::new(entry(MediaKind::Album, "x"))),
                Child::Season(season(1)),
            ],
            facts: TitleFacts::default(),
        };
        let numbers: Vec<_> = details.seasons().map(|s| s.number).collect();
        assert_eq!(numbers, [0, 1]);
    }
}
