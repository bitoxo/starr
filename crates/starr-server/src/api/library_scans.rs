//! The scans Starr has music servers do once an album's files are in place:
//! how they are going, the switch, and "Check now".
//!
//! Only while the wishlist is the source of music; another source has its own
//! way to tell the servers.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use starr_core::jobs::{JobKind, Trigger};
use starr_db::jobs::NewJob;
use starr_db::library_scans::ServerScan;
use starr_worker::adapters;
use utoipa::ToSchema;

use super::error::{ApiError, ErrorBody};
use crate::AppState;
use crate::auth::AdminSession;

/// How far a scan is.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LibraryScanStage {
    /// Starr asked for none.
    Idle,
    /// An admin waits for one ("Check now"); it starts as soon as it may.
    Wanted,
    /// Starr asked for one and waits for its end.
    Running,
}

/// The scans Starr has a music server do.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = LibraryScans)]
pub struct LibraryScansDto {
    /// The admin's switch; on until turned off.
    on: bool,
    /// Writes to the server are paused: no scans either.
    paused: bool,
    stage: LibraryScanStage,
    /// Why the last one could not be asked for, or how it went wrong: codes
    /// as `lastError` of a service, `scan_failed` (it broke off or ended with
    /// an error) and `no_music_library`. Absent once one went well, and when
    /// Starr no longer tries.
    error: Option<String>,
}

impl LibraryScansDto {
    pub(super) fn of(scan: &ServerScan) -> Option<Self> {
        adapters::has_scans(&scan.adapter_type).then(|| Self {
            on: !scan.off,
            paused: scan.writes_paused,
            stage: if scan.round.under_way {
                LibraryScanStage::Running
            } else if scan.allowed()
                && scan.round.wanted_at.is_some()
                && scan.progress.error.is_none()
            {
                LibraryScanStage::Wanted
            } else {
                LibraryScanStage::Idle
            },
            error: scan.due_at().and(scan.progress.error.clone()),
        })
    }
}

/// Whether Starr has a music server scan.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetLibraryScans {
    on: bool,
}

/// What "Check now" set off.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LibraryCheck {
    /// The queued job: a scan with a look at the albums after it
    /// (`library.scan`), or only that look (`inventory.sync`). Follow it via
    /// `/api/v1/runs?jobId=`.
    job_id: i64,
    /// The job only reads; a scan follows at this time at the earliest, since
    /// the last one was a moment ago or still runs. Absent if the job scans,
    /// or if Starr has the server do no scans.
    scan_at: Option<DateTime<Utc>>,
}

async fn load(
    state: &AppState,
    id: i64,
    now: DateTime<Utc>,
) -> Result<Option<ServerScan>, ApiError> {
    let servers = state.db.server_scans(now).await?;
    Ok(servers
        .into_iter()
        .find(|s| s.service_id == id && adapters::has_scans(&s.adapter_type)))
}

/// Have Starr start scans on a music server, or not.
///
/// On until turned off. While on, Starr has the server scan for new music
/// once an album's files are in place. Only a change is audit-logged.
#[utoipa::path(put, path = "/api/v1/services/{id}/library-scans", tag = "services",
    params(("id" = i64, Path, description = "Service id")),
    request_body = SetLibraryScans,
    responses(
        (status = 204, description = "Set"),
        (status = 404, body = ErrorBody, description = "`services.not_found` (no music server Starr has scans on: it needs Navidrome, Jellyfin or Emby watched by music, with Starr's own list as the source)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn set_library_scans(
    admin: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<SetLibraryScans>,
) -> Result<StatusCode, ApiError> {
    let now = state.clock.now();
    let server = load(&state, id, now)
        .await?
        .ok_or(ApiError::NotFound("services.not_found"))?;
    if state.db.set_library_scans(id, body.on).await? {
        let action = if body.on {
            "services.scans_on"
        } else {
            "services.scans_off"
        };
        super::services::audit(&state, &admin, action, &server.name, &json!({ "id": id })).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Look now whether a music server has the albums ("Check now"): Starr has it
/// scan and reads its albums after that.
///
/// Where Starr may not have it scan (switched off, writes paused, another
/// source of music), and while the last scan is less than five minutes ago or
/// still runs, the albums are read at once as they are.
#[utoipa::path(post, path = "/api/v1/services/{id}/library-check", tag = "services",
    params(("id" = i64, Path, description = "Service id")),
    responses(
        (status = 202, body = LibraryCheck),
        (status = 404, body = ErrorBody, description = "`services.not_found`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn check_library(
    _admin: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<(StatusCode, Json<LibraryCheck>), ApiError> {
    if state.db.get_service(id).await?.is_none() {
        return Err(ApiError::NotFound("services.not_found"));
    }
    // The queue and the worker go by the real clock.
    let now = Utc::now();
    let (mut scan_at, mut under_way) = (None, false);
    if load(&state, id, now).await?.is_some_and(|s| s.allowed()) {
        state.db.want_library_scan(id, now).await?;
        if let Some(server) = load(&state, id, now).await? {
            under_way = server.round.under_way;
            scan_at = server
                .round
                .next_scan_at(server.files.map(|(first, _)| first));
        }
    }
    let found = if !under_way && scan_at.is_some_and(|at| at <= now) {
        LibraryCheck {
            job_id: scan_now(&state, now).await?,
            scan_at: None,
        }
    } else {
        LibraryCheck {
            job_id: super::jobs::enqueue_for_instance(&state, JobKind::InventorySync, id).await?,
            scan_at: scan_at.map(|at| at.max(now)),
        }
    };
    Ok((StatusCode::ACCEPTED, Json(found)))
}

/// Queue `library.scan`, which does what is due.
async fn scan_now(state: &AppState, now: DateTime<Utc>) -> Result<i64, ApiError> {
    let kind = JobKind::LibraryScan;
    let job_id = state
        .db
        .enqueue_job(
            &NewJob {
                kind: kind.name(),
                payload: "{}",
                unique_key: Some(&kind.unique_key()),
                trigger: Trigger::Manual,
                run_after: now,
                max_attempts: kind.spec().max_attempts,
            },
            now,
        )
        .await?;
    state.wake.notify_one();
    Ok(job_id)
}
