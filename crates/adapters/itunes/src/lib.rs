//! iTunes podcast directory adapter: [`Probe`] and [`Catalog`] over the
//! iTunes Search API (search, lookup by iTunes ID) and Apple's marketing
//! RSS charts (the "Top podcasts" lane per storefront country), plus the
//! artwork client for Starr's image proxy ([`artwork`]).
//!
//! No credential. Apple allows about 20 calls per minute per IP and asks
//! for caching: Starr keeps the budget per host and process
//! ([`client_options`]: web 70 %, worker 30 % in split mode) and caches
//! search 1 h, details 1 day, charts 6 h. Starr sends
//! [`starr_adapter_kit::USER_AGENT`] (the project URL, nothing about the
//! operator). Feed URLs are only ever kept as their hash
//! ([`starr_adapter_kit::feed_hash`]).
//!
//! Facts used here and their evidence: `docs/concept/capabilities.md`,
//! "Podcast directories".

pub mod artwork;
mod wire;

use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use starr_adapter_kit::{AuthScheme, CachePolicy, ClientOptions, ResponseCache, ServiceClient};
use starr_core::adapters::{
    AdapterDescriptor, AdapterError, Budgets, Capability, IdentityRule, Probe, ProbeReport,
    RateLimit, SecretClass, Version,
};
use starr_core::catalog::{
    Catalog, CatalogConfiguration, CatalogDetails, CatalogEntry, CatalogRef, ExternalId, Genre,
    ListKind, ListQuery, MediaKind, PODCAST_DEFAULT_COUNTRY, Page, Region, SearchQuery, TitleFacts,
    WatchProvider,
};
use starr_core::source::FeedUrl;
use url::Url;

/// The directory needs no credential.
pub const AUTH: AuthScheme = AuthScheme::None;

/// Base URL operators enter for the iTunes Search API.
pub const API_BASE: &str = "https://itunes.apple.com";

/// Base URL of Apple's marketing RSS charts (fixed; not an operator
/// setting).
pub const CHARTS_BASE: &str = "https://rss.marketingtools.apple.com";

/// The Search API has no version; this stands for "the current one".
const API_VERSION: Version = Version::new(1, 0, 0, 0);

/// A podcast every storefront lists (The Daily): the probe looks it up.
const PROBE_PODCAST: &str = "1200361736";

/// Results per search (one page) and per chart page.
pub const PAGE_SIZE: u32 = 25;

/// Places of the chart Starr reads (100 works, 200 fails).
pub const CHART_SIZE: u32 = 100;

/// Longest a request waits for its turn in the budget before it fails as
/// busy ([`AdapterError::Throttled`]).
pub const MAX_WAIT: Duration = Duration::from_secs(15);

/// About 20 calls per minute per IP (Search API documentation), per host:
/// one call every three seconds, without a burst, so no minute holds more
/// than 20 even right after a start (in split mode at most one call more
/// per process).
pub const RATE_LIMIT: RateLimit = RateLimit {
    requests: 1,
    per: Duration::from_secs(3),
};

/// Cache lifetimes, fixed (Apple's headers vary): search 1 h, details 1
/// day, charts 6 h.
pub const SEARCH_CACHE: CachePolicy = fixed(Duration::from_hours(1));
pub const DETAILS_CACHE: CachePolicy = fixed(Duration::from_hours(24));
pub const CHART_CACHE: CachePolicy = fixed(Duration::from_hours(6));

const fn fixed(ttl: Duration) -> CachePolicy {
    CachePolicy {
        min_ttl: ttl,
        max_ttl: ttl,
    }
}

pub const DESCRIPTOR: AdapterDescriptor = AdapterDescriptor {
    type_id: "itunes",
    display_name: "Apple Podcasts directory",
    capabilities: &[Capability::Metadata],
    min_version: API_VERSION,
    budgets: Budgets {
        rate_limit: RATE_LIMIT,
        login_limit: None,
        expensive_endpoints: &[],
    },
    identity: IdentityRule::SingleUser,
    // No credential at all; the catalog class lets the web process use it
    // for search and Discover (like MusicBrainz).
    secret_class: SecretClass::CatalogReadToken,
    // The charts: "Top podcasts".
    lists: &[ListKind::Popular],
};

/// The storefronts Starr offers as a podcast category's country: ISO
/// 3166-1 code and English name. Apple answers an unknown country with
/// 400 (search) or 500 (charts), so the relevance only takes these.
pub const COUNTRIES: &[(&str, &str)] = &[
    ("AE", "United Arab Emirates"),
    ("AR", "Argentina"),
    ("AT", "Austria"),
    ("AU", "Australia"),
    ("BE", "Belgium"),
    ("BG", "Bulgaria"),
    ("BR", "Brazil"),
    ("CA", "Canada"),
    ("CH", "Switzerland"),
    ("CL", "Chile"),
    ("CO", "Colombia"),
    ("CY", "Cyprus"),
    ("CZ", "Czechia"),
    ("DE", "Germany"),
    ("DK", "Denmark"),
    ("EE", "Estonia"),
    ("ES", "Spain"),
    ("FI", "Finland"),
    ("FR", "France"),
    ("GB", "United Kingdom"),
    ("GR", "Greece"),
    ("HK", "Hong Kong"),
    ("HR", "Croatia"),
    ("HU", "Hungary"),
    ("ID", "Indonesia"),
    ("IE", "Ireland"),
    ("IL", "Israel"),
    ("IN", "India"),
    ("IS", "Iceland"),
    ("IT", "Italy"),
    ("JP", "Japan"),
    ("KR", "South Korea"),
    ("LT", "Lithuania"),
    ("LU", "Luxembourg"),
    ("LV", "Latvia"),
    ("MT", "Malta"),
    ("MX", "Mexico"),
    ("MY", "Malaysia"),
    ("NL", "Netherlands"),
    ("NO", "Norway"),
    ("NZ", "New Zealand"),
    ("PE", "Peru"),
    ("PH", "Philippines"),
    ("PL", "Poland"),
    ("PT", "Portugal"),
    ("RO", "Romania"),
    ("SA", "Saudi Arabia"),
    ("SE", "Sweden"),
    ("SG", "Singapore"),
    ("SI", "Slovenia"),
    ("SK", "Slovakia"),
    ("TH", "Thailand"),
    ("TR", "Türkiye"),
    ("TW", "Taiwan"),
    ("US", "United States"),
    ("VN", "Vietnam"),
    ("ZA", "South Africa"),
];

/// Client options for the directory and the charts in a process that
/// holds `percent` of the host's budget (100 in single-process mode; web
/// 70, worker 30 in split mode: 14 and 6 calls a minute).
#[must_use]
pub fn client_options(percent: u32) -> ClientOptions {
    ClientOptions {
        rate_limit: starr_adapter_kit::share_of(RATE_LIMIT, percent),
        unavailable_is_throttle: false,
        max_wait: Some(MAX_WAIT),
        private_content: false,
    }
}

/// The charts client of a process holding `percent` of the budget.
pub fn charts_client(base: Url, percent: u32) -> Result<ServiceClient, AdapterError> {
    ServiceClient::public_with("itunes-charts", client_options(percent), base)
}

/// What the directory offers to choose: its storefront countries only.
/// Static, so a relevance is validated without opening the catalog.
#[must_use]
pub fn directory_configuration() -> CatalogConfiguration {
    CatalogConfiguration {
        countries: COUNTRIES
            .iter()
            .map(|(code, name)| Region {
                code: (*code).to_owned(),
                english_name: (*name).to_owned(),
                native_name: String::new(),
            })
            .collect(),
        ..CatalogConfiguration::default()
    }
}

/// The iTunes adapter. Cheap to clone.
#[derive(Debug, Clone)]
pub struct ITunes {
    client: ServiceClient,
    charts: Option<ServiceClient>,
    cache: Option<Arc<dyn ResponseCache>>,
    /// Storefront of search and details (ISO 3166-1, lower case).
    country: String,
}

impl ITunes {
    /// The adapter over the instance's directory client. Without
    /// [`Self::with_charts`] the lane is unavailable (the probe needs
    /// none).
    #[must_use]
    pub fn new(client: ServiceClient) -> Self {
        Self {
            client,
            charts: None,
            cache: None,
            country: PODCAST_DEFAULT_COUNTRY.to_ascii_lowercase(),
        }
    }

    /// Read the charts over `client`.
    #[must_use]
    pub fn with_charts(mut self, client: ServiceClient) -> Self {
        self.charts = Some(client);
        self
    }

    /// Cache responses in `cache`.
    #[must_use]
    pub fn with_cache(mut self, cache: Arc<dyn ResponseCache>) -> Self {
        self.cache = Some(cache);
        self
    }

    /// Search and look up in storefront `country` (the category's
    /// relevance; unknown codes are kept out by its validation). A blank
    /// one keeps the default.
    #[must_use]
    pub fn with_country(mut self, country: &str) -> Self {
        let country = country.trim();
        if !country.is_empty() {
            self.country = country.to_ascii_lowercase();
        }
        self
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

    /// One chart page of storefront `country`: the whole chart is one
    /// cached answer, paged here.
    async fn chart(&self, country: &str, page: u32) -> Result<Page<CatalogEntry>, AdapterError> {
        let charts = self
            .charts
            .as_ref()
            .ok_or_else(|| AdapterError::Unknown("no charts client".to_owned()))?;
        let country = country.trim().to_ascii_lowercase();
        if country.len() != 2 || !country.bytes().all(|b| b.is_ascii_lowercase()) {
            return Err(AdapterError::Rejected(format!(
                "not a storefront country: {country:?}"
            )));
        }
        let wire: wire::ChartWire = self
            .get(
                charts,
                &format!("api/v2/{country}/podcasts/top/{CHART_SIZE}/podcasts.json"),
                &[],
                CHART_CACHE,
            )
            .await?;
        let entries: Vec<CatalogEntry> = wire
            .feed
            .results
            .into_iter()
            .filter_map(wire::ChartEntryWire::into_entry)
            .collect();
        let size = PAGE_SIZE as usize;
        let start = usize::try_from(page.saturating_sub(1))
            .unwrap_or(usize::MAX)
            .saturating_mul(size);
        let more = entries.len() > start.saturating_add(size);
        Ok(Page {
            items: entries.into_iter().skip(start).take(size).collect(),
            next: more.then_some(page + 1),
        })
    }
}

/// What subscribing a podcast at a source needs from the directory: read
/// fresh by [`ITunes::podcast_feed`], never cached. The feed URL may carry
/// a secret: it shows in no `Debug` output.
#[derive(Debug, Clone)]
pub struct PodcastFeed {
    pub title: String,
    pub author: Option<String>,
    pub feed_url: FeedUrl,
    /// The artwork on Apple's CDN (https only), for the source to fetch.
    pub image_url: Option<String>,
}

/// Largest lookup answer read when subscribing (one podcast's result).
const MAX_LOOKUP_BODY: usize = 1024 * 1024;

impl ITunes {
    /// The feed of podcast `id` for subscribing it at a source: looked up
    /// now (a feed moves), not cached (the URL is kept nowhere), and an
    /// answer that does not parse is reported by position only (it would
    /// quote the URL). Not found without a feed.
    pub async fn podcast_feed(&self, id: u64) -> Result<PodcastFeed, AdapterError> {
        let path = format!("lookup?id={id}&country={}", self.country);
        let response = self.client.get_bytes(&path, None, MAX_LOOKUP_BODY).await?;
        let wire: wire::ResultsWire = serde_json::from_slice(&response.body).map_err(|err| {
            AdapterError::Unknown(format!(
                "the lookup of podcast {id} is not the expected JSON (line {}, column {})",
                err.line(),
                err.column()
            ))
        })?;
        wire.results
            .into_iter()
            .find(|r| r.is_podcast() && r.collection_id == Some(id))
            .and_then(wire::ResultWire::into_feed)
            .ok_or_else(|| AdapterError::NotFound(format!("no podcast {id} with a feed")))
    }
}

/// The iTunes ID of a podcast ref: canonical digits only.
fn podcast_id(item: &CatalogRef) -> Result<u64, AdapterError> {
    item.id
        .parse::<u64>()
        .ok()
        .filter(|id| *id > 0 && id.to_string() == item.id && item.kind == MediaKind::Podcast)
        .ok_or_else(|| AdapterError::NotFound(format!("not an iTunes podcast: {:?}", item.id)))
}

impl Probe for ITunes {
    fn descriptor(&self) -> &'static AdapterDescriptor {
        &DESCRIPTOR
    }

    async fn probe(&self) -> Result<ProbeReport, AdapterError> {
        // Never cached: the probe must prove reachability now.
        let _: wire::ResultsWire = self
            .client
            .get_json_cached(
                "lookup",
                &[
                    ("id", PROBE_PODCAST.to_owned()),
                    ("country", self.country.clone()),
                ],
                None,
            )
            .await?;
        Ok(ProbeReport {
            version: API_VERSION,
        })
    }
}

impl Catalog for ITunes {
    /// Only the storefront countries; no languages, providers or genres to
    /// configure.
    fn configuration(
        &self,
    ) -> impl std::future::Future<Output = Result<CatalogConfiguration, AdapterError>> + Send {
        std::future::ready(Ok(directory_configuration()))
    }

    fn providers(
        &self,
        _kind: MediaKind,
        _region: &str,
    ) -> impl std::future::Future<Output = Result<Vec<WatchProvider>, AdapterError>> + Send {
        std::future::ready(Ok(Vec::new()))
    }

    /// Podcasts in the storefront: one page of [`PAGE_SIZE`].
    async fn search(&self, query: &SearchQuery<'_>) -> Result<Page<CatalogEntry>, AdapterError> {
        let text = query.text.trim();
        if text.is_empty() || query.page != 1 || !query.kinds.contains(&MediaKind::Podcast) {
            return Ok(Page::end());
        }
        let wire: wire::ResultsWire = self
            .get(
                &self.client,
                "search",
                &[
                    ("term", text.to_owned()),
                    ("media", "podcast".to_owned()),
                    ("entity", "podcast".to_owned()),
                    ("country", self.country.clone()),
                    ("limit", PAGE_SIZE.to_string()),
                ],
                SEARCH_CACHE,
            )
            .await?;
        Ok(Page {
            items: wire
                .results
                .into_iter()
                .filter_map(wire::ResultWire::into_entry)
                .collect(),
            next: None,
        })
    }

    /// The "Top podcasts" chart of the relevance's country (`Popular`);
    /// every other list is empty.
    async fn list(&self, query: &ListQuery<'_>) -> Result<Page<CatalogEntry>, AdapterError> {
        if query.kind != MediaKind::Podcast
            || query.list != ListKind::Popular
            || query.filter.is_some()
            || query.page == 0
        {
            return Ok(Page::end());
        }
        let country = query
            .relevance
            .country
            .as_deref()
            .unwrap_or(PODCAST_DEFAULT_COUNTRY);
        self.chart(country, query.page).await
    }

    /// A podcast by its iTunes ID; anything the lookup answers that is not
    /// that podcast (an artist, an album) is not found.
    async fn details(
        &self,
        item: &CatalogRef,
        _language: &str,
    ) -> Result<CatalogDetails, AdapterError> {
        let id = podcast_id(item)?;
        let wire: wire::ResultsWire = self
            .get(
                &self.client,
                "lookup",
                &[("id", id.to_string()), ("country", self.country.clone())],
                DETAILS_CACHE,
            )
            .await?;
        let found = wire
            .results
            .into_iter()
            .find(|r| r.is_podcast() && r.collection_id == Some(id))
            .ok_or_else(|| AdapterError::NotFound(format!("no podcast {id}")))?;
        let mut external_ids = vec![ExternalId::ItunesPodcast(id)];
        if let Some(hash) = found.feed_hash() {
            external_ids.push(ExternalId::PodcastFeed(hash));
        }
        let entry = found
            .into_entry()
            .ok_or_else(|| AdapterError::Unknown(format!("podcast {id} without a title")))?;
        let genres = entry.podcast.as_ref().map_or_else(Vec::new, |p| {
            p.genres
                .iter()
                .map(|name| Genre {
                    kind: MediaKind::Podcast,
                    id: 0,
                    name: name.clone(),
                })
                .collect()
        });
        Ok(CatalogDetails {
            entry,
            external_ids,
            genres,
            trailer: None,
            certifications: Vec::new(),
            watch_offers: Vec::new(),
            children: Vec::new(),
            facts: TitleFacts::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_is_split_fourteen_to_six() {
        // No burst: one call at a time, in every process.
        assert_eq!(RATE_LIMIT.requests, 1);
        assert_eq!(client_options(70).rate_limit.requests, 1);
        assert_eq!(client_options(30).rate_limit.requests, 1);
        // Per minute: 20 alone, 14 in the web process, 6 in the worker.
        let per_minute = |percent| {
            let limit = client_options(percent).rate_limit;
            f64::from(limit.requests) * 60.0 / limit.per.as_secs_f64()
        };
        assert!((per_minute(100) - 20.0).abs() < 0.01);
        assert!((per_minute(70) - 14.0).abs() < 0.01);
        assert!((per_minute(30) - 6.0).abs() < 0.01);
        assert_eq!(client_options(70).max_wait, Some(MAX_WAIT));
    }

    #[test]
    fn countries_are_upper_case_codes_and_unique() {
        let mut codes: Vec<_> = COUNTRIES.iter().map(|(c, _)| *c).collect();
        assert!(
            codes
                .iter()
                .all(|c| c.len() == 2 && c.bytes().all(|b| b.is_ascii_uppercase()))
        );
        assert!(codes.contains(&PODCAST_DEFAULT_COUNTRY));
        let total = codes.len();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), total);
    }

    #[test]
    fn only_canonical_podcast_ids_are_looked_up() {
        let r = |kind, id: &str| CatalogRef {
            kind,
            id: id.to_owned(),
        };
        assert_eq!(
            podcast_id(&r(MediaKind::Podcast, "1451109634")).ok(),
            Some(1_451_109_634)
        );
        for bad in ["", "0", "01", "+1", " 1", "x"] {
            assert!(podcast_id(&r(MediaKind::Podcast, bad)).is_err(), "{bad:?}");
        }
        assert!(podcast_id(&r(MediaKind::Album, "1451109634")).is_err());
    }
}
