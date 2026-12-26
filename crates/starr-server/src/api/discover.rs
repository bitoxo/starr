//! Discover, search and title details for members.
//!
//! Only categories the member is entitled to appear, and only those that
//! are switched on with a saved relevance on their default catalog can be
//! browsed. Lists use that relevance; search does not. Every title
//! carries the member's view of its status: available, requested (by
//! anyone, never by whom) or new. Images are file names for Starr's
//! proxy, and "open in" links point at the consume services' public URLs.
//!
//! Catalog calls run here with the web key through the cached catalog
//! adapter of each category's default catalog: TMDB for movies and series,
//! `MusicBrainz` for music. Music has no request flow yet, so its titles
//! always show as new; its details live in `music.rs`.

use std::collections::{BTreeMap, BTreeSet};

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use starr_core::adapters::{AdapterDescriptor, AdapterError};
use starr_core::catalog::{
    Catalog, CatalogEntry, CatalogRef, Child, GenreRef, ListFilter, ListKind, ListQuery, MediaKind,
    Page, ReleaseType, Relevance, SearchQuery, Trailer,
};
use starr_core::categories::{catalog_kinds, is_private};
use starr_core::members::Category;
use starr_core::requests::DownloadStage;
use starr_worker::catalog::AnyCatalog;
use utoipa::{IntoParams, ToSchema};

use super::artist_pictures::ArtistPictures;
use super::catalog::{
    MediaKindDto, ProviderDto, ReleaseTypeDto, SecondaryTypeDto, adapter_error, file_name,
    open_catalog,
};
use super::common::{CategoryDto, OpenInLink, OwnUserIds, open_in_links};
use super::error::{ApiError, ErrorBody};
use super::journey::{MemberRequests, UnitJourney};
use super::requests::{
    AvailabilityDto, DownloadStageDto, MemberTitleStatus, Record, arriving_in, category_of,
    is_deezer, member_title_status, read_ref, record_title, source_target, title_ref,
    title_ref_or_404,
};
use super::title_facts::{
    Attribution, CARD_GENRES, CastDto, CertificationDto, CrewDto, EpisodeDto, GenreNames,
    NextEpisodeDto, TitleExtras, WatchProviderDto, certification, digital_release, genre_names,
    provider_region, release_region, short_overview,
};
use crate::AppState;
use crate::auth::MemberSession;

/// Longest search text accepted.
pub(super) const SEARCH_MAX_CHARS: usize = 200;

/// A browse list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = DiscoverList)]
pub enum ListKindDto {
    Trending,
    Popular,
    Upcoming,
    OnServices,
    TopRated,
    FreshReleases,
    /// Music with Deezer as a catalog: Deezer's album charts, read live
    /// on every view and never stored; one page.
    Charts,
}

impl ListKindDto {
    /// The API name of `list`; `None` for the adult lane `new`, which has
    /// no API before the adult catalog.
    const fn of(list: ListKind) -> Option<Self> {
        match list {
            ListKind::Trending => Some(Self::Trending),
            ListKind::Popular => Some(Self::Popular),
            ListKind::Upcoming => Some(Self::Upcoming),
            ListKind::OnServices => Some(Self::OnServices),
            ListKind::TopRated => Some(Self::TopRated),
            ListKind::FreshReleases => Some(Self::FreshReleases),
            ListKind::New | ListKind::OnTheAir => None,
        }
    }
}

/// The kind a category's Discover lanes show: albums for music (artists
/// are found by search and through their albums), podcasts for podcasts.
pub(crate) const fn lane_kind(category: Category) -> Option<MediaKind> {
    match category {
        Category::Movies => Some(MediaKind::Movie),
        Category::Series => Some(MediaKind::Series),
        Category::Music => Some(MediaKind::Album),
        Category::Podcasts => Some(MediaKind::Podcast),
        Category::Adult | Category::Audiobooks => None,
    }
}

/// A category the member may request in.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverCategory {
    category: CategoryDto,
    kind: MediaKindDto,
    /// The admin switched the category on. Switched on but not
    /// `discover_ready`: members are told it isn't available right now
    /// (detail views answer 409 `discover.not_ready`); switched off: it is
    /// not offered at all.
    enabled: bool,
    /// Switched on with a saved relevance; otherwise nothing can be
    /// browsed or searched here yet.
    discover_ready: bool,
    /// The category's source is set up, so requests can be made.
    requestable: bool,
    /// The lists that can show something with this relevance, in display
    /// order ("On your services" needs providers).
    lists: Vec<ListKindDto>,
    /// The provider switcher of the category page: the relevance's
    /// providers first, then the region's next ones in its display
    /// order, at most 12; empty without a provider region or for
    /// catalogs without providers.
    providers: Vec<ProviderDto>,
    /// Genre tiles and the grid's genre filter: TMDB genres of the kind
    /// without the excluded ones; for music the fixed list of broad
    /// `MusicBrainz` genres.
    genres: Vec<DiscoverGenre>,
    /// Credits for what is shown here (`JustWatch` for providers,
    /// `MusicBrainz` for genres with their licence).
    attributions: Vec<Attribution>,
    /// Music: the release types the admin offers, those an artist page
    /// shows by default and a follow asks for (album and EP unless the
    /// admin chose others; every type when the admin chose none). Empty
    /// for other categories and while the category cannot be browsed.
    release_types: Vec<ReleaseTypeDto>,
}

/// A genre to browse by: `id` is the `genre` parameter of a list.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverGenre {
    /// TMDB: the numeric genre id; music: the `MusicBrainz` genre name.
    id: String,
    name: String,
}

/// One title of the Discover hero (A4): a card with a backdrop and its
/// rank in its category's Trending list.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Highlight {
    /// 1-based rank in the category's Trending list (after relevance).
    rank: u32,
    category: CategoryDto,
    #[serde(flatten)]
    title: TitleCard,
}

/// A title in a list or search result, with the member's view of it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TitleCard {
    kind: MediaKindDto,
    /// The title's id in the category's catalog (TMDB for movies and
    /// series); with `kind` it addresses the title everywhere.
    id: String,
    title: String,
    year: Option<i32>,
    /// Image reference for the proxy: a TMDB file for
    /// `/api/v1/images/tmdb/{size}/{ref}` (movies, series) or a release
    /// group MBID for `/api/v1/images/caa/{size}/{ref}` (albums), or an
    /// artwork reference for `/api/v1/images/itunes/{size}/{ref}`
    /// (podcasts). Albums without a cover answer 404 there. Artists: their
    /// picture as on their page (Deezer's as `deezer:<ref>` where Deezer
    /// is on and maps them, else the newest album's cover where known).
    poster: Option<String>,
    /// Albums: the artist credit (e.g. `A & B`); podcasts: the author.
    artist: Option<String>,
    /// Albums: album, EP, single, ...
    release_type: Option<ReleaseTypeDto>,
    status: AvailabilityDto,
    /// The member has an open request for (part of) it.
    requested_by_me: bool,
    /// The journeys of the member's open requests for it, per unit (movie,
    /// or season); empty without one.
    journeys: Vec<UnitJourney>,
    /// Backdrop file for the image proxy (movies, series).
    backdrop: Option<String>,
    /// At most 200 characters, cut at a word.
    overview: Option<String>,
    /// Genre names, at most three.
    genres: Vec<String>,
    /// Catalog rating 0–10.
    rating: Option<f32>,
    /// The exact release (movies) or first air date (series), e.g. for
    /// Upcoming.
    release_date: Option<NaiveDate>,
    /// Albums: `releaseDate` is known only to the month or the year (and
    /// given as its first day); absent for a full date.
    #[serde(skip_serializing_if = "Option::is_none")]
    release_date_precision: Option<DatePrecisionDto>,
    /// Albums: live, compilation, ... as the list or search has them;
    /// absent when there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    secondary_types: Vec<SecondaryTypeDto>,
    /// Podcasts: episodes the directory counts, if it says (search only,
    /// not charts).
    episode_count: Option<u32>,
    /// Podcasts: the directory marks it explicit; absent otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    explicit: bool,
    /// Labels: `MusicBrainz`'s type name as it spells it (`Original
    /// Production`, `Imprint`, ...); `year` is the founding year.
    label_type: Option<String>,
    /// Labels: ISO 3166-1 code (or `XW` for worldwide).
    country: Option<String>,
    /// Labels: the last year active, once it ended.
    dissolved: Option<i32>,
    /// Labels: it ended, also where no year is known; absent otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    ended: bool,
}

impl TitleCard {
    pub(super) fn id(&self) -> &str {
        &self.id
    }

    /// Whether the member has all of it in the library.
    pub(super) fn is_available(&self) -> bool {
        matches!(self.status, AvailabilityDto::Available)
    }
}

/// How much of a partial release date is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = DatePrecision)]
pub enum DatePrecisionDto {
    Month,
    Year,
}

impl DatePrecisionDto {
    /// `None` for a full date.
    pub(crate) fn of(precision: starr_core::catalog::DatePrecision) -> Option<Self> {
        match precision {
            starr_core::catalog::DatePrecision::Day => None,
            starr_core::catalog::DatePrecision::Month => Some(Self::Month),
            starr_core::catalog::DatePrecision::Year => Some(Self::Year),
        }
    }
}

/// One page of titles; `next` is the page to ask for next, absent at the
/// end.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TitlePage {
    items: Vec<TitleCard>,
    next: Option<u32>,
    /// Music's charts: the country they are of (ISO 3166-1 alpha-2, e.g.
    /// `CH`), the one the server's internet connection is in; absent when
    /// unknown and on every other list.
    #[serde(skip_serializing_if = "Option::is_none")]
    country: Option<String>,
    /// Music's `from_your_artists`: some followed artist was not read yet
    /// (just followed, or followed before an upgrade), so the lane may
    /// still fill; absent otherwise and on every other list.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    catching_up: bool,
}

/// One page of search results; `next` is the page to ask for next, absent
/// at the end. `unavailable` lists the categories whose catalog could not
/// be searched while others answered (empty when every catalog answered).
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchPage {
    items: Vec<TitleCard>,
    next: Option<u32>,
    unavailable: Vec<CategoryDto>,
}

/// A season with the member's view of it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SeasonDetails {
    number: u32,
    name: String,
    episode_count: u32,
    air_date: Option<NaiveDate>,
    /// Season 0 (specials).
    special: bool,
    status: AvailabilityDto,
    requested_by_me: bool,
    /// Requested and downloading: importing, or arriving in the media
    /// server (the title's `arrivingIn` names it).
    stage: Option<DownloadStageDto>,
}

/// A title's trailer on `YouTube`.
#[derive(Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrailerDto {
    /// The video's key: letters, digits, `-` and `_` only.
    key: String,
    /// The video's page on `YouTube`.
    url: String,
    /// An admin lets trailers play in the detail view; otherwise it is a
    /// link.
    plays_here: bool,
}

/// Everything the detail view shows.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TitleDetails {
    kind: MediaKindDto,
    /// The title's id in the category's catalog.
    id: String,
    category: CategoryDto,
    title: String,
    original_title: String,
    year: Option<i32>,
    overview: String,
    poster: Option<String>,
    /// Backdrop file for the image proxy.
    backdrop: Option<String>,
    genres: Vec<String>,
    /// TMDB rating 0–10.
    rating: Option<f32>,
    vote_count: u64,
    /// The trailer in the content language, else an English one.
    trailer: Option<TrailerDto>,
    status: AvailabilityDto,
    requested_by_me: bool,
    /// Movies: requested and downloading, importing or arriving in the
    /// media server. Series carry it per season.
    stage: Option<DownloadStageDto>,
    /// A movie or season arriving: the media server(s) it will show up in.
    arriving_in: Option<String>,
    /// The journeys of the member's open requests for it, per unit (movie,
    /// or season; a season's chip shows its unit); empty without one.
    journeys: Vec<UnitJourney>,
    /// Series only, specials included.
    seasons: Vec<SeasonDetails>,
    open_in: Vec<OpenInLink>,
    /// Requests can be made in the category right now.
    requestable: bool,
    /// Movies: primary release; series: first air date.
    release_date: Option<NaiveDate>,
    /// Movies: the digital release in the category's release region,
    /// else the earliest one.
    digital_release_date: Option<NaiveDate>,
    /// Movies: running time; series: a typical episode's, if TMDB lists
    /// one.
    runtime_minutes: Option<u32>,
    /// The age rating in the category's release region (else its provider
    /// region).
    certification: Option<CertificationDto>,
    tagline: Option<String>,
    /// Series: TMDB's status (`Returning Series`, `Ended`, `Canceled`, …).
    series_status: Option<String>,
    /// Series: seasons in all.
    season_count: Option<u32>,
    next_episode: Option<NextEpisodeDto>,
    networks: Vec<String>,
    /// Top 12 billed.
    cast: Vec<CastDto>,
    /// Directors or creators, then writers.
    crew: Vec<CrewDto>,
    /// Offers in the category's provider region, in TMDB's order.
    watch_providers: Vec<WatchProviderDto>,
    details: TitleExtras,
    /// Credits for what is shown (`JustWatch` with providers).
    attributions: Vec<Attribution>,
}

/// The episodes of one season.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SeasonEpisodes {
    number: u32,
    name: String,
    overview: String,
    air_date: Option<NaiveDate>,
    episodes: Vec<EpisodeDto>,
}

/// How a "See all" grid is sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = DiscoverSort)]
pub enum SortDto {
    Popularity,
    /// Vote average, with the minimum votes of "Top rated".
    Rating,
    /// Newest first, released up to today.
    ReleaseDate,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub struct ListParams {
    /// 1-based page from `next` (default 1).
    page: Option<u32>,
    /// A watch provider id (`DiscoverCategory.providers`): the list of
    /// `on_provider`, or a filter of the discover lists ("On \<provider\>"
    /// in the provider region; TMDB catalogs only, not on `trending` or
    /// `on_the_air`: 422 `validation.provider`).
    provider: Option<u64>,
    /// A genre id (`DiscoverCategory.genres`): the list of `genre`, or a
    /// filter. Music: the genre lanes (`list=genre`) only.
    genre: Option<String>,
    /// `popularity`, `rating` or `release_date`: lists `popular`,
    /// `top_rated`, `on_provider` and `genre` of TMDB catalogs only.
    #[param(inline)]
    sort: Option<SortDto>,
    /// Leave out what is available to the member (a page may then hold
    /// fewer titles; `next` stays).
    #[serde(default)]
    hide_owned: bool,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct HighlightsQuery {
    /// One category's top 10 (`movies`, `series`); absent: movies and
    /// series mixed.
    category: Option<String>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchParams {
    /// What to look for (at most 200 characters).
    query: String,
    /// 1-based page from `next` (default 1).
    page: Option<u32>,
}

/// A category's default catalog when Discover is ready there: the
/// instance, its saved relevance and its adapter's descriptor (which lists
/// it serves). For music, whose two catalogs go by priority (the default
/// is priority 1), the catalog is `MusicBrainz` whenever it is one (lanes,
/// genres and labels exist only there), else Deezer; the relevance is
/// priority 1's.
pub(crate) struct BrowsableCatalog {
    pub(crate) instance_id: i64,
    pub(crate) relevance: Relevance,
    pub(crate) descriptor: &'static AdapterDescriptor,
    /// Music only: Deezer is priority 1, so search and album and artist
    /// pages read Deezer first. With `descriptor` Deezer's, Deezer is the
    /// only music catalog.
    pub(crate) deezer_first: bool,
    /// Music only: Deezer's instance when it is one of music's catalogs
    /// (whatever its priority), so Discover has Deezer's charts.
    pub(crate) charts: Option<i64>,
}

impl BrowsableCatalog {
    /// Music with Deezer as its only catalog: `MusicBrainz` is asked by
    /// lookup only, for MBIDs (no search, labels, lanes or genres).
    pub(crate) fn deezer_alone(&self) -> bool {
        self.descriptor.type_id == starr_adapter_deezer::DESCRIPTOR.type_id
    }
}

/// A category as the member sees it.
struct MemberCategory {
    category: Category,
    kind: MediaKindDto,
    /// The admin switched the category on.
    switched_on: bool,
    catalog: Option<BrowsableCatalog>,
}

/// The categories with a catalog `member_id` is entitled to, in display
/// order. Never the private category: global Discover and search do not
/// touch its catalog at all, so its latency or errors cannot be observed
/// outside its own area.
async fn member_categories(
    state: &AppState,
    member_id: i64,
) -> Result<Vec<MemberCategory>, ApiError> {
    let entitled = state.db.entitlements(member_id).await?;
    let enabled = state.db.list_categories().await?;
    let mut out = Vec::new();
    for category in Category::ALL {
        if is_private(category) {
            continue;
        }
        let Some(kind) = lane_kind(category).and_then(MediaKindDto::of) else {
            continue;
        };
        if !entitled.iter().any(|e| e.category == category && e.enabled) {
            continue;
        }
        let switched_on = enabled.iter().any(|c| c.category == category && c.enabled);
        // Music needs a MusicBrainz service; without one members see music
        // as switched on but not ready (no service named).
        let ready = switched_on
            && !(category == Category::Music
                && super::categories::lacks_musicbrainz(state).await?);
        let catalog = match state.db.default_catalog(category).await? {
            Some(role) if ready => {
                let deezer_first = role.adapter_type == starr_adapter_deezer::DESCRIPTOR.type_id;
                // Deezer first: MusicBrainz, when it is a catalog too.
                let musicbrainz = if deezer_first {
                    super::categories::music_catalog(
                        state,
                        starr_adapter_musicbrainz::DESCRIPTOR.type_id,
                    )
                    .await?
                } else {
                    None
                };
                let charts = if deezer_first {
                    Some(role.service_instance_id)
                } else if category == Category::Music {
                    super::categories::music_catalog(
                        state,
                        starr_adapter_deezer::DESCRIPTOR.type_id,
                    )
                    .await?
                    .map(|deezer| deezer.service_instance_id)
                } else {
                    None
                };
                let browsed = musicbrainz.as_ref().unwrap_or(&role);
                // An adapter this build does not know (rolled back after a
                // newer one) cannot be browsed.
                let descriptor = starr_worker::adapters::descriptor(&browsed.adapter_type);
                match (role.relevance()?, descriptor) {
                    (Some(relevance), Some(descriptor)) => Some(BrowsableCatalog {
                        instance_id: browsed.service_instance_id,
                        relevance,
                        descriptor,
                        deezer_first,
                        charts,
                    }),
                    _ => None,
                }
            }
            _ => None,
        };
        out.push(MemberCategory {
            category,
            kind,
            switched_on,
            catalog,
        });
    }
    Ok(out)
}

/// The default catalog of `category`, if the member may browse it. A
/// category the member is entitled to and the admin switched on, but that
/// is not ready (no saved relevance, music without a `MusicBrainz`
/// service), is `discover.not_ready`, so members can be told it isn't
/// available right now; anything else is `discover.unavailable`.
pub(crate) async fn browsable(
    state: &AppState,
    member_id: i64,
    category: Category,
) -> Result<BrowsableCatalog, ApiError> {
    match member_categories(state, member_id)
        .await?
        .into_iter()
        .find(|c| c.category == category)
    {
        Some(MemberCategory {
            catalog: Some(catalog),
            ..
        }) => Ok(catalog),
        Some(MemberCategory {
            switched_on: true, ..
        }) => Err(ApiError::Conflict("discover.not_ready")),
        _ => Err(ApiError::NotFound("discover.unavailable")),
    }
}

/// The lists a catalog serves that can show something with this relevance,
/// in the catalog's order ("On your services" needs providers), then
/// Deezer's charts for music with Deezer.
fn lists_for(catalog: &BrowsableCatalog) -> Vec<ListKindDto> {
    let relevance = &catalog.relevance;
    let mut lists: Vec<ListKindDto> = catalog
        .descriptor
        .lists
        .iter()
        .copied()
        .filter(|l| {
            *l != ListKind::OnServices
                || (relevance.provider_region.is_some() && !relevance.providers.is_empty())
        })
        .filter_map(ListKindDto::of)
        .collect();
    if catalog.charts.is_some() {
        lists.push(ListKindDto::Charts);
    }
    lists
}

/// Pages the catalog serves (TMDB stops at 500).
const MAX_PAGE: u32 = 500;

fn page_of(page: Option<u32>) -> Result<u32, ApiError> {
    match page.unwrap_or(1) {
        n @ 1..=MAX_PAGE => Ok(n),
        _ => Err(ApiError::Validation("validation.page")),
    }
}

fn parse_list(catalog: &BrowsableCatalog, raw: &str) -> Result<ListKind, ApiError> {
    catalog
        .descriptor
        .lists
        .iter()
        .copied()
        .find(|l| l.as_str() == raw)
        .ok_or(ApiError::NotFound("discover.unknown_list"))
}

/// Cards for catalog entries, each with the member's status; genre names
/// from `genres`.
pub(super) async fn cards(
    state: &AppState,
    member_id: i64,
    entries: Vec<CatalogEntry>,
    genres: &GenreNames,
) -> Result<Vec<TitleCard>, ApiError> {
    let mine = MemberRequests::load(state, member_id, None).await?;
    let entries = with_recorded_feeds(state, entries).await?;
    let entries = with_artist_pictures(state, entries).await?;
    let in_library = podcasts_in_library(state, &entries).await?;
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        if entry.item.kind == MediaKind::Podcast {
            out.extend(podcast_card(state, member_id, &mine, entry, &in_library).await?);
            continue;
        }
        if let Some(card) = card(state, member_id, &mine, entry, genres).await? {
            out.push(card);
        }
    }
    Ok(out)
}

/// Artists get their one picture (`artist_pictures`): Deezer's where it
/// is a music catalog and they are mapped, else what the catalog sent or,
/// without one, the newest album's cover Starr stored for them (an
/// artist search names no albums). Two reads for all artists.
async fn with_artist_pictures(
    state: &AppState,
    mut entries: Vec<CatalogEntry>,
) -> Result<Vec<CatalogEntry>, ApiError> {
    let artists: Vec<uuid::Uuid> = entries
        .iter()
        .filter(|e| e.item.kind == MediaKind::Artist)
        .filter_map(|e| uuid::Uuid::parse_str(&e.item.id).ok())
        .collect();
    if artists.is_empty() {
        return Ok(entries);
    }
    let pictures = ArtistPictures::load(state, &artists).await?;
    let mut stored = state.db.artist_pictures(&artists).await?;
    for entry in entries
        .iter_mut()
        .filter(|e| e.item.kind == MediaKind::Artist)
    {
        let known = uuid::Uuid::parse_str(&entry.item.id)
            .ok()
            .and_then(|mbid| stored.remove(&mbid));
        let fallback = entry.poster.take().or(known);
        entry.poster = pictures.picture(&entry.item.id, fallback);
    }
    Ok(entries)
}

/// Podcasts without a feed (chart entries) get the feed recorded for their
/// iTunes id, so a podcast Audiobookshelf knows by its feed only is in the
/// library on its card as on its page, once its page was opened.
async fn with_recorded_feeds(
    state: &AppState,
    mut entries: Vec<CatalogEntry>,
) -> Result<Vec<CatalogEntry>, ApiError> {
    let without: Vec<u64> = entries
        .iter()
        .filter(|e| e.item.kind == MediaKind::Podcast)
        .filter(|e| e.podcast.as_ref().is_none_or(|p| p.feed_hash.is_none()))
        .filter_map(|e| e.item.id.parse().ok())
        .collect();
    if without.is_empty() {
        return Ok(entries);
    }
    let mut feeds = state.db.podcast_feeds(&without).await?;
    for entry in &mut entries {
        if let Some(feed) = entry.item.id.parse().ok().and_then(|id| feeds.remove(&id)) {
            entry.podcast.get_or_insert_with(Default::default).feed_hash = Some(feed);
        }
    }
    Ok(entries)
}

/// The inventory keys of the podcasts among `entries` that are in a
/// podcasts library (Audiobookshelf), in one query.
async fn podcasts_in_library(
    state: &AppState,
    entries: &[CatalogEntry],
) -> Result<BTreeSet<String>, ApiError> {
    let keys: Vec<String> = entries
        .iter()
        .filter(|e| e.item.kind == MediaKind::Podcast)
        .flat_map(podcast_keys)
        .collect();
    Ok(state.db.podcasts_present(&keys).await?)
}

/// The inventory keys of a podcast entry: its iTunes id, and its feed's
/// hash when the directory named the feed.
pub(crate) fn podcast_keys(entry: &CatalogEntry) -> Vec<String> {
    starr_db::inventory::podcast_keys(
        entry.item.id.parse().ok(),
        entry.podcast.as_ref().and_then(|p| p.feed_hash.as_deref()),
    )
}

/// The card of a podcast: available when it is in a podcasts library
/// (unless Starr turned off its auto-download), else the member's status
/// (requested, ready to listen) and journeys; `None` for an id without an
/// API.
async fn podcast_card(
    state: &AppState,
    member_id: i64,
    mine: &MemberRequests,
    entry: CatalogEntry,
    in_library: &BTreeSet<String>,
) -> Result<Option<TitleCard>, ApiError> {
    let Some(title) = title_ref(MediaKind::Podcast, &entry.item.id) else {
        return Ok(None);
    };
    let available = podcast_keys(&entry).iter().any(|k| in_library.contains(k));
    let found = member_title_status(state, member_id, &title).await?;
    let status = if available && !found.fetch_stopped {
        starr_core::requests::Availability::Available
    } else {
        found.status
    };
    let journeys = mine.title(MediaKindDto::Podcast, &title.id);
    let podcast = entry.podcast.unwrap_or_default();
    Ok(Some(TitleCard {
        kind: MediaKindDto::Podcast,
        id: title.id,
        title: entry.title,
        year: entry.release_date.map(|d| d.year()),
        poster: file_name(entry.poster),
        artist: Some(podcast.author).filter(|a| !a.is_empty()),
        release_type: None,
        status: status.into(),
        requested_by_me: found.requested_by_me,
        journeys,
        backdrop: None,
        overview: None,
        genres: podcast.genres.into_iter().take(CARD_GENRES).collect(),
        rating: None,
        release_date: entry.release_date,
        release_date_precision: None,
        secondary_types: Vec::new(),
        episode_count: podcast.episode_count,
        explicit: podcast.explicit,
        label_type: None,
        country: None,
        dissolved: None,
        ended: false,
    }))
}

/// The card of one entry; `None` for kinds and ids without an API.
async fn card(
    state: &AppState,
    member_id: i64,
    mine: &MemberRequests,
    entry: CatalogEntry,
    genres: &GenreNames,
) -> Result<Option<TitleCard>, ApiError> {
    let Some(title) = read_ref(entry.item.kind, &entry.item.id) else {
        return Ok(None);
    };
    let Some(kind) = MediaKindDto::of(title.kind) else {
        return Ok(None);
    };
    // An album's track count as the list read it (Deezer's search and
    // charts have it, `MusicBrainz`'s lists do not).
    let tracks = entry.album.as_ref().and_then(|a| a.track_count);
    let release_date_precision = entry
        .album
        .as_ref()
        .and_then(|a| DatePrecisionDto::of(a.date_precision));
    let (artist, release_type, secondary_types) = match entry.album {
        Some(album) => (
            Some(album.artist_credit),
            album.primary_type.map(ReleaseTypeDto::from),
            album
                .secondary_types
                .into_iter()
                .map(SecondaryTypeDto::from)
                .collect(),
        ),
        None => (None, None, Vec::new()),
    };
    let label = entry.label.unwrap_or_default();
    // A Deezer title is shown only: nobody requested it by that id.
    let (status, requested_by_me) = if is_deezer(&title) {
        (AvailabilityDto::New, false)
    } else {
        let found = if title.kind == MediaKind::Album {
            super::music::album_status(state, member_id, &title, tracks).await?
        } else {
            member_title_status(state, member_id, &title).await?
        };
        (found.status.into(), found.requested_by_me)
    };
    // An album's journey is that of its item in the artist's request.
    let journeys = match uuid::Uuid::parse_str(&title.id) {
        Ok(release_group) if title.kind == MediaKind::Album => mine.album(release_group),
        _ => mine.title(kind, &title.id),
    };
    let genre_names = entry
        .genre_ids
        .iter()
        .filter_map(|id| genres.get(&(title.kind, *id)).cloned())
        .take(CARD_GENRES)
        .collect();
    Ok(Some(TitleCard {
        kind,
        journeys,
        id: title.id,
        title: entry.title,
        year: entry.release_date.map(|d| d.year()),
        poster: file_name(entry.poster),
        artist,
        release_type,
        status,
        requested_by_me,
        backdrop: file_name(entry.backdrop),
        overview: short_overview(&entry.overview),
        genres: genre_names,
        rating: entry.rating,
        release_date: entry.release_date,
        release_date_precision,
        secondary_types,
        episode_count: None,
        explicit: false,
        label_type: label.label_type,
        country: label.country,
        dissolved: label.dissolved,
        ended: label.ended,
    }))
}

/// The category page data of a browsable category: its provider
/// switcher, its genres and their credits. A catalog that cannot answer
/// leaves them empty (Discover itself still works).
async fn page_data(
    state: &AppState,
    category: Category,
    catalog: &BrowsableCatalog,
) -> (Vec<ProviderDto>, Vec<DiscoverGenre>, Vec<Attribution>) {
    let mut attributions = Vec::new();
    // The podcast directory: no genres or providers to browse by.
    if catalog.descriptor.type_id == starr_adapter_itunes::DESCRIPTOR.type_id {
        attributions.push(Attribution::apple_podcasts());
        return (Vec::new(), Vec::new(), attributions);
    }
    // Deezer-only music: no genre lanes (they are MusicBrainz searches).
    if catalog.descriptor.type_id == starr_adapter_deezer::DESCRIPTOR.type_id {
        return (Vec::new(), Vec::new(), attributions);
    }
    if catalog.descriptor.type_id == starr_adapter_musicbrainz::DESCRIPTOR.type_id {
        attributions.push(Attribution::musicbrainz_genres());
        let genres = starr_adapter_musicbrainz::GENRES
            .iter()
            .map(|(id, name)| DiscoverGenre {
                id: (*id).to_owned(),
                name: (*name).to_owned(),
            })
            .collect();
        return (Vec::new(), genres, attributions);
    }
    let Some(kind) = lane_kind(category) else {
        return (Vec::new(), Vec::new(), attributions);
    };
    let Ok(opened) = open_catalog(state, catalog.instance_id).await else {
        return (Vec::new(), Vec::new(), attributions);
    };
    let relevance = &catalog.relevance;
    // Both cached for a day at least; asked side by side.
    let region_providers = async {
        match provider_region(relevance) {
            Some(region) => Some(opened.providers(kind, region).await),
            None => None,
        }
    };
    let (config, region_providers) = tokio::join!(opened.configuration(), region_providers);
    let genres = match config {
        Ok(config) => config
            .genres
            .into_iter()
            .filter(|g| g.kind == kind && !relevance.excluded_genres.contains(&g.id))
            .map(|g| DiscoverGenre {
                id: g.id.to_string(),
                name: g.name,
            })
            .collect(),
        Err(err) => {
            tracing::warn!(error = %err, "catalog genres unavailable");
            Vec::new()
        }
    };
    let providers = match region_providers {
        Some(Ok(all)) => switcher(relevance, all),
        Some(Err(err)) => {
            tracing::warn!(error = %err, "catalog providers unavailable");
            Vec::new()
        }
        None => Vec::new(),
    };
    if !providers.is_empty() {
        attributions.push(Attribution::justwatch());
    }
    (providers, genres, attributions)
}

/// Providers in the switcher.
const SWITCHER_PROVIDERS: usize = 12;

/// The relevance's providers first (in their order), then the region's
/// others in its display order, at most [`SWITCHER_PROVIDERS`].
fn switcher(
    relevance: &Relevance,
    region: Vec<starr_core::catalog::WatchProvider>,
) -> Vec<ProviderDto> {
    let (mut configured, rest): (Vec<_>, Vec<_>) = region
        .into_iter()
        .partition(|p| relevance.providers.contains(&p.id));
    configured.sort_by_key(|p| relevance.providers.iter().position(|id| *id == p.id));
    configured
        .into_iter()
        .chain(rest)
        .take(SWITCHER_PROVIDERS)
        .map(|p| ProviderDto {
            id: p.id,
            name: p.name,
            logo: file_name(p.logo),
        })
        .collect()
}

/// The member's categories and whether each can be browsed.
#[utoipa::path(get, path = "/api/v1/discover", tag = "discover",
    responses(
        (status = 200, body = Vec<DiscoverCategory>, description = "Empty when the member is entitled to nothing"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn discover_categories(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<Vec<DiscoverCategory>>, ApiError> {
    let mut out = Vec::new();
    for c in member_categories(&state, session.subject.id).await? {
        let requestable = c.catalog.is_some() && source_target(&state, c.category).await?.is_some();
        let (providers, genres, attributions) = match &c.catalog {
            Some(catalog) => page_data(&state, c.category, catalog).await,
            None => (Vec::new(), Vec::new(), Vec::new()),
        };
        out.push(DiscoverCategory {
            category: c.category.into(),
            kind: c.kind,
            enabled: c.switched_on,
            discover_ready: c.catalog.is_some(),
            requestable,
            lists: c.catalog.as_ref().map_or_default(lists_for),
            providers,
            genres,
            attributions,
            release_types: c
                .catalog
                .as_ref()
                .map_or_default(|catalog| offered_release_types(c.category, &catalog.relevance)),
        });
    }
    Ok(Json(out))
}

/// The release types music offers with `relevance` (none chosen: every
/// type); none for other categories.
fn offered_release_types(category: Category, relevance: &Relevance) -> Vec<ReleaseTypeDto> {
    if category != Category::Music {
        return Vec::new();
    }
    let types = if relevance.release_types.is_empty() {
        ReleaseType::ALL.as_slice()
    } else {
        relevance.release_types.as_slice()
    };
    types.iter().copied().map(Into::into).collect()
}

/// One page of a browse list of a category, filtered by its
/// relevance. Endless scrolling follows `next`.
#[utoipa::path(get, path = "/api/v1/discover/{category}/{list}", tag = "discover",
    params(
        ("category" = String, Path, description = "Category (`movies`, `series`, `music`)"),
        ("list" = String, Path, description = "A lane of the category (`DiscoverCategory.lists`): TMDB `trending`, `popular`, `upcoming`, `on_services`, `top_rated`; MusicBrainz `trending`, `fresh_releases`, `popular`; with Deezer as a music catalog `charts` (read live, one page, no filters, the music relevance applies as Deezer's record types and genres tell, and albums Deezer files under no genre are left out; empty while Deezer fails; `country` names the country they are of). Music's `from_your_artists`: the newest albums of the member's followed artists (one page, no filters, read from what the worker kept; no catalog is asked; `catchingUp` while some followed artist was not read yet). Category page lists: `on_provider` (needs `provider`), `genre` (needs `genre`; music: the genre lanes, one page, refreshed in the background), and for series `on_the_air`"),
        ListParams,
    ),
    responses(
        (status = 200, body = TitlePage),
        (status = 404, body = ErrorBody, description = "`discover.unavailable` (not entitled, or switched off), `discover.unknown_list`"),
        (status = 409, body = ErrorBody, description = "`discover.not_ready` (switched on, but Discover is not ready there)"),
        (status = 422, body = ErrorBody, description = "`validation.page` (1 to 500), `validation.provider` (missing for `on_provider`, or on `trending`/`on_the_air` or a non-TMDB catalog), `validation.genre`, `validation.sort`"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable`, `catalog.credentials_invalid`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn discover_list(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path((category, list)): Path<(String, String)>,
    Query(params): Query<ListParams>,
) -> Result<Json<TitlePage>, ApiError> {
    let category = Category::parse(&category).ok_or(ApiError::NotFound("discover.unavailable"))?;
    let page = page_of(params.page)?;
    let member_id = session.subject.id;
    let browsable = browsable(&state, member_id, category).await?;
    let kind = lane_kind(category).ok_or(ApiError::NotFound("discover.unavailable"))?;
    if list == FROM_YOUR_ARTISTS {
        if category != Category::Music {
            return Err(ApiError::NotFound("discover.unknown_list"));
        }
        return from_your_artists(&state, member_id, &browsable.relevance, page, &params)
            .await
            .map(Json);
    }
    if list == "charts" {
        let deezer = browsable
            .charts
            .ok_or(ApiError::NotFound("discover.unknown_list"))?;
        return charts(
            &state,
            member_id,
            deezer,
            &browsable.relevance,
            page,
            &params,
        )
        .await
        .map(Json);
    }
    let plan = plan_list(&browsable, kind, &list, &params)?;
    let catalog = open_catalog(&state, browsable.instance_id).await?;
    let language = state.db.content_language().await?.code;
    let found = match &plan.music_genre {
        // Genre lanes are read from the cache the worker fills; the web
        // process never spends its MusicBrainz budget on them.
        Some(genre) => match &catalog {
            AnyCatalog::MusicBrainz(mb) if page == 1 => {
                mb.cached_genre_lane(genre).await.unwrap_or_else(Page::end)
            }
            _ => Page::end(),
        },
        None => catalog
            .list(&ListQuery {
                kind,
                list: plan.list,
                page,
                language,
                relevance: &browsable.relevance,
                filter: plan.filter,
            })
            .await
            .map_err(|e| adapter_error(&e))?,
    };
    let mut entries = found.items;
    if let Some(genre) = plan.genre_after {
        entries.retain(|e| e.genre_ids.contains(&genre));
    }
    let names = genre_names(&catalog).await;
    let mut items = cards(&state, member_id, entries, &names).await?;
    if params.hide_owned {
        items.retain(|c| !matches!(c.status, AvailabilityDto::Available));
    }
    Ok(Json(TitlePage {
        items,
        next: found.next,
        country: None,
        catching_up: false,
    }))
}

/// Deezer's album charts as a lane (one page, no filters): read live and
/// kept nowhere, the albums `relevance` admits (release types and left-out
/// kinds, [`super::ChartKinds`]). Albums with a stored mapping are their
/// `MusicBrainz` cards; the others stay `deezer:` cards, and a
/// `MusicBrainz` URL lookup for them runs in the background (at most every
/// few minutes), so later views show more of them mapped. When Deezer
/// fails the lane is empty.
async fn charts(
    state: &AppState,
    member_id: i64,
    deezer: i64,
    relevance: &Relevance,
    page: u32,
    params: &ListParams,
) -> Result<TitlePage, ApiError> {
    if params.provider.is_some() {
        return Err(ApiError::Validation("validation.provider"));
    }
    if params.genre.is_some() {
        return Err(ApiError::Validation("validation.genre"));
    }
    if params.sort.is_some() {
        return Err(ApiError::Validation("validation.sort"));
    }
    let empty = || TitlePage {
        items: Vec::new(),
        next: None,
        country: None,
        catching_up: false,
    };
    if page > 1 {
        return Ok(empty());
    }
    // The charts follow the country of the asking IP: read which one it is
    // beside them (one more request, kept nowhere either), so the lane can
    // say so. Without it the lane has a neutral title.
    let (mut entries, country) = match open_catalog(state, deezer).await {
        Ok(AnyCatalog::Deezer(client)) => {
            match tokio::join!(client.chart_albums(), client.country()) {
                (Ok(entries), country) => (
                    state
                        .chart_kinds
                        .admitted(&client, deezer, &state.clock, relevance, entries),
                    country.unwrap_or_else(|err| {
                        tracing::debug!(error = %err, "the charts' country is unknown");
                        None
                    }),
                ),
                (Err(err), _) => {
                    tracing::warn!(error = %err, "Deezer's charts are unavailable");
                    return Ok(empty());
                }
            }
        }
        Ok(_) => return Ok(empty()),
        Err(err) => {
            tracing::warn!(error = ?err, "Deezer cannot be opened for its charts");
            return Ok(empty());
        }
    };
    starr_worker::deezer_mapping::swap_in_mbids(&state.db, &mut entries).await?;
    map_charts_later(state, &entries).await;
    let mut items = cards(state, member_id, entries, &GenreNames::default()).await?;
    if params.hide_owned {
        items.retain(|c| !matches!(c.status, AvailabilityDto::Available));
    }
    Ok(TitlePage {
        items,
        next: None,
        country,
        catching_up: false,
    })
}

/// The music lane of the member's followed artists' newest albums.
const FROM_YOUR_ARTISTS: &str = "from_your_artists";

/// Albums "New from your artists" shows at most.
const FROM_YOUR_ARTISTS_MAX: usize = 50;

/// "New from your artists" (one page, no filters): the albums of every
/// artist the member follows first released in the last 30 days, newest
/// first, then the announced ones, soonest first
/// (`follows::recent_albums`), of the release types a follow asks for
/// (`relevance`, read now, so a narrower choice applies at once), each
/// with its status. Read from what the worker kept
/// when it last read the artists (`follows.record` right after following,
/// `follows.check` daily): no catalog is asked while the page loads.
/// `catching_up` while some followed artist was not read yet.
async fn from_your_artists(
    state: &AppState,
    member_id: i64,
    relevance: &Relevance,
    page: u32,
    params: &ListParams,
) -> Result<TitlePage, ApiError> {
    if params.provider.is_some() {
        return Err(ApiError::Validation("validation.provider"));
    }
    if params.genre.is_some() {
        return Err(ApiError::Validation("validation.genre"));
    }
    if params.sort.is_some() {
        return Err(ApiError::Validation("validation.sort"));
    }
    if page > 1 {
        return Ok(TitlePage {
            items: Vec::new(),
            next: None,
            country: None,
            catching_up: false,
        });
    }
    let today = state.clock.now().date_naive();
    let since = starr_core::follows::recent_since(today);
    let entries: Vec<CatalogEntry> = state
        .db
        .followed_releases(member_id, since, today)
        .await?
        .into_iter()
        .filter(|r| relevance.admits_album(r.primary_type, &r.secondary_types))
        .take(FROM_YOUR_ARTISTS_MAX)
        .map(release_entry)
        .collect();
    let mut items = cards(state, member_id, entries, &GenreNames::default()).await?;
    if params.hide_owned {
        items.retain(|c| !matches!(c.status, AvailabilityDto::Available));
    }
    Ok(TitlePage {
        items,
        next: None,
        country: None,
        catching_up: state.db.catching_up_on_artists(member_id).await?,
    })
}

/// A kept release as the album entry its card is made of.
pub(crate) fn release_entry(release: starr_db::artist_releases::ArtistRelease) -> CatalogEntry {
    CatalogEntry {
        item: CatalogRef {
            kind: MediaKind::Album,
            id: release.release_group.hyphenated().to_string(),
        },
        original_title: release.title.clone(),
        title: release.title,
        original_language: String::new(),
        overview: String::new(),
        release_date: Some(release.release_date),
        poster: release.poster,
        backdrop: None,
        genre_ids: Vec::new(),
        rating: None,
        vote_count: 0,
        album: Some(starr_core::catalog::AlbumFacts {
            artist_credit: release.artist_credit,
            primary_type: release.primary_type,
            secondary_types: release.secondary_types,
            date_precision: release.date_precision,
            ..starr_core::catalog::AlbumFacts::default()
        }),
        scene: None,
        podcast: None,
        label: None,
    }
}

/// Map the charts' albums still under their Deezer id in the background
/// (one `MusicBrainz` URL lookup and a few release lookups), unless that
/// started a short while ago. Best effort.
async fn map_charts_later(state: &AppState, entries: &[CatalogEntry]) {
    let ids: Vec<u64> = entries
        .iter()
        .filter_map(|e| starr_adapter_deezer::parse_id(&e.item.id))
        .collect();
    if ids.is_empty() {
        return;
    }
    match super::music::music_records(state).await {
        Ok(super::music::MusicRecords {
            catalog: AnyCatalog::MusicBrainz(mb),
            ..
        }) => starr_worker::deezer_mapping::Resolver::chart_albums_later(
            &state.chart_mapping,
            state.db.clone(),
            mb,
            state.clock.now(),
            ids,
        ),
        Ok(_) => {}
        Err(err) => {
            tracing::debug!(error = ?err, "no MusicBrainz to map Deezer's charts");
        }
    }
}

/// What a list request asks the catalog for.
#[derive(Debug, PartialEq)]
struct ListPlan {
    list: ListKind,
    filter: Option<ListFilter>,
    /// A TMDB genre applied to the page here (with a provider filter,
    /// which takes the catalog's one filter).
    genre_after: Option<u64>,
    /// A music genre lane, read from the cache.
    music_genre: Option<String>,
}

/// Validate a list request against the category's catalog and turn its
/// list name, filters and sort into the catalog's list and filter.
fn plan_list(
    catalog: &BrowsableCatalog,
    kind: MediaKind,
    raw: &str,
    params: &ListParams,
) -> Result<ListPlan, ApiError> {
    let is_tmdb = catalog.descriptor.type_id == starr_adapter_tmdb::DESCRIPTOR.type_id;
    let is_music = catalog.descriptor.type_id == starr_adapter_musicbrainz::DESCRIPTOR.type_id;
    let unknown = || ApiError::NotFound("discover.unknown_list");
    if params.provider.is_some() && !is_tmdb {
        return Err(ApiError::Validation("validation.provider"));
    }
    let genre = match params.genre.as_deref() {
        None => None,
        Some(raw_genre) if is_tmdb => Some(GenreRef::Id(
            raw_genre
                .parse()
                .map_err(|_| ApiError::Validation("validation.genre"))?,
        )),
        Some(raw_genre)
            if is_music
                && starr_adapter_musicbrainz::GENRES
                    .iter()
                    .any(|(id, _)| *id == raw_genre) =>
        {
            Some(GenreRef::Name(raw_genre.to_owned()))
        }
        Some(_) => return Err(ApiError::Validation("validation.genre")),
    };
    let base = match raw {
        "on_provider" if is_tmdb => {
            if params.provider.is_none() {
                return Err(ApiError::Validation("validation.provider"));
            }
            ListKind::Popular
        }
        "genre" if is_tmdb || is_music => {
            if genre.is_none() {
                return Err(ApiError::Validation("validation.genre"));
            }
            ListKind::Popular
        }
        "on_the_air" if is_tmdb && kind == MediaKind::Series => ListKind::OnTheAir,
        "on_provider" | "genre" | "on_the_air" => return Err(unknown()),
        other => {
            let list = parse_list(catalog, other)?;
            if !ListKindDto::of(list).is_some_and(|l| lists_for(catalog).contains(&l)) {
                return Err(unknown());
            }
            list
        }
    };
    // Trending and "On the air" are TMDB's own lists without a provider
    // filter: refused rather than answered with an empty page.
    if params.provider.is_some() && matches!(base, ListKind::Trending | ListKind::OnTheAir) {
        return Err(ApiError::Validation("validation.provider"));
    }
    if is_music {
        // Music genres exist as lanes only.
        return match genre {
            Some(GenreRef::Name(name)) if raw == "genre" => Ok(ListPlan {
                list: base,
                filter: None,
                genre_after: None,
                music_genre: Some(name),
            }),
            Some(_) => Err(ApiError::Validation("validation.genre")),
            None if params.sort.is_some() => Err(ApiError::Validation("validation.sort")),
            None => Ok(ListPlan {
                list: base,
                filter: None,
                genre_after: None,
                music_genre: None,
            }),
        };
    }
    let list = match params.sort {
        None => base,
        Some(sort) if is_tmdb && matches!(base, ListKind::Popular | ListKind::TopRated) => {
            match sort {
                SortDto::Popularity => ListKind::Popular,
                SortDto::Rating => ListKind::TopRated,
                SortDto::ReleaseDate => ListKind::New,
            }
        }
        Some(_) => return Err(ApiError::Validation("validation.sort")),
    };
    let (filter, genre_after) = match (params.provider, genre) {
        (Some(provider), Some(GenreRef::Id(genre))) => {
            (Some(ListFilter::Provider(provider)), Some(genre))
        }
        (Some(provider), _) => (Some(ListFilter::Provider(provider)), None),
        (None, Some(genre)) => (Some(ListFilter::Genre(genre)), None),
        (None, None) => (None, None),
    };
    Ok(ListPlan {
        list,
        filter,
        genre_after,
        music_genre: None,
    })
}

/// The Discover hero (A4): up to ten titles with a backdrop from the
/// Trending lists of the member's movie and series categories,
/// interleaved by rank (or one category's top 10). Music is never in it
/// (no backdrops); composed from the cached Trending lists.
#[utoipa::path(get, path = "/api/v1/discover/highlights", tag = "discover",
    params(HighlightsQuery),
    responses(
        (status = 200, body = Vec<Highlight>, description = "Empty without a browsable movie or series category, and for `music`"),
        (status = 404, body = ErrorBody, description = "`discover.unavailable` (`category` not entitled, unknown, or switched off)"),
        (status = 409, body = ErrorBody, description = "`discover.not_ready` (switched on, but Discover is not ready there)"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable`, `catalog.credentials_invalid`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn discover_highlights(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Query(query): Query<HighlightsQuery>,
) -> Result<Json<Vec<Highlight>>, ApiError> {
    let member_id = session.subject.id;
    let wanted = match query.category.as_deref() {
        Some(raw) => {
            let category =
                Category::parse(raw).ok_or(ApiError::NotFound("discover.unavailable"))?;
            browsable(&state, member_id, category).await?;
            vec![category]
        }
        None => vec![Category::Movies, Category::Series],
    };
    // (rank, lane, category, entry) of every candidate, and each lane's
    // genre names.
    let mut ranked: Vec<(u32, usize, Category, CatalogEntry)> = Vec::new();
    let mut names: Vec<GenreNames> = Vec::new();
    let mut failure = None;
    for c in member_categories(&state, member_id).await? {
        let Some(catalog) = c.catalog else { continue };
        let Some(kind) = lane_kind(c.category).filter(|k| {
            wanted.contains(&c.category) && matches!(k, MediaKind::Movie | MediaKind::Series)
        }) else {
            continue;
        };
        // Mixed, one failing catalog leaves its titles out; the hero fails
        // only when every catalog failed (as search).
        let (opened, trending) = match trending_of(&state, &catalog, kind).await {
            Ok(found) => found,
            Err(err) if query.category.is_none() => {
                failure.get_or_insert(err);
                continue;
            }
            Err(err) => return Err(err),
        };
        let lane = names.len();
        ranked.extend(
            (1..)
                .zip(trending.items)
                .filter(|(_, e)| e.backdrop.is_some())
                .map(|(rank, e)| (rank, lane, c.category, e)),
        );
        names.push(genre_names(&opened).await);
    }
    if names.is_empty()
        && let Some(err) = failure
    {
        return Err(err);
    }
    interleave(&mut ranked);
    let no_names = GenreNames::new();
    let mine = MemberRequests::load(&state, member_id, None).await?;
    let mut out = Vec::new();
    for (rank, lane, category, entry) in ranked {
        if out.len() == HIGHLIGHTS {
            break;
        }
        if let Some(title) = card(
            &state,
            member_id,
            &mine,
            entry,
            names.get(lane).unwrap_or(&no_names),
        )
        .await?
        {
            out.push(Highlight {
                rank,
                category: category.into(),
                title,
            });
        }
    }
    Ok(Json(out))
}

/// Titles in the hero.
const HIGHLIGHTS: usize = 10;

/// The first Trending page of a category's catalog, with the opened
/// catalog.
async fn trending_of(
    state: &AppState,
    catalog: &BrowsableCatalog,
    kind: MediaKind,
) -> Result<(AnyCatalog, Page<CatalogEntry>), ApiError> {
    let opened = open_catalog(state, catalog.instance_id).await?;
    let language = state.db.content_language().await?.code;
    let trending = opened
        .list(&ListQuery {
            kind,
            list: ListKind::Trending,
            page: 1,
            language,
            relevance: &catalog.relevance,
            filter: None,
        })
        .await
        .map_err(|e| adapter_error(&e))?;
    Ok((opened, trending))
}

/// Candidates of several lanes merged by rank: every lane's first, then
/// every lane's second, … (lanes in their order on equal rank).
fn interleave<T>(ranked: &mut [(u32, usize, Category, T)]) {
    ranked.sort_by_key(|(rank, lane, _, _)| (*rank, *lane));
}

/// Search the member's browsable categories: movies and series (TMDB),
/// artists and albums from music's priority 1 (`MusicBrainz` or Deezer;
/// priority 2 when it fails) and labels from `MusicBrainz`; the relevance
/// does not apply and people are left out.
#[utoipa::path(get, path = "/api/v1/search", tag = "discover",
    params(SearchParams),
    responses(
        (status = 200, body = SearchPage, description = "Empty for blank text or without browsable categories; `unavailable` names the categories whose catalog failed while others answered"),
        (status = 422, body = ErrorBody, description = "`validation.page` (1 to 500), `validation.search_query`"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable`, `catalog.credentials_invalid`: every catalog failed"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn search(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Query(params): Query<SearchParams>,
) -> Result<Json<SearchPage>, ApiError> {
    let page = page_of(params.page)?;
    let text = params.query.trim();
    if text.chars().count() > SEARCH_MAX_CHARS {
        return Err(ApiError::Validation("validation.search_query"));
    }
    if text.is_empty() {
        return Ok(Json(SearchPage {
            items: Vec::new(),
            next: None,
            unavailable: Vec::new(),
        }));
    }
    let member_id = session.subject.id;
    let mut found = Page::end();
    let language = state.db.content_language().await?.code;
    let (plans, mut failure, mut unavailable) = search_plans(&state, member_id).await?;
    // The catalogs answer side by side (MusicBrainz is slow by budget), and
    // one failing catalog does not hide the others' results: its
    // categories are named as unavailable, and the search fails only when
    // every catalog failed.
    let mut searches = tokio::task::JoinSet::new();
    let mut names = GenreNames::new();
    for (index, plan) in plans.into_iter().enumerate() {
        let text = text.to_owned();
        searches.spawn(async move {
            let (result, genres) = plan.run(&text, page, language).await;
            (index, plan.categories, result, genres)
        });
    }
    let mut results = Vec::new();
    while let Some(joined) = searches.join_next().await {
        match joined? {
            (index, _, Ok(page), genres) => {
                names.extend(genres);
                results.push((index, page));
            }
            (_, categories, Err(err), _) => {
                let err = adapter_error(&err);
                failure.get_or_insert(err);
                unavailable.extend(categories);
            }
        }
    }
    if results.is_empty()
        && let Some(err) = failure
    {
        return Err(err);
    }
    // In catalog order, as before.
    results.sort_by_key(|(index, _)| *index);
    for (_, result) in results {
        found.items.extend(result.items);
        found.next = found.next.max(result.next);
    }
    // In category order, whichever catalog failed first (music once, if
    // both its searches failed).
    unavailable.sort_by_key(|c| Category::ALL.iter().position(|a| a == c));
    unavailable.dedup();
    // Deezer titles MusicBrainz is known to have behave as MusicBrainz's.
    starr_worker::deezer_mapping::swap_in_mbids(&state.db, &mut found.items).await?;
    Ok(Json(SearchPage {
        items: cards(&state, member_id, found.items, &names).await?,
        next: found.next,
        unavailable: unavailable.into_iter().map(CategoryDto::from).collect(),
    }))
}

/// One search per catalog over the kinds it is the default for and the
/// categories it serves, music's by priority (see [`music_plans`]); the
/// first catalog that could not be
/// opened, and the categories left without a search by that.
async fn search_plans(
    state: &AppState,
    member_id: i64,
) -> Result<(Vec<SearchPlan>, Option<ApiError>, Vec<Category>), ApiError> {
    let mut by_catalog: BTreeMap<i64, (Vec<MediaKind>, Vec<Category>)> = BTreeMap::new();
    // The music catalog's instance and whether Deezer is priority 1.
    let mut music_catalog = None;
    for c in member_categories(state, member_id).await? {
        if let Some(catalog) = c.catalog {
            if c.category == Category::Music {
                music_catalog = Some((catalog.instance_id, catalog.deezer_first));
            }
            let (kinds, categories) = by_catalog.entry(catalog.instance_id).or_default();
            kinds.extend(catalog_kinds(c.category));
            categories.push(c.category);
        }
    }
    let mut failure = None;
    let mut unavailable = Vec::new();
    let mut plans = Vec::with_capacity(by_catalog.len() + 1);
    for (catalog_id, (kinds, categories)) in by_catalog {
        let catalog = match open_catalog(state, catalog_id).await {
            Ok(catalog) => catalog,
            Err(err) => {
                failure.get_or_insert(err);
                unavailable.extend(categories);
                continue;
            }
        };
        if let Some((music, deezer_first)) = music_catalog
            && music == catalog_id
        {
            plans.extend(music_plans(state, catalog, kinds, categories, deezer_first).await);
            continue;
        }
        plans.push(SearchPlan {
            catalog,
            kinds,
            categories,
            fallback: None,
        });
    }
    Ok((plans, failure, unavailable))
}

impl SearchPlan {
    /// Search `text` (page `page`), with genre names for the cards read
    /// beside it; when it fails on the first page and there is a fallback,
    /// the fallback searches instead (on later pages the results end).
    async fn run(
        &self,
        text: &str,
        page: u32,
        language: &str,
    ) -> (Result<Page<CatalogEntry>, AdapterError>, GenreNames) {
        let query = SearchQuery {
            text,
            kinds: &self.kinds,
            page,
            language,
        };
        let (result, genres) =
            tokio::join!(self.catalog.search(&query), genre_names(&self.catalog));
        match (result, &self.fallback) {
            (Err(err), Some(fallback)) if page == 1 => {
                tracing::warn!(error = %err, "music's priority 1 search failed; priority 2 answers");
                tokio::join!(fallback.search(&query), genre_names(fallback))
            }
            // A later page of Deezer: priority 2's would follow a first
            // page the member never saw, so the results end here
            // (MusicBrainz's failure stays a failure: music is unavailable).
            (Err(err), Some(_)) if matches!(self.catalog, AnyCatalog::Deezer(_)) => {
                tracing::warn!(error = %err, page, "music's priority 1 search failed on a later page");
                (Ok(Page::end()), genres)
            }
            (result, _) => (result, genres),
        }
    }
}

/// The kinds Deezer searches for music (labels stay on `MusicBrainz`).
const DEEZER_KINDS: [MediaKind; 2] = [MediaKind::Artist, MediaKind::Album];

/// One catalog's search over `kinds`, and the catalog that searches them
/// instead when it fails.
struct SearchPlan {
    catalog: AnyCatalog,
    kinds: Vec<MediaKind>,
    /// The categories whose results go missing when it fails.
    categories: Vec<Category>,
    fallback: Option<AnyCatalog>,
}

/// Music's searches, by priority: artists and albums from priority 1,
/// priority 2 searching instead when it fails; labels from `MusicBrainz`
/// whenever it is a catalog. `catalog` is music's catalog (`MusicBrainz`
/// whenever it is one, else Deezer alone), `kinds` what it is asked for.
async fn music_plans(
    state: &AppState,
    catalog: AnyCatalog,
    kinds: Vec<MediaKind>,
    categories: Vec<Category>,
    deezer_first: bool,
) -> Vec<SearchPlan> {
    let (theirs, labels): (Vec<MediaKind>, Vec<MediaKind>) = kinds
        .iter()
        .copied()
        .partition(|k| DEEZER_KINDS.contains(k));
    if matches!(catalog, AnyCatalog::Deezer(_)) {
        // Deezer alone: no labels.
        return vec![SearchPlan {
            catalog,
            kinds: theirs,
            categories,
            fallback: None,
        }];
    }
    let Some(deezer) = deezer_beside(state, &theirs).await else {
        return vec![SearchPlan {
            catalog,
            kinds,
            categories,
            fallback: None,
        }];
    };
    if !deezer_first {
        // MusicBrainz searches everything; Deezer artists and albums when
        // it fails (Deezer passes over labels).
        return vec![SearchPlan {
            catalog,
            kinds,
            categories,
            fallback: Some(deezer),
        }];
    }
    let mut plans = vec![SearchPlan {
        catalog: deezer,
        kinds: theirs,
        categories: categories.clone(),
        fallback: Some(catalog.clone()),
    }];
    if !labels.is_empty() {
        plans.push(SearchPlan {
            catalog,
            kinds: labels,
            categories,
            fallback: None,
        });
    }
    plans
}

/// Deezer, when the music category has it as a catalog beside
/// `MusicBrainz`, `kinds` has some of its kinds and it opens; `None`
/// otherwise (then `MusicBrainz` searches everything, as without Deezer).
async fn deezer_beside(state: &AppState, kinds: &[MediaKind]) -> Option<AnyCatalog> {
    if kinds.is_empty() {
        return None;
    }
    let role = match super::categories::music_catalog(
        state,
        starr_adapter_deezer::DESCRIPTOR.type_id,
    )
    .await
    {
        Ok(Some(role)) => role,
        Ok(None) => return None,
        Err(err) => {
            tracing::warn!(error = ?err, "Deezer's role could not be read; MusicBrainz searches music");
            return None;
        }
    };
    match open_catalog(state, role.service_instance_id).await {
        Ok(deezer) => Some(deezer),
        Err(err) => {
            tracing::warn!(error = ?err, "Deezer cannot be opened; MusicBrainz searches music");
            None
        }
    }
}

/// A trailer on `YouTube`; other sites and odd keys give none.
fn trailer_dto(trailer: Trailer, plays_here: bool) -> Option<TrailerDto> {
    let key_ok = !trailer.key.is_empty()
        && trailer.key.len() <= 32
        && trailer
            .key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    (trailer.site.eq_ignore_ascii_case("youtube") && key_ok).then(|| TrailerDto {
        url: format!("https://www.youtube.com/watch?v={}", trailer.key),
        key: trailer.key,
        plays_here,
    })
}

/// "Open in" links for a title in the consume services of its category.
async fn open_in(
    state: &AppState,
    member_id: i64,
    category: Category,
    kind: MediaKind,
    item: &starr_db::catalog::CatalogItem,
) -> Result<Vec<OpenInLink>, ApiError> {
    let links = state
        .db
        .title_links(
            category,
            kind.as_str(),
            item.tmdb_id,
            item.tvdb_id,
            item.imdb_id.as_deref(),
        )
        .await?;
    let users = OwnUserIds::load(state, member_id).await?;
    Ok(open_in_links(links, &users))
}

/// Whether this view shows the kind: artists, albums, labels and podcasts
/// have their own views (`/artists`, `/albums`, `/labels`, `/podcasts`),
/// scenes only the private area.
fn has_title_view(kind: MediaKind) -> bool {
    !matches!(
        kind,
        MediaKind::Artist
            | MediaKind::Album
            | MediaKind::Label
            | MediaKind::Scene
            | MediaKind::Podcast
    )
}

/// Details of a movie or series with the member's status per season and
/// where to watch it. Side effect: opening a title records it in the
/// shared catalog cache (when missing, expired or missing a season), so
/// its seasons are known to the status lookup.
#[utoipa::path(get, path = "/api/v1/titles/{kind}/{id}", tag = "discover",
    params(
        ("kind" = MediaKindDto, Path, description = "`movie` or `series` (artists and albums: `/api/v1/artists/{id}`, `/api/v1/albums/{id}`)"),
        ("id" = String, Path, description = "The title's id in the category's catalog (TMDB for movies and series), as in `TitleCard.id`"),
    ),
    responses(
        (status = 200, body = TitleDetails),
        (status = 404, body = ErrorBody, description = "`discover.unavailable` (not entitled, or switched off), `catalog.not_found`"),
        (status = 409, body = ErrorBody, description = "`discover.not_ready` (switched on, but Discover is not ready there)"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable`, `catalog.credentials_invalid`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn title_details(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path((api_kind, id)): Path<(MediaKindDto, String)>,
) -> Result<Json<TitleDetails>, ApiError> {
    let kind: MediaKind = api_kind.into();
    if !has_title_view(kind) {
        return Err(ApiError::NotFound("catalog.not_found"));
    }
    let title = title_ref_or_404(kind, &id)?;
    let category = category_of(kind);
    let member_id = session.subject.id;
    let catalog = browsable(&state, member_id, category).await?;
    let (details, item) = record_title(&state, category, &title, Record::IfStale).await?;
    let MemberTitleStatus {
        status,
        requested_by_me,
        stage,
        seasons: season_status,
        ..
    } = member_title_status(&state, member_id, &title).await?;
    let arriving = stage
        .into_iter()
        .chain(season_status.iter().filter_map(|u| u.stage))
        .find(|s| *s == DownloadStage::Arriving);
    let library = match arriving {
        Some(_) => state.db.library_name(category).await?,
        None => None,
    };
    let journeys = MemberRequests::load(&state, member_id, Some(item.id))
        .await?
        .title(api_kind, &title.id);
    let seasons = details
        .children
        .into_iter()
        .filter_map(|child| match child {
            Child::Season(season) => Some(season),
            Child::Album(_) | Child::Scene(_) => None,
        })
        .map(|s| {
            let unit = season_status.iter().find(|u| u.season == Some(s.number));
            SeasonDetails {
                number: s.number,
                name: s.name,
                episode_count: s.episode_count,
                air_date: s.air_date,
                special: s.is_special,
                status: unit.map_or(AvailabilityDto::New, |u| u.status.into()),
                requested_by_me: unit.is_some_and(|u| u.mine),
                stage: unit.and_then(|u| u.stage).map(Into::into),
            }
        })
        .collect();
    let open_in = open_in(&state, member_id, category, kind, &item).await?;
    let requestable = source_target(&state, category).await?.is_some();
    let (entry, facts) = (details.entry, details.facts);
    let release_in = release_region(&catalog.relevance);
    let (watch_providers, attributions) = region_offers(details.watch_offers, &catalog.relevance);
    let series = facts.series.unwrap_or_default();
    let trailers_play = state.trailers.is_on(&state.db).await;
    Ok(Json(TitleDetails {
        kind: api_kind,
        id: title.id,
        category: category.into(),
        title: entry.title,
        original_title: entry.original_title,
        year: entry.release_date.map(|d| d.year()),
        overview: entry.overview,
        poster: file_name(entry.poster),
        backdrop: file_name(entry.backdrop),
        genres: details.genres.into_iter().map(|g| g.name).collect(),
        rating: entry.rating,
        vote_count: entry.vote_count,
        trailer: details.trailer.and_then(|t| trailer_dto(t, trailers_play)),
        status: status.into(),
        requested_by_me,
        stage: stage.map(Into::into),
        arriving_in: arriving_in(arriving, library),
        journeys,
        seasons,
        open_in,
        requestable,
        release_date: entry.release_date,
        digital_release_date: digital_release(&facts.digital_releases, release_in),
        runtime_minutes: facts.runtime_minutes,
        certification: certification(&details.certifications, release_in),
        tagline: Some(facts.tagline).filter(|t| !t.is_empty()),
        series_status: Some(series.status).filter(|s| !s.is_empty()),
        season_count: series.season_count,
        next_episode: series.next_episode.map(Into::into),
        networks: series.networks,
        cast: facts.cast.into_iter().map(Into::into).collect(),
        crew: facts.crew.into_iter().map(Into::into).collect(),
        watch_providers,
        details: TitleExtras {
            original_language: entry.original_language,
            companies: facts.production_companies,
            external_ids: super::title_facts::ExternalIdsDto::of(&details.external_ids),
        },
        attributions,
    }))
}

/// The offers of the relevance's provider region, credited to
/// `JustWatch` when there are any.
fn region_offers(
    offers: Vec<starr_core::catalog::WatchOffer>,
    relevance: &Relevance,
) -> (Vec<WatchProviderDto>, Vec<Attribution>) {
    let Some(region) = provider_region(relevance) else {
        return (Vec::new(), Vec::new());
    };
    let shown: Vec<WatchProviderDto> = offers
        .into_iter()
        .filter(|o| o.region.eq_ignore_ascii_case(region))
        .map(Into::into)
        .collect();
    let credits = if shown.is_empty() {
        Vec::new()
    } else {
        vec![Attribution::justwatch()]
    };
    (shown, credits)
}

/// The episodes of one season, read when its "Episodes" are opened: one
/// catalog request per season, cached a day.
#[utoipa::path(get, path = "/api/v1/titles/series/{id}/seasons/{number}", tag = "discover",
    params(
        ("id" = String, Path, description = "The series' TMDB id, as in `TitleCard.id`"),
        ("number" = u32, Path, description = "Season number (0: specials)"),
    ),
    responses(
        (status = 200, body = SeasonEpisodes),
        (status = 404, body = ErrorBody, description = "`discover.unavailable` (not entitled to series, or switched off), `catalog.not_found`"),
        (status = 409, body = ErrorBody, description = "`discover.not_ready` (switched on, but Discover is not ready there)"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable`, `catalog.credentials_invalid`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn season_episodes(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path((id, number)): Path<(String, u32)>,
) -> Result<Json<SeasonEpisodes>, ApiError> {
    let series = title_ref_or_404(MediaKind::Series, &id)?;
    let catalog = browsable(&state, session.subject.id, Category::Series).await?;
    let language = state.db.content_language().await?.code;
    let details = open_catalog(&state, catalog.instance_id)
        .await?
        .details(&CatalogRef::season(&series.id, number), language)
        .await
        .map_err(|e| adapter_error(&e))?;
    let overview = details.entry.overview;
    let season = details
        .children
        .into_iter()
        .find_map(|child| match child {
            Child::Season(season) if season.number == number => Some(season),
            _ => None,
        })
        .ok_or(ApiError::NotFound("catalog.not_found"))?;
    Ok(Json(SeasonEpisodes {
        number: season.number,
        name: season.name,
        overview,
        air_date: season.air_date,
        episodes: season.episodes.into_iter().map(Into::into).collect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trailer(site: &str, key: &str) -> Option<TrailerDto> {
        let trailer = Trailer {
            site: site.to_owned(),
            key: key.to_owned(),
            name: "Trailer".to_owned(),
        };
        trailer_dto(trailer, true)
    }

    #[test]
    fn only_plain_youtube_keys_become_trailers() {
        assert_eq!(
            trailer("YouTube", "YoHD9XEInc0"),
            Some(TrailerDto {
                key: "YoHD9XEInc0".to_owned(),
                url: "https://www.youtube.com/watch?v=YoHD9XEInc0".to_owned(),
                plays_here: true,
            })
        );
        assert_eq!(trailer("Vimeo", "123"), None);
        for odd in ["a&b=c", "a/../b", "a?b", ""] {
            assert_eq!(trailer("YouTube", odd), None, "{odd}");
        }
    }

    fn catalog(descriptor: &'static AdapterDescriptor, relevance: Relevance) -> BrowsableCatalog {
        BrowsableCatalog {
            instance_id: 1,
            deezer_first: false,
            charts: None,
            relevance,
            descriptor,
        }
    }

    #[test]
    fn on_services_needs_region_and_providers() {
        let tmdb = &starr_adapter_tmdb::DESCRIPTOR;
        let mut relevance = Relevance::default();
        assert!(!lists_for(&catalog(tmdb, relevance.clone())).contains(&ListKindDto::OnServices));
        relevance.provider_region = Some("CH".to_owned());
        assert!(!lists_for(&catalog(tmdb, relevance.clone())).contains(&ListKindDto::OnServices));
        relevance.providers = vec![8];
        assert_eq!(lists_for(&catalog(tmdb, relevance)).len(), 5);
    }

    #[test]
    fn lists_come_from_the_catalogs_own_descriptor() {
        let relevance = Relevance {
            provider_region: Some("CH".to_owned()),
            providers: vec![8],
            ..Relevance::default()
        };
        let tmdb = catalog(&starr_adapter_tmdb::DESCRIPTOR, relevance);
        assert_eq!(
            lists_for(&tmdb),
            [
                ListKindDto::Trending,
                ListKindDto::Popular,
                ListKindDto::Upcoming,
                ListKindDto::OnServices,
                ListKindDto::TopRated,
            ]
        );
        assert!(matches!(
            parse_list(&tmdb, "fresh_releases"),
            Err(ApiError::NotFound("discover.unknown_list"))
        ));
        assert_eq!(
            parse_list(&tmdb, "top_rated").ok(),
            Some(ListKind::TopRated)
        );
        let music = catalog(
            &starr_adapter_musicbrainz::DESCRIPTOR,
            Relevance::music_default(),
        );
        assert_eq!(
            lists_for(&music),
            [
                ListKindDto::Trending,
                ListKindDto::FreshReleases,
                ListKindDto::Popular
            ]
        );
        assert!(matches!(
            parse_list(&music, "top_rated"),
            Err(ApiError::NotFound("discover.unknown_list"))
        ));
    }

    fn params(provider: Option<u64>, genre: Option<&str>, sort: Option<SortDto>) -> ListParams {
        ListParams {
            page: None,
            provider,
            genre: genre.map(str::to_owned),
            sort,
            hide_owned: false,
        }
    }

    fn code(result: Result<ListPlan, ApiError>) -> &'static str {
        match result {
            Err(ApiError::Validation(code) | ApiError::NotFound(code)) => code,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn category_page_lists_and_filters_become_catalog_lists() {
        let tmdb = catalog(&starr_adapter_tmdb::DESCRIPTOR, Relevance::default());
        let plan = |kind, raw, p: ListParams| plan_list(&tmdb, kind, raw, &p);
        // "On <provider>" and genre lists are Popular with a filter.
        let on = plan(MediaKind::Movie, "on_provider", params(Some(8), None, None)).unwrap();
        assert_eq!(on.list, ListKind::Popular);
        assert_eq!(on.filter, Some(ListFilter::Provider(8)));
        let genre = plan(MediaKind::Movie, "genre", params(None, Some("18"), None)).unwrap();
        assert_eq!(genre.filter, Some(ListFilter::Genre(GenreRef::Id(18))));
        // Both: the provider goes to the catalog, the genre is applied here.
        let both = plan(
            MediaKind::Movie,
            "on_provider",
            params(Some(8), Some("18"), Some(SortDto::Rating)),
        )
        .unwrap();
        assert_eq!(
            (both.list, both.filter, both.genre_after),
            (ListKind::TopRated, Some(ListFilter::Provider(8)), Some(18))
        );
        let newest = plan(
            MediaKind::Series,
            "popular",
            params(None, None, Some(SortDto::ReleaseDate)),
        )
        .unwrap();
        assert_eq!(newest.list, ListKind::New);
        // Series lists for series only.
        assert_eq!(
            plan(MediaKind::Series, "on_the_air", params(None, None, None))
                .unwrap()
                .list,
            ListKind::OnTheAir
        );
        assert_eq!(
            code(plan(
                MediaKind::Movie,
                "on_the_air",
                params(None, None, None)
            )),
            "discover.unknown_list"
        );
        // "Returning soon" was dropped.
        assert_eq!(
            code(plan(
                MediaKind::Series,
                "returning_soon",
                params(None, None, None)
            )),
            "discover.unknown_list"
        );
        // Missing or malformed parameters, and sorts of windowed lists.
        for (raw, p, expected) in [
            (
                "on_provider",
                params(None, None, None),
                "validation.provider",
            ),
            ("genre", params(None, None, None), "validation.genre"),
            (
                "genre",
                params(None, Some("drama"), None),
                "validation.genre",
            ),
            (
                "upcoming",
                params(None, None, Some(SortDto::Rating)),
                "validation.sort",
            ),
            (
                "trending",
                params(None, None, Some(SortDto::Popularity)),
                "validation.sort",
            ),
            (
                "on_services",
                params(None, None, None),
                "discover.unknown_list",
            ),
            // TMDB's own lists take no provider filter.
            (
                "trending",
                params(Some(8), None, None),
                "validation.provider",
            ),
        ] {
            assert_eq!(code(plan(MediaKind::Movie, raw, p)), expected, "{raw}");
        }
        assert_eq!(
            code(plan(
                MediaKind::Series,
                "on_the_air",
                params(Some(8), None, None)
            )),
            "validation.provider"
        );
        // A genre there is applied to the results.
        assert!(
            plan(
                MediaKind::Series,
                "on_the_air",
                params(None, Some("18"), None)
            )
            .is_ok()
        );
    }

    #[test]
    fn music_takes_genre_lanes_only() {
        let music = catalog(
            &starr_adapter_musicbrainz::DESCRIPTOR,
            Relevance::music_default(),
        );
        let plan = |raw, p: ListParams| plan_list(&music, MediaKind::Album, raw, &p);
        let lane = plan("genre", params(None, Some("hip hop"), None)).unwrap();
        assert_eq!(lane.music_genre.as_deref(), Some("hip hop"));
        assert_eq!(lane.filter, None);
        for (raw, p, expected) in [
            (
                "genre",
                params(None, Some("polka"), None),
                "validation.genre",
            ),
            (
                "trending",
                params(None, Some("rock"), None),
                "validation.genre",
            ),
            (
                "trending",
                params(Some(8), None, None),
                "validation.provider",
            ),
            (
                "popular",
                params(None, None, Some(SortDto::Rating)),
                "validation.sort",
            ),
            (
                "on_provider",
                params(None, None, None),
                "discover.unknown_list",
            ),
            (
                "on_the_air",
                params(None, None, None),
                "discover.unknown_list",
            ),
        ] {
            assert_eq!(code(plan(raw, p)), expected, "{raw}");
        }
        assert_eq!(
            plan("fresh_releases", params(None, None, None))
                .unwrap()
                .list,
            ListKind::FreshReleases
        );
    }

    #[test]
    fn the_switcher_lists_configured_providers_first_up_to_twelve() {
        let relevance = Relevance {
            providers: vec![337, 8, 999],
            ..Relevance::default()
        };
        let region: Vec<_> = (1..=20)
            .chain([337])
            .map(|id| starr_core::catalog::WatchProvider {
                id,
                name: format!("P{id}"),
                logo: None,
            })
            .collect();
        let ids: Vec<u64> = switcher(&relevance, region).iter().map(|p| p.id).collect();
        assert_eq!(ids, [337, 8, 1, 2, 3, 4, 5, 6, 7, 9, 10, 11]);
    }

    #[test]
    fn highlights_interleave_by_rank() {
        let mut ranked = vec![
            (1, 0, Category::Movies, "m1"),
            (3, 0, Category::Movies, "m3"),
            (2, 1, Category::Series, "s2"),
            (1, 1, Category::Series, "s1"),
        ];
        interleave(&mut ranked);
        let order: Vec<_> = ranked.iter().map(|r| r.3).collect();
        assert_eq!(order, ["m1", "s1", "s2", "m3"]);
    }
}
