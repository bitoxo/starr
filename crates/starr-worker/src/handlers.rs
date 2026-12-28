//! The production job handlers: one function per [`JobKind`].

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use chrono::{TimeDelta, Utc};
use starr_adapter_kit::ClientPool;
use starr_adapter_musicbrainz::covers::CoverArchive;
use starr_core::jobs::{Expectation, JobKind, Report};
use starr_db::audit::{ActorKind, AuditEntry};
use starr_db::{Database, DbError};
use starr_secrets::CatalogTokenKey;
use url::Url;

#[cfg(unix)]
use crate::audio::AudioAnalyser;
use crate::catalog::{CATALOG_CACHE_MAX_ROWS, CatalogAccess};
use crate::image_cache::{
    ADULT_IMAGE_CACHE_DEFAULT_BYTES, ADULT_UNUSED_FOR, IMAGE_CACHE_DEFAULT_BYTES, ImageCache,
};
use crate::play_imports::PlayLogins;
use crate::play_uploads::PlayUploads;
use crate::secrets::CredentialKey;
use crate::services::Openers;
use crate::{
    JobContext, JobError, JobHandler, accounts, album_notes, audio_analysis, follows,
    heard_artists, inventory, library_scans, mixes, notifications, passwords, play_imports,
    playlists, provisioning, requests, services, sources, tracks,
};

/// Finished runs older than this are deleted by `system.housekeeping`.
const RUN_RETENTION: TimeDelta = TimeDelta::days(30);

/// Notifications older than this are deleted by `system.housekeeping`.
const NOTIFICATION_RETENTION: TimeDelta = TimeDelta::days(180);

/// Notifications of the private category go earlier: what is only a
/// message does not linger.
const PRIVATE_NOTIFICATION_RETENTION: TimeDelta = TimeDelta::days(90);

/// Dispatches every [`JobKind`] to its handler. Holds the service
/// credential key and one HTTP client per service instance, so every job
/// that talks to an instance shares its rate limiter.
#[derive(Debug)]
pub struct SystemJobs {
    pub(crate) credentials: CredentialKey,
    pub(crate) clients: ClientPool,
    /// Opens catalog tokens with the web key; shared with the HTTP
    /// side in single-process mode. Empty in a split-mode worker until it
    /// finds `web.key`.
    pub(crate) catalog: OnceLock<Arc<CatalogAccess>>,
    /// Where a split-mode worker looks for the web key before each job
    /// while it has none.
    web_key: Option<WebKeyFile>,
    /// The image proxy's disk cache and its size limit, kept by
    /// housekeeping; `catalog.refresh-lists` warms lane covers into it.
    pub(crate) image_cache: Option<(ImageCache, u64)>,
    /// The Cover Art Archive client lane covers are warmed with: the web
    /// side's own in single-process mode (one budget), the worker's share
    /// in split mode. `None`: covers are left to the web process.
    pub(crate) covers: Option<CoverArchive>,
    /// Size limit of the adult image cache next to it
    /// (`STARR_ADULT_IMAGE_CACHE_MB`).
    adult_image_bytes: u64,
    /// `STARR_PUBLIC_URL`, for links in notifications.
    public_url: Option<Url>,
    /// Where members' uploads of past plays wait; read by
    /// `listening.import`, tidied by housekeeping.
    uploads: Option<PlayUploads>,
    /// When `listening.import` logs in to members' music servers.
    pub(crate) play_logins: PlayLogins,
    /// After how long `follows.check` and `follows.record` go on in another
    /// run.
    pub(crate) follow_runs: Duration,
    /// After how long `catalog.refresh-lists` goes on in another run.
    pub(crate) list_runs: Duration,
    /// Measures tracks for `audio.analyse`, one at a time.
    #[cfg(unix)]
    analyser: Option<AudioAnalyser>,
}

impl SystemJobs {
    #[must_use]
    pub fn new(credentials: CredentialKey) -> Self {
        Self {
            credentials,
            clients: ClientPool::new(),
            catalog: OnceLock::new(),
            web_key: None,
            image_cache: None,
            covers: None,
            adult_image_bytes: ADULT_IMAGE_CACHE_DEFAULT_BYTES,
            public_url: None,
            uploads: None,
            play_logins: PlayLogins::default(),
            follow_runs: follows::RUN_FOR,
            list_runs: crate::catalog::REFRESH_RUN_FOR,
            #[cfg(unix)]
            analyser: None,
        }
    }

    /// Measure tracks with `analyser` (`audio.analyse`).
    #[cfg(unix)]
    #[must_use]
    pub fn with_audio_analyser(mut self, analyser: AudioAnalyser) -> Self {
        self.analyser = Some(analyser);
        self
    }

    /// Import members' past plays from `uploads`.
    #[must_use]
    pub fn with_play_uploads(mut self, uploads: PlayUploads) -> Self {
        self.uploads = Some(uploads);
        self
    }

    /// Let housekeeping evict from the image proxy's disk cache, keeping
    /// it at most `max_bytes` (`STARR_IMAGE_CACHE_MB`).
    #[must_use]
    pub fn with_image_cache(mut self, cache: ImageCache, max_bytes: u64) -> Self {
        self.image_cache = Some((cache, max_bytes));
        self
    }

    /// Warm the music lanes' covers into the image cache through
    /// `covers` (`catalog.refresh-lists`).
    #[must_use]
    pub fn with_covers(mut self, covers: CoverArchive) -> Self {
        self.covers = Some(covers);
        self
    }

    /// Keep the adult image cache at most `max_bytes`
    /// (`STARR_ADULT_IMAGE_CACHE_MB`).
    #[must_use]
    pub fn with_adult_image_limit(mut self, max_bytes: u64) -> Self {
        self.adult_image_bytes = max_bytes;
        self
    }

    /// Link notifications to `url` (`STARR_PUBLIC_URL`).
    #[must_use]
    pub fn with_public_url(mut self, url: Option<Url>) -> Self {
        self.public_url = url;
        self
    }

    /// Open catalog tokens through `access` (the web key).
    #[must_use]
    pub fn with_catalog(mut self, access: Arc<CatalogAccess>) -> Self {
        self.catalog = OnceLock::from(access);
        self
    }

    /// Open catalog tokens with the web key in `path` (split mode), through
    /// the access `build` makes of it. The web side creates that file,
    /// maybe after this worker started: while it is missing or unusable,
    /// every job looks again. Never creates it.
    #[must_use]
    pub fn with_web_key_file(
        mut self,
        path: PathBuf,
        build: impl Fn(CatalogTokenKey) -> CatalogAccess + Send + Sync + 'static,
    ) -> Self {
        self.web_key = Some(WebKeyFile {
            path,
            build: Box::new(build),
            last_problem: Mutex::new(None),
        });
        self.find_web_key();
        self
    }

    /// Look for the web key if this worker still lacks it; `true` if this
    /// call found it. Logs a problem once, not at every look.
    fn find_web_key(&self) -> bool {
        let Some(file) = &self.web_key else {
            return false;
        };
        if self.catalog.get().is_some() {
            return false;
        }
        // Held while looking: jobs of both lanes run at once.
        let mut last_problem = file
            .last_problem
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let problem = match CatalogTokenKey::load_existing(&file.path) {
            Ok(Some(key)) => {
                let found = self.catalog.set(Arc::new((file.build)(key))).is_ok();
                if found {
                    tracing::info!(path = %file.path.display(), "found the web key; this worker can open catalog tokens");
                }
                return found;
            }
            Ok(None) => "the file does not exist".to_owned(),
            Err(err) => err.to_string(),
        };
        if last_problem.as_ref() != Some(&problem) {
            tracing::warn!(
                path = %file.path.display(),
                %problem,
                "cannot use the web key yet: until then, this worker cannot check catalog services (TMDB) or run catalog jobs. The web process creates the file; mount it into the worker read-only. The worker looks again before every job"
            );
            *last_problem = Some(problem);
        }
        false
    }

    /// Let `follows.check` and `follows.record` go on in another run after
    /// `length` (tests; [`follows::RUN_FOR`] otherwise).
    #[must_use]
    pub fn with_follow_runs_of(mut self, length: Duration) -> Self {
        self.follow_runs = length;
        self
    }

    /// Let `catalog.refresh-lists` go on in another run after `length`
    /// (tests; ten seconds otherwise).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_list_runs_of(mut self, length: Duration) -> Self {
        self.list_runs = length;
        self
    }

    pub(crate) fn openers(&self) -> Openers<'_> {
        Openers {
            credentials: &self.credentials,
            clients: &self.clients,
            catalog: self.catalog.get().map(Arc::as_ref),
        }
    }
}

/// The web key's file of a split-mode worker that may start before the web
/// side created it.
struct WebKeyFile {
    path: PathBuf,
    build: Box<dyn Fn(CatalogTokenKey) -> CatalogAccess + Send + Sync>,
    /// Why the last look found no key; logged when it changes.
    last_problem: Mutex<Option<String>>,
}

impl std::fmt::Debug for WebKeyFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebKeyFile")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// The default image cache limit when none is configured (1 GiB).
pub const DEFAULT_IMAGE_CACHE_BYTES: u64 = IMAGE_CACHE_DEFAULT_BYTES;

impl JobHandler for SystemJobs {
    async fn run(&self, kind: JobKind, ctx: JobContext) -> Result<Report, JobError> {
        // Housekeeping (hourly) tries again if this fails, or if the web side
        // made the key but has not published its recipient yet.
        if self.find_web_key()
            && let Err(err) = self.credentials.reseal_catalog_tokens(&ctx.db).await
        {
            tracing::error!(error = %err, "re-sealing catalog tokens failed");
        }
        match kind {
            JobKind::Housekeeping => {
                let report =
                    housekeeping(&ctx, self.image_cache.as_ref(), self.adult_image_bytes).await?;
                // The re-seal is a one-time migration; its trouble must not
                // stop retention and pruning.
                let resealed = match self.credentials.reseal_catalog_tokens(&ctx.db).await {
                    Ok(r) => r.resealed as u64,
                    Err(err) => {
                        tracing::error!(error = %err, "re-sealing catalog tokens failed");
                        0
                    }
                };
                let uploads = match &self.uploads {
                    Some(uploads) => play_imports::tidy(&ctx.db, uploads, Utc::now()).await?,
                    None => 0,
                };
                Ok(report
                    .with_counter("catalog_tokens_resealed", resealed)
                    .with_counter("play_uploads_deleted", uploads))
            }
            JobKind::Noop => noop(),
            JobKind::ServicesCheck => services::check(&ctx, self.openers()).await,
            JobKind::SourcesLists => sources::lists(&ctx, self.openers()).await,
            JobKind::InventorySync => inventory::sync(&ctx, self.openers()).await,
            JobKind::RequestsSubmit => requests::submit(&ctx, self.openers()).await,
            JobKind::AcquisitionsSync => requests::sync(&ctx, self.openers()).await,
            JobKind::NotificationsDeliver => {
                notifications::deliver(&ctx, &self.credentials, self.public_url.as_ref()).await
            }
            JobKind::FollowsCheck => follows::check(&ctx, self).await,
            JobKind::FollowsRecord => follows::record(&ctx, self).await,
            JobKind::AccountsScan => accounts::scan(&ctx, self.openers()).await,
            JobKind::AccountsReconcile => provisioning::reconcile(&ctx, self.openers()).await,
            JobKind::AccountsPassword => {
                passwords::run(&ctx, self.openers(), &self.credentials).await
            }
            JobKind::CatalogRefreshLists => crate::catalog::refresh_lists(&ctx, self).await,
            JobKind::ListeningRemind => play_imports::remind(&ctx).await,
            JobKind::ArtistsMatch => heard_artists::run(&ctx, self).await,
            JobKind::AlbumNotesCheck => Box::pin(album_notes::run(&ctx, self)).await,
            JobKind::TracksSync => tracks::sync(&ctx, self.openers(), Utc::now()).await,
            JobKind::LibraryScan => library_scans::run(&ctx, self.openers()).await,
            JobKind::MixesBuild => mixes::run(&ctx, Utc::now()).await,
            JobKind::PlaylistsWrite => playlists::write(&ctx, self.openers()).await,
            #[cfg(unix)]
            JobKind::AudioAnalyse => {
                audio_analysis::run(&ctx, self.openers(), self.analyser.as_ref()).await
            }
            #[cfg(not(unix))]
            JobKind::AudioAnalyse => Err(JobError::Failed("needs a Unix system".to_owned())),
            JobKind::ListeningImport => {
                play_imports::run(
                    &ctx,
                    self.uploads.as_ref(),
                    &self.credentials,
                    &self.play_logins,
                )
                .await
            }
        }
    }

    /// Inventory sync is only scheduled while some category watches in a
    /// consume instance; submission, sync, the follow check and recording
    /// followed artists while they have something to do.
    async fn has_work(&self, kind: JobKind, db: &Database) -> Result<bool, DbError> {
        match kind {
            JobKind::ServicesCheck => Ok(!db.service_ids().await?.is_empty()),
            JobKind::InventorySync => Ok(!db.consume_instance_ids().await?.is_empty()),
            JobKind::RequestsSubmit => {
                // Writes of the private category wait while it is off.
                let private_off = !db
                    .category_state(starr_core::members::Category::Adult)
                    .await?
                    .enabled_with_statement();
                db.has_due_submissions_outside(
                    Utc::now(),
                    private_off.then_some(starr_core::members::Category::Adult),
                )
                .await
            }
            JobKind::AcquisitionsSync => Ok(db.has_synced_acquisitions().await?
                || db.has_removal_candidates(Utc::now()).await?
                || db.has_scene_file_checks(Utc::now()).await?
                || db.has_podcast_feed_checks(Utc::now()).await?),
            JobKind::NotificationsDeliver => Ok(db.has_due_deliveries(Utc::now()).await?
                || crate::outages::has_news(db, Utc::now()).await?),
            JobKind::FollowsCheck => {
                db.has_due_follows(Utc::now() - starr_core::follows::CHECK_INTERVAL)
                    .await
            }
            JobKind::FollowsRecord => follows::record_has_work(db).await,
            JobKind::AccountsScan | JobKind::AccountsReconcile => has_account_instances(db).await,
            // Only while music is on with a MusicBrainz catalog.
            JobKind::CatalogRefreshLists => {
                Ok(crate::catalog::music_lanes_catalog(db).await?.is_some())
            }
            JobKind::ListeningImport => db.has_play_imports_under_way().await,
            JobKind::ListeningRemind => db.has_due_spotify_reminders(Utc::now()).await,
            JobKind::ArtistsMatch => {
                Ok(!db.due_artist_match_requests(Utc::now()).await?.is_empty())
            }
            JobKind::AlbumNotesCheck => album_notes::has_work(db).await,
            JobKind::TracksSync => tracks::has_work(db).await,
            JobKind::LibraryScan => library_scans::has_work(db, Utc::now()).await,
            JobKind::MixesBuild => db.has_due_mixes(Utc::now()).await,
            JobKind::PlaylistsWrite => db.has_due_playlists(Utc::now()).await,
            JobKind::AudioAnalyse => audio_analysis::has_work(db, Utc::now()).await,
            _ => Ok(true),
        }
    }

    /// The active worker publishes its credential recipient, re-seals
    /// catalog tokens still held under its key, and checks the services at
    /// once: they or this release may be new.
    async fn on_lease_acquired(&self, db: &Database) -> Result<(), DbError> {
        self.credentials.publish(db).await?;
        self.credentials.reseal_catalog_tokens(db).await?;
        if self.has_work(JobKind::ServicesCheck, db).await? {
            services::enqueue_check_of_all(db).await?;
        }
        Ok(())
    }
}

/// Whether some consume instance's adapter reads accounts (`accounts.scan`
/// has work).
async fn has_account_instances(db: &Database) -> Result<bool, DbError> {
    for id in db.consume_instance_ids().await? {
        if let Some(service) = db.get_service(id).await?
            && crate::adapters::has_accounts(&service.adapter_type)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Deletes old runs and notifications (the private category's after 90
/// days), turns members whose deletion grace period ended into
/// tombstones, and keeps the catalog response cache and the image caches
/// in bounds: adult images not used for 30 days go, and while the adult
/// category is off its images and cached catalog answers go entirely
/// (switching it off purges at once too).
async fn housekeeping(
    ctx: &JobContext,
    images: Option<&(ImageCache, u64)>,
    adult_image_bytes: u64,
) -> Result<Report, JobError> {
    let now = Utc::now();
    let deleted = ctx
        .db
        .delete_runs_finished_before(now - RUN_RETENTION)
        .await?;
    let tombstoned = ctx.db.tombstone_due_members(now).await?;
    let notifications = ctx
        .db
        .delete_notifications_before(now - NOTIFICATION_RETENTION)
        .await?;
    // A handoff lives at most an hour, also without a worker run.
    let handoffs = ctx.db.delete_expired_password_handoffs(now).await?
        + ctx.db.delete_expired_play_import_logins(now).await?;
    for username in &tombstoned {
        let entry = AuditEntry {
            actor_kind: ActorKind::System,
            actor_name: None,
            action: "member.tombstoned",
            target: Some(username),
            details: None,
        };
        // The tombstone is already committed; a retry would not find it again.
        if let Err(err) = ctx.db.audit(&entry, now).await {
            tracing::error!(%username, error = %err, "member tombstoned but audit entry not written");
        }
    }
    ctx.db.delete_tombstoned_plays().await?;
    let tombstoned = tombstoned.len() as u64;
    let cache_rows = ctx
        .db
        .catalog_cache_prune(now, CATALOG_CACHE_MAX_ROWS)
        .await?;
    let images_deleted = match images {
        Some((cache, max_bytes)) => {
            let (cache, max_bytes) = (cache.clone(), *max_bytes);
            blocking_count("image cache eviction", move || {
                cache.evict(max_bytes).map(|r| r.deleted)
            })
            .await
        }
        None => 0,
    };
    let adult_on = ctx
        .db
        .category_state(starr_core::members::Category::Adult)
        .await?
        .enabled_with_statement();
    let private_rows = if adult_on {
        0
    } else {
        ctx.db
            .catalog_cache_purge_prefix(starr_adapter_stashdb::CACHE_PREFIX)
            .await?
    };
    let private_images = match images {
        Some((cache, _)) => {
            let adult = cache.adult();
            blocking_count("adult image cache eviction", move || {
                if adult_on {
                    adult
                        .evict_unused(adult_image_bytes, ADULT_UNUSED_FOR)
                        .map(|r| r.deleted)
                } else {
                    adult.purge()
                }
            })
            .await
        }
        None => 0,
    };
    // After the cache purges, so trouble here never keeps them from running.
    let private_notifications = ctx
        .db
        .delete_category_notifications_before(
            starr_core::members::Category::Adult,
            now - PRIVATE_NOTIFICATION_RETENTION,
        )
        .await?;
    let total = deleted + tombstoned;
    Ok(Report::new(total, total, 0, 0, Expectation::NotApplicable)?
        .with_counter("runs_deleted", deleted)
        .with_counter("members_tombstoned", tombstoned)
        .with_counter("notifications_deleted", notifications)
        .with_counter("private_notifications_deleted", private_notifications)
        .with_counter("password_handoffs_expired", handoffs)
        .with_counter("catalog_cache_rows_deleted", cache_rows)
        .with_counter("images_evicted", images_deleted)
        .with_counter("private_images_deleted", private_images)
        .with_counter("private_cache_rows_deleted", private_rows))
}

/// Run a cache step off the async threads; the caches are an optimisation,
/// so trouble is reported and counts as nothing done, never a failed run.
async fn blocking_count(
    what: &'static str,
    step: impl FnOnce() -> std::io::Result<u64> + Send + 'static,
) -> u64 {
    match tokio::task::spawn_blocking(step).await {
        Ok(Ok(deleted)) => deleted,
        Ok(Err(err)) => {
            tracing::warn!(error = %err, "{what} failed");
            0
        }
        Err(err) => {
            tracing::warn!(error = %err, "{what} panicked");
            0
        }
    }
}

fn noop() -> Result<Report, JobError> {
    Ok(Report::new(
        0,
        0,
        0,
        0,
        Expectation::Met("noop has nothing to do".to_owned()),
    )?)
}
