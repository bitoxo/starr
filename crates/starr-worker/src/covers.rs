//! Cover Art Archive covers in the image cache: the one way covers are
//! named, fetched and stored, shared by the web process's image proxy
//! (`/api/v1/images/caa/{size}/{mbid}`) and the worker, which warms the
//! covers of the music lanes in `catalog.refresh-lists` ([`warm`]). Both
//! write the same files under `<cache>/caa/<size>/<mbid without dashes>`,
//! so a cover the worker fetched is served by the proxy from disk.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use starr_adapter_musicbrainz::covers::CoverArchive;
use starr_core::adapters::AdapterError;
use tokio::task::JoinSet;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::JobError;
use crate::image_cache::{ImageCache, ImageFormat};

/// Cache directory name of Cover Art Archive covers.
pub const SOURCE: &str = "caa";

/// How long "this album has no cover" is believed.
pub const MISSING_FOR: Duration = Duration::from_hours(24);

/// The formats a cover is stored in: the archive serves JPEG thumbnails;
/// PNG is kept as it came.
pub const FORMATS: [ImageFormat; 2] = [ImageFormat::Jpeg, ImageFormat::Png];

/// The sizes lane cards ask for (`srcset` 250w and 500w).
pub const LANE_SIZES: [&str; 2] = ["250", "500"];

/// The cache file name of release group `mbid`'s cover: cache names are
/// letters and digits only.
#[must_use]
pub fn stem(mbid: &str) -> String {
    mbid.replace('-', "")
}

/// The cached cover of `mbid` in `size`, if any. Blocking file IO.
pub fn lookup(
    cache: &ImageCache,
    size: &str,
    mbid: &str,
) -> io::Result<Option<(PathBuf, ImageFormat)>> {
    cache.lookup(SOURCE, size, &stem(mbid), &FORMATS)
}

/// Whether the archive said "no cover" for `mbid` in `size` within
/// [`MISSING_FOR`]. Blocking file IO.
pub fn is_missing(cache: &ImageCache, size: &str, mbid: &str) -> io::Result<bool> {
    cache.is_missing(SOURCE, size, &stem(mbid), MISSING_FOR)
}

/// What [`fetch`] got from the archive.
#[derive(Debug)]
pub enum Fetched {
    /// The cover, stored in the cache (unless storing failed, which is
    /// logged: serving works without the disk cache).
    Cover { body: Vec<u8>, format: ImageFormat },
    /// The archive has no front cover; remembered for [`MISSING_FOR`].
    Missing,
}

/// Why [`fetch`] got no cover.
#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error(transparent)]
    Upstream(#[from] AdapterError),
    #[error("the Cover Art Archive answered with an unexpected type {0:?}")]
    UnexpectedType(Option<String>),
    #[error("an image cache task failed: {0}")]
    Task(#[from] tokio::task::JoinError),
}

/// Fetch the cover of release group `mbid` in `size` from the archive and
/// store it in `cache`; a 404 is remembered as "no cover". The caller has
/// validated `size` and `mbid` (the archive client refuses anything else
/// without a request).
pub async fn fetch(
    archive: &CoverArchive,
    cache: &ImageCache,
    size: &str,
    mbid: &str,
) -> Result<Fetched, FetchError> {
    let stem = stem(mbid);
    let fetched = match archive.front(size, mbid).await {
        Ok(fetched) => fetched,
        Err(AdapterError::NotFound(_)) => {
            let cache = cache.clone();
            let size = size.to_owned();
            let marked =
                tokio::task::spawn_blocking(move || cache.mark_missing(SOURCE, &size, &stem))
                    .await?;
            if let Err(err) = marked {
                tracing::warn!(error = %err, "remembering a missing cover failed");
            }
            return Ok(Fetched::Missing);
        }
        Err(err) => return Err(err.into()),
    };
    let Some(format) = fetched
        .content_type
        .as_deref()
        .and_then(ImageFormat::from_content_type)
        .filter(|f| FORMATS.contains(f))
    else {
        return Err(FetchError::UnexpectedType(fetched.content_type));
    };
    let cache = cache.clone();
    let size = size.to_owned();
    let body = fetched.body;
    let (body, stored) = tokio::task::spawn_blocking(move || {
        let stored = cache.store(SOURCE, &size, &stem, format, &body);
        (body, stored)
    })
    .await?;
    if let Err(err) = stored {
        tracing::warn!(error = %err, "storing a cover in the cache failed");
    }
    Ok(Fetched::Cover { body, format })
}

/// How much one [`warm`] may fetch.
#[derive(Debug, Clone, Copy)]
pub struct WarmLimits {
    /// Covers fetched at most (the rest is skipped for the next run).
    pub max_fetches: usize,
    /// No fetch starts after this; those under way finish.
    pub until: Instant,
    /// Fetches at once.
    pub concurrent: usize,
}

/// What one [`warm`] did, per cover and size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WarmReport {
    /// Fetched and stored.
    pub fetched: u64,
    /// Fetched, and the archive has no cover (remembered).
    pub missing: u64,
    /// On disk already, or remembered as missing: nothing fetched.
    pub cached: u64,
    pub failed: u64,
    /// Left for the next run: over the limits, or after the archive or the
    /// budget said to slow down.
    pub skipped: u64,
    /// Only the time was up: another [`warm`] can go on with `wanted` from
    /// here.
    pub goes_on_at: Option<usize>,
}

/// Fetch into `cache` every cover of `wanted` (size, release-group MBID)
/// that is neither on disk nor remembered as missing, within `limits`.
/// Once the archive asks Starr to slow down (a 503) or the budget is busy
/// for longer than the client waits, the rest is skipped.
pub async fn warm(
    archive: &CoverArchive,
    cache: &ImageCache,
    wanted: Vec<(&'static str, String)>,
    limits: WarmLimits,
    cancel: &CancellationToken,
) -> Result<WarmReport, JobError> {
    let mut report = WarmReport::default();
    let mut queue = wanted.into_iter().enumerate();
    let mut running: JoinSet<Result<Fetched, FetchError>> = JoinSet::new();
    let mut started = 0;
    let mut throttled = false;
    loop {
        while !throttled && running.len() < limits.concurrent {
            let Some((at, (size, mbid))) = queue.next() else {
                break;
            };
            match known(cache, size, &mbid).await {
                Ok(true) => {
                    report.cached += 1;
                    continue;
                }
                Ok(false) => {}
                Err(err) => {
                    tracing::warn!(error = %err, "image cache lookup failed");
                    report.failed += 1;
                    continue;
                }
            }
            let allowed = started < limits.max_fetches;
            if !allowed || Instant::now() >= limits.until {
                if allowed && report.goes_on_at.is_none() {
                    report.goes_on_at = Some(at);
                }
                report.skipped += 1;
                continue;
            }
            started += 1;
            let (archive, cache) = (archive.clone(), cache.clone());
            running.spawn(async move { fetch(&archive, &cache, size, &mbid).await });
        }
        let joined = tokio::select! {
            () = cancel.cancelled() => {
                running.abort_all();
                return Err(JobError::Cancelled);
            }
            joined = running.join_next() => joined,
        };
        let Some(joined) = joined else {
            break;
        };
        match joined {
            Ok(Ok(Fetched::Cover { .. })) => report.fetched += 1,
            Ok(Ok(Fetched::Missing)) => report.missing += 1,
            Ok(Err(err)) => {
                throttled |= matches!(err, FetchError::Upstream(AdapterError::Throttled { .. }));
                tracing::warn!(error = %err, "warming a cover failed");
                report.failed += 1;
            }
            Err(err) => {
                tracing::warn!(error = %err, "a cover warm-up task failed");
                report.failed += 1;
            }
        }
    }
    // After "slow down" the rest waits for the next refresh.
    if throttled {
        report.goes_on_at = None;
    }
    for (_, (size, mbid)) in queue {
        match known(cache, size, &mbid).await {
            Ok(true) => report.cached += 1,
            Ok(false) | Err(_) => report.skipped += 1,
        }
    }
    Ok(report)
}

/// Whether `mbid`'s cover in `size` is on disk or remembered as missing.
async fn known(cache: &ImageCache, size: &'static str, mbid: &str) -> io::Result<bool> {
    let (cache, mbid) = (cache.clone(), mbid.to_owned());
    tokio::task::spawn_blocking(move || {
        Ok(lookup(&cache, size, &mbid)?.is_some() || is_missing(&cache, size, &mbid)?)
    })
    .await
    .map_err(io::Error::other)?
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use url::Url;
    use wiremock::matchers::path_regex;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::services_tests::TempDir;

    const A: &str = "b1392450-e666-3926-a536-22c65f834433";
    const B: &str = "78570bea-2a26-467c-a3db-c52723ceb394";
    const C: &str = "326b4a29-dff5-4fab-87dc-efc1494001c6";
    const D: &str = "a74b1b7f-71a5-4011-9441-d0b5e4122711";

    fn limits(max_fetches: usize) -> WarmLimits {
        WarmLimits {
            max_fetches,
            until: Instant::now() + Duration::from_secs(60),
            concurrent: 4,
        }
    }

    async fn archive() -> (MockServer, CoverArchive) {
        let caa = MockServer::start().await;
        Mock::given(path_regex("^/release-group/[0-9a-f-]+/front-(250|500)$"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/jpeg")
                    .set_body_bytes(b"JPEG".to_vec()),
            )
            .mount(&caa)
            .await;
        let archive = CoverArchive::with_base(Url::parse(&caa.uri()).unwrap(), 100).unwrap();
        (caa, archive)
    }

    fn both_sizes(mbids: &[&str]) -> Vec<(&'static str, String)> {
        mbids
            .iter()
            .flat_map(|m| LANE_SIZES.iter().map(|s| (*s, (*m).to_owned())))
            .collect()
    }

    /// Warmed covers land where the image proxy looks for them:
    /// `caa/<size>/<mbid without dashes>.jpg`, read through [`lookup`].
    #[tokio::test]
    async fn warmed_covers_are_stored_under_the_proxys_names() {
        let dir = TempDir::new("covers-names");
        let cache = ImageCache::new(dir.0.clone());
        let (caa, archive) = archive().await;
        let report = warm(
            &archive,
            &cache,
            both_sizes(&[A]),
            limits(200),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(
            report,
            WarmReport {
                fetched: 2,
                ..WarmReport::default()
            }
        );
        assert_eq!(caa.received_requests().await.unwrap().len(), 2);
        for size in LANE_SIZES {
            let path = dir.0.join(format!("caa/{size}/{}.jpg", stem(A)));
            assert_eq!(std::fs::read(&path).unwrap(), b"JPEG");
            let (found, format) = lookup(&cache, size, A).unwrap().unwrap();
            assert_eq!((found, format), (path, ImageFormat::Jpeg));
        }
    }

    /// Covers on disk or remembered as missing cost no request and do not
    /// count against the cap; beyond the cap the rest is skipped.
    #[tokio::test]
    async fn warming_skips_known_covers_and_stops_at_the_cap() {
        let dir = TempDir::new("covers-cap");
        let cache = ImageCache::new(dir.0.clone());
        cache
            .store(SOURCE, "250", &stem(A), ImageFormat::Jpeg, b"old")
            .unwrap();
        cache.mark_missing(SOURCE, "500", &stem(A)).unwrap();
        let (caa, archive) = archive().await;
        let report = warm(
            &archive,
            &cache,
            both_sizes(&[A, B, C, D]),
            limits(3),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(
            report,
            WarmReport {
                fetched: 3,
                cached: 2,
                skipped: 3,
                ..WarmReport::default()
            }
        );
        assert_eq!(caa.received_requests().await.unwrap().len(), 3);
        // The stored cover stays as it was.
        assert_eq!(
            std::fs::read(lookup(&cache, "250", A).unwrap().unwrap().0).unwrap(),
            b"old"
        );
    }

    /// After the time limit no fetch starts: everything not known is
    /// skipped, nothing is requested.
    #[tokio::test]
    async fn warming_starts_nothing_after_the_time_limit() {
        let dir = TempDir::new("covers-late");
        let cache = ImageCache::new(dir.0.clone());
        cache
            .store(SOURCE, "250", &stem(A), ImageFormat::Jpeg, b"old")
            .unwrap();
        let (caa, archive) = archive().await;
        let report = warm(
            &archive,
            &cache,
            both_sizes(&[A, B]),
            WarmLimits {
                until: Instant::now(),
                ..limits(200)
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(
            report,
            WarmReport {
                cached: 1,
                skipped: 3,
                goes_on_at: Some(1),
                ..WarmReport::default()
            }
        );
        assert_eq!(caa.received_requests().await.unwrap().len(), 0);
    }

    /// The time limit is checked before every fetch: slow covers started
    /// in time finish, later ones are skipped.
    #[tokio::test]
    async fn warming_stops_starting_fetches_when_time_runs_out() {
        let dir = TempDir::new("covers-slow");
        let cache = ImageCache::new(dir.0.clone());
        let caa = MockServer::start().await;
        Mock::given(path_regex("^/release-group/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/jpeg")
                    .set_body_bytes(b"JPEG".to_vec())
                    .set_delay(Duration::from_secs(2)),
            )
            .mount(&caa)
            .await;
        let archive = CoverArchive::with_base(Url::parse(&caa.uri()).unwrap(), 100).unwrap();
        let report = warm(
            &archive,
            &cache,
            both_sizes(&[A, B, C, D]),
            WarmLimits {
                max_fetches: 200,
                until: Instant::now() + Duration::from_secs(1),
                concurrent: 1,
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(report.fetched, 1, "{report:?}");
        assert_eq!(report.skipped, 7, "{report:?}");
        assert_eq!(report.goes_on_at, Some(1));
        assert_eq!(caa.received_requests().await.unwrap().len(), 1);
    }

    /// A 404 is remembered as "no cover" (the proxy then answers 404
    /// without asking); a 503 pauses the archive and the rest waits for
    /// the next run.
    #[tokio::test]
    async fn missing_covers_are_remembered_and_a_503_ends_the_warm_up() {
        let dir = TempDir::new("covers-missing");
        let cache = ImageCache::new(dir.0.clone());
        let caa = MockServer::start().await;
        Mock::given(path_regex(format!("^/release-group/{A}/")))
            .respond_with(ResponseTemplate::new(404))
            .mount(&caa)
            .await;
        Mock::given(path_regex(format!("^/release-group/{B}/")))
            .respond_with(ResponseTemplate::new(503))
            .mount(&caa)
            .await;
        let archive = CoverArchive::with_base(Url::parse(&caa.uri()).unwrap(), 100).unwrap();
        let report = warm(
            &archive,
            &cache,
            both_sizes(&[A, B, C]),
            WarmLimits {
                concurrent: 1,
                ..limits(200)
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(
            report,
            WarmReport {
                missing: 2,
                failed: 1,
                skipped: 3,
                ..WarmReport::default()
            }
        );
        assert!(is_missing(&cache, "250", A).unwrap());
        assert!(is_missing(&cache, "500", A).unwrap());
        // A, A, and B asked twice: a brief 503 is retried once.
        assert_eq!(caa.received_requests().await.unwrap().len(), 4);
    }

    /// Other failures (here an answer that is no image) count as failed,
    /// store nothing and the warm-up goes on.
    #[tokio::test]
    async fn other_failures_are_counted_and_the_warm_up_goes_on() {
        let dir = TempDir::new("covers-failed");
        let cache = ImageCache::new(dir.0.clone());
        let caa = MockServer::start().await;
        Mock::given(path_regex(format!("^/release-group/{A}/")))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/html")
                    .set_body_string("<html>"),
            )
            .with_priority(1)
            .mount(&caa)
            .await;
        Mock::given(path_regex("^/release-group/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/jpeg")
                    .set_body_bytes(b"JPEG".to_vec()),
            )
            .with_priority(2)
            .mount(&caa)
            .await;
        let archive = CoverArchive::with_base(Url::parse(&caa.uri()).unwrap(), 100).unwrap();
        let report = warm(
            &archive,
            &cache,
            both_sizes(&[A, B]),
            limits(200),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(
            report,
            WarmReport {
                fetched: 2,
                failed: 2,
                ..WarmReport::default()
            }
        );
        assert!(lookup(&cache, "250", A).unwrap().is_none());
        assert!(!is_missing(&cache, "250", A).unwrap());
    }

    /// A cancelled job stops at once: fetches under way are dropped and
    /// nothing else starts.
    #[tokio::test]
    async fn a_cancelled_warm_up_stops_at_once() {
        let dir = TempDir::new("covers-cancel");
        let cache = ImageCache::new(dir.0.clone());
        let caa = MockServer::start().await;
        Mock::given(path_regex("^/release-group/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/jpeg")
                    .set_body_bytes(b"JPEG".to_vec())
                    .set_delay(Duration::from_secs(5)),
            )
            .mount(&caa)
            .await;
        let archive = CoverArchive::with_base(Url::parse(&caa.uri()).unwrap(), 100).unwrap();
        let cancel = CancellationToken::new();
        let later = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            later.cancel();
        });
        let started = std::time::Instant::now();
        let result = warm(
            &archive,
            &cache,
            both_sizes(&[A, B, C, D]),
            WarmLimits {
                concurrent: 2,
                ..limits(200)
            },
            &cancel,
        )
        .await;
        assert!(matches!(result, Err(JobError::Cancelled)), "{result:?}");
        assert!(started.elapsed() < Duration::from_secs(4));
        assert!(caa.received_requests().await.unwrap().len() <= 2);
        assert!(lookup(&cache, "250", A).unwrap().is_none());
    }
}
