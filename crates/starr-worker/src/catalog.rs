//! Catalog access: the catalog adapter of a service instance (TMDB,
//! `MusicBrainz`, `StashDB`, the iTunes podcast directory or Deezer) over
//! the instance's shared client, with responses cached in the
//! `catalog_cache` table; Deezer's never are (its terms allow no local
//! copies).
//!
//! Catalog read tokens are sealed to the web-held key, so [`CatalogAccess`]
//! works in the web process (interactive search, discover, the relevance
//! preview) as well as in the worker (checks, catalog jobs). It opens
//! catalog tokens only: an instance whose adapter is not a catalog, or whose
//! credential is a service credential, is refused before anything is
//! decrypted.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use chrono::Utc;
use secrecy::SecretString;
use starr_adapter_deezer::Deezer;
use starr_adapter_itunes::ITunes;
use starr_adapter_kit::{AgedBody, BoxFuture, ClientPool, ResponseCache, ServiceClient};
pub use starr_adapter_musicbrainz::DiscographyRead;
use starr_adapter_musicbrainz::{GENRES, MusicBrainz};
use starr_adapter_stashdb::StashDb;
use starr_adapter_tmdb::Tmdb;
use starr_core::adapters::{AdapterDescriptor, AdapterError, Probe, ProbeReport, SecretClass};
use starr_core::catalog::{
    Catalog, CatalogConfiguration, CatalogDetails, CatalogEntry, CatalogRef, ListKind, ListQuery,
    MediaKind, Page, Relevance, SearchQuery, SongHit, WatchProvider,
};
use starr_core::jobs::{Expectation, ItemOutcome, Report, ReportItem};
use starr_core::members::Category;
use starr_db::services::ServiceConnection;
use starr_db::{Database, DbError};
use starr_secrets::CatalogTokenKey;
use url::Url;

use crate::covers::WarmReport;
use crate::services::{CODE_CREDENTIALS_UNREADABLE, Failure, build_client};
use crate::{JobContext, JobError, SystemJobs};

/// Rows kept in `catalog_cache` at most; housekeeping deletes the
/// soonest-expiring beyond it. Lists and details are a few KB each.
pub const CATALOG_CACHE_MAX_ROWS: u32 = 20_000;

/// Error code of a catalog instance the process cannot open because it has
/// no web key (a split-mode worker that has not found `web.key` yet).
pub const CODE_CATALOG_KEY_UNAVAILABLE: &str = "catalog_key_unavailable";

/// `app_meta` key holding the recipient (public key) catalog tokens are
/// sealed for: the web key's. Published by the web side; the worker reads
/// it to re-seal TMDB tokens it still holds under its own key.
pub const CATALOG_RECIPIENT_META_KEY: &str = "catalog_tokens_recipient";

/// Response cache of one service instance in `catalog_cache`. Best effort:
/// database errors are logged and count as a miss.
#[derive(Debug)]
pub struct DbResponseCache {
    db: Database,
    instance_id: i64,
}

impl DbResponseCache {
    #[must_use]
    pub fn new(db: Database, instance_id: i64) -> Self {
        Self { db, instance_id }
    }
}

impl ResponseCache for DbResponseCache {
    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Option<Vec<u8>>> {
        Box::pin(async move {
            match self
                .db
                .catalog_cache_get(self.instance_id, key, Utc::now())
                .await
            {
                Ok(hit) => hit,
                Err(err) => {
                    tracing::warn!(service = self.instance_id, error = %err, "catalog cache read failed");
                    None
                }
            }
        })
    }

    fn get_with_age<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Option<AgedBody>> {
        Box::pin(async move {
            match self
                .db
                .catalog_cache_get_aged(self.instance_id, key, Utc::now())
                .await
            {
                Ok(hit) => hit.map(|(body, age)| AgedBody { body, age }),
                Err(err) => {
                    tracing::warn!(service = self.instance_id, error = %err, "catalog cache read failed");
                    None
                }
            }
        })
    }

    fn put<'a>(&'a self, key: &'a str, body: &'a [u8], ttl: Duration) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Err(err) = self
                .db
                .catalog_cache_put(self.instance_id, key, body, Utc::now(), ttl)
                .await
            {
                tracing::warn!(service = self.instance_id, error = %err, "catalog cache write failed");
            }
        })
    }
}

/// Why no catalog could be opened for an instance.
#[derive(Debug, thiserror::Error)]
pub enum CatalogOpenError {
    #[error("service {0} does not exist")]
    Missing(i64),
    #[error("service {id} is a {adapter_type}, not a catalog")]
    NotACatalog { id: i64, adapter_type: String },
    /// The client could not be built (unknown adapter, unreadable or not
    /// yet re-sealed credential, no web key, invalid URL); `code` as in
    /// `services.check`.
    #[error("{detail}")]
    Unavailable { code: &'static str, detail: String },
    /// Music needs a `MusicBrainz` service (the public server or a
    /// mirror): there is none, so nothing is asked.
    #[error("no MusicBrainz service: music needs one")]
    NoMusicBrainz,
    #[error(transparent)]
    Db(#[from] DbError),
}

impl From<Failure> for CatalogOpenError {
    fn from(f: Failure) -> Self {
        Self::Unavailable {
            code: f.code,
            detail: f.detail,
        }
    }
}

/// A catalog adapter of one of the known types. [`Catalog`] is not object
/// safe (its methods return `impl Future`), so callers get this enum.
#[derive(Debug, Clone)]
pub enum AnyCatalog {
    Tmdb(Tmdb),
    MusicBrainz(MusicBrainz),
    /// The private category's catalog: only ever opened by code paths
    /// behind the privacy gate.
    StashDb(StashDb),
    /// The podcasts category's directory.
    Itunes(ITunes),
    /// The music category's optional search source: opened without a
    /// response cache, so nothing it answers is stored.
    Deezer(Deezer),
}

impl Probe for AnyCatalog {
    fn descriptor(&self) -> &'static AdapterDescriptor {
        match self {
            Self::Tmdb(c) => c.descriptor(),
            Self::MusicBrainz(c) => c.descriptor(),
            Self::StashDb(c) => c.descriptor(),
            Self::Itunes(c) => c.descriptor(),
            Self::Deezer(c) => c.descriptor(),
        }
    }

    async fn probe(&self) -> Result<ProbeReport, AdapterError> {
        match self {
            Self::Tmdb(c) => c.probe().await,
            Self::MusicBrainz(c) => c.probe().await,
            Self::StashDb(c) => c.probe().await,
            Self::Itunes(c) => c.probe().await,
            Self::Deezer(c) => c.probe().await,
        }
    }
}

impl Catalog for AnyCatalog {
    async fn configuration(&self) -> Result<CatalogConfiguration, AdapterError> {
        match self {
            Self::Tmdb(c) => c.configuration().await,
            Self::MusicBrainz(c) => c.configuration().await,
            Self::StashDb(c) => c.configuration().await,
            Self::Itunes(c) => c.configuration().await,
            Self::Deezer(c) => c.configuration().await,
        }
    }

    async fn providers(
        &self,
        kind: MediaKind,
        region: &str,
    ) -> Result<Vec<WatchProvider>, AdapterError> {
        match self {
            Self::Tmdb(c) => c.providers(kind, region).await,
            Self::MusicBrainz(c) => c.providers(kind, region).await,
            Self::StashDb(c) => c.providers(kind, region).await,
            Self::Itunes(c) => c.providers(kind, region).await,
            Self::Deezer(c) => c.providers(kind, region).await,
        }
    }

    async fn search(&self, query: &SearchQuery<'_>) -> Result<Page<CatalogEntry>, AdapterError> {
        match self {
            Self::Tmdb(c) => c.search(query).await,
            Self::MusicBrainz(c) => c.search(query).await,
            Self::StashDb(c) => c.search(query).await,
            Self::Itunes(c) => c.search(query).await,
            Self::Deezer(c) => c.search(query).await,
        }
    }

    async fn list(&self, query: &ListQuery<'_>) -> Result<Page<CatalogEntry>, AdapterError> {
        match self {
            Self::Tmdb(c) => c.list(query).await,
            Self::MusicBrainz(c) => c.list(query).await,
            Self::StashDb(c) => c.list(query).await,
            Self::Itunes(c) => c.list(query).await,
            Self::Deezer(c) => c.list(query).await,
        }
    }

    async fn details(
        &self,
        item: &CatalogRef,
        language: &str,
    ) -> Result<CatalogDetails, AdapterError> {
        match self {
            Self::Tmdb(c) => c.details(item, language).await,
            Self::MusicBrainz(c) => c.details(item, language).await,
            Self::StashDb(c) => c.details(item, language).await,
            Self::Itunes(c) => c.details(item, language).await,
            Self::Deezer(c) => c.details(item, language).await,
        }
    }
}

/// Which of an artist's albums [`AnyCatalog::artist`] reads.
#[derive(Debug, Clone, Copy)]
pub enum Discography<'a> {
    /// The albums the relevance admits: the artist page's default view
    /// and what `follows.check` reads (`MusicBrainz`: one search).
    Relevant(&'a Relevance),
    /// The whole discography as far as the catalog reads it ("Show all";
    /// `MusicBrainz`: up to three browse pages).
    All,
}

impl AnyCatalog {
    /// Artist `item` with the albums `discography` names, its stored
    /// discography read as `read` says (`MusicBrainz`: the web serves a
    /// stale copy and refreshes it in the background, `follows.check`
    /// takes only a fresh one). Catalogs without a cheaper read for the
    /// relevant albums answer with their details.
    pub async fn artist(
        &self,
        item: &CatalogRef,
        discography: Discography<'_>,
        read: DiscographyRead,
        language: &str,
    ) -> Result<CatalogDetails, AdapterError> {
        match (self, discography) {
            (Self::MusicBrainz(c), Discography::Relevant(relevance)) => {
                c.artist_default_view(item, relevance, read).await
            }
            (Self::MusicBrainz(c), Discography::All) => c.artist_discography(item, read).await,
            (_, Discography::Relevant(_) | Discography::All) => self.details(item, language).await,
        }
    }

    /// Songs matching `text`, each with the releases it is on; only the
    /// music catalogs know songs, the others find none.
    pub async fn songs(&self, text: &str) -> Result<Vec<SongHit>, AdapterError> {
        match self {
            Self::Deezer(c) => c.songs(text).await,
            Self::MusicBrainz(c) => c.songs(text).await,
            Self::Tmdb(_) | Self::StashDb(_) | Self::Itunes(_) => Ok(Vec::new()),
        }
    }

    /// Artists similar to artist `item`, the closest first; only
    /// `MusicBrainz` (through `ListenBrainz`) knows any.
    pub async fn similar_artists(
        &self,
        item: &CatalogRef,
    ) -> Result<Vec<CatalogEntry>, AdapterError> {
        match self {
            Self::MusicBrainz(c) => c.similar_artists(item).await,
            Self::Tmdb(_) | Self::StashDb(_) | Self::Itunes(_) | Self::Deezer(_) => Ok(Vec::new()),
        }
    }

    /// Artist `item` alone, without a discography (`MusicBrainz`: one
    /// lookup, no search); other catalogs answer with their details.
    pub async fn artist_alone(
        &self,
        item: &CatalogRef,
        language: &str,
    ) -> Result<CatalogDetails, AdapterError> {
        match self {
            Self::MusicBrainz(c) => c.artist_alone(item).await,
            _ => self.details(item, language).await,
        }
    }
}

/// Longest an artist page waits for its `ListenBrainz` listens, counted
/// from when the page starts reading the artist. `ListenBrainz` answers
/// the read in about 0.3 s (1.3 MB for a big artist), and a cold page
/// spends one to two seconds on `MusicBrainz` (two requests at one per
/// second) meanwhile, so the listens usually arrive first; a slot in the
/// `ListenBrainz` budget can take up to a second more. Past this the page
/// answers without listens: the read goes on in the background and caches
/// its answer for the next visit.
pub const LISTENS_WAIT: Duration = Duration::from_secs(2);

/// Listens per release group (canonical MBID), as the adapter reads them.
type Listens = std::collections::HashMap<String, u64>;

/// The listens of an artist page, read while the page reads the artist
/// ([`AnyCatalog::artist_listens`]): the read and when to stop waiting.
#[derive(Debug)]
pub struct ArtistListens(
    Option<(
        tokio::task::JoinHandle<Result<Listens, AdapterError>>,
        tokio::time::Instant,
    )>,
);

impl ArtistListens {
    /// Join the listens into `details`'s albums if they arrive within
    /// [`LISTENS_WAIT`] of the start; otherwise, or when `ListenBrainz`
    /// fails or pauses, `details` stays as it is (no listens). Never fails.
    pub async fn add_to(self, details: &mut CatalogDetails) {
        let Some((task, deadline)) = self.0 else {
            return;
        };
        match tokio::time::timeout_at(deadline, task).await {
            Ok(Ok(Ok(listens))) => starr_adapter_musicbrainz::add_listens(details, &listens),
            Ok(Ok(Err(err))) => {
                tracing::debug!(error = %err, "artist page without listens");
            }
            Ok(Err(err)) => tracing::warn!(error = %err, "the listens read stopped"),
            Err(_) => tracing::debug!("listens late; artist page without them"),
        }
    }
}

impl AnyCatalog {
    /// Start reading the listens of artist `item`'s albums now, in
    /// parallel with the artist itself (`ListenBrainz` is another host
    /// with its own budget); `MusicBrainz` only, nothing for other
    /// catalogs. Only the artist MBID goes to `ListenBrainz`.
    #[must_use]
    pub fn artist_listens(&self, item: &CatalogRef) -> ArtistListens {
        let Self::MusicBrainz(catalog) = self else {
            return ArtistListens(None);
        };
        let deadline = tokio::time::Instant::now() + LISTENS_WAIT;
        let (catalog, item) = (catalog.clone(), item.clone());
        let task = tokio::spawn(async move { catalog.artist_listens(&item).await });
        ArtistListens(Some((task, deadline)))
    }
}

/// Opens catalog instances with the web key. One per process; the HTTP
/// side and the in-process worker share it, so each instance has one rate
/// limiter per process, and `ListenBrainz` one per process.
#[derive(Debug)]
pub struct CatalogAccess {
    key: CatalogTokenKey,
    clients: ClientPool,
    /// This process's share of per-host budgets in percent: 100 in
    /// single-process mode, web 70 and worker 30 when split.
    percent: u32,
    listenbrainz_base: String,
    listenbrainz: Mutex<Option<ServiceClient>>,
    listenbrainz_labs_base: String,
    listenbrainz_labs: Mutex<Option<ServiceClient>>,
    itunes_charts_base: String,
    itunes_charts: Mutex<Option<ServiceClient>>,
}

/// `MusicBrainz` for lookups by MBID (and the barcode search) where music
/// runs on Deezer alone: the admin's `MusicBrainz` service.
#[derive(Debug)]
pub struct MusicBrainzLookups {
    pub catalog: MusicBrainz,
    /// The service instance.
    pub instance_id: i64,
}

/// The web process's share of the `MusicBrainz` budget in split mode.
pub const WEB_SHARE: u32 = 70;
/// A single process (`all` mode) holds the whole budget.
pub use crate::services::FULL_SHARE;
/// The worker process's share of the `MusicBrainz` budget in split mode.
pub const WORKER_SHARE: u32 = 30;

impl CatalogAccess {
    /// Access holding the whole budget, reading lists from the public
    /// `ListenBrainz`.
    #[must_use]
    pub fn new(key: CatalogTokenKey) -> Self {
        Self {
            key,
            clients: ClientPool::new(),
            percent: FULL_SHARE,
            listenbrainz_base: starr_adapter_musicbrainz::LISTENBRAINZ_BASE.to_owned(),
            listenbrainz: Mutex::new(None),
            listenbrainz_labs_base: starr_adapter_musicbrainz::LISTENBRAINZ_LABS_BASE.to_owned(),
            listenbrainz_labs: Mutex::new(None),
            itunes_charts_base: starr_adapter_itunes::CHARTS_BASE.to_owned(),
            itunes_charts: Mutex::new(None),
        }
    }

    /// `MusicBrainz` for lookups by MBID where music runs on Deezer alone:
    /// the admin's `MusicBrainz` service (a mirror too; it need not be a
    /// music catalog), with its response cache and budget. Without one,
    /// [`CatalogOpenError::NoMusicBrainz`]: music needs it, and Starr asks
    /// `MusicBrainz` through no other path. Lookups, browse and the barcode
    /// search, an admin's artist search and that of `artists.match`; never
    /// member-facing search.
    pub async fn musicbrainz_lookups(
        &self,
        db: &Database,
    ) -> Result<MusicBrainzLookups, CatalogOpenError> {
        let service = db
            .list_services()
            .await?
            .into_iter()
            .find(|s| s.adapter_type == starr_adapter_musicbrainz::DESCRIPTOR.type_id)
            .ok_or(CatalogOpenError::NoMusicBrainz)?;
        match self.catalog(db, service.id).await? {
            AnyCatalog::MusicBrainz(catalog) => Ok(MusicBrainzLookups {
                catalog,
                instance_id: service.id,
            }),
            _ => Err(CatalogOpenError::NotACatalog {
                id: service.id,
                adapter_type: service.adapter_type,
            }),
        }
    }

    /// This process holds `percent` of each per-host budget (split mode).
    #[must_use]
    pub fn with_budget_share(mut self, percent: u32) -> Self {
        self.percent = percent;
        self
    }

    /// Read `ListenBrainz` from `base` instead, its experimental data sets
    /// too (tests and development fakes).
    #[must_use]
    pub fn with_listenbrainz_base(mut self, base: &Url) -> Self {
        base.as_str().clone_into(&mut self.listenbrainz_base);
        base.as_str().clone_into(&mut self.listenbrainz_labs_base);
        self
    }

    /// Read `ListenBrainz` through `client` instead, its experimental data
    /// sets too (tests in which its budget of a second per read is not what
    /// is tested).
    #[must_use]
    pub fn with_listenbrainz_client(mut self, client: ServiceClient) -> Self {
        self.listenbrainz_labs = Mutex::new(Some(client.clone()));
        self.listenbrainz = Mutex::new(Some(client));
        self
    }

    /// Read Apple's podcast charts from `base` instead (tests and
    /// development fakes).
    #[must_use]
    pub fn with_itunes_charts_base(mut self, base: &Url) -> Self {
        base.as_str().clone_into(&mut self.itunes_charts_base);
        self
    }

    /// The process's client for Apple's podcast charts, built once.
    fn itunes_charts(&self) -> Result<ServiceClient, Failure> {
        let mut client = self
            .itunes_charts
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(client) = client.as_ref() {
            return Ok(client.clone());
        }
        let base = Url::parse(&self.itunes_charts_base).map_err(|err| {
            Failure::from(AdapterError::Unknown(format!(
                "invalid iTunes charts base URL: {err}"
            )))
        })?;
        let built = starr_adapter_itunes::charts_client(base, self.percent)?;
        *client = Some(built.clone());
        Ok(built)
    }

    /// The process's `ListenBrainz` client, built once.
    fn listenbrainz(&self) -> Result<ServiceClient, Failure> {
        built_once(
            &self.listenbrainz,
            &self.listenbrainz_base,
            self.percent,
            starr_adapter_musicbrainz::listenbrainz_client,
        )
    }

    /// The process's client for `ListenBrainz`'s experimental data sets,
    /// built once.
    fn listenbrainz_labs(&self) -> Result<ServiceClient, Failure> {
        built_once(
            &self.listenbrainz_labs,
            &self.listenbrainz_labs_base,
            self.percent,
            starr_adapter_musicbrainz::listenbrainz_labs_client,
        )
    }

    /// The recipient catalog tokens are sealed for.
    #[must_use]
    pub fn recipient(&self) -> &str {
        self.key.recipient()
    }

    /// Seals catalog tokens for this key.
    #[must_use]
    pub fn sealer(&self) -> &starr_secrets::CatalogTokenSealer {
        self.key.sealer()
    }

    /// Publish this key's recipient for the worker (which re-seals with
    /// it) and mark catalog tokens sealed for another web key as
    /// unreadable (a lost or replaced `web.key`). Called by the web side
    /// on start.
    pub async fn publish(&self, db: &Database) -> Result<(), DbError> {
        let lost = db
            .mark_credentials_unreadable(
                SecretClass::CatalogReadToken,
                self.recipient(),
                CODE_CREDENTIALS_UNREADABLE,
                Utc::now(),
            )
            .await?;
        if lost > 0 {
            tracing::error!(
                services = lost,
                "web.key does not match the key stored catalog tokens were sealed with; re-enter the TMDB token of those services, or restore web.key from the backup"
            );
        }
        db.meta_set(CATALOG_RECIPIENT_META_KEY, self.recipient())
            .await
    }

    /// Open the token of a catalog connection. Refuses (without
    /// decrypting) anything that is not a catalog token.
    pub(crate) fn open(&self, conn: &ServiceConnection) -> Result<SecretString, Failure> {
        let adapter_is_catalog = crate::adapters::descriptor(&conn.adapter_type)
            .is_some_and(|d| d.secret_class == SecretClass::CatalogReadToken);
        if !adapter_is_catalog || conn.credential.class != SecretClass::CatalogReadToken {
            return Err(Failure::starr(
                CODE_CREDENTIALS_UNREADABLE,
                "the stored credential is not a catalog token (not re-sealed yet?)".to_owned(),
            ));
        }
        self.key
            .open_token(&conn.credential.recipient, &conn.credential.ciphertext)
            .map_err(|err| {
                Failure::starr(
                    CODE_CREDENTIALS_UNREADABLE,
                    format!("the stored catalog token cannot be opened: {err}"),
                )
            })
    }

    /// The shared client of a catalog connection.
    pub(crate) fn client(
        &self,
        conn: &ServiceConnection,
    ) -> Result<(&'static AdapterDescriptor, ServiceClient), Failure> {
        self.client_in(None, conn)
    }

    /// [`Self::client`], from `scratch` instead of the shared pool if given.
    pub(crate) fn client_in(
        &self,
        scratch: Option<&ClientPool>,
        conn: &ServiceConnection,
    ) -> Result<(&'static AdapterDescriptor, ServiceClient), Failure> {
        build_client(scratch.unwrap_or(&self.clients), conn, self.percent, || {
            self.open(conn)
        })
    }

    /// Check a `StashDB` key before it is stored: a throwaway client over
    /// `base_url` with this process's share of the budget, asking for
    /// version and roles only.
    pub async fn check_stashdb_key(
        &self,
        base_url: Url,
        key: SecretString,
    ) -> Result<starr_adapter_stashdb::KeyCheck, AdapterError> {
        let descriptor = &starr_adapter_stashdb::DESCRIPTOR;
        let client = ServiceClient::with_options(
            descriptor,
            starr_adapter_kit::Endpoint {
                base_url,
                auth: starr_adapter_stashdb::AUTH,
                credential: key,
            },
            starr_adapter_stashdb::client_options(self.percent),
        )?;
        StashDb::new(client).check_key().await
    }

    /// The catalog adapter of service instance `instance_id`, caching
    /// responses in the database (Deezer: none, ever).
    pub async fn catalog(
        &self,
        db: &Database,
        instance_id: i64,
    ) -> Result<AnyCatalog, CatalogOpenError> {
        let conn = db
            .service_connection(instance_id)
            .await?
            .ok_or(CatalogOpenError::Missing(instance_id))?;
        let is_tmdb = conn.adapter_type == starr_adapter_tmdb::DESCRIPTOR.type_id;
        let is_musicbrainz = conn.adapter_type == starr_adapter_musicbrainz::DESCRIPTOR.type_id;
        let is_stashdb = conn.adapter_type == starr_adapter_stashdb::DESCRIPTOR.type_id;
        let is_itunes = conn.adapter_type == starr_adapter_itunes::DESCRIPTOR.type_id;
        let is_deezer = conn.adapter_type == starr_adapter_deezer::DESCRIPTOR.type_id;
        if !is_tmdb && !is_musicbrainz && !is_stashdb && !is_itunes && !is_deezer {
            return Err(CatalogOpenError::NotACatalog {
                id: instance_id,
                adapter_type: conn.adapter_type,
            });
        }
        let (_, client) = self.client(&conn)?;
        if is_deezer {
            // No cache at all: Deezer's answers are never stored.
            return Ok(AnyCatalog::Deezer(Deezer::new(client)));
        }
        let cache = Arc::new(DbResponseCache::new(db.clone(), instance_id));
        Ok(if is_tmdb {
            AnyCatalog::Tmdb(Tmdb::new(client).with_cache(cache))
        } else if is_stashdb {
            AnyCatalog::StashDb(StashDb::new(client).with_cache(cache))
        } else if is_itunes {
            let country = podcast_country(db, instance_id).await?;
            AnyCatalog::Itunes(
                ITunes::new(client)
                    .with_charts(self.itunes_charts()?)
                    .with_country(&country)
                    .with_cache(cache),
            )
        } else {
            AnyCatalog::MusicBrainz(
                MusicBrainz::new(client)
                    .with_listenbrainz(self.listenbrainz()?)
                    .with_listenbrainz_labs(self.listenbrainz_labs()?)
                    .with_cache(cache),
            )
        })
    }
}

/// The client in `slot`, built by `build` for `base` and `percent` of the
/// host's budget the first time.
fn built_once(
    slot: &Mutex<Option<ServiceClient>>,
    base: &str,
    percent: u32,
    build: fn(Url, u32) -> Result<ServiceClient, AdapterError>,
) -> Result<ServiceClient, Failure> {
    let mut client = slot.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(client) = client.as_ref() {
        return Ok(client.clone());
    }
    let base = Url::parse(base).map_err(|err| {
        Failure::from(AdapterError::Unknown(format!(
            "invalid ListenBrainz base URL: {err}"
        )))
    })?;
    let new = build(base, percent)?;
    *client = Some(new.clone());
    Ok(new)
}

/// The storefront country the podcasts category set for directory
/// instance `instance_id` (its catalog role's relevance), or the default.
async fn podcast_country(db: &Database, instance_id: i64) -> Result<String, DbError> {
    let roles = db.list_roles(Some(Category::Podcasts)).await?;
    let country = roles
        .iter()
        .find(|role| {
            role.kind == starr_core::categories::RoleKind::Catalog
                && role.service_instance_id == instance_id
        })
        .map(starr_db::categories::ServiceRole::relevance)
        .transpose()?
        .flatten()
        .and_then(|relevance| relevance.country);
    Ok(country.unwrap_or_else(|| starr_core::catalog::PODCAST_DEFAULT_COUNTRY.to_owned()))
}

/// The music category's `MusicBrainz` catalog (whatever its priority:
/// lanes exist only there) when its lanes are worth refreshing (the
/// category is switched on), with music's saved relevance, priority 1's
/// (the default one until an admin saved it).
pub(crate) async fn music_lanes_catalog(
    db: &Database,
) -> Result<Option<(i64, Relevance)>, DbError> {
    if !db.category_state(Category::Music).await?.enabled {
        return Ok(None);
    }
    let Some(role) = db.default_catalog(Category::Music).await? else {
        return Ok(None);
    };
    let musicbrainz = starr_adapter_musicbrainz::DESCRIPTOR.type_id;
    let Some(instance) = db
        .list_roles(Some(Category::Music))
        .await?
        .into_iter()
        .find(|r| {
            r.kind == starr_core::categories::RoleKind::Catalog && r.adapter_type == musicbrainz
        })
        .map(|r| r.service_instance_id)
    else {
        return Ok(None);
    };
    // A relevance that does not read (an older shape) must not stop the
    // lanes: the default one, as the music pages do.
    let relevance = match role.relevance() {
        Ok(relevance) => relevance.unwrap_or_else(Relevance::music_default),
        Err(err) => {
            tracing::warn!(error = %err, "the music catalog's relevance does not read; using the default");
            Relevance::music_default()
        }
    };
    Ok(Some((instance, relevance)))
}

/// The `ListenBrainz` lanes `catalog.refresh-lists` refreshes (page 1), in
/// the order Discover shows them.
const LISTENBRAINZ_LANES: [ListKind; 3] = [
    ListKind::Trending,
    ListKind::FreshReleases,
    ListKind::Popular,
];

/// Covers fetched at most per `catalog.refresh-lists` run; the rest waits
/// for the next run (steady state is only the lanes' newcomers).
pub const COVER_WARM_MAX: usize = 200;
/// The cover warm-up starts no fetch after this, well within the job's
/// timeout; the rest waits for the next run.
pub const COVER_WARM_FOR: Duration = Duration::from_mins(5);
/// Cover fetches of the warm-up at once.
const COVER_WARM_CONCURRENT: usize = 4;

/// `catalog.refresh-lists`: refreshes the music lanes at this process's
/// (the worker's) share of the budgets, so the web process reads them from
/// the cache:
/// - the genre lanes, one `MusicBrainz` search per genre of [`GENRES`],
///   each cached a day. Once `MusicBrainz` asks to slow down, the rest
///   wait for the next run;
/// - page 1 of the `ListenBrainz` lanes (Trending, Fresh releases,
///   Popular), each cached a day. Once `ListenBrainz` asks to slow down,
///   the rest wait for the next run;
/// - then the covers of every lane in both card sizes, into the image
///   cache the proxy reads, at most [`COVER_WARM_MAX`] fetches and none
///   after [`COVER_WARM_FOR`] or once the archive or the budget says to
///   slow down (counters `covers_*`). Only with an image
///   cache and a Cover Art Archive client ([`SystemJobs::with_covers`]).
///
/// Failures of single lanes are part of the report.
pub(crate) async fn refresh_lists(ctx: &JobContext, jobs: &SystemJobs) -> Result<Report, JobError> {
    let total = (GENRES.len() + LISTENBRAINZ_LANES.len()) as u64;
    let Some((instance, relevance)) = music_lanes_catalog(&ctx.db).await? else {
        return Ok(Report::new(total, 0, 0, total, Expectation::NotApplicable)?);
    };
    let mb = match jobs.catalog(&ctx.db, instance).await {
        Ok(AnyCatalog::MusicBrainz(mb)) => mb,
        Ok(_) => {
            return Ok(Report::new(total, 0, 0, total, Expectation::NotApplicable)?);
        }
        Err(CatalogOpenError::Db(err)) => return Err(err.into()),
        Err(err) => {
            let detail = err.to_string();
            let report = Report::new(total, 0, total, 0, Expectation::Unmet(detail.clone()))?;
            return Ok(report.with_item(ReportItem {
                target: format!("service #{instance}"),
                outcome: ItemOutcome::Failed,
                code: Some(open_error_code(&err).to_owned()),
                detail: Some(detail),
            }));
        }
    };
    let mut lanes = Lanes::default();
    let mut throttled = false;
    for (genre, _) in GENRES {
        if ctx.cancel.is_cancelled() {
            return Err(JobError::Cancelled);
        }
        let target = format!("genre lane {genre}");
        if throttled {
            lanes.skipped(target);
            continue;
        }
        match mb.refresh_genre_lane(genre).await {
            Ok(page) => lanes.succeeded(target, page.items.len()),
            Err(err) => {
                throttled = matches!(err, AdapterError::Throttled { .. });
                lanes.failed(target, &err);
            }
        }
    }
    // Lanes as the web process will show them, for the covers: Discover's
    // lanes first, then the genre lanes as last cached.
    let mut shown: Vec<CatalogEntry> = Vec::new();
    let mut throttled = false;
    for list in LISTENBRAINZ_LANES {
        if ctx.cancel.is_cancelled() {
            return Err(JobError::Cancelled);
        }
        let target = format!("list {}", list.as_str());
        if throttled {
            lanes.skipped(target);
            continue;
        }
        match mb.refresh_list(list, &relevance).await {
            Ok(page) => {
                lanes.succeeded(target, page.items.len());
                shown.extend(page.items);
            }
            Err(err) => {
                throttled = matches!(err, AdapterError::Throttled { .. });
                lanes.failed(target, &err);
            }
        }
    }
    for (genre, _) in GENRES {
        if let Some(page) = mb.cached_genre_lane(genre).await {
            shown.extend(page.items);
        }
    }
    let covers = match (jobs.covers.as_ref(), jobs.image_cache.as_ref()) {
        (Some(archive), Some((cache, _))) => Some(
            crate::covers::warm(
                archive,
                cache,
                lane_covers(&shown),
                crate::covers::WarmLimits {
                    max_fetches: COVER_WARM_MAX,
                    until: tokio::time::Instant::now() + COVER_WARM_FOR,
                    concurrent: COVER_WARM_CONCURRENT,
                },
                &ctx.cancel,
            )
            .await?,
        ),
        _ => None,
    };
    lanes.report(total, covers)
}

/// Every lane's cover (release-group MBID from the entry's `caa:` poster)
/// in each card size, each once, in lane order.
fn lane_covers(entries: &[CatalogEntry]) -> Vec<(&'static str, String)> {
    let mut seen = std::collections::HashSet::new();
    entries
        .iter()
        .filter_map(|e| e.poster.as_deref()?.strip_prefix("caa:"))
        .filter(|mbid| starr_adapter_musicbrainz::covers::valid_ref(mbid))
        .filter(|mbid| seen.insert(*mbid))
        .flat_map(|mbid| {
            crate::covers::LANE_SIZES
                .iter()
                .map(move |size| (*size, mbid.to_owned()))
        })
        .collect()
}

/// The lane outcomes of one `catalog.refresh-lists` run.
#[derive(Default)]
struct Lanes {
    succeeded: u64,
    failed: u64,
    skipped: u64,
    items: Vec<ReportItem>,
}

impl Lanes {
    fn succeeded(&mut self, target: String, albums: usize) {
        self.succeeded += 1;
        self.items.push(ReportItem {
            target,
            outcome: ItemOutcome::Succeeded,
            code: None,
            detail: Some(format!("{albums} albums")),
        });
    }

    fn failed(&mut self, target: String, err: &AdapterError) {
        self.failed += 1;
        self.items.push(ReportItem {
            target,
            outcome: ItemOutcome::Failed,
            code: Some(err.code().to_owned()),
            detail: Some(err.to_string()),
        });
    }

    fn skipped(&mut self, target: String) {
        self.skipped += 1;
        self.items.push(ReportItem {
            target,
            outcome: ItemOutcome::Skipped,
            code: Some("throttled".to_owned()),
            detail: None,
        });
    }

    fn report(self, total: u64, covers: Option<WarmReport>) -> Result<Report, JobError> {
        let covered = covers.map_or_else(String::new, |c| {
            format!(
                "; covers: {} fetched, {} already cached, {} left for the next run",
                c.fetched + c.missing,
                c.cached,
                c.skipped + c.failed
            )
        });
        let expectation = if self.failed + self.skipped == 0 {
            Expectation::Met(format!("{} lanes refreshed{covered}", self.succeeded))
        } else {
            Expectation::Unmet(format!(
                "{} of {total} lanes refreshed; the others stay as cached until the next run{covered}",
                self.succeeded
            ))
        };
        let mut report = Report::new(
            total,
            self.succeeded,
            self.failed,
            self.skipped,
            expectation,
        )?;
        for item in self.items {
            report = report.with_item(item);
        }
        if let Some(c) = covers {
            report = report
                .with_counter("covers_fetched", c.fetched)
                .with_counter("covers_missing", c.missing)
                .with_counter("covers_cached", c.cached)
                .with_counter("covers_failed", c.failed)
                .with_counter("covers_skipped", c.skipped);
        }
        Ok(report)
    }
}

pub(crate) fn open_error_code(err: &CatalogOpenError) -> &'static str {
    match err {
        CatalogOpenError::Unavailable { code, .. } => code,
        CatalogOpenError::Missing(_) | CatalogOpenError::NotACatalog { .. } => "not_a_catalog",
        CatalogOpenError::NoMusicBrainz => "category_not_ready",
        CatalogOpenError::Db(_) => "database",
    }
}

impl SystemJobs {
    /// The catalog adapter of service instance `instance_id` for jobs.
    /// Needs the web key ([`SystemJobs::with_catalog`] or
    /// [`SystemJobs::with_web_key_file`]); a split-mode worker without it
    /// gets [`CODE_CATALOG_KEY_UNAVAILABLE`].
    pub async fn catalog(
        &self,
        db: &Database,
        instance_id: i64,
    ) -> Result<AnyCatalog, CatalogOpenError> {
        match self.catalog.get() {
            Some(access) => access.catalog(db, instance_id).await,
            None => Err(CatalogOpenError::Unavailable {
                code: CODE_CATALOG_KEY_UNAVAILABLE,
                detail: "this worker has no web key to open catalog tokens".to_owned(),
            }),
        }
    }
}
