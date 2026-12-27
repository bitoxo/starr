//! Follows.
//!
//! Members (`/api/v1/follows…`) follow a series, an artist or a label
//! without requesting anything (from the detail sheet), list their follows
//! and unfollow. Requesting with "also get new seasons" or "follow the artist"
//! follows too (`requests.rs`, `music.rs`). Follows are personal: a member
//! only ever sees and ends their own.
//!
//! `follows.check` (worker, daily per follow) turns new seasons and releases
//! into requests in the member's name; this side only records the follow
//! and its cutoff: the seasons the catalog lists with an air date right
//! now, or a date for an artist or a label (releases first out after
//! it are new): for a label the day following started, for an artist the
//! day before the 30 days that end on it, so a new artist follow also asks
//! for what came out just before (as "New from your artists" shows it). A
//! new artist follow is checked right away (`follows.check`), not within
//! the hour. A label follow requests at most the music
//! category's weekly cap of releases; the rest show on the follow
//! (`cappedAlbums`).
//!
//! An invitation can carry artists: accepting it follows them for the new
//! member the same way ([`follow_starter_artists`]).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use starr_core::catalog::{CatalogDetails, CatalogRef, MediaKind};
use starr_core::categories::is_private;
use starr_core::follows::{self, CAP_WINDOW, DEFAULT_CAP_PER_WEEK};
use starr_core::jobs::{JobKind, Trigger};
use starr_core::members::Category;
use starr_db::catalog::{CatalogItem, ItemKind};
use starr_db::follows::{Cutoff, FollowRecord};
use starr_db::invitations::PresetArtist;
use starr_db::jobs::NewJob;
use utoipa::ToSchema;

use super::artist_pictures::ArtistPictures;
use super::catalog::{MediaKindDto, file_name};
use super::common::{CategoryDto, audit_session};
use super::error::{ApiError, ErrorBody};
use super::privacy;
use super::requests::{
    Record, category_of, entitled, natural_key, ready_source, record_title, title_ref_or_404,
};
use crate::AppState;
use crate::auth::{MemberSession, Session};

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateFollow {
    /// `series` (new seasons), `artist` or `label` (new releases).
    kind: MediaKindDto,
    /// The title's id in the category's catalog (TMDB for series, the
    /// artist or label MBID for music), as in `TitleCard.id`.
    title_id: String,
    /// Artists and labels: the name the page shows. The follow is listed
    /// under it until Starr has read the artist or label (right after
    /// following, in the background); ignored when Starr knows it
    /// already. At most 300 characters are kept.
    #[serde(default)]
    name: Option<String>,
}

/// The most of a client's name kept for an artist or label not read yet.
const NAME_MAX_CHARS: usize = 300;

/// A follow of the logged-in member. Carries no other member's data.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Follow {
    id: i64,
    /// `series`, `artist` or `label`.
    kind: MediaKindDto,
    /// The title's id in the category's catalog; with `kind` it opens the
    /// title.
    title_id: Option<String>,
    title: String,
    year: Option<i32>,
    /// Poster file (series: `/api/v1/images/tmdb/{size}/{file}`) or an
    /// artist's picture: Deezer's (`deezer:<ref>`) where Deezer is a music
    /// catalog and the artist is mapped to it, else their newest album's
    /// cover (`/api/v1/images/caa/{size}/{ref}`); labels have none.
    poster: Option<String>,
    category: CategoryDto,
    /// Series: seasons up to this number were known when following started
    /// (or were handled since); later seasons are asked for once they have
    /// an air date. Absent for artists.
    seasons_through: Option<u32>,
    /// Artists and labels: releases first out after this day are asked
    /// for, of the category's release types. A label: the day following
    /// started. An artist: the day before the 30 days that end on the day
    /// following started (an artist follow from an earlier release: that
    /// day; one an admin took over from a source that watched the artist:
    /// the day before it). Absent for series.
    known_through: Option<NaiveDate>,
    created_at: DateTime<Utc>,
    /// The last daily check of this follow.
    checked_at: Option<DateTime<Utc>>,
    /// Labels: the music category's weekly cap per follow ("up to N new
    /// releases a week"). Absent for series and artists.
    weekly_cap: Option<u32>,
    /// Labels: new releases the last check (within the past week) left
    /// beyond the weekly cap ("N more new releases this week — request
    /// them yourself"). Absent when none.
    capped_albums: Option<u32>,
}

/// The music category's weekly cap per label follow: its catalog's
/// setting, else the default (as `follows.check` reads it).
async fn weekly_cap(state: &AppState) -> Result<u32, ApiError> {
    Ok(state
        .db
        .default_catalog(Category::Music)
        .await?
        .and_then(|role| role.follow_cap_per_week)
        .unwrap_or(DEFAULT_CAP_PER_WEEK))
}

impl Follow {
    /// The DTO of `f`; a label follow carries the weekly `cap` and, from
    /// a check within the past week, what it left beyond it. An artist
    /// shows the picture the one rule gives (`pictures`).
    fn of(f: FollowRecord, cap: u32, now: DateTime<Utc>, pictures: &ArtistPictures) -> Self {
        let (kind, title_id) = match f.kind {
            ItemKind::Artist => (
                MediaKindDto::Artist,
                f.mb_artist.map(|id| id.hyphenated().to_string()),
            ),
            ItemKind::Label => (
                MediaKindDto::Label,
                f.mb_label.map(|id| id.hyphenated().to_string()),
            ),
            _ => (MediaKindDto::Series, f.tmdb_id.map(|v| v.to_string())),
        };
        let label = f.kind == ItemKind::Label;
        let poster = match &title_id {
            Some(mbid) if kind == MediaKindDto::Artist => pictures.picture(mbid, f.poster_path),
            _ => f.poster_path,
        };
        // A hint from a check older than the week no longer says anything.
        let fresh = f.checked_at.is_some_and(|at| at > now - CAP_WINDOW);
        Self {
            weekly_cap: label.then_some(cap),
            capped_albums: f.capped_scenes.filter(|_| label && fresh),
            id: f.id,
            kind,
            title_id,
            title: f.title,
            year: f.year,
            poster: file_name(poster),
            category: f.category.into(),
            seasons_through: f.cutoff.seasons(),
            known_through: f.cutoff.date(),
            created_at: f.created_at,
            checked_at: f.checked_at,
        }
    }
}

/// The logged-in member's follows, newest first.
#[utoipa::path(get, path = "/api/v1/follows", tag = "follows",
    responses(
        (status = 200, body = Vec<Follow>),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn list_follows(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<Vec<Follow>>, ApiError> {
    let follows = state.db.member_follows(session.subject.id).await?;
    let cap = weekly_cap(&state).await?;
    let now = state.clock.now();
    let artists: Vec<uuid::Uuid> = follows.iter().filter_map(|f| f.mb_artist).collect();
    let pictures = ArtistPictures::load(&state, &artists).await?;
    // Private follows (performers, studios) are listed in the private area
    // only, through its gate.
    Ok(Json(
        follows
            .into_iter()
            .filter(|f| !is_private(f.category))
            .map(|f| Follow::of(f, cap, now, &pictures))
            .collect(),
    ))
}

/// Follow a series, an artist or a label without requesting anything. A
/// series: its seasons listed with an air date now are known; every later
/// one is asked for in the member's name with their request mode once the
/// catalog lists it with an air date. An artist: every release of the
/// category's release types first out in the last 30 days or later
/// is asked for the same way (what the member asked for before is not),
/// checked right after a new follow. A label: every release of its own (the
/// category's release types, no compilations, live or remix records, no "Various Artists")
/// first out after today, under its first credited artist, at most
/// the music category's weekly cap per follow. Following a title already
/// followed returns that follow (200).
///
/// An artist or label follow is stored at once, without reading the
/// catalog, so a slow or unreachable catalog never fails it: one Starr
/// has not read yet is listed under `name` until `follows.record` reads
/// and records it in the background (and retries while the catalog
/// fails); for a new follow of an artist Starr knows, that job keeps its
/// recent releases. A series is read first (its seasons are its cutoff).
#[utoipa::path(post, path = "/api/v1/follows", tag = "follows",
    request_body = CreateFollow,
    responses(
        (status = 201, body = Follow, description = "Now following"),
        (status = 200, body = Follow, description = "Already following"),
        (status = 404, body = ErrorBody, description = "`catalog.not_found` (an id that names no title; artists and labels are not looked up, so an unknown MBID is followed under `name`)"),
        (status = 409, body = ErrorBody, description = "`requests.category_not_ready`"),
        (status = 422, body = ErrorBody, description = "`requests.not_entitled`, `follows.not_followable` (only series, artists and labels; no labels with Deezer as the only music catalog), `requests.no_tvdb_id`"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable`, `catalog.credentials_invalid` (series only)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn create_follow(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Json(body): Json<CreateFollow>,
) -> Result<(StatusCode, Json<Follow>), ApiError> {
    let kind: MediaKind = body.kind.into();
    if !matches!(
        kind,
        MediaKind::Series | MediaKind::Artist | MediaKind::Label
    ) {
        return Err(ApiError::Validation("follows.not_followable"));
    }
    let category = category_of(kind);
    let member_id = session.subject.id;
    entitled(&state, member_id, category).await?;
    // New seasons and releases become requests: the category must take them.
    ready_source(&state, category, kind).await?;
    let title_ref = title_ref_or_404(kind, &body.title_id)?;
    // Music needs a MusicBrainz service: without one it is not ready (and
    // nothing could record the artist).
    if category == Category::Music && super::categories::lacks_musicbrainz(&state).await? {
        return Err(ApiError::Conflict("requests.category_not_ready"));
    }
    // Labels are MusicBrainz's: music on Deezer alone follows none.
    if kind == MediaKind::Label && super::music::music_records(&state).await?.lookups_only {
        return Err(ApiError::Validation("follows.not_followable"));
    }
    let (follow, created) = if matches!(kind, MediaKind::Artist | MediaKind::Label) {
        let title = music_title(&state, &title_ref, body.name.as_deref()).await?;
        let followed = follow_artist(&state, &session, &title).await?;
        if to_record(&state, &title, followed.1).await? {
            enqueue_record(&state).await?;
        }
        if followed.1 && kind == MediaKind::Artist {
            enqueue_check(&state).await?;
        }
        followed
    } else {
        let (details, title) = record_title(&state, category, &title_ref, Record::IfStale).await?;
        // Sonarr keeps series by TVDB id: without one no season could be
        // asked for.
        if title.tvdb_id.is_none() {
            return Err(ApiError::Validation("requests.no_tvdb_id"));
        }
        follow_series(&state, &session, &title, &details).await?
    };
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let cap = weekly_cap(&state).await?;
    let artists: Vec<uuid::Uuid> = follow.mb_artist.into_iter().collect();
    let pictures = ArtistPictures::load(&state, &artists).await?;
    Ok((
        status,
        Json(Follow::of(follow, cap, state.clock.now(), &pictures)),
    ))
}

/// Whether the member may follow artists now, as [`create_follow`] checks it:
/// entitled to music, and music takes requests.
pub(crate) async fn may_follow_artists(state: &AppState, member_id: i64) -> Result<(), ApiError> {
    entitled(state, member_id, Category::Music).await?;
    ready_source(state, Category::Music, MediaKind::Artist).await?;
    if super::categories::lacks_musicbrainz(state).await? {
        return Err(ApiError::Conflict("requests.category_not_ready"));
    }
    Ok(())
}

/// The artist or label `title` as Starr knows it, or stored now under
/// `name` (else its MBID) for `follows.record` to read: no catalog read.
async fn music_title(
    state: &AppState,
    title: &CatalogRef,
    name: Option<&str>,
) -> Result<CatalogItem, ApiError> {
    let key = natural_key(title).ok_or(ApiError::NotFound("catalog.not_found"))?;
    let name = name
        .and_then(printable_name)
        .unwrap_or_else(|| title.id.clone());
    Ok(state
        .db
        .ensure_catalog_item(title.kind, &key, &name, state.clock.now())
        .await?)
}

/// A client's name for an artist or label as Starr keeps it: printable
/// text only (no control or bidi override characters), at most
/// [`NAME_MAX_CHARS`]; `None` when nothing is left.
pub(crate) fn printable_name(name: &str) -> Option<String> {
    let name: String = name
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.chars().take(NAME_MAX_CHARS).collect())
}

/// Whether `follows.record` has something to do for `title`, followed just
/// now (`created`: anew): it was never read, or its recent releases are to be
/// kept ([`recent_albums_wanted`]).
async fn to_record(state: &AppState, title: &CatalogItem, created: bool) -> Result<bool, ApiError> {
    Ok(title.metadata_fetched_at.is_none()
        || (created && recent_albums_wanted(state, title).await?))
}

/// Whether artist `title`, known to Starr and just followed, needs its
/// recent releases kept for "New from your artists" before the follow's
/// first check: unless someone else follows it (their check or recording
/// keeps them already).
async fn recent_albums_wanted(state: &AppState, title: &CatalogItem) -> Result<bool, ApiError> {
    Ok(title.kind == ItemKind::Artist
        && title.metadata.is_some()
        && state.db.active_follows_of(title.id).await? == 1)
}

/// Artist `title` was just followed: enqueue `follows.record` if its
/// recent releases are to be kept ([`recent_albums_wanted`]). No catalog
/// read here.
pub(crate) async fn keep_recent_albums(
    state: &AppState,
    title: &CatalogItem,
) -> Result<(), ApiError> {
    if recent_albums_wanted(state, title).await? {
        enqueue_record(state).await?;
    }
    Ok(())
}

/// Run `follows.check` now and wake the worker: a new artist follow asks
/// for its recent releases at once, not at the next hourly run. A check
/// queued for later (the hourly schedule) is moved to now; one running
/// right now leaves the new follow to the next run, within the hour.
/// Only follows due are checked, so this asks for nothing twice.
pub(crate) async fn enqueue_check(state: &AppState) -> Result<(), ApiError> {
    let now = Utc::now();
    let kind = JobKind::FollowsCheck;
    let key = kind.unique_key();
    state
        .db
        .enqueue_job(
            &NewJob {
                kind: kind.name(),
                payload: "{}",
                unique_key: Some(&key),
                trigger: Trigger::Manual,
                run_after: now,
                max_attempts: kind.spec().max_attempts,
            },
            now,
        )
        .await?;
    state.wake.notify_one();
    Ok(())
}

/// Enqueue `follows.record` and wake the worker, unless one is queued
/// already: a pending one reads this follow's title too, a running one
/// lists titles until none is left, and one waiting for a retry keeps its
/// backoff (a follow during a catalog outage does not use up its
/// attempts).
async fn enqueue_record(state: &AppState) -> Result<(), ApiError> {
    let now = Utc::now();
    let kind = JobKind::FollowsRecord;
    let key = kind.unique_key();
    if state.db.job_queued(&key).await? {
        return Ok(());
    }
    state
        .db
        .enqueue_job(
            &NewJob {
                kind: kind.name(),
                payload: "{}",
                unique_key: Some(&key),
                trigger: Trigger::Manual,
                run_after: now,
                max_attempts: kind.spec().max_attempts,
            },
            now,
        )
        .await?;
    state.wake.notify_one();
    Ok(())
}

/// Follow the series `title` for the session's member from the seasons that
/// have aired today on, or keep following it; audited when new. Returns the
/// follow and whether it is new.
pub(crate) async fn follow_series(
    state: &AppState,
    session: &Session,
    title: &CatalogItem,
    details: &CatalogDetails,
) -> Result<(FollowRecord, bool), ApiError> {
    let today = state.clock.now().date_naive();
    let cutoff = Cutoff::Seasons(follows::seasons_through(details.seasons(), today));
    follow_title(state, session, title, Category::Series, cutoff).await
}

/// Follow the artist or label `title` for the session's member from its
/// cutoff on ([`artist_cutoff`], [`label_cutoff`]), or keep following it
/// with its date; audited when new.
pub(crate) async fn follow_artist(
    state: &AppState,
    session: &Session,
    title: &CatalogItem,
) -> Result<(FollowRecord, bool), ApiError> {
    let cutoff = if title.kind == ItemKind::Label {
        label_cutoff(state)
    } else {
        artist_cutoff(state)
    };
    follow_title(state, session, title, Category::Music, cutoff).await
}

/// Follow the artists an invitation carried for the member it just
/// created, like follows made by hand: same cutoff, no catalog read, read
/// and checked in the background (each job enqueued once, for all). Stored
/// also while music is not ready: `follows.check` skips them then and looks
/// again a day later, from the same cutoff. Returns how
/// many are followed; the caller's audit entry counts them, none is named.
/// Runs after the member was committed, so a failure is logged, not
/// returned, and leaves out only the artist it hit.
pub(crate) async fn follow_starter_artists(
    state: &AppState,
    member_id: i64,
    artists: &[PresetArtist],
) -> usize {
    let mut followed = 0;
    let mut record = false;
    for artist in artists {
        match follow_quietly(state, member_id, artist, artist_cutoff(state)).await {
            Ok((_, wanted)) => {
                followed += 1;
                record |= wanted;
            }
            Err(err) => tracing::error!(
                member = member_id,
                code = err.code(),
                "an artist of the invitation is not followed"
            ),
        }
    }
    enqueue_for_many(state, record, followed > 0).await;
    followed
}

/// Follow the artists a member ticked among those they play most, like
/// follows made by hand: same cutoff, no catalog read, read and checked in the
/// background (each job enqueued once, for all). The audit log counts them:
/// what a member listens to is not named there.
/// Returns how many are new; at
/// the first that cannot be stored it stops, keeping those before.
pub(crate) async fn follow_heard_artists(
    state: &AppState,
    session: &Session,
    artists: &[PresetArtist],
) -> Result<usize, ApiError> {
    let mut created = 0;
    let mut record = false;
    let mut stopped = Ok(());
    for artist in artists {
        match follow_quietly(state, session.subject.id, artist, artist_cutoff(state)).await {
            Ok((new, wanted)) => {
                created += usize::from(new);
                record |= wanted;
            }
            Err(err) => {
                stopped = Err(err);
                break;
            }
        }
    }
    enqueue_for_many(state, record, created > 0).await;
    if created > 0 {
        let detail = json!({ "artistsFollowed": created });
        audit_session(state, session, "follow.create_heard", None, Some(detail)).await?;
    }
    stopped.map(|()| created)
}

/// Follow artists a source watched so far for member `member_id`, for an
/// admin: from today on ([`takeover_cutoff`]) and not from the last 30 days,
/// which the source has seen to. No catalog read here; read and checked in
/// the background, artist by artist. One follow that cannot be stored leaves
/// out only itself: returns for each artist whether it is new, `None` when it
/// could not be stored. The caller's audit entry counts them.
pub(crate) async fn follow_watched_artists(
    state: &AppState,
    member_id: i64,
    artists: &[PresetArtist],
) -> Vec<Option<bool>> {
    let mut followed = Vec::with_capacity(artists.len());
    let mut record = false;
    for artist in artists {
        match follow_quietly(state, member_id, artist, takeover_cutoff(state)).await {
            Ok((new, wanted)) => {
                followed.push(Some(new));
                record |= wanted;
            }
            Err(err) => {
                tracing::error!(
                    member = member_id,
                    code = err.code(),
                    "an artist a source watched is not followed"
                );
                followed.push(None);
            }
        }
    }
    enqueue_for_many(state, record, followed.contains(&Some(true))).await;
    followed
}

/// Enqueue `follows.record` and `follows.check` after several follows, as
/// far as they are needed. The follows are stored: trouble here only means
/// that the hourly runs do it.
async fn enqueue_for_many(state: &AppState, record: bool, check: bool) {
    if record && let Err(err) = enqueue_record(state).await {
        tracing::warn!(
            code = err.code(),
            "followed artists are recorded by the next hourly run"
        );
    }
    if check && let Err(err) = enqueue_check(state).await {
        tracing::warn!(
            code = err.code(),
            "new follows are checked by the next hourly run"
        );
    }
}

/// Store one follow without an audit entry: whether it is new, and whether
/// `follows.record` has something to do for it.
async fn follow_quietly(
    state: &AppState,
    member_id: i64,
    artist: &PresetArtist,
    cutoff: Cutoff,
) -> Result<(bool, bool), ApiError> {
    let title_ref = title_ref_or_404(MediaKind::Artist, &artist.mbid)?;
    let title = music_title(state, &title_ref, artist.name.as_deref()).await?;
    let (_, created) = state
        .db
        .follow(
            member_id,
            title.id,
            Category::Music,
            cutoff,
            state.clock.now(),
        )
        .await?;
    // The follow is stored: not knowing whether there is something to
    // record is no reason to call it failed (the job finds nothing to do).
    let wanted = to_record(state, &title, created)
        .await
        .unwrap_or_else(|err| {
            tracing::warn!(code = err.code(), "recording a new follow to be safe");
            true
        });
    Ok((created, wanted))
}

/// Follow artist `title`, recorded already, for the session's member
/// ([`follow_artist`]); a new follow keeps its recent releases
/// ([`keep_recent_albums`]) and is checked at once ([`enqueue_check`]).
pub(crate) async fn follow_known_artist(
    state: &AppState,
    session: &Session,
    title: &CatalogItem,
) -> Result<(), ApiError> {
    if follow_artist(state, session, title).await?.1 {
        keep_recent_albums(state, title).await?;
        enqueue_check(state).await?;
    }
    Ok(())
}

/// Where an artist follow starting now starts: the day before the last 30
/// days, so it also asks for what "New from your artists" shows today
/// ([`follows::artist_follow_cutoff`]).
pub(crate) fn artist_cutoff(state: &AppState) -> Cutoff {
    Cutoff::Date(follows::artist_follow_cutoff(
        state.clock.now().date_naive(),
    ))
}

/// Where a label follow starting now starts: today.
fn label_cutoff(state: &AppState) -> Cutoff {
    Cutoff::Date(state.clock.now().date_naive())
}

/// Where a follow starts that an admin takes over from a source that watched
/// the artist: yesterday, so what comes out on the day of the change is asked
/// for by one of the two (what is in the library already is left out).
fn takeover_cutoff(state: &AppState) -> Cutoff {
    let today = state.clock.now().date_naive();
    Cutoff::Date(today.pred_opt().unwrap_or(today))
}

async fn follow_title(
    state: &AppState,
    session: &Session,
    title: &CatalogItem,
    category: Category,
    cutoff: Cutoff,
) -> Result<(FollowRecord, bool), ApiError> {
    let now = state.clock.now();
    let (follow, created) = state
        .db
        .follow(session.subject.id, title.id, category, cutoff, now)
        .await?;
    if created {
        let detail = match follow.cutoff {
            Cutoff::Seasons(n) => json!({ "followId": follow.id, "seasonsThrough": n }),
            Cutoff::Date(d) => json!({ "followId": follow.id, "knownThrough": d }),
        };
        audit_session(
            state,
            session,
            "follow.create",
            Some(&title.title),
            Some(detail),
        )
        .await?;
    }
    Ok((follow, created))
}

/// Stop following (new seasons or releases are no longer asked for).
/// Requests made so far stay.
#[utoipa::path(delete, path = "/api/v1/follows/{id}", tag = "follows",
    params(("id" = i64, Path, description = "Follow id")),
    responses(
        (status = 204, description = "Unfollowed"),
        (status = 404, body = ErrorBody, description = "`follows.not_found` (also for other members' follows)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn delete_follow(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let member_id = session.subject.id;
    let follow = state
        .db
        .member_follow(member_id, id)
        .await?
        .ok_or(ApiError::NotFound("follows.not_found"))?;
    if !privacy::visible(&state, &session, follow.category).await? {
        return Err(ApiError::NotFound("follows.not_found"));
    }
    if !state.db.unfollow(member_id, id, state.clock.now()).await? {
        return Err(ApiError::NotFound("follows.not_found"));
    }
    audit_session(
        &state,
        &session,
        "follow.end",
        privacy::audit_title(follow.category, &follow.title),
        Some(json!({ "followId": id, "category": follow.category.as_str() })),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
