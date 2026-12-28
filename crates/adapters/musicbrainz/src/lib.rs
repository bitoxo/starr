//! `MusicBrainz` catalog adapter: [`Probe`] and [`Catalog`] over
//! `MusicBrainz` `/ws/2` (search, details, discography) and
//! `ListenBrainz` (the Trending, Fresh releases and Popular lanes, the
//! listens and similar artists on artist pages and the order of album
//! search results), plus the Cover Art Archive client for Starr's image
//! proxy ([`covers`]).
//!
//! Both services want one request per second at most and a User-Agent with a
//! contact; Starr sends [`starr_adapter_kit::USER_AGENT`] (the project URL,
//! nothing about the operator) and keeps the budget per host and process
//! ([`client_options`]). An operator's own `MusicBrainz` mirror (any host
//! but `musicbrainz.org` and its subdomains) gets a higher budget
//! ([`service_options`]). `MusicBrainz` answers overload with 503, which pauses
//! every caller ([`AdapterError::Throttled`]). Responses are cached long:
//! `MusicBrainz` asks clients not to poll.
//!
//! Facts used here and their evidence: `docs/concept/capabilities.md`,
//! sections "`MusicBrainz` and `ListenBrainz`" and "Cover Art Archive".

mod artist_names;
pub mod covers;
mod editions;
mod mapping;
mod similar;
mod songs;
mod titled;
mod wire;

pub use editions::{ALL_EDITION_PAGES, EDITION_PAGES};
pub use mapping::{BARCODE_BATCH, URL_BATCH, UrlLinks};
pub use similar::SIMILAR_ARTISTS;
pub use songs::SONGS;

use std::sync::Arc;
use std::time::Duration;

use chrono::{Datelike, NaiveDate};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use starr_adapter_kit::{AuthScheme, CachePolicy, ClientOptions, ResponseCache, ServiceClient};
use starr_core::adapters::{
    AdapterDescriptor, AdapterError, Budgets, Capability, IdentityRule, Probe, ProbeReport,
    RateLimit, SecretClass, Version,
};
use starr_core::catalog::{
    Catalog, CatalogConfiguration, CatalogDetails, CatalogEntry, CatalogRef, Child, ExternalId,
    Genre, ListKind, ListQuery, MediaKind, Page, Relevance, SearchQuery, SecondaryType, SongHit,
    TracklistRelease, WatchProvider,
};
use url::Url;
use uuid::Uuid;

use wire::{mbid, mbid_text};

/// `MusicBrainz` needs no credential.
pub const AUTH: AuthScheme = AuthScheme::None;

/// Base URL operators enter for the `MusicBrainz` service (a mirror works
/// too).
pub const API_BASE: &str = "https://musicbrainz.org";

/// Base URL of the `ListenBrainz` API (fixed; not an operator setting).
pub const LISTENBRAINZ_BASE: &str = "https://api.listenbrainz.org";

/// Base URL of `ListenBrainz`'s experimental data sets (fixed; not an
/// operator setting): the similar artists. Nobody promises that they stay
/// or keep their form.
pub const LISTENBRAINZ_LABS_BASE: &str = "https://labs.api.listenbrainz.org";

/// How `ListenBrainz` works out similar artists: the name of the method is
/// part of the request.
const SIMILAR_ALGORITHM: &str =
    "session_based_days_7500_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30";

/// `/ws/2` is the only `MusicBrainz` API version.
const API_VERSION: Version = Version::new(2, 0, 0, 0);

/// An artist every `MusicBrainz` database has (Radiohead): the probe reads
/// it.
const PROBE_ARTIST: &str = "a74b1b7f-71a5-4011-9441-d0b5e4122711";

/// Results per search or list page (the `MusicBrainz` default).
pub const PAGE_SIZE: u32 = 25;

/// Pages a search or list offers at most.
pub const PAGE_CAP: u32 = 20;

/// Recordings a song search reads (the search maximum): a popular song has
/// dozens, and the one on its album may be far down.
const SONG_RECORDINGS: u32 = 100;

/// Marks the cache keys of song searches (the request key follows): they
/// hold the songs, not `MusicBrainz`'s answer.
const SONG_KEY_PREFIX: &str = "songs:";

/// Release groups per discography page (the browse maximum).
const BROWSE_LIMIT: u32 = 100;

/// Discography pages read at most for one artist page (300 release
/// groups): each costs a second or more of the budget while a member
/// waits.
pub const DISCOGRAPHY_PAGES: u32 = 3;

/// Release pages of a label read at most besides the first: the newest
/// 200 releases (`MusicBrainz` lists a label's releases in the order they
/// were added, so the newest are on the last pages). A label page then
/// costs at most four requests (the label, the first browse page for the
/// count, two pages from the end): about four seconds cold on the public
/// server, cached for a day after. On a big label (Ninja Tune, 2,328
/// releases on 2026-12-12) the newest 200 releases reach back about a year
/// and a half and hold some 65 albums and EPs of its own; a label with
/// fewer than 300 releases is read whole.
pub const LABEL_PAGES: u64 = 2;

/// A label's release pages: a day, like an artist's discography is fresh
/// for. The offsets of the newest pages follow the count of the first
/// page, so a day's reads ask for the same pages.
pub const LABEL_RELEASES_CACHE: CachePolicy = CachePolicy {
    min_ttl: Duration::from_hours(24),
    max_ttl: Duration::from_hours(24),
};

/// Longest a request waits for its turn in the budget before it fails as
/// "busy" ([`AdapterError::Throttled`]), so interactive requests do not
/// pile up behind a slow budget.
pub const MAX_WAIT: Duration = Duration::from_secs(10);

/// Days before and after today the Fresh releases lane spans
/// (`ListenBrainz` allows 90).
pub const FRESH_DAYS: u32 = 30;

/// One request per second towards `MusicBrainz` (and towards
/// `ListenBrainz`, whose API guidelines ask the same), per host.
pub const RATE_LIMIT: RateLimit = RateLimit {
    requests: 1,
    per: Duration::from_secs(1),
};

/// Cache lifetimes: search 1 day (raised from 1 h: each search costs two
/// requests of the 1 req/s budget, and results barely change in a day), album
/// details 7 days, discography kept 30 days and fresh for 1 day
/// ([`DISCOGRAPHY_FRESH`]), `ListenBrainz` lists by their headers within 1 h
/// to 1 day. `MusicBrainz` sends no useful lifetimes, so min = max.
pub const SEARCH_CACHE: CachePolicy = CachePolicy {
    min_ttl: Duration::from_hours(24),
    max_ttl: Duration::from_hours(24),
};
pub const DETAILS_CACHE: CachePolicy = CachePolicy {
    min_ttl: Duration::from_hours(7 * 24),
    max_ttl: Duration::from_hours(7 * 24),
};
/// An artist's discography (the default view and "Show all") is kept a
/// month: a repeat artist page answers from it at once, however old, and
/// refreshes it in the background once it is no longer fresh.
pub const DISCOGRAPHY_CACHE: CachePolicy = CachePolicy {
    min_ttl: Duration::from_hours(30 * 24),
    max_ttl: Duration::from_hours(30 * 24),
};
/// How long a stored discography counts as fresh (by when it was
/// fetched): new albums show within about a day, and `follows.check`
/// takes nothing older ([`DiscographyRead::FreshOnly`]).
pub const DISCOGRAPHY_FRESH: Duration = Duration::from_hours(24);
/// Marks the cache keys of discography pages (the request key follows).
/// Releases up to 0.6.1 read cached bodies until they expire: under their
/// keys a month-long entry would be taken for fresh after a rollback, so
/// these entries live under keys those releases never ask for.
pub const DISCOGRAPHY_KEY_PREFIX: &str = "swr:";
pub const LIST_CACHE: CachePolicy = CachePolicy {
    min_ttl: Duration::from_hours(1),
    max_ttl: Duration::from_hours(24),
};
/// `ListenBrainz` lanes the worker refreshed ([`MusicBrainz::refresh_list`]):
/// a day like the genre lanes, so the twice-daily refresh replaces them
/// before they expire and the web process reads them without a request.
pub const REFRESHED_LIST_CACHE: CachePolicy = CachePolicy {
    min_ttl: Duration::from_hours(24),
    max_ttl: Duration::from_hours(24),
};
/// Genre lanes: a day, refreshed twice a day by the worker, so a lane
/// is replaced before it expires.
pub const GENRE_LANE_CACHE: CachePolicy = CachePolicy {
    min_ttl: Duration::from_hours(24),
    max_ttl: Duration::from_hours(24),
};

/// `ListenBrainz`'s sitewide statistics (Trending: week, Popular: month).
const STATS_PATH: &str = "1/stats/sitewide/release-groups";
/// `ListenBrainz`'s releases around a date (Fresh releases).
const FRESH_PATH: &str = "1/explore/fresh-releases/";

/// How a `ListenBrainz` lane is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LaneRead {
    /// The web process: a cached answer if there is one, else fetched.
    Cached,
    /// The worker's refresh: fetched now, replacing the cached answer.
    Refresh,
}

/// How an artist's discography may be read from the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscographyRead {
    /// The web process: any stored copy (up to [`DISCOGRAPHY_CACHE`] old)
    /// is used at once; one older than [`DISCOGRAPHY_FRESH`] is refetched
    /// in the background, once per discography at a time.
    ServeStale,
    /// `follows.check`: only a copy younger than [`DISCOGRAPHY_FRESH`];
    /// otherwise fetched now (and stored for the web).
    FreshOnly,
}

/// Which release groups of an artist a discography read asks for.
#[derive(Debug, Clone)]
enum DiscographyRequest {
    /// The relevance-built search (the default view).
    Search(String),
    /// The unfiltered browse ("Show all").
    Browse,
}

/// An album search whose `ListenBrainz` order failed (down, 429, paused,
/// too slow) is cached this long in `MusicBrainz` order, instead of
/// [`SEARCH_CACHE`]'s day: repeats and paging cost nothing for a while,
/// and the order is tried again soon after.
pub const UNRANKED_SEARCH_TTL: Duration = Duration::from_hours(1);

/// Longest an album search waits for its `ListenBrainz` order (the
/// request itself takes about 0.3 s; a busy budget up to a second more).
/// Past it the search answers in `MusicBrainz` order.
pub const SEARCH_LISTENS_WAIT: Duration = Duration::from_secs(2);

/// `ListenBrainz`'s popularity lookup by release group (genre lanes and
/// the album search order).
const POPULARITY_PATH: &str = "1/popularity/release-group";

/// `ListenBrainz`'s release groups of an artist with their listens (the
/// artist page), followed by the artist MBID.
const ARTIST_LISTENS_PATH: &str = "1/popularity/top-release-groups-for-artist";

/// An artist's listens: a day, like the discography they decorate. Listen
/// counts drift slowly, so a day costs at most one `ListenBrainz` request
/// per artist and day.
pub const LISTENS_CACHE: CachePolicy = CachePolicy {
    min_ttl: Duration::from_hours(24),
    max_ttl: Duration::from_hours(24),
};

/// `ListenBrainz`'s similar artists of an artist (labs).
const SIMILAR_PATH: &str = "similar-artists/json";

/// `ListenBrainz`'s popularity lookup by artist (the order of the similar
/// artists).
const ARTIST_POPULARITY_PATH: &str = "1/popularity/artist";

/// How long an artist's similar artists are kept: they are worked out over
/// years of listening and hardly change.
pub const SIMILAR_TTL: Duration = Duration::from_hours(30 * 24);
/// How long "no similar artists" is kept: a new artist may get some soon.
pub const NO_SIMILAR_TTL: Duration = Duration::from_hours(7 * 24);

/// Longest the similar artists may take (two requests to two hosts, each
/// 0.2 to 2.5 s when seen live, and a slot in either budget).
pub const SIMILAR_WAIT: Duration = Duration::from_secs(8);

/// `inc` of the album's release-group lookup. `media` gives the track count
/// of each release listed (`MusicBrainz` lists 25 at most), without the
/// tracks.
pub const ALBUM_INC: &str = "artist-credits+releases+genres+media";
/// `inc` of the counted release's lookup: track count, tracklist, label.
pub const RELEASE_INC: &str = "media+recordings+artist-credits+labels";

/// How far back a genre lane looks for first releases (about a year).
const GENRE_LANE_DAYS: u64 = 365;

/// The genres of the music category page's tiles and lanes, in display
/// order (a fixed list of broad `MusicBrainz` genres in code, no setting):
/// the genre as `MusicBrainz` names it, and its display name.
pub const GENRES: [(&str, &str); 12] = [
    ("indie", "Indie"),
    ("electronic", "Electronic"),
    ("jazz", "Jazz"),
    ("hip hop", "Hip-Hop"),
    ("soul", "Soul"),
    ("classical", "Classical"),
    ("ambient", "Ambient"),
    ("rock", "Rock"),
    ("pop", "Pop"),
    ("metal", "Metal"),
    ("folk", "Folk"),
    ("punk", "Punk"),
];

pub const DESCRIPTOR: AdapterDescriptor = AdapterDescriptor {
    type_id: "musicbrainz",
    display_name: "MusicBrainz",
    capabilities: &[Capability::Metadata],
    min_version: API_VERSION,
    budgets: Budgets {
        rate_limit: RATE_LIMIT,
        login_limit: None,
        expensive_endpoints: &[],
    },
    identity: IdentityRule::SingleUser,
    // No credential at all; the catalog class lets the web process use it
    // for search and Discover.
    secret_class: SecretClass::CatalogReadToken,
    lists: &[
        ListKind::Trending,
        ListKind::FreshReleases,
        ListKind::Popular,
    ],
};

/// Client options at the public budget, for `ListenBrainz` and the public
/// `MusicBrainz` servers, in a process that holds `percent` of the host's
/// budget (100 in single-process mode; web 70, worker 30 in split mode).
/// 503 pauses every caller. The `MusicBrainz` service's client is built
/// with [`service_options`], which lifts the budget for a mirror.
#[must_use]
pub fn client_options(percent: u32) -> ClientOptions {
    ClientOptions {
        rate_limit: starr_adapter_kit::share_of(RATE_LIMIT, percent),
        unavailable_is_throttle: true,
        max_wait: Some(MAX_WAIT),
        private_content: false,
    }
}

/// The budget towards the operator's own `MusicBrainz` mirror: 10 requests
/// per second with a burst of 5 (5 requests per 500 ms; the limiter spreads
/// them one every 100 ms). Fixed in code, no setting: far below what a
/// mirror serves, and enough for every page to answer without waiting.
pub const MIRROR_RATE_LIMIT: RateLimit = RateLimit {
    requests: 5,
    per: Duration::from_millis(500),
};

/// The public `MusicBrainz` servers: `musicbrainz.org` and its subdomains
/// (`beta.`, `test.`).
const PUBLIC_HOST: &str = "musicbrainz.org";

/// Whether `base` points at a public `MusicBrainz` server (its host is
/// `musicbrainz.org` or a subdomain of it, case and trailing dots ignored)
/// rather than an operator's own mirror. Any other host, IP literals
/// included, is a mirror. A URL without a host counts as public, the
/// cautious side.
#[must_use]
pub fn is_public_host(base: &Url) -> bool {
    match base.host() {
        Some(url::Host::Domain(domain)) => {
            let domain = domain.trim_end_matches('.').to_ascii_lowercase();
            domain == PUBLIC_HOST
                || domain
                    .strip_suffix(PUBLIC_HOST)
                    .is_some_and(|rest| rest.ends_with('.'))
        }
        Some(url::Host::Ipv4(_) | url::Host::Ipv6(_)) => false,
        None => true,
    }
}

/// Client options for the operator's `MusicBrainz` service at `base` in a
/// process that holds `percent` of the host's budget: the public budget
/// ([`client_options`]) for `musicbrainz.org` and its subdomains, the
/// [`MIRROR_RATE_LIMIT`] for any other host ([`is_public_host`]). Split
/// mode shares either budget the same way (web 70, worker 30); 503 pauses
/// every caller and [`MAX_WAIT`] holds for both.
#[must_use]
pub fn service_options(base: &Url, percent: u32) -> ClientOptions {
    let public = client_options(percent);
    if is_public_host(base) {
        public
    } else {
        ClientOptions {
            rate_limit: starr_adapter_kit::share_of(MIRROR_RATE_LIMIT, percent),
            ..public
        }
    }
}

/// The `ListenBrainz` client of a process holding `percent` of the budget.
pub fn listenbrainz_client(base: Url, percent: u32) -> Result<ServiceClient, AdapterError> {
    ServiceClient::public_with("listenbrainz", client_options(percent), base)
}

/// The client for `ListenBrainz`'s experimental data sets: another host,
/// so a budget of its own.
pub fn listenbrainz_labs_client(base: Url, percent: u32) -> Result<ServiceClient, AdapterError> {
    ServiceClient::public_with("listenbrainz-labs", client_options(percent), base)
}

/// The image reference of a release group's cover (`catalog_item`
/// convention: `<source>:<ref>`).
#[must_use]
pub fn cover_ref(release_group: Uuid) -> String {
    format!("caa:{}", mbid_text(release_group))
}

/// The `MusicBrainz` adapter. Cheap to clone.
#[derive(Debug, Clone)]
pub struct MusicBrainz {
    client: ServiceClient,
    listenbrainz: Option<ServiceClient>,
    listenbrainz_labs: Option<ServiceClient>,
    cache: Option<Arc<dyn ResponseCache>>,
    /// Fixed "today" for tests; the system date otherwise.
    today: Option<NaiveDate>,
}

impl MusicBrainz {
    /// The adapter over the instance's `MusicBrainz` client. Without
    /// [`Self::with_listenbrainz`] the lists are unavailable (the probe
    /// needs none).
    #[must_use]
    pub fn new(client: ServiceClient) -> Self {
        Self {
            client,
            listenbrainz: None,
            listenbrainz_labs: None,
            cache: None,
            today: None,
        }
    }

    /// Read the lists from `ListenBrainz` over `client`.
    #[must_use]
    pub fn with_listenbrainz(mut self, client: ServiceClient) -> Self {
        self.listenbrainz = Some(client);
        self
    }

    /// Read similar artists from `ListenBrainz`'s experimental data sets
    /// over `client`.
    #[must_use]
    pub fn with_listenbrainz_labs(mut self, client: ServiceClient) -> Self {
        self.listenbrainz_labs = Some(client);
        self
    }

    /// Cache responses in `cache`.
    #[must_use]
    pub fn with_cache(mut self, cache: Arc<dyn ResponseCache>) -> Self {
        self.cache = Some(cache);
        self
    }

    /// Use `today` for date windows instead of the system date.
    #[must_use]
    pub fn with_today(mut self, today: NaiveDate) -> Self {
        self.today = Some(today);
        self
    }

    fn today(&self) -> NaiveDate {
        self.today
            .unwrap_or_else(|| chrono::Utc::now().date_naive())
    }

    async fn get<T: DeserializeOwned>(
        &self,
        client: &ServiceClient,
        path: &str,
        query: &[(&str, String)],
        policy: CachePolicy,
    ) -> Result<T, AdapterError> {
        let cache = self
            .cache
            .as_deref()
            .map(|c| (c as &dyn ResponseCache, policy));
        client.get_json_cached(path, query, cache).await
    }

    /// A `ListenBrainz` lane request, read as `read` says.
    async fn lane<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
        read: LaneRead,
    ) -> Result<T, AdapterError> {
        let client = self.listenbrainz()?;
        match (read, self.cache.as_deref()) {
            (LaneRead::Refresh, Some(cache)) => {
                client
                    .get_json_refreshed(path, query, (cache, REFRESHED_LIST_CACHE))
                    .await
            }
            _ => self.get(client, path, query, LIST_CACHE).await,
        }
    }

    /// Fetch page 1 of a `ListenBrainz` lane (Trending, Popular, Fresh
    /// releases) now and replace its cached answer for a day
    /// ([`REFRESHED_LIST_CACHE`]), for the worker's `catalog.refresh-lists`:
    /// the web process's [`Catalog::list`] then reads it without a request.
    /// Returns the page as the web shows it (Fresh releases filtered by
    /// `relevance`); other lists are not refreshed ([`Page::end`]).
    pub async fn refresh_list(
        &self,
        list: ListKind,
        relevance: &Relevance,
    ) -> Result<Page<CatalogEntry>, AdapterError> {
        match list {
            ListKind::Trending => self.statistic("week", 1, LaneRead::Refresh).await,
            ListKind::Popular => self.statistic("month", 1, LaneRead::Refresh).await,
            ListKind::FreshReleases => self.fresh_releases(1, relevance, LaneRead::Refresh).await,
            ListKind::Upcoming
            | ListKind::OnServices
            | ListKind::TopRated
            | ListKind::New
            | ListKind::OnTheAir => Ok(Page::end()),
        }
    }

    /// `GET /ws/2/<path>` as JSON.
    async fn ws<T: DeserializeOwned>(
        &self,
        path: &str,
        mut query: Vec<(&str, String)>,
        policy: CachePolicy,
    ) -> Result<T, AdapterError> {
        query.push(("fmt", "json".to_owned()));
        self.get(&self.client, &format!("ws/2/{path}"), &query, policy)
            .await
    }

    fn listenbrainz(&self) -> Result<&ServiceClient, AdapterError> {
        self.listenbrainz
            .as_ref()
            .ok_or_else(|| AdapterError::Unknown("no ListenBrainz client".to_owned()))
    }

    async fn search_artists(
        &self,
        text: &str,
        offset: u32,
    ) -> Result<(Vec<CatalogEntry>, bool), AdapterError> {
        let wire: wire::ArtistSearchWire = self
            .ws("artist", search_query(text, offset), SEARCH_CACHE)
            .await?;
        let more = wire::has_more(wire.offset, wire.artists.len(), wire.count);
        Ok((
            wire.artists
                .into_iter()
                .filter_map(wire::ArtistWire::into_entry)
                .collect(),
            more,
        ))
    }

    async fn search_labels(
        &self,
        text: &str,
        offset: u32,
    ) -> Result<(Vec<CatalogEntry>, bool), AdapterError> {
        let wire: wire::LabelSearchWire = self
            .ws("label", search_query(text, offset), SEARCH_CACHE)
            .await?;
        let more = wire::has_more(wire.offset, wire.labels.len(), wire.count);
        Ok((
            wire.labels
                .into_iter()
                .filter_map(wire::LabelEntityWire::into_entry)
                .collect(),
            more,
        ))
    }

    /// One page of the album search, ordered by `ListenBrainz` listens
    /// (most first; ties and albums without listens keep the `MusicBrainz`
    /// order behind) and cached in that order under the search's own key
    /// for [`SEARCH_CACHE`], in the search's shape (an older Starr reads it
    /// as a plain search). Only the page's release-group MBIDs go to
    /// `ListenBrainz`, never the search text. When the order fails (see
    /// [`Self::search_listens`]) the search answers in `MusicBrainz` order,
    /// cached for [`UNRANKED_SEARCH_TTL`] only; it never fails for
    /// `ListenBrainz`.
    async fn search_albums(
        &self,
        text: &str,
        offset: u32,
    ) -> Result<(Vec<CatalogEntry>, bool), AdapterError> {
        let path = "ws/2/release-group";
        let mut query = search_query(text, offset);
        query.push(("fmt", "json".to_owned()));
        let cache = self.cache.as_deref();
        if let Some(cache) = cache
            && let Some(cached) = self
                .client
                .get_json_cache_only::<wire::ReleaseGroupSearchWire>(path, &query, cache)
                .await
        {
            return Ok(Self::album_hits(cached));
        }
        let raw: serde_json::Value = self.client.get_json_cached(path, &query, None).await?;
        // Every release group must read as the cache's readers will read
        // it, before ListenBrainz is asked or anything is stored.
        wire::ReleaseGroupSearchWire::deserialize(&raw)
            .map_err(|e| AdapterError::Unknown(format!("album search: {e}")))?;
        let mut found = wire::RawSearchWire::deserialize(&raw)
            .map_err(|e| AdapterError::Unknown(format!("album search: {e}")))?;
        let ttl = match self.search_listens(&found.release_groups).await {
            Ok(listens) => {
                found.order_by(&listens);
                SEARCH_CACHE.min_ttl
            }
            Err(_) => UNRANKED_SEARCH_TTL,
        };
        let body = serde_json::to_vec(&found).map_err(|e| AdapterError::Unknown(e.to_string()))?;
        let wire: wire::ReleaseGroupSearchWire =
            serde_json::from_slice(&body).map_err(|e| AdapterError::Unknown(e.to_string()))?;
        if let Some(cache) = cache {
            cache
                .put(&starr_adapter_kit::cache_key(path, &query), &body, ttl)
                .await;
        }
        Ok(Self::album_hits(wire))
    }

    fn album_hits(wire: wire::ReleaseGroupSearchWire) -> (Vec<CatalogEntry>, bool) {
        let more = wire::has_more(wire.offset, wire.release_groups.len(), wire.count);
        (
            wire.release_groups
                .into_iter()
                .filter_map(|rg| rg.into_entry(None))
                .collect(),
            more,
        )
    }

    /// Songs matching `text`, at most [`SONGS`], each with the official
    /// releases it is on, the artist's own before samplers: one recording
    /// search, its songs cached for [`SEARCH_CACHE`]. `MusicBrainz` cannot
    /// rank a title alone (it lists covers and namesakes alike), so `text`
    /// is always read as a title and an artist; a single word is not
    /// asked for, and a longer title alone finds little or nothing.
    pub async fn songs(&self, text: &str) -> Result<Vec<SongHit>, AdapterError> {
        const PATH: &str = "ws/2/recording";
        let Some(query) = songs::query(text) else {
            return Ok(Vec::new());
        };
        let query = [
            ("query", query),
            ("limit", SONG_RECORDINGS.to_string()),
            ("fmt", "json".to_owned()),
        ];
        let key = format!(
            "{SONG_KEY_PREFIX}{}",
            starr_adapter_kit::cache_key(PATH, &query)
        );
        let cache = self.cache.as_deref();
        let cached = match cache {
            Some(cache) => cache.get(&key).await,
            None => None,
        };
        // A body this Starr cannot read is asked for again.
        let cached = cached.and_then(|b| serde_json::from_slice::<Vec<songs::Song>>(&b).ok());
        let found = if let Some(found) = cached {
            found
        } else {
            let wire: wire::RecordingSearchWire =
                self.client.get_json_cached(PATH, &query, None).await?;
            let found = songs::songs(wire.recordings);
            if let Some(cache) = cache {
                let body =
                    serde_json::to_vec(&found).map_err(|e| AdapterError::Unknown(e.to_string()))?;
                cache.put(&key, &body, SEARCH_CACHE.min_ttl).await;
            }
            found
        };
        Ok(found.into_iter().map(songs::Song::into_hit).collect())
    }

    /// The listens of an album search's release groups: one popularity
    /// lookup, waited for at most [`SEARCH_LISTENS_WAIT`]. Fails when
    /// `ListenBrainz` is down, refuses (429) or answers in another shape,
    /// and at once, without a request, while it pauses (the client's own
    /// gate).
    async fn search_listens(
        &self,
        release_groups: &[serde_json::Value],
    ) -> Result<std::collections::HashMap<String, u64>, AdapterError> {
        tokio::time::timeout(SEARCH_LISTENS_WAIT, self.listens(release_groups))
            .await
            .map_err(|_| AdapterError::Transient("ListenBrainz answered too late".to_owned()))?
    }

    /// A sitewide release-group statistic (`week` or `month`), one page.
    async fn statistic(
        &self,
        range: &str,
        page: u32,
        read: LaneRead,
    ) -> Result<Page<CatalogEntry>, AdapterError> {
        let offset = (page - 1) * PAGE_SIZE;
        let wire: Option<wire::StatsWire> = self
            .lane(
                STATS_PATH,
                &[
                    ("range", range.to_owned()),
                    ("count", PAGE_SIZE.to_string()),
                    ("offset", offset.to_string()),
                ],
                read,
            )
            .await?;
        // 204: not computed yet.
        let Some(wire) = wire else {
            return Ok(Page::end());
        };
        let payload = wire.payload;
        let more = wire::has_more(
            payload.offset,
            payload.release_groups.len(),
            payload.total_release_group_count,
        );
        // Statistics count by artist credit and title, so one release
        // group can come back in two rows (e.g. credited with and without
        // a featured artist): keep its first, most listened one on the
        // page.
        let mut seen = std::collections::HashSet::new();
        Ok(Page {
            items: payload
                .release_groups
                .into_iter()
                .filter_map(wire::StatsReleaseGroupWire::into_entry)
                .filter(|e| seen.insert(e.item.id.clone()))
                .collect(),
            next: next_page(page, more),
        })
    }

    /// Recent and announced releases around today, newest first, filtered
    /// by the relevance's release types; paged here (`ListenBrainz` returns
    /// the whole window at once).
    async fn fresh_releases(
        &self,
        page: u32,
        relevance: &Relevance,
        read: LaneRead,
    ) -> Result<Page<CatalogEntry>, AdapterError> {
        let today = self.today();
        // The web process takes yesterday's cached answer too (usually the
        // worker's refresh, which runs every 12 hours): the request names
        // the day, and a window shifted by a day shows the same releases.
        let cached = match (read, self.cache.as_deref()) {
            (LaneRead::Cached, Some(cache)) => {
                let client = self.listenbrainz()?;
                let mut found = None;
                for day in [Some(today), today.pred_opt()].into_iter().flatten() {
                    found = client
                        .get_json_cache_only(FRESH_PATH, &fresh_query(day), cache)
                        .await;
                    if found.is_some() {
                        break;
                    }
                }
                found
            }
            _ => None,
        };
        let wire: wire::FreshWire = match cached {
            Some(wire) => wire,
            None => self.lane(FRESH_PATH, &fresh_query(today), read).await?,
        };
        let mut seen = std::collections::HashSet::new();
        let mut items: Vec<CatalogEntry> = wire
            .payload
            .releases
            .into_iter()
            .filter_map(wire::FreshReleaseWire::into_entry)
            .filter(|e| admitted(relevance, e))
            .filter(|e| seen.insert(e.item.id.clone()))
            .collect();
        items.sort_by_key(|e| std::cmp::Reverse(e.release_date));
        let start = usize::try_from((page - 1) * PAGE_SIZE).unwrap_or(usize::MAX);
        let size = PAGE_SIZE as usize;
        let more = items.len() > start.saturating_add(size);
        Ok(Page {
            items: items.into_iter().skip(start).take(size).collect(),
            next: next_page(page, more),
        })
    }

    /// An album: the release group with its genres, and the counted
    /// release with its tracklist and label (still two requests, both
    /// cached 7 days).
    async fn album(&self, id: Uuid) -> Result<CatalogDetails, AdapterError> {
        let mut rg: wire::ReleaseGroupWire = self
            .ws(
                &format!("release-group/{}", mbid_text(id)),
                vec![("inc", ALBUM_INC.to_owned())],
                DETAILS_CACHE,
            )
            .await?;
        let counted = wire::counted_release(&rg.releases).and_then(|r| mbid(&r.id));
        let release = match counted {
            Some(release) => Some(
                self.ws::<wire::ReleaseWire>(
                    &format!("release/{}", mbid_text(release)),
                    vec![("inc", RELEASE_INC.to_owned())],
                    DETAILS_CACHE,
                )
                .await?,
            ),
            None => None,
        };
        let release_count = u32::try_from(rg.releases.len()).unwrap_or(u32::MAX);
        let genres = wire::genre_names(std::mem::take(&mut rg.genres));
        let artists: Vec<Uuid> = rg
            .artist_credit
            .iter()
            .filter_map(|c| mbid(&c.artist.id))
            .collect();
        let mut entry = rg
            .into_entry(None)
            .ok_or_else(|| AdapterError::Unknown("release group without a valid id".to_owned()))?;
        if let Some(facts) = entry.album.as_mut() {
            facts.genres = genres;
            if let Some(release) = release {
                facts.track_count = Some(release.media.iter().map(|m| m.track_count).sum());
                facts.tracks = release.tracks(&facts.artist_credit);
                if let Some((name, id)) = release.label() {
                    facts.label = Some(name);
                    facts.label_id = id;
                }
                facts.tracklist_release = Some(TracklistRelease {
                    date: wire::partial_date(release.date.as_deref()),
                    country: release.country.filter(|c| !c.trim().is_empty()),
                    release_count,
                });
            }
        }
        let mut external_ids = vec![ExternalId::MbReleaseGroup(id)];
        external_ids.extend(artists.into_iter().map(ExternalId::MbArtist));
        Ok(details(entry, external_ids, Vec::new()))
    }

    /// A label with the release groups of its newest releases (at most
    /// [`LABEL_PAGES`] pages from the end, plus the first page when it
    /// adjoins them), each once, unfiltered: what the label page and a
    /// label follow count is `starr_core::catalog::label_albums`. Album
    /// credits are the release groups' own.
    async fn label(&self, id: Uuid) -> Result<CatalogDetails, AdapterError> {
        let label: wire::LabelEntityWire = self
            .ws(
                &format!("label/{}", mbid_text(id)),
                Vec::new(),
                DETAILS_CACHE,
            )
            .await?;
        let mut entry = label
            .into_entry()
            .ok_or_else(|| AdapterError::Unknown("label without a valid id".to_owned()))?;
        let first = self.label_releases(id, 0).await?;
        let mut pages = Vec::new();
        for offset in label_page_offsets(first.count) {
            pages.push(self.label_releases(id, offset).await?);
        }
        let keep_first = label_keeps_first_page(first.count);
        let mut seen = std::collections::HashSet::new();
        let albums: Vec<Child> = pages
            .into_iter()
            .chain(keep_first.then_some(first))
            .flat_map(|page| page.releases)
            .filter_map(|r| r.release_group.into_entry(None))
            .filter(|a| seen.insert(a.item.id.clone()))
            .map(|a| Child::Album(Box::new(a)))
            .collect();
        let facts = entry.label.take();
        let mut found = details(entry, vec![ExternalId::MbLabel(id)], albums);
        found.facts.label = facts;
        Ok(found)
    }

    /// One page of label `id`'s releases from `offset`.
    async fn label_releases(
        &self,
        id: Uuid,
        offset: u64,
    ) -> Result<wire::LabelReleasesWire, AdapterError> {
        self.ws(
            "release",
            vec![
                ("label", mbid_text(id)),
                ("inc", "release-groups+artist-credits".to_owned()),
                ("limit", BROWSE_LIMIT.to_string()),
                ("offset", offset.to_string()),
            ],
            LABEL_RELEASES_CACHE,
        )
        .await
    }

    /// An artist with its whole discography as the browse lists it, at
    /// most [`DISCOGRAPHY_PAGES`] pages ("Show all"), read from the cache as
    /// `read` says.
    pub async fn artist_discography(
        &self,
        item: &CatalogRef,
        read: DiscographyRead,
    ) -> Result<CatalogDetails, AdapterError> {
        let id = parse_artist(item)?;
        self.artist(id, read).await
    }

    async fn artist(
        &self,
        id: Uuid,
        read: DiscographyRead,
    ) -> Result<CatalogDetails, AdapterError> {
        let (entry, genres) = self.artist_lookup(id).await?;
        let albums = self
            .discography(id, &entry.title, &DiscographyRequest::Browse, read)
            .await?;
        Ok(self.artist_details(id, entry, genres, albums))
    }

    /// An artist with the albums `relevance` admits (the artist page's
    /// default view, and what `follows.check` reads): one release-group
    /// search built from the relevance's types instead of the unfiltered
    /// browse, paged at 100 up to [`DISCOGRAPHY_PAGES`] pages and stored
    /// like the browse, under its own key, read from the cache as `read`
    /// says. Release groups the search returns that the relevance does not
    /// admit are dropped.
    pub async fn artist_default_view(
        &self,
        item: &CatalogRef,
        relevance: &Relevance,
        read: DiscographyRead,
    ) -> Result<CatalogDetails, AdapterError> {
        let id = parse_artist(item)?;
        let (entry, genres) = self.artist_lookup(id).await?;
        let request = DiscographyRequest::Search(default_view_query(id, relevance));
        let albums = self
            .discography(id, &entry.title, &request, read)
            .await?
            .into_iter()
            .filter(|a| admitted(relevance, a))
            .collect();
        Ok(self.artist_details(id, entry, genres, albums))
    }

    /// The release groups `request` lists for artist `id` (named
    /// `artist`), paged at 100 up to [`DISCOGRAPHY_PAGES`] pages, each page
    /// read from the cache as `read` says. A page served stale starts one
    /// background refresh of the whole discography ([`Self::refresh`]). A
    /// release group on two pages appears once. Pages may come from
    /// different fetches (one refreshed while another is not yet); for a
    /// big discography a release group can then be missing until the next
    /// read, which is accepted.
    async fn discography(
        &self,
        id: Uuid,
        artist: &str,
        request: &DiscographyRequest,
        read: DiscographyRead,
    ) -> Result<Vec<CatalogEntry>, AdapterError> {
        let mut seen = std::collections::HashSet::new();
        let mut albums = Vec::new();
        let mut stale = false;
        for page in 0..DISCOGRAPHY_PAGES {
            let (wire, page_stale) = self
                .discography_page(&discography_query(id, request, page), read)
                .await?;
            stale |= page_stale;
            let more = wire::has_more(wire.offset, wire.release_groups.len(), wire.count);
            let empty = wire.release_groups.is_empty();
            albums.extend(
                wire.release_groups
                    .into_iter()
                    .filter_map(|rg| rg.into_entry(Some((artist, id))))
                    .filter(|a| seen.insert(a.item.id.clone())),
            );
            if !more || empty {
                break;
            }
        }
        if stale {
            self.refresh(id, artist, request);
        }
        Ok(albums)
    }

    /// One discography page and whether it was served stale. Without a
    /// cache it is fetched.
    async fn discography_page(
        &self,
        query: &[(&str, String)],
        read: DiscographyRead,
    ) -> Result<(wire::ReleaseGroupSearchWire, bool), AdapterError> {
        const PATH: &str = "ws/2/release-group";
        let Some(cache) = self.cache.as_deref() else {
            return Ok((self.client.get_json_cached(PATH, query, None).await?, false));
        };
        let key = discography_key(query);
        if let Some((page, age)) = self.client.get_json_cached_with_age(&key, cache).await {
            let stale = age >= DISCOGRAPHY_FRESH;
            if !stale || read == DiscographyRead::ServeStale {
                return Ok((page, stale));
            }
        }
        let page = self
            .client
            .get_json_stored(PATH, query, &key, (cache, DISCOGRAPHY_CACHE))
            .await?;
        Ok((page, false))
    }

    /// Refetch artist `id`'s discography `request` in the background and
    /// store it fresh, unless it is being refreshed already (keyed by its
    /// first page, on the shared client: once per process at a time). The
    /// page that found it stale has answered from the stored copy; a
    /// failing refresh keeps that copy.
    fn refresh(&self, id: Uuid, artist: &str, request: &DiscographyRequest) {
        let key = discography_key(&discography_query(id, request, 0));
        let (this, artist, request) = (self.clone(), artist.to_owned(), request.clone());
        self.client.refresh_once(&key, async move {
            this.discography(id, &artist, &request, DiscographyRead::FreshOnly)
                .await
                .map(drop)
        });
    }

    /// The artist itself with its genres (cached 7 days).
    async fn artist_lookup(&self, id: Uuid) -> Result<(CatalogEntry, Vec<Genre>), AdapterError> {
        let mut artist: wire::ArtistWire = self
            .ws(
                &format!("artist/{}", mbid_text(id)),
                vec![("inc", "genres".to_owned())],
                DETAILS_CACHE,
            )
            .await?;
        let genres: Vec<Genre> = wire::genre_names(std::mem::take(&mut artist.genres))
            .into_iter()
            .map(|name| Genre {
                kind: MediaKind::Artist,
                id: 0,
                name,
            })
            .collect();
        let entry = artist
            .into_entry()
            .ok_or_else(|| AdapterError::Unknown("artist without a valid id".to_owned()))?;
        Ok((entry, genres))
    }

    /// The artist's details with `albums` newest first (undated last) and
    /// the newest released album as its picture.
    fn artist_details(
        &self,
        id: Uuid,
        mut entry: CatalogEntry,
        genres: Vec<Genre>,
        mut albums: Vec<CatalogEntry>,
    ) -> CatalogDetails {
        albums.sort_by_key(|a| std::cmp::Reverse(a.release_date));
        // MusicBrainz has no artist pictures: the newest released album of
        // the followed types stands in.
        let today = self.today();
        let picture = Relevance::music_default();
        entry.poster = albums
            .iter()
            .filter(|a| a.release_date.is_some_and(|d| d <= today))
            .find(|a| admitted(&picture, a))
            .and_then(|a| a.poster.clone());
        let mut found = details(
            entry,
            vec![ExternalId::MbArtist(id)],
            albums
                .into_iter()
                .map(|a| Child::Album(Box::new(a)))
                .collect(),
        );
        found.genres = genres;
        found
    }

    /// The `MusicBrainz` search behind a genre lane: albums tagged with
    /// the genre, first released within the last year, by score. The
    /// window starts on the first of a month, so the request (and its
    /// cache key) stays the same between the worker's refresh and the
    /// web's reads for a whole month.
    fn genre_lane_request(&self, genre: &str) -> (String, Vec<(&'static str, String)>) {
        genre_lane_request(genre, lane_window_start(self.today()))
    }

    fn genre_lane_page(wire: wire::ReleaseGroupSearchWire) -> Page<CatalogEntry> {
        Page {
            items: wire
                .release_groups
                .into_iter()
                .filter_map(|rg| rg.into_entry(None))
                .collect(),
            // One page per lane: the background refresh keeps exactly that.
            next: None,
        }
    }

    /// Fetch a genre lane now and replace its cached page, for the worker's
    /// `catalog.refresh-lists`: it runs at the worker's share of the
    /// budget, so members never wait for it. The search's release groups
    /// are ranked by their `ListenBrainz` listens (one popularity lookup
    /// per lane), most listened first; those without listens are dropped.
    /// The ranked answer is cached where the web process reads the lane.
    /// Any failure (a 429 or 503, `ListenBrainz` down, an answer of another
    /// shape, a lane where nothing has listens) leaves the lane cached
    /// before until it expires. `genre` must be one of [`GENRES`].
    pub async fn refresh_genre_lane(
        &self,
        genre: &str,
    ) -> Result<Page<CatalogEntry>, AdapterError> {
        if !GENRES.iter().any(|(id, _)| *id == genre) {
            return Ok(Page::end());
        }
        // A paused ListenBrainz would fail the ranking: spare the search.
        if let Some(retry_after) = self.listenbrainz()?.throttled_for() {
            return Err(AdapterError::Throttled {
                retry_after: Some(retry_after),
            });
        }
        let (path, query) = self.genre_lane_request(genre);
        let raw: serde_json::Value = self.client.get_json_cached(&path, &query, None).await?;
        // Every release group must read as the web will read it, before
        // ListenBrainz is asked or anything is stored.
        wire::ReleaseGroupSearchWire::deserialize(&raw)
            .map_err(|e| AdapterError::Unknown(format!("genre lane: {e}")))?;
        let mut found = wire::RawSearchWire::deserialize(&raw)
            .map_err(|e| AdapterError::Unknown(format!("genre lane: {e}")))?;
        let searched = !found.release_groups.is_empty();
        let listens = self.listens(&found.release_groups).await?;
        found.rank_by(&listens);
        // A search with results but no release group with listens means
        // the popularity answer changed or is empty for now: keep the lane.
        if searched && found.release_groups.is_empty() {
            return Err(AdapterError::Unknown(
                "no release group of the lane has ListenBrainz listens".to_owned(),
            ));
        }
        let body = serde_json::to_vec(&found).map_err(|e| AdapterError::Unknown(e.to_string()))?;
        let wire: wire::ReleaseGroupSearchWire =
            serde_json::from_slice(&body).map_err(|e| AdapterError::Unknown(e.to_string()))?;
        if let Some(cache) = self.cache.as_deref() {
            cache
                .put(
                    &starr_adapter_kit::cache_key(&path, &query),
                    &body,
                    GENRE_LANE_CACHE.min_ttl,
                )
                .await;
        }
        Ok(Self::genre_lane_page(wire))
    }

    /// Listens per release group from `ListenBrainz`'s popularity lookup
    /// (`POST /1/popularity/release-group`, [V 11-07]); unknown ones are
    /// missing or 0.
    async fn listens(
        &self,
        release_groups: &[serde_json::Value],
    ) -> Result<std::collections::HashMap<String, u64>, AdapterError> {
        let ids: Vec<&str> = release_groups
            .iter()
            .filter_map(|rg| rg.get("id").and_then(serde_json::Value::as_str))
            .collect();
        if ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let found: Vec<wire::PopularityWire> = self
            .listenbrainz()?
            .post_json(
                POPULARITY_PATH,
                &serde_json::json!({ "release_group_mbids": ids }),
            )
            .await?;
        Ok(found
            .into_iter()
            .filter_map(|p| Some((p.release_group_mbid, p.total_listen_count?)))
            .collect())
    }

    /// Listens per release group of artist `item` (canonical release-group
    /// MBID to listens), from `ListenBrainz`'s top release groups of the
    /// artist: one `GET` that carries only the artist MBID. Cached for
    /// [`LISTENS_CACHE`] in a compact form (release group and listens; the
    /// answer itself runs to megabytes for a big artist). Entries without
    /// listens are left out; an artist `ListenBrainz` does not know has
    /// none. While `ListenBrainz` pauses, fails at once
    /// ([`AdapterError::Throttled`]) instead of waiting for the budget.
    pub async fn artist_listens(
        &self,
        item: &CatalogRef,
    ) -> Result<std::collections::HashMap<String, u64>, AdapterError> {
        if item.kind != MediaKind::Artist {
            return Err(AdapterError::NotFound(format!(
                "not an artist: {}",
                item.kind.as_str()
            )));
        }
        let id = parse_mbid(item)?;
        let path = format!("{ARTIST_LISTENS_PATH}/{}", mbid_text(id));
        let listenbrainz = self.listenbrainz()?;
        let cache = self.cache.as_deref();
        if let Some(cache) = cache
            && let Some(cached) = listenbrainz
                .get_json_cache_only::<Vec<wire::PopularityWire>>(&path, &[], cache)
                .await
        {
            return Ok(listens_by_release_group(cached));
        }
        if let Some(retry_after) = listenbrainz.throttled_for() {
            return Err(AdapterError::Throttled {
                retry_after: Some(retry_after),
            });
        }
        // An artist ListenBrainz does not know (404, or 204 without a body)
        // has no listens: cached like any answer, so its page asks nothing
        // the next time. Other failures are not cached.
        let fetched: Vec<wire::PopularityWire> = match listenbrainz
            .get_json_cached::<Option<Vec<wire::PopularityWire>>>(&path, &[], None)
            .await
        {
            Ok(found) => found.unwrap_or_default(),
            Err(AdapterError::NotFound(_)) => Vec::new(),
            Err(err) => return Err(err),
        };
        let compact: Vec<wire::PopularityWire> = fetched
            .into_iter()
            .filter_map(|p| {
                Some(wire::PopularityWire {
                    release_group_mbid: mbid_text(mbid(&p.release_group_mbid)?),
                    total_listen_count: Some(p.total_listen_count.filter(|n| *n > 0)?),
                })
            })
            .collect();
        if let Some(cache) = cache {
            let body =
                serde_json::to_vec(&compact).map_err(|e| AdapterError::Unknown(e.to_string()))?;
            cache
                .put(
                    &starr_adapter_kit::cache_key(&path, &[]),
                    &body,
                    LISTENS_CACHE.min_ttl,
                )
                .await;
        }
        Ok(listens_by_release_group(compact))
    }

    /// Up to [`SIMILAR_ARTISTS`] artists similar to artist `item`, the
    /// closest first ([`similar::order`]), with name and disambiguation
    /// only. Kept in that order for [`SIMILAR_TTL`] ([`NO_SIMILAR_TTL`]
    /// when there are none); a failure is not kept.
    pub async fn similar_artists(
        &self,
        item: &CatalogRef,
    ) -> Result<Vec<CatalogEntry>, AdapterError> {
        if item.kind != MediaKind::Artist {
            return Err(AdapterError::NotFound(format!(
                "not an artist: {}",
                item.kind.as_str()
            )));
        }
        let id = parse_mbid(item)?;
        let query = [
            ("artist_mbids", mbid_text(id)),
            ("algorithm", SIMILAR_ALGORITHM.to_owned()),
        ];
        let labs = self
            .listenbrainz_labs
            .as_ref()
            .ok_or_else(|| AdapterError::Unknown("no ListenBrainz labs client".to_owned()))?;
        let cache = self.cache.as_deref();
        if let Some(cache) = cache
            && let Some(kept) = labs
                .get_json_cache_only::<Vec<similar::Similar>>(SIMILAR_PATH, &query, cache)
                .await
        {
            return Ok(kept.into_iter().map(similar::Similar::into_entry).collect());
        }
        let found = tokio::time::timeout(SIMILAR_WAIT, self.read_similar(labs, id, &query))
            .await
            .map_err(|_| AdapterError::Transient("similar artists came too late".to_owned()))??;
        if let Some(cache) = cache {
            let ttl = if found.is_empty() {
                NO_SIMILAR_TTL
            } else {
                SIMILAR_TTL
            };
            let body =
                serde_json::to_vec(&found).map_err(|e| AdapterError::Unknown(e.to_string()))?;
            let key = starr_adapter_kit::cache_key(SIMILAR_PATH, &query);
            cache.put(&key, &body, ttl).await;
        }
        Ok(found
            .into_iter()
            .map(similar::Similar::into_entry)
            .collect())
    }

    /// The similar artists of artist `id` as `ListenBrainz` has them now,
    /// in the finished order: one request for the artists, one for how
    /// many people listen to them. Only artist MBIDs are sent. Fails, too,
    /// where the answers no longer look as Starr knows them.
    async fn read_similar(
        &self,
        labs: &ServiceClient,
        id: Uuid,
        query: &[(&str, String)],
    ) -> Result<Vec<similar::Similar>, AdapterError> {
        let listenbrainz = self.listenbrainz()?;
        // Either host pausing fails the row: spare the other request.
        if let Some(retry_after) = labs.throttled_for().or(listenbrainz.throttled_for()) {
            return Err(AdapterError::Throttled {
                retry_after: Some(retry_after),
            });
        }
        let found: Vec<wire::SimilarArtistWire> =
            match labs.get_json_cached(SIMILAR_PATH, query, None).await {
                // An unknown artist has an empty list: this address is gone.
                Err(AdapterError::NotFound(detail)) => {
                    return Err(AdapterError::Unknown(format!("similar artists: {detail}")));
                }
                answer => answer?,
            };
        if !found.is_empty() && found.iter().all(|a| mbid(&a.artist_mbid).is_none()) {
            return Err(AdapterError::Unknown(
                "no similar artist has a valid MBID".to_owned(),
            ));
        }
        let candidates = similar::candidates(id, found);
        if candidates.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<String> = candidates.iter().map(|a| mbid_text(a.id)).collect();
        let popularity: Vec<wire::ArtistPopularityWire> = listenbrainz
            .post_json(
                ARTIST_POPULARITY_PATH,
                &serde_json::json!({ "artist_mbids": ids }),
            )
            .await?;
        let answered: std::collections::HashMap<Uuid, Option<u32>> = popularity
            .into_iter()
            .filter_map(|p| Some((mbid(&p.artist_mbid)?, p.total_user_count)))
            .collect();
        // An unknown artist is answered without a count. One missing means
        // a cut answer, whose order would be wrong for a month.
        if candidates.iter().any(|a| !answered.contains_key(&a.id)) {
            return Err(AdapterError::Unknown(
                "listener counts of some similar artists are missing".to_owned(),
            ));
        }
        let listeners: std::collections::HashMap<Uuid, u32> = answered
            .into_iter()
            .filter_map(|(id, count)| Some((id, count?)))
            .collect();
        // Single artists may be unknown there; all of them means the answer
        // changed, and the order would be the raw one for a month.
        if listeners.values().all(|count| *count == 0) {
            return Err(AdapterError::Unknown(
                "no similar artist has a listener count".to_owned(),
            ));
        }
        Ok(similar::order(candidates, &listeners)
            .into_iter()
            .take(SIMILAR_ARTISTS)
            .map(similar::Similar::from)
            .collect())
    }

    /// A genre lane as the last refresh cached it, without any request
    /// (the web process); `None` when none is cached (not refreshed yet, or
    /// expired). `genre` must be one of [`GENRES`].
    pub async fn cached_genre_lane(&self, genre: &str) -> Option<Page<CatalogEntry>> {
        if !GENRES.iter().any(|(id, _)| *id == genre) {
            return None;
        }
        let cache = self.cache.as_deref()?;
        // This month's window; right after the month turned, the lane the
        // last refresh cached under the previous month's window.
        let since = lane_window_start(self.today());
        for since in [since, previous_window_start(since)] {
            let (path, query) = genre_lane_request(genre, since);
            if let Some(cached) = self.client.get_json_cache_only(&path, &query, cache).await {
                return Some(Self::genre_lane_page(cached));
            }
        }
        None
    }
}

/// The compact listens (see [`MusicBrainz::artist_listens`]) as a map.
fn listens_by_release_group(
    compact: Vec<wire::PopularityWire>,
) -> std::collections::HashMap<String, u64> {
    compact
        .into_iter()
        .filter_map(|p| Some((p.release_group_mbid, p.total_listen_count?)))
        .collect()
}

/// Join `listens` (canonical release-group MBID to listens, from
/// [`MusicBrainz::artist_listens`]) into the albums of an artist's
/// `details`. `ListenBrainz` only decorates: albums it does not list keep
/// no listens, and its entries outside `details` are never added.
pub fn add_listens<S: std::hash::BuildHasher>(
    details: &mut CatalogDetails,
    listens: &std::collections::HashMap<String, u64, S>,
) {
    for child in &mut details.children {
        if let Child::Album(album) = child {
            let found = listens.get(&album.item.id).copied();
            if let Some(facts) = album.album.as_mut() {
                facts.listens = found;
            }
        }
    }
}

/// The first day of a genre lane's window for `today`: the first of the
/// month a year back, so the request (and its cache key) stays the same
/// for a whole month.
fn lane_window_start(today: NaiveDate) -> NaiveDate {
    today
        .checked_sub_days(chrono::Days::new(GENRE_LANE_DAYS))
        .and_then(|d| d.with_day(1))
        .unwrap_or(today)
}

/// The window start of the month before `since`.
fn previous_window_start(since: NaiveDate) -> NaiveDate {
    since
        .checked_sub_days(chrono::Days::new(1))
        .and_then(|d| d.with_day(1))
        .unwrap_or(since)
}

/// The query of the Fresh releases around `day`.
fn fresh_query(day: NaiveDate) -> Vec<(&'static str, String)> {
    vec![
        ("release_date", day.format("%Y-%m-%d").to_string()),
        ("days", FRESH_DAYS.to_string()),
        ("sort", "release_date".to_owned()),
        ("past", "true".to_owned()),
        ("future", "true".to_owned()),
    ]
}

/// The search of a genre lane whose window starts on `since`.
fn genre_lane_request(genre: &str, since: NaiveDate) -> (String, Vec<(&'static str, String)>) {
    let query = format!(
        "tag:\"{}\" AND primarytype:album AND firstreleasedate:[{} TO *]",
        genre.replace(['"', '\\'], ""),
        since.format("%Y-%m-%d")
    );
    (
        "ws/2/release-group".to_owned(),
        vec![
            ("query", query),
            ("limit", PAGE_SIZE.to_string()),
            ("offset", "0".to_owned()),
            ("fmt", "json".to_owned()),
        ],
    )
}

/// The release-group search of an artist's albums that `relevance` admits.
/// Checked live 2026-12-10: for the default relevance it returns exactly
/// the default view, and `"compilation"` and `"live"` exclude just their
/// types; the names with a space, slash or hyphen are unchecked, and
/// whatever the search lets through is filtered by the relevance after. Built from the validated MBID and the relevance's
/// enums only: never from text a member typed. No release types means
/// every primary type; excluding every secondary type excludes any.
fn default_view_query(artist: Uuid, relevance: &Relevance) -> String {
    let mut clauses = vec![format!("arid:{}", mbid_text(artist))];
    if !relevance.release_types.is_empty() {
        let types: Vec<String> = relevance
            .release_types
            .iter()
            .map(|t| format!("primarytype:{}", t.as_str()))
            .collect();
        clauses.push(format!("AND ({})", types.join(" OR ")));
    }
    let excluded = &relevance.excluded_secondary_types;
    if SecondaryType::ALL.iter().all(|s| excluded.contains(s)) {
        clauses.push("NOT secondarytype:*".to_owned());
    } else {
        clauses.extend(
            SecondaryType::ALL
                .iter()
                .filter(|s| excluded.contains(s))
                .map(|s| format!("NOT secondarytype:\"{}\"", wire::secondary_type_name(*s))),
        );
    }
    clauses.join(" ")
}

/// The query of page `page` (from 0) of artist `id`'s discography
/// `request`.
fn discography_query(
    id: Uuid,
    request: &DiscographyRequest,
    page: u32,
) -> Vec<(&'static str, String)> {
    let mut query = match request {
        DiscographyRequest::Search(search) => vec![("query", search.clone())],
        DiscographyRequest::Browse => vec![
            ("artist", mbid_text(id)),
            ("inc", "artist-credits".to_owned()),
        ],
    };
    query.extend([
        ("limit", BROWSE_LIMIT.to_string()),
        ("offset", (page * BROWSE_LIMIT).to_string()),
        ("fmt", "json".to_owned()),
    ]);
    query
}

/// The cache key of a discography page: the request's, marked
/// ([`DISCOGRAPHY_KEY_PREFIX`]).
fn discography_key(query: &[(&str, String)]) -> String {
    format!(
        "{DISCOGRAPHY_KEY_PREFIX}{}",
        starr_adapter_kit::cache_key("ws/2/release-group", query)
    )
}

/// Whether a label with `count` releases keeps its first browse page: when
/// the newest [`LABEL_PAGES`] pages reach back into it (fewer than 300
/// releases), so the read is the whole label without a gap.
fn label_keeps_first_page(count: u64) -> bool {
    let limit = u64::from(BROWSE_LIMIT);
    count.saturating_sub(LABEL_PAGES * limit) < limit
}

/// The offsets read after the first browse page of a label with `count`
/// releases, newest first: pages from the end, at most [`LABEL_PAGES`],
/// never below the first page's end when that page is kept.
fn label_page_offsets(count: u64) -> Vec<u64> {
    let limit = u64::from(BROWSE_LIMIT);
    let floor = if label_keeps_first_page(count) {
        limit
    } else {
        count.saturating_sub(LABEL_PAGES * limit)
    };
    let mut offsets = Vec::new();
    let mut end = count;
    while end > floor {
        let offset = end.saturating_sub(limit).max(floor);
        offsets.push(offset);
        end = offset;
    }
    offsets
}

/// The MBID of an artist reference; anything else is not found.
fn parse_artist(item: &CatalogRef) -> Result<Uuid, AdapterError> {
    if item.kind != MediaKind::Artist {
        return Err(AdapterError::NotFound(format!(
            "not an artist: {}",
            item.kind.as_str()
        )));
    }
    parse_mbid(item)
}

/// Whether `relevance` admits an album entry by its types.
fn admitted(relevance: &Relevance, entry: &CatalogEntry) -> bool {
    entry
        .album
        .as_ref()
        .is_none_or(|a| relevance.admits_album(a.primary_type, &a.secondary_types))
}

fn details(
    entry: CatalogEntry,
    external_ids: Vec<ExternalId>,
    children: Vec<Child>,
) -> CatalogDetails {
    CatalogDetails {
        entry,
        external_ids,
        genres: Vec::new(),
        trailer: None,
        certifications: Vec::new(),
        watch_offers: Vec::new(),
        children,
        facts: starr_core::catalog::TitleFacts::default(),
    }
}

fn next_page(page: u32, more: bool) -> Option<u32> {
    (more && page < PAGE_CAP).then_some(page + 1)
}

/// Lucene query syntax characters `MusicBrainz` search would interpret;
/// member text is searched as typed.
fn escape_query(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "+-&|!(){}[]^\"~*?:\\/".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn search_query(text: &str, offset: u32) -> Vec<(&'static str, String)> {
    vec![
        ("query", escape_query(text)),
        ("limit", PAGE_SIZE.to_string()),
        ("offset", offset.to_string()),
    ]
}

fn parse_mbid(item: &CatalogRef) -> Result<Uuid, AdapterError> {
    mbid(&item.id)
        .filter(|id| mbid_text(*id) == item.id)
        .ok_or_else(|| AdapterError::NotFound(format!("not an MBID: {:?}", item.id)))
}

impl Probe for MusicBrainz {
    fn descriptor(&self) -> &'static AdapterDescriptor {
        &DESCRIPTOR
    }

    async fn probe(&self) -> Result<ProbeReport, AdapterError> {
        // Never cached: the probe must prove reachability now.
        let _: wire::ArtistWire = self
            .client
            .get_json_cached(
                &format!("ws/2/artist/{PROBE_ARTIST}"),
                &[("fmt", "json".to_owned())],
                None,
            )
            .await?;
        Ok(ProbeReport {
            version: API_VERSION,
        })
    }
}

impl Catalog for MusicBrainz {
    /// `MusicBrainz` has no languages, regions, providers or genres to
    /// configure: the empty value means "not offered".
    fn configuration(
        &self,
    ) -> impl std::future::Future<Output = Result<CatalogConfiguration, AdapterError>> + Send {
        std::future::ready(Ok(CatalogConfiguration::default()))
    }

    fn providers(
        &self,
        _kind: MediaKind,
        _region: &str,
    ) -> impl std::future::Future<Output = Result<Vec<WatchProvider>, AdapterError>> + Send {
        std::future::ready(Ok(Vec::new()))
    }

    /// Artists, then albums, then labels: one `MusicBrainz` search per requested kind
    /// and page; albums ordered by `ListenBrainz` listens
    /// ([`Self::search_albums`]). Only the label search may fail without
    /// failing the page.
    async fn search(&self, query: &SearchQuery<'_>) -> Result<Page<CatalogEntry>, AdapterError> {
        let text = query.text.trim();
        if text.is_empty() || !(1..=PAGE_CAP).contains(&query.page) {
            return Ok(Page::end());
        }
        let offset = (query.page - 1) * PAGE_SIZE;
        let mut items = Vec::new();
        let mut more = false;
        if query.kinds.contains(&MediaKind::Artist) {
            let (found, has_more) = self.search_artists(text, offset).await?;
            items.extend(found);
            more |= has_more;
        }
        if query.kinds.contains(&MediaKind::Album) {
            let (found, has_more) = self.search_albums(text, offset).await?;
            items.extend(found);
            more |= has_more;
        }
        // Labels come last and are the extra: a failed label search (the
        // public server answers "busy" now and then) leaves the artists and
        // albums already found, as before labels were searched.
        if query.kinds.contains(&MediaKind::Label)
            && let Ok((found, has_more)) = self.search_labels(text, offset).await
        {
            items.extend(found);
            more |= has_more;
        }
        Ok(Page {
            items,
            next: next_page(query.page, more),
        })
    }

    /// Album lanes from `ListenBrainz`. Trending and Popular are sitewide
    /// statistics without release types, so the relevance applies to Fresh
    /// releases only.
    async fn list(&self, query: &ListQuery<'_>) -> Result<Page<CatalogEntry>, AdapterError> {
        if query.kind != MediaKind::Album || !(1..=PAGE_CAP).contains(&query.page) {
            return Ok(Page::end());
        }
        // Lists take no filters: genre lanes are refreshed by the worker
        // (`refresh_genre_lane`) and read from the cache only
        // (`cached_genre_lane`), so no list call spends the web budget on
        // them.
        if query.filter.is_some() {
            return Ok(Page::end());
        }
        match query.list {
            ListKind::Trending => self.statistic("week", query.page, LaneRead::Cached).await,
            ListKind::Popular => self.statistic("month", query.page, LaneRead::Cached).await,
            ListKind::FreshReleases => {
                self.fresh_releases(query.page, query.relevance, LaneRead::Cached)
                    .await
            }
            ListKind::Upcoming
            | ListKind::OnServices
            | ListKind::TopRated
            | ListKind::New
            | ListKind::OnTheAir => Ok(Page::end()),
        }
    }

    async fn details(
        &self,
        item: &CatalogRef,
        _language: &str,
    ) -> Result<CatalogDetails, AdapterError> {
        let id = parse_mbid(item)?;
        match item.kind {
            MediaKind::Album => self.album(id).await,
            MediaKind::Artist => self.artist(id, DiscographyRead::FreshOnly).await,
            MediaKind::Label => self.label(id).await,
            MediaKind::Movie
            | MediaKind::Series
            | MediaKind::Scene
            | MediaKind::Performer
            | MediaKind::Studio
            | MediaKind::Podcast => Err(AdapterError::NotFound(format!(
                "not a MusicBrainz kind: {}",
                item.kind.as_str()
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_syntax_is_escaped() {
        assert_eq!(escape_query("AC/DC"), "AC\\/DC");
        assert_eq!(escape_query("a+b (live)"), "a\\+b \\(live\\)");
        assert_eq!(escape_query("Sigur Rós"), "Sigur Rós");
    }

    #[test]
    fn pages_stop_at_the_cap() {
        assert_eq!(next_page(1, true), Some(2));
        assert_eq!(next_page(1, false), None);
        assert_eq!(next_page(PAGE_CAP, true), None);
    }

    #[test]
    fn genre_lane_windows_start_on_the_first_of_a_month() {
        let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).unwrap();
        // The same window (cache key) for the whole month.
        assert_eq!(lane_window_start(d(2026, 11, 3)), d(2025, 11, 1));
        assert_eq!(lane_window_start(d(2026, 11, 30)), d(2025, 11, 1));
        assert_eq!(lane_window_start(d(2026, 12, 1)), d(2025, 12, 1));
        // After the turn, the web also reads the previous month's lane.
        assert_eq!(previous_window_start(d(2025, 12, 1)), d(2025, 11, 1));
        assert_eq!(previous_window_start(d(2025, 1, 1)), d(2024, 12, 1));
        let (_, q) = genre_lane_request("hip \"hop\"", d(2025, 11, 1));
        assert_eq!(
            q[0].1,
            "tag:\"hip hop\" AND primarytype:album AND firstreleasedate:[2025-11-01 TO *]"
        );
    }

    #[test]
    fn the_default_view_query_is_built_from_the_relevance_only() {
        use starr_core::catalog::{ReleaseType, SecondaryType};
        let id = mbid("a74b1b7f-71a5-4011-9441-d0b5e4122711").unwrap();
        // The default (verified live: Radiohead's 9 studio albums and EPs).
        assert_eq!(
            default_view_query(id, &Relevance::music_default()),
            "arid:a74b1b7f-71a5-4011-9441-d0b5e4122711 AND (primarytype:album OR primarytype:ep) NOT secondarytype:*"
        );
        // Every release type and secondary type: one quoted name each, from
        // the enums (never text a member typed).
        let everything_but = Relevance {
            release_types: ReleaseType::ALL.to_vec(),
            excluded_secondary_types: SecondaryType::ALL[1..].to_vec(),
            ..Relevance::default()
        };
        assert_eq!(
            default_view_query(id, &everything_but),
            "arid:a74b1b7f-71a5-4011-9441-d0b5e4122711 AND (primarytype:album OR primarytype:single OR primarytype:ep OR primarytype:broadcast OR primarytype:other) \
             NOT secondarytype:\"soundtrack\" NOT secondarytype:\"spokenword\" NOT secondarytype:\"interview\" \
             NOT secondarytype:\"audiobook\" NOT secondarytype:\"audio drama\" NOT secondarytype:\"live\" \
             NOT secondarytype:\"remix\" NOT secondarytype:\"dj-mix\" NOT secondarytype:\"mixtape/street\" \
             NOT secondarytype:\"demo\" NOT secondarytype:\"field recording\""
        );
        // No release types: no primary-type clause; nothing excluded: none.
        let any = Relevance::default();
        assert_eq!(
            default_view_query(id, &any),
            "arid:a74b1b7f-71a5-4011-9441-d0b5e4122711"
        );
        let singles_without_live = Relevance {
            release_types: vec![ReleaseType::Single],
            excluded_secondary_types: vec![SecondaryType::Live, SecondaryType::Live],
            ..Relevance::default()
        };
        assert_eq!(
            default_view_query(id, &singles_without_live),
            "arid:a74b1b7f-71a5-4011-9441-d0b5e4122711 AND (primarytype:single) NOT secondarytype:\"live\""
        );
    }

    #[test]
    fn a_label_reads_its_newest_pages_and_the_first_only_when_they_adjoin() {
        // Up to 100 releases: the first page is the label.
        assert!(label_keeps_first_page(0));
        assert_eq!(label_page_offsets(0), Vec::<u64>::new());
        assert_eq!(label_page_offsets(100), Vec::<u64>::new());
        // Small labels are read whole.
        assert!(label_keeps_first_page(130));
        assert_eq!(label_page_offsets(130), [100]);
        assert_eq!(label_page_offsets(250), [150, 100]);
        assert!(label_keeps_first_page(299));
        assert_eq!(label_page_offsets(299), [199, 100]);
        // Big labels: the newest 200 releases, without the oldest page.
        assert!(!label_keeps_first_page(300));
        assert_eq!(label_page_offsets(300), [200, 100]);
        assert!(!label_keeps_first_page(2328));
        assert_eq!(label_page_offsets(2328), [2228, 2128]);
    }

    #[test]
    fn covers_use_the_caa_reference() {
        let id = mbid("B1392450-E666-3926-A536-22C65F834433").unwrap();
        assert_eq!(cover_ref(id), "caa:b1392450-e666-3926-a536-22c65f834433");
    }
}
