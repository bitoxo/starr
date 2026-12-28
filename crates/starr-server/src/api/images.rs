//! Image proxy: `/api/v1/images/{source}/{size}/{ref}`.
//! Sources: `tmdb` (`ref` is the file name) and `caa`, the Cover
//! Art Archive (`ref` is a release-group MBID). The browser never contacts
//! TMDB, the archive or archive.org; Starr fetches each image once, keeps
//! it on disk and serves it with long browser caching. Size and reference
//! are validated strictly per source before anything touches the disk or
//! the network: the TMDB CDN resolves `..`. An album without a cover is
//! remembered for a day, so the archive is not asked on every view.
//!
//! Podcast artwork (`itunes`) comes from Apple's CDN: `ref` is a reference
//! the iTunes adapter made from an artwork URL (host label under
//! `mzstatic.com` and path segments, see
//! `starr_adapter_itunes::artwork`), so only `https://*.mzstatic.com` can
//! ever be asked; sizes as for covers.
//!
//! Deezer's covers and artist pictures (`deezer`, `ref` is `cover:<md5>`
//! or `artist:<md5>`, see `starr_adapter_deezer::images`) are forwarded
//! and **never stored**: no disk tree, `private, no-store` without `ETag`
//! (Deezer's terms allow no local copies), only from Deezer's one image
//! host, only while Deezer is a music catalog, and only when the bytes are a
//! JPEG, PNG or WebP image. An artist's picture may also be named by their
//! Deezer artist ID (`artist-id:<id>`): its hash is then read from Deezer's
//! API first and remembered in memory only (a day; "no picture" an hour;
//! a few thousand artists), never on disk or in the database, so a page of
//! artists does not spend Deezer's request budget on every view.
//!
//! The private category's source `stashdb` (`ref` is a `StashDB` image id)
//! is different in every way: the privacy gate comes first (closed: 404
//! before any cache or upstream is touched), the files live in their own
//! cache tree, and every answer is `private, no-store` without `ETag`.
//! Neither its references nor errors with them are logged.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, TimeDelta, Utc};
use starr_adapter_deezer::images::{self as deezer, DeezerImages};
use starr_adapter_itunes::artwork::{self, ArtworkCdn};
use starr_adapter_musicbrainz::covers::{self as caa, CoverArchive};
use starr_adapter_tmdb::images::{ImageCdn, valid_file, valid_size};
use starr_core::adapters::AdapterError;
use starr_worker::catalog::{AnyCatalog, CatalogOpenError};
use starr_worker::covers;
use starr_worker::image_cache::{ImageCache, ImageFormat};
use tokio::sync::Semaphore;

use super::error::{ApiError, ErrorBody};
use super::privacy;
use crate::AppState;
use crate::auth::{AnySession, Session};

/// Cache directory name of TMDB images.
const SOURCE: &str = "tmdb";
/// Cache directory name of podcast artwork (Apple's CDN).
const ITUNES: &str = "itunes";
/// How long "this podcast has no artwork" is believed.
const MISSING_FOR: std::time::Duration = std::time::Duration::from_hours(24);
/// Concurrent CDN fetches; TMDB's CDN allows ~20 connections per IP.
const MAX_FETCHES: usize = 8;
/// Proxied images never change under their name (TMDB names are content
/// ids), but they are only served to logged-in accounts.
const BROWSER_CACHE: &str = "private, max-age=31536000, immutable";
/// Source name of adult images (`StashDB`).
const STASHDB: &str = "stashdb";
/// Adult images are never stored by a browser or an intermediary.
const ADULT_BROWSER_CACHE: &str = "private, no-store";
/// Source name of Deezer's images (forwarded, never stored).
const DEEZER: &str = "deezer";
/// How long a Deezer artist's picture hash is believed.
const PICTURE_FOR: TimeDelta = TimeDelta::hours(24);
/// How long "this Deezer artist has no picture" is believed: shorter, so a
/// picture added on Deezer shows the same day.
const NO_PICTURE_FOR: TimeDelta = TimeDelta::hours(1);
/// Deezer artists whose picture hash is remembered at most.
const PICTURES_KEPT: usize = 4096;

/// Upstream clients, disk cache and the fetch limit, shared by all
/// requests.
#[derive(Debug)]
pub struct ImageProxy {
    cdn: ImageCdn,
    covers: CoverArchive,
    artwork: ArtworkCdn,
    /// Deezer's image CDN; `None` if its client could not be built.
    deezer: Option<DeezerImages>,
    cache: ImageCache,
    /// The adult image cache (its own tree).
    adult: ImageCache,
    fetches: Semaphore,
    /// Cover fetches wait for the archive's slow budget; they get their own
    /// permits so TMDB posters never queue behind them.
    cover_fetches: Semaphore,
    /// Adult fetches wait for `StashDB`'s budget; their own permits too.
    adult_fetches: Semaphore,
    /// Podcast artwork fetches; their own permits too.
    artwork_fetches: Semaphore,
    /// Deezer image fetches; their own permits too.
    deezer_fetches: Semaphore,
    /// Deezer artists' picture hashes, in memory only.
    artist_pictures: ArtistPictures,
}

impl ImageProxy {
    #[must_use]
    pub fn new(cdn: ImageCdn, covers: CoverArchive, cache: ImageCache) -> Self {
        Self {
            cdn,
            covers,
            artwork: ArtworkCdn::new(),
            deezer: DeezerImages::new()
                .inspect_err(
                    |err| tracing::warn!(error = %err, "Deezer's image client could not be built"),
                )
                .ok(),
            adult: cache.adult(),
            cache,
            fetches: Semaphore::new(MAX_FETCHES),
            cover_fetches: Semaphore::new(MAX_FETCHES),
            adult_fetches: Semaphore::new(MAX_FETCHES),
            artwork_fetches: Semaphore::new(MAX_FETCHES),
            deezer_fetches: Semaphore::new(MAX_FETCHES),
            artist_pictures: ArtistPictures::new(PICTURES_KEPT),
        }
    }

    /// Fetch Deezer's images from `images` instead of its CDN (tests,
    /// development fakes).
    #[must_use]
    pub fn with_deezer_images(mut self, images: DeezerImages) -> Self {
        self.deezer = Some(images);
        self
    }

    /// Fetch podcast artwork from `artwork` instead of Apple's CDN (tests,
    /// development fakes).
    #[must_use]
    pub fn with_artwork(mut self, artwork: ArtworkCdn) -> Self {
        self.artwork = artwork;
        self
    }

    /// The Cover Art Archive client (shared with a worker in the same
    /// process: one budget).
    #[must_use]
    pub fn covers(&self) -> &CoverArchive {
        &self.covers
    }

    /// Delete every cached adult image (the category was switched off).
    /// Blocking file IO.
    pub(crate) fn purge_adult(&self) -> std::io::Result<u64> {
        self.adult.purge()
    }
}

/// The cached image as a response (304 when `If-None-Match` matches, without
/// reading the file), or `None` on a miss.
async fn from_cache(
    proxy: &Arc<ImageProxy>,
    source: &'static str,
    size: &str,
    stem: &str,
    formats: &[ImageFormat],
    request: &HeaderMap,
) -> Result<Option<Response>, ApiError> {
    let cache = proxy.cache.clone();
    let (s, st, f) = (size.to_owned(), stem.to_owned(), formats.to_vec());
    let found = tokio::task::spawn_blocking(move || cache.lookup(source, &s, &st, &f))
        .await?
        .map_err(|err| {
            tracing::warn!(error = %err, "image cache lookup failed");
            ApiError::Internal
        })?;
    let Some((path, format)) = found else {
        return Ok(None);
    };
    let tag = etag(source, size, stem, format);
    if not_modified(request, &tag) {
        return Ok(Some(not_modified_response(&tag)));
    }
    match tokio::fs::read(&path).await {
        Ok(body) => Ok(Some(respond(body, format, &tag))),
        // Evicted between lookup and read: a miss.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => {
            tracing::warn!(error = %err, "reading a cached image failed");
            Err(ApiError::Internal)
        }
    }
}

fn respond(body: Vec<u8>, format: ImageFormat, etag: &str) -> Response {
    let mut res = Response::new(Body::from(body));
    let headers = res.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(format.content_type()),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(BROWSER_CACHE),
    );
    headers.insert(header::VARY, HeaderValue::from_static("Accept"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Ok(value) = HeaderValue::from_str(etag) {
        headers.insert(header::ETAG, value);
    }
    res
}

/// Strong `ETag` from the validated name and served format: a name always
/// stands for the same image.
fn etag(source: &str, size: &str, stem: &str, format: ImageFormat) -> String {
    format!("\"{source}-{size}-{stem}-{}\"", format.extension())
}

/// Whether `Accept` lists `image/webp` with a non-zero quality.
fn accepts_webp(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|range| {
            let mut parts = range.split(';').map(str::trim);
            let is_webp = parts
                .next()
                .is_some_and(|m| m.eq_ignore_ascii_case("image/webp"));
            let zero = parts.any(|p| {
                p.strip_prefix("q=")
                    .and_then(|q| q.parse::<f32>().ok())
                    .is_some_and(|q| q <= 0.0)
            });
            is_webp && !zero
        })
}

pub(super) fn not_modified(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|tag| {
            let tag = tag.trim();
            tag == "*" || tag.trim_start_matches("W/") == etag
        })
}

fn not_modified_response(etag: &str) -> Response {
    let mut res = StatusCode::NOT_MODIFIED.into_response();
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(BROWSER_CACHE),
    );
    if let Ok(value) = HeaderValue::from_str(etag) {
        res.headers_mut().insert(header::ETAG, value);
    }
    res
}

/// An image of a catalog, proxied and cached by Starr; each source has its
/// own validator. Prefers WebP when the browser accepts it.
#[utoipa::path(get, path = "/api/v1/images/{source}/{size}/{ref}", tag = "images",
    params(
        ("source" = String, Path, description = "Image source: `tmdb`, `caa` (Cover Art Archive), `itunes` (podcast artwork from Apple's CDN), `deezer` (Deezer's covers and artist pictures, forwarded and never stored: `Cache-Control: private, no-store`, no `ETag`; only while Deezer is a music catalog) or `stashdb` (the private category: only through the privacy gate, never cached: `Cache-Control: private, no-store`, no `ETag`)"),
        ("size" = String, Path, description = "Image size of the source; TMDB: from its configuration, e.g. `w500`; CAA and iTunes: `250`, `500` or `1200`; Deezer: `250`, `500` or `1000`; StashDB: `300`, `600` or `1280`"),
        ("ref" = String, Path, description = "Image reference of the source; TMDB: file name without the leading slash, e.g. `kqjL17yufvn9OVLyXYpvtyrFfak.jpg`; CAA: release-group MBID in lower case; iTunes: the artwork reference of a podcast's `poster` (after `itunes:`); Deezer: `cover:<md5>`, `artist:<md5>` or `artist-id:<Deezer artist ID>` (a `poster` or `cover` after `deezer:`; the last reads the picture from Deezer first); StashDB: image UUID in lower case"),
    ),
    responses(
        (status = 200, description = "The image (`image/webp`, `image/jpeg` or `image/png`)", content_type = "image/*"),
        (status = 304, description = "Not modified (`If-None-Match`)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 404, description = "`images.not_found`: unknown source, the source has no such image (an album without a cover), a private image the session may not see, a Deezer image while Deezer is no music catalog, or a Deezer artist without a picture", body = ErrorBody),
        (status = 422, description = "`validation.image_path`: size or reference not valid", body = ErrorBody),
        (status = 503, description = "`images.unavailable` (proxy not configured) or `images.upstream_unavailable` (source unreachable or asking Starr to slow down)", body = ErrorBody),
    ))]
pub async fn image(
    AnySession(session): AnySession,
    State(state): State<AppState>,
    Path((source, size, file)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    match source.as_str() {
        SOURCE => tmdb_image(&state, &size, &file, &headers).await,
        covers::SOURCE => cover(&state, &size, &file, &headers).await,
        ITUNES => podcast_artwork(&state, &size, &file, &headers).await,
        DEEZER => Ok(private_no_store(
            deezer_image(&state, &size, &file)
                .await
                .unwrap_or_else(IntoResponse::into_response),
        )),
        STASHDB => Ok(private_no_store(
            adult_image(&state, &session, &size, &file)
                .await
                .unwrap_or_else(IntoResponse::into_response),
        )),
        _ => Err(ApiError::NotFound("images.not_found")),
    }
}

/// An image of the adult catalog. The privacy gate comes first: closed, the
/// answer is 404 before any cache or upstream is touched, as for an image
/// that does not exist. Then the adult cache, then `StashDB` (without the
/// key, `StashDb::image`). Every answer (images and errors) is `private,
/// no-store` without `ETag`, and it never answers 304.
async fn adult_image(
    state: &AppState,
    session: &Session,
    size: &str,
    reference: &str,
) -> Result<Response, ApiError> {
    if !privacy::adult_open(state, session).await? {
        return Err(ApiError::NotFound("images.not_found"));
    }
    if !starr_adapter_stashdb::valid_image_size(size)
        || !starr_adapter_stashdb::valid_image_ref(reference)
    {
        return Err(ApiError::Validation("validation.image_path"));
    }
    privacy::touch(state, session).await?;
    let proxy = state
        .images
        .clone()
        .ok_or(ApiError::Unavailable("images.unavailable"))?;
    // Cache names are letters and digits only.
    let stem = reference.replace('-', "");
    let formats = [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::Webp];
    if let Some(res) = from_adult_cache(&proxy, size, &stem, &formats).await? {
        return Ok(res);
    }
    let _permit = proxy
        .adult_fetches
        .acquire()
        .await
        .map_err(|_| ApiError::Internal)?;
    if let Some(res) = from_adult_cache(&proxy, size, &stem, &formats).await? {
        return Ok(res);
    }
    let catalog = super::private_catalog::private_catalog(state)
        .await?
        .ok_or(ApiError::NotFound("images.not_found"))?;
    let fetched = match catalog.image(size, reference).await {
        Ok(fetched) => fetched,
        Err(AdapterError::NotFound(_)) => return Err(ApiError::NotFound("images.not_found")),
        Err(err) => {
            // The code only: the reference is a private title's image.
            tracing::warn!(code = err.code(), "fetching an adult image failed");
            return Err(ApiError::Unavailable("images.upstream_unavailable"));
        }
    };
    let Some(format) = fetched
        .content_type
        .as_deref()
        .and_then(ImageFormat::from_content_type)
        .filter(|f| formats.contains(f))
    else {
        tracing::warn!("the adult catalog answered with an unexpected image type");
        return Err(ApiError::Unavailable("images.upstream_unavailable"));
    };
    let cache = proxy.adult.clone();
    let (s, body) = (size.to_owned(), fetched.body);
    let (body, stored) = tokio::task::spawn_blocking(move || {
        let stored = cache.store(STASHDB, &s, &stem, format, &body);
        (body, stored)
    })
    .await?;
    if let Err(err) = stored {
        tracing::warn!(error = %err, "storing an adult image in its cache failed");
    }
    Ok(respond_private(body, format))
}

/// A cached adult image, or `None` on a miss (no `ETag`, no 304).
async fn from_adult_cache(
    proxy: &Arc<ImageProxy>,
    size: &str,
    stem: &str,
    formats: &[ImageFormat],
) -> Result<Option<Response>, ApiError> {
    let cache = proxy.adult.clone();
    let (s, st, f) = (size.to_owned(), stem.to_owned(), formats.to_vec());
    let found = tokio::task::spawn_blocking(move || cache.lookup(STASHDB, &s, &st, &f))
        .await?
        .map_err(|err| {
            tracing::warn!(error = %err, "adult image cache lookup failed");
            ApiError::Internal
        })?;
    let Some((path, format)) = found else {
        return Ok(None);
    };
    match tokio::fs::read(&path).await {
        Ok(body) => Ok(Some(respond_private(body, format))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => {
            tracing::warn!(error = %err, "reading a cached adult image failed");
            Err(ApiError::Internal)
        }
    }
}

/// An adult image: never stored by a browser or an intermediary.
fn respond_private(body: Vec<u8>, format: ImageFormat) -> Response {
    let mut res = Response::new(Body::from(body));
    let headers = res.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(format.content_type()),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    private_no_store(res)
}

/// Keep `res` out of every cache (browser disk cache, reverse proxies):
/// what adult responses carry.
fn private_no_store(mut res: Response) -> Response {
    let headers = res.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(ADULT_BROWSER_CACHE),
    );
    headers.remove(header::ETAG);
    res
}

/// A Deezer cover or artist picture, forwarded and never stored: no disk
/// tree, no `ETag`, `private, no-store` (set by the caller). Validated
/// before anything else; only while Deezer is a music catalog; the body must
/// be a JPEG, PNG or WebP image by its first bytes, whatever its
/// `Content-Type` says.
async fn deezer_image(state: &AppState, size: &str, reference: &str) -> Result<Response, ApiError> {
    let artist_id = deezer::parse_artist_id_ref(reference);
    if !deezer::valid_size(size) || !(artist_id.is_some() || deezer::valid_ref(reference)) {
        return Err(ApiError::Validation("validation.image_path"));
    }
    // As for search and the Deezer views: only while Deezer is a music
    // catalog (one query over the music roles).
    let Some(deezer_role) =
        super::categories::music_catalog(state, starr_adapter_deezer::DESCRIPTOR.type_id).await?
    else {
        return Err(ApiError::NotFound("images.not_found"));
    };
    let proxy = state
        .images
        .clone()
        .ok_or(ApiError::Unavailable("images.unavailable"))?;
    let client = proxy
        .deezer
        .as_ref()
        .ok_or(ApiError::Unavailable("images.unavailable"))?;
    // The Deezer API read below shares the image fetches' few slots.
    let _permit = proxy
        .deezer_fetches
        .acquire()
        .await
        .map_err(|_| ApiError::Internal)?;
    // An artist's picture by their Deezer ID: its hash read from Deezer
    // (the artist alone) and remembered in memory only. Only artists Starr
    // mapped to a MusicBrainz artist (the IDs it hands out), not any ID
    // asked for; checked on every request, before the memo.
    let resolved;
    let reference = match artist_id {
        Some(id) => {
            if state.db.deezer_mbids(&[], &[id]).await?.is_empty() {
                return Err(ApiError::NotFound("images.not_found"));
            }
            resolved = remembered_picture(state, &proxy, deezer_role.service_instance_id, id)
                .await?
                .ok_or(ApiError::NotFound("images.not_found"))?;
            resolved.as_str()
        }
        None => reference,
    };
    let fetched = match client.fetch(size, reference).await {
        Ok(fetched) => fetched,
        Err(AdapterError::NotFound(_)) => {
            // A remembered hash may be one Deezer has since replaced: read
            // the artist again next time.
            if let Some(id) = artist_id {
                proxy
                    .artist_pictures
                    .forget((deezer_role.service_instance_id, id));
            }
            return Err(ApiError::NotFound("images.not_found"));
        }
        Err(err) => {
            tracing::warn!(error = %err, %size, "fetching an image from Deezer failed");
            return Err(ApiError::Unavailable("images.upstream_unavailable"));
        }
    };
    let Some(format) = sniff(&fetched.body) else {
        tracing::warn!(%size, "Deezer answered an image request with something else");
        return Err(ApiError::Unavailable("images.upstream_unavailable"));
    };
    Ok(respond_private(fetched.body, format))
}

/// The reference of Deezer artist `id`'s picture from the memo, else read
/// from Deezer and remembered; `None` for no picture.
async fn remembered_picture(
    state: &AppState,
    proxy: &ImageProxy,
    instance_id: i64,
    id: u64,
) -> Result<Option<String>, ApiError> {
    let key = (instance_id, id);
    if let Some(known) = proxy.artist_pictures.get(key, state.clock.now()) {
        return Ok(known.picture);
    }
    let read = artist_picture(state, instance_id, id).await?;
    proxy
        .artist_pictures
        .remember(key, read.as_deref(), state.clock.now());
    Ok(read)
}

/// The reference (`artist:<md5>`) of Deezer artist `id`'s picture, read
/// from the Deezer service `instance_id`; `None` for an artist Deezer
/// has no picture of (or does not know).
async fn artist_picture(
    state: &AppState,
    instance_id: i64,
    id: u64,
) -> Result<Option<String>, ApiError> {
    // Kept to the image route's own errors.
    let opened = match state.catalog.catalog(&state.db, instance_id).await {
        Ok(opened) => opened,
        Err(CatalogOpenError::Db(err)) => return Err(err.into()),
        Err(CatalogOpenError::Missing(_) | CatalogOpenError::NotACatalog { .. }) => {
            return Err(ApiError::NotFound("images.not_found"));
        }
        Err(err) => {
            tracing::warn!(error = %err, "opening Deezer for an artist's picture failed");
            return Err(ApiError::Unavailable("images.upstream_unavailable"));
        }
    };
    let AnyCatalog::Deezer(deezer) = opened else {
        return Err(ApiError::NotFound("images.not_found"));
    };
    match deezer.artist_picture(id).await {
        Ok(picture) => Ok(picture),
        Err(AdapterError::NotFound(_)) => Ok(None),
        Err(err) => {
            tracing::warn!(error = %err, "reading an artist's picture from Deezer failed");
            Err(ApiError::Unavailable("images.upstream_unavailable"))
        }
    }
}

/// Deezer artists' picture references (`artist:<md5>`, or none) by Deezer
/// service and artist ID, in memory only: a picture for [`PICTURE_FOR`],
/// "no picture" for [`NO_PICTURE_FOR`]. At most `cap` artists; when full,
/// expired ones go first, then the one read from Deezer longest ago (not
/// least recently shown). Errors are never remembered. Requests for the
/// same unknown artist at the same moment may each read it (at most the
/// few Deezer fetch slots).
#[derive(Debug)]
struct ArtistPictures {
    cap: usize,
    known: Mutex<HashMap<(i64, u64), KnownPicture>>,
}

#[derive(Debug, Clone)]
struct KnownPicture {
    picture: Option<String>,
    read_at: DateTime<Utc>,
}

impl KnownPicture {
    fn fresh(&self, now: DateTime<Utc>) -> bool {
        let lasts = if self.picture.is_some() {
            PICTURE_FOR
        } else {
            NO_PICTURE_FOR
        };
        // A clock set back since the read: read again rather than keep it
        // longer.
        now >= self.read_at && now - self.read_at < lasts
    }
}

impl ArtistPictures {
    fn new(cap: usize) -> Self {
        Self {
            cap,
            known: Mutex::new(HashMap::new()),
        }
    }

    /// What is known of `key` at `now`; `None` when it has to be read.
    fn get(&self, key: (i64, u64), now: DateTime<Utc>) -> Option<KnownPicture> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        match known.get(&key) {
            Some(entry) if entry.fresh(now) => Some(entry.clone()),
            Some(_) => {
                known.remove(&key);
                None
            }
            None => None,
        }
    }

    /// Forget `key` (its picture was not found under the remembered hash).
    fn forget(&self, key: (i64, u64)) {
        self.known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&key);
    }

    /// Remember `picture` for `key`, read at `now`.
    fn remember(&self, key: (i64, u64), picture: Option<&str>, now: DateTime<Utc>) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if known.len() >= self.cap && !known.contains_key(&key) {
            known.retain(|_, entry| entry.fresh(now));
            if known.len() >= self.cap
                && let Some(oldest) = known
                    .iter()
                    .min_by_key(|(_, entry)| entry.read_at)
                    .map(|(key, _)| *key)
            {
                known.remove(&oldest);
            }
        }
        known.insert(
            key,
            KnownPicture {
                picture: picture.map(str::to_owned),
                read_at: now,
            },
        );
    }
}

/// The format of an image by its first bytes: JPEG, PNG or WebP; `None`
/// for anything else (never pass through e.g. HTML or SVG).
fn sniff(body: &[u8]) -> Option<ImageFormat> {
    match body {
        [0xFF, 0xD8, 0xFF, ..] => Some(ImageFormat::Jpeg),
        [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] => Some(ImageFormat::Png),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some(ImageFormat::Webp),
        _ => None,
    }
}

/// A Cover Art Archive front cover: `mbid` is a release-group MBID. Named,
/// fetched and stored as the worker's lane warm-up does
/// (`starr_worker::covers`), so covers it warmed are served from disk.
pub(super) async fn cover(
    state: &AppState,
    size: &str,
    mbid: &str,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    if !caa::valid_size(size) || !caa::valid_ref(mbid) {
        return Err(ApiError::Validation("validation.image_path"));
    }
    let stem = covers::stem(mbid);
    let proxy = state
        .images
        .clone()
        .ok_or(ApiError::Unavailable("images.unavailable"))?;
    let formats = covers::FORMATS;
    if let Some(res) = from_cache(&proxy, covers::SOURCE, size, &stem, &formats, headers).await? {
        return Ok(res);
    }
    if cover_missing(&proxy, size, mbid).await? {
        return Err(ApiError::NotFound("images.not_found"));
    }
    let _permit = proxy
        .cover_fetches
        .acquire()
        .await
        .map_err(|_| ApiError::Internal)?;
    if let Some(res) = from_cache(&proxy, covers::SOURCE, size, &stem, &formats, headers).await? {
        return Ok(res);
    }
    if cover_missing(&proxy, size, mbid).await? {
        return Err(ApiError::NotFound("images.not_found"));
    }
    match covers::fetch(&proxy.covers, &proxy.cache, size, mbid).await {
        Ok(covers::Fetched::Cover { body, format }) => Ok(respond(
            body,
            format,
            &etag(covers::SOURCE, size, &stem, format),
        )),
        Ok(covers::Fetched::Missing) => Err(ApiError::NotFound("images.not_found")),
        Err(covers::FetchError::Task(err)) => Err(err.into()),
        Err(err) => {
            tracing::warn!(error = %err, %size, %mbid, "fetching a cover from the Cover Art Archive failed");
            Err(ApiError::Unavailable("images.upstream_unavailable"))
        }
    }
}

/// Whether the archive said "no cover" for this one within a day.
async fn cover_missing(proxy: &Arc<ImageProxy>, size: &str, mbid: &str) -> Result<bool, ApiError> {
    let cache = proxy.cache.clone();
    let (s, m) = (size.to_owned(), mbid.to_owned());
    tokio::task::spawn_blocking(move || covers::is_missing(&cache, &s, &m))
        .await?
        .map_err(|err| {
            tracing::warn!(error = %err, "image cache lookup failed");
            ApiError::Internal
        })
}

/// Podcast artwork: `reference` names an image on Apple's CDN
/// (`starr_adapter_itunes::artwork`); validated before the disk or the
/// network is touched.
async fn podcast_artwork(
    state: &AppState,
    size: &str,
    reference: &str,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    if !artwork::valid_size(size) || !artwork::valid_ref(reference) {
        return Err(ApiError::Validation("validation.image_path"));
    }
    // Cache names are letters and digits only.
    let stem = artwork::cache_stem(reference);
    let proxy = state
        .images
        .clone()
        .ok_or(ApiError::Unavailable("images.unavailable"))?;
    let formats = [ImageFormat::Jpeg, ImageFormat::Png];
    if let Some(res) = from_cache(&proxy, ITUNES, size, &stem, &formats, headers).await? {
        return Ok(res);
    }
    if is_missing(&proxy, ITUNES, size, &stem).await? {
        return Err(ApiError::NotFound("images.not_found"));
    }
    let _permit = proxy
        .artwork_fetches
        .acquire()
        .await
        .map_err(|_| ApiError::Internal)?;
    if let Some(res) = from_cache(&proxy, ITUNES, size, &stem, &formats, headers).await? {
        return Ok(res);
    }
    if is_missing(&proxy, ITUNES, size, &stem).await? {
        return Err(ApiError::NotFound("images.not_found"));
    }
    let fetched = match proxy.artwork.fetch(size, reference).await {
        Ok(fetched) => fetched,
        Err(AdapterError::NotFound(_)) => {
            // Remembered for a day: members cannot make Starr ask Apple
            // again and again for artwork it does not have.
            let cache = proxy.cache.clone();
            let (s, st) = (size.to_owned(), stem.clone());
            let marked =
                tokio::task::spawn_blocking(move || cache.mark_missing(ITUNES, &s, &st)).await?;
            if let Err(err) = marked {
                tracing::warn!(error = %err, "remembering missing podcast artwork failed");
            }
            return Err(ApiError::NotFound("images.not_found"));
        }
        Err(other) => {
            tracing::warn!(error = %other, %size, "fetching podcast artwork from Apple failed");
            return Err(ApiError::Unavailable("images.upstream_unavailable"));
        }
    };
    let Some(format) = fetched
        .content_type
        .as_deref()
        .and_then(ImageFormat::from_content_type)
        .filter(|f| formats.contains(f))
    else {
        tracing::warn!(content_type = ?fetched.content_type, %size, "Apple answered artwork with an unexpected type");
        return Err(ApiError::Unavailable("images.upstream_unavailable"));
    };
    let tag = etag(ITUNES, size, &stem, format);
    let cache = proxy.cache.clone();
    let (s, body) = (size.to_owned(), fetched.body);
    let (body, stored) = tokio::task::spawn_blocking(move || {
        let stored = cache.store(ITUNES, &s, &stem, format, &body);
        (body, stored)
    })
    .await?;
    if let Err(err) = stored {
        tracing::warn!(error = %err, "storing podcast artwork in the cache failed");
    }
    Ok(respond(body, format, &tag))
}

/// Whether `source` said "no image" for this one within a day.
async fn is_missing(
    proxy: &Arc<ImageProxy>,
    source: &'static str,
    size: &str,
    stem: &str,
) -> Result<bool, ApiError> {
    let cache = proxy.cache.clone();
    let (s, st) = (size.to_owned(), stem.to_owned());
    tokio::task::spawn_blocking(move || cache.is_missing(source, &s, &st, MISSING_FOR))
        .await?
        .map_err(|err| {
            tracing::warn!(error = %err, "image cache lookup failed");
            ApiError::Internal
        })
}

/// A TMDB image: `file` is the TMDB file name.
pub(crate) async fn tmdb_image(
    state: &AppState,
    size: &str,
    file: &str,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    let invalid = ApiError::Validation("validation.image_path");
    if !valid_size(size) || !valid_file(file) {
        return Err(invalid);
    }
    let (stem, ext) = file.split_once('.').ok_or(invalid)?;
    let original = ImageFormat::from_extension(ext).ok_or(invalid)?;
    let proxy = state
        .images
        .clone()
        .ok_or(ApiError::Unavailable("images.unavailable"))?;
    let webp = accepts_webp(headers);
    let formats = if webp {
        vec![ImageFormat::Webp, original]
    } else {
        vec![original]
    };

    if let Some(res) = from_cache(&proxy, SOURCE, size, stem, &formats, headers).await? {
        return Ok(res);
    }
    let _permit = proxy
        .fetches
        .acquire()
        .await
        .map_err(|_| ApiError::Internal)?;
    // Someone else may have fetched it while this request waited.
    if let Some(res) = from_cache(&proxy, SOURCE, size, stem, &formats, headers).await? {
        return Ok(res);
    }
    let fetched = proxy
        .cdn
        .fetch(size, file, webp)
        .await
        .map_err(|err| match err {
            AdapterError::NotFound(_) => ApiError::NotFound("images.not_found"),
            other => {
                tracing::warn!(error = %other, %size, %file, "fetching an image from TMDB failed");
                ApiError::Unavailable("images.upstream_unavailable")
            }
        })?;
    // Only images Starr knows are served; never pass through e.g. HTML.
    let Some(format) = fetched
        .content_type
        .as_deref()
        .and_then(ImageFormat::from_content_type)
    else {
        tracing::warn!(content_type = ?fetched.content_type, %size, %file, "TMDB answered with a non-image type");
        return Err(ApiError::Unavailable("images.upstream_unavailable"));
    };

    let tag = etag(SOURCE, size, stem, format);
    if !formats.contains(&format) {
        // A format this request's lookup would never find (e.g. JPEG for a
        // `.png` name): serve it, but do not fill the cache with it.
        tracing::debug!(%size, %file, ?format, "TMDB answered in an unexpected format; not cached");
        return Ok(respond(fetched.body, format, &tag));
    }
    let cache = proxy.cache.clone();
    let (s, st, body) = (size.to_owned(), stem.to_owned(), fetched.body);
    let (body, stored) = tokio::task::spawn_blocking(move || {
        let stored = cache.store(SOURCE, &s, &st, format, &body);
        (body, stored)
    })
    .await?;
    if let Err(err) = stored {
        // Serving works without the disk cache; it only costs a refetch.
        tracing::warn!(error = %err, "storing an image in the cache failed");
    }
    Ok(respond(body, format, &tag))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adult_answers_are_never_stored_and_carry_no_etag() {
        let tag = etag(STASHDB, "w300", "abc", ImageFormat::Jpeg);
        let res = private_no_store(respond(b"x".to_vec(), ImageFormat::Jpeg, &tag));
        assert_eq!(
            res.headers().get(header::CACHE_CONTROL).unwrap(),
            "private, no-store"
        );
        assert!(res.headers().get(header::ETAG).is_none());
        // Other sources keep their year of private caching.
        let res = respond(b"x".to_vec(), ImageFormat::Jpeg, &tag);
        assert_eq!(
            res.headers().get(header::CACHE_CONTROL).unwrap(),
            BROWSER_CACHE
        );
    }

    #[test]
    fn artist_pictures_expire_and_no_picture_sooner() {
        let memo = ArtistPictures::new(10);
        let picture = |key, now| memo.get(key, now).map(|known| known.picture);
        let start = DateTime::UNIX_EPOCH;
        memo.remember((1, 7), Some("artist:abc"), start);
        memo.remember((1, 8), None, start);
        assert_eq!(picture((1, 7), start), Some(Some("artist:abc".into())));
        assert_eq!(picture((1, 8), start), Some(None));
        // Per service: another Deezer service reads its own.
        assert_eq!(picture((2, 7), start), None);
        let hour = start + NO_PICTURE_FOR;
        assert_eq!(picture((1, 8), hour), None);
        assert_eq!(picture((1, 7), hour), Some(Some("artist:abc".into())));
        assert_eq!(picture((1, 7), start + PICTURE_FOR), None);
        // A clock set back since the read: not believed.
        memo.remember((1, 9), Some("artist:def"), hour);
        assert_eq!(picture((1, 9), start), None);
        memo.remember((1, 9), Some("artist:def"), hour);
        memo.forget((1, 9));
        assert_eq!(picture((1, 9), hour), None);
    }

    #[test]
    fn artist_pictures_stay_within_their_cap() {
        let memo = ArtistPictures::new(2);
        let picture = |key, now| memo.get(key, now).map(|known| known.picture);
        let start = DateTime::UNIX_EPOCH;
        let later = |minutes| start + TimeDelta::minutes(minutes);
        memo.remember((1, 1), Some("artist:a"), start);
        memo.remember((1, 2), Some("artist:b"), later(1));
        // Full: the one read longest ago goes.
        memo.remember((1, 3), Some("artist:c"), later(2));
        assert_eq!(picture((1, 1), later(2)), None);
        assert_eq!(picture((1, 2), later(2)), Some(Some("artist:b".into())));
        assert_eq!(picture((1, 3), later(2)), Some(Some("artist:c".into())));
        // Expired ones go first, even if read more recently: "no picture"
        // of 4 (read last) makes room, not the picture of 3.
        memo.remember((1, 4), None, later(3));
        let now = later(3) + NO_PICTURE_FOR;
        memo.remember((1, 5), Some("artist:e"), now);
        assert_eq!(memo.known.lock().unwrap().len(), 2);
        assert_eq!(picture((1, 3), now), Some(Some("artist:c".into())));
        assert_eq!(picture((1, 5), now), Some(Some("artist:e".into())));
    }

    #[test]
    fn only_image_bytes_are_images() {
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(ImageFormat::Jpeg));
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n\0\0"), Some(ImageFormat::Png));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some(ImageFormat::Webp));
        for bad in [
            &b"<html>"[..],
            b"GIF89a",
            b"<svg",
            b"RIFF\0\0\0\0WAVE",
            b"",
            &[0xFF, 0xD8],
        ] {
            assert_eq!(sniff(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn webp_needs_a_non_zero_quality() {
        let h = |v: &str| {
            let mut map = HeaderMap::new();
            map.insert(header::ACCEPT, HeaderValue::from_str(v).unwrap());
            map
        };
        assert!(accepts_webp(&h("image/avif,image/webp,*/*")));
        assert!(accepts_webp(&h("image/webp;q=0.8")));
        assert!(!accepts_webp(&h("image/webp;q=0, image/*")));
        assert!(!accepts_webp(&h("image/*")));
        assert!(!accepts_webp(&h("image/webpx")));
        assert!(!accepts_webp(&HeaderMap::new()));
    }

    #[test]
    fn if_none_match_accepts_lists_weak_tags_and_star() {
        let tag = etag("tmdb", "w500", "abc", ImageFormat::Webp);
        assert_eq!(tag, "\"tmdb-w500-abc-webp\"");
        let h = |v: &str| {
            let mut map = HeaderMap::new();
            map.insert(header::IF_NONE_MATCH, HeaderValue::from_str(v).unwrap());
            map
        };
        assert!(not_modified(&h("\"x\", \"tmdb-w500-abc-webp\""), &tag));
        assert!(not_modified(&h("W/\"tmdb-w500-abc-webp\""), &tag));
        assert!(not_modified(&h("*"), &tag));
        assert!(!not_modified(&h("\"tmdb-w500-abc-jpg\""), &tag));
        assert!(!not_modified(&HeaderMap::new(), &tag));
    }
}
