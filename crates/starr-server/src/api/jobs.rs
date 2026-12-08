//! Manual job triggers: `/api/v1/jobs`. The web side only enqueues and wakes
//! the worker; it never executes jobs.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use starr_core::jobs::{JobKind, Trigger};
use starr_db::jobs::NewJob;
use utoipa::{IntoParams, ToSchema};

use super::error::{ApiError, ErrorBody};
use crate::AppState;
use crate::auth::AdminSession;

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TriggeredJob {
    /// The queued job. If the same kind was already pending, this is that job
    /// (pulled forward to now); if it is running, this is the running job and
    /// no further execution is queued.
    job_id: i64,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub struct TriggerQuery {
    /// Run for this service instance only (`accounts.scan` and
    /// `inventory.sync`); without it every instance.
    instance_id: Option<i64>,
}

/// Run a job now. Every job kind can be triggered by hand.
#[utoipa::path(post, path = "/api/v1/jobs/{kind}/trigger", tag = "jobs",
    params(("kind" = String, Path, description = "Job kind, e.g. `system.housekeeping`"), TriggerQuery),
    responses(
        (status = 202, body = TriggeredJob),
        (status = 404, body = ErrorBody, description = "`jobs.unknown_kind`, `services.not_found` (no instance `instanceId`)"),
        (status = 422, body = ErrorBody, description = "`jobs.instance_unsupported` (the kind runs for every instance only)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn trigger_job(
    _admin: AdminSession,
    State(state): State<AppState>,
    Path(kind): Path<String>,
    Query(query): Query<TriggerQuery>,
) -> Result<(StatusCode, Json<TriggeredJob>), ApiError> {
    let Some(kind) = JobKind::from_name(&kind) else {
        return Err(ApiError::NotFound("jobs.unknown_kind"));
    };
    if let Some(id) = query.instance_id {
        if !matches!(kind, JobKind::AccountsScan | JobKind::InventorySync) {
            return Err(ApiError::Validation("jobs.instance_unsupported"));
        }
        if state.db.get_service(id).await?.is_none() {
            return Err(ApiError::NotFound("services.not_found"));
        }
        let job_id = enqueue_for_instance(&state, kind, id).await?;
        return Ok((StatusCode::ACCEPTED, Json(TriggeredJob { job_id })));
    }
    let now = Utc::now();
    let key = kind.unique_key();
    let job_id = state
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
    Ok((StatusCode::ACCEPTED, Json(TriggeredJob { job_id })))
}

/// Queue `kind` (`accounts.scan` or `inventory.sync`) for one instance only,
/// deduplicated per instance: a run of every instance already under way
/// does not swallow it. Returns the job's id.
pub(crate) async fn enqueue_for_instance(
    state: &AppState,
    kind: JobKind,
    service_id: i64,
) -> Result<i64, ApiError> {
    let now = Utc::now();
    let key = format!("{}:instance:{service_id}", kind.unique_key());
    let payload = serde_json::json!({ "instanceId": service_id }).to_string();
    let job_id = state
        .db
        .enqueue_job(
            &NewJob {
                kind: kind.name(),
                payload: &payload,
                unique_key: Some(&key),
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
