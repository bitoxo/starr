//! EXPERIMENTAL: the interface for a service the admin runs. It reads the
//! albums on the wishlist and reports how far it is; Starr calls nobody and
//! hands out no more than what the album is. The two calls take the
//! service's own key ([`crate::auth::service_key`]), which admins manage
//! here.
//!
//! A report changes what is shown and nothing else: an album has arrived
//! when the music server has it, or an admin says so.

use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate, Utc};
use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};
use starr_core::service_report::{InvalidReport, ReportStatus, ServiceReport};
use starr_db::acquisition_interface::{OrderState, WantedAlbum};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::{OpenApiRouter, UtoipaMethodRouterExt};
use utoipa_axum::routes;

use super::catalog::{ReleaseTypeDto, SecondaryTypeDto};
use super::common;
use super::discover::DatePrecisionDto;
use super::error::{ApiError, ErrorBody};
use super::wishlist::released;
use crate::AppState;
use crate::auth::AdminSession;
use crate::auth::crypto::{hash_token, new_token};
use crate::auth::service_key::ServiceKey;

/// The version of the interface, in every list. It goes up when something
/// a service relies on changes; a new field alone does not raise it.
const VERSION: u32 = 1;

/// A report with the longest text stays far below.
const MAX_REPORT_BYTES: usize = 16 * 1024;

pub(super) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(get_key, create_key, revoke_key))
        .routes(routes!(list_wanted))
        .routes(routes!(report_status).layer(DefaultBodyLimit::max(MAX_REPORT_BYTES)))
}

/// The key of the service, if there is one.
#[derive(Debug, Serialize, ToSchema)]
pub struct AcquisitionKeyInfo {
    key: Option<AcquisitionKeyDto>,
}

/// The key, without the key itself.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AcquisitionKey)]
pub struct AcquisitionKeyDto {
    created_at: DateTime<Utc>,
    /// To the minute; absent until its first use.
    last_used_at: Option<DateTime<Utc>>,
}

/// The new key, shown only in this answer.
#[derive(Debug, Serialize, ToSchema)]
pub struct AcquisitionKeyCreated {
    key: String,
}

/// Whether a service the admin runs has a key, since when, and when it was
/// used last.
#[utoipa::path(get, path = "/api/v1/admin/acquisition-key", tag = "acquisition",
    responses(
        (status = 200, body = AcquisitionKeyInfo),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn get_key(
    _admin: AdminSession,
    State(state): State<AppState>,
) -> Result<Json<AcquisitionKeyInfo>, ApiError> {
    let key = state.db.acquisition_key().await?;
    Ok(Json(AcquisitionKeyInfo {
        key: key.map(|k| AcquisitionKeyDto {
            created_at: k.created_at,
            last_used_at: k.last_used_at,
        }),
    }))
}

/// Create the key (needs a fresh elevation). It replaces an earlier one,
/// which stops working at once.
#[utoipa::path(post, path = "/api/v1/admin/acquisition-key", tag = "acquisition",
    responses(
        (status = 201, body = AcquisitionKeyCreated),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin), `auth.elevation_required`", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn create_key(
    admin: AdminSession,
    State(state): State<AppState>,
) -> Result<(StatusCode, Json<AcquisitionKeyCreated>), ApiError> {
    common::require_elevation(&state, &admin.0)?;
    let key = new_token();
    let replaced = state
        .db
        .set_acquisition_key(&hash_token(key.expose_secret()), state.clock.now())
        .await?;
    let action = if replaced {
        "acquisition_key.replaced"
    } else {
        "acquisition_key.created"
    };
    common::audit(&state, &admin.0.subject, action, None, None).await?;
    Ok((
        StatusCode::CREATED,
        Json(AcquisitionKeyCreated {
            key: key.expose_secret().to_owned(),
        }),
    ))
}

/// Revoke the key: it stops working at once. Revoking it again changes
/// nothing.
#[utoipa::path(delete, path = "/api/v1/admin/acquisition-key", tag = "acquisition",
    responses(
        (status = 204, description = "No key works any more"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn revoke_key(
    admin: AdminSession,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    if state.db.delete_acquisition_key().await? {
        let action = "acquisition_key.revoked";
        common::audit(&state, &admin.0.subject, action, None, None).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct WantedParams {
    /// `next` of the last answer, to get only what came since. Without it
    /// the whole list.
    since: Option<String>,
}

/// Albums on the wishlist, up to 100.
#[derive(Debug, Serialize, ToSchema)]
pub struct WantedPage {
    /// The version of this interface.
    #[schema(example = 1)]
    version: u32,
    orders: Vec<WantedOrder>,
    /// Pass this as `since` to continue here. Opaque: do not compute with
    /// it.
    next: String,
    /// There are more right now: ask again at once.
    more: bool,
}

/// An album that is wanted. It says what the album is, and never who wants
/// it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WantedOrder {
    /// Starr's ID of the order: the same as long as Starr knows the album.
    id: i64,
    /// Its release-group ID at `MusicBrainz`; absent when it is not known
    /// there.
    release_group: Option<String>,
    artist: String,
    title: String,
    primary_type: Option<ReleaseTypeDto>,
    secondary_types: Vec<SecondaryTypeDto>,
    /// May be in the future.
    release_date: Option<NaiveDate>,
    /// Only the month or year of `release_date` is known; absent for a full
    /// date.
    release_date_precision: Option<DatePrecisionDto>,
    /// Barcodes (EAN/UPC) of its editions as far as Starr knows them; may
    /// be empty.
    barcodes: Vec<String>,
    /// `false` only when it is known to come out later.
    released: bool,
    /// How many of its tracks the music server has already (with several
    /// servers, the one with the most).
    tracks_on_server: u32,
}

impl WantedOrder {
    fn new(a: WantedAlbum, now: DateTime<Utc>) -> Self {
        Self {
            id: a.id,
            release_group: a.release_group.map(|rg| rg.to_string()),
            artist: a.artist,
            title: a.title,
            primary_type: a.primary_type.map(Into::into),
            secondary_types: a.secondary_types.into_iter().map(Into::into).collect(),
            release_date: a.release_date,
            release_date_precision: DatePrecisionDto::of(a.date_precision),
            // Starr stores none yet.
            barcodes: Vec::new(),
            released: released(a.release_date, now),
            tracks_on_server: a.tracks_on_server,
        }
    }
}

/// EXPERIMENTAL. The albums on the wishlist, for a service you run: with
/// `since` those that came on it since that answer and those without news
/// for 24 hours after a report, without it all. Needs the service's key
/// (`Authorization: Bearer`), not a session; at most 120 calls a minute.
#[utoipa::path(get, path = "/api/v1/acquisition/wanted", tag = "acquisition",
    params(WantedParams),
    responses(
        (status = 200, body = WantedPage),
        (status = 401, description = "`auth.unauthenticated` (no key, or not the current one)", body = ErrorBody),
        (status = 422, description = "`acquisition.since_invalid`", body = ErrorBody),
        (status = 429, description = "`acquisition.too_many_requests`; `Retry-After` says when to go on", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn list_wanted(
    _key: ServiceKey,
    State(state): State<AppState>,
    params: Result<Query<WantedParams>, QueryRejection>,
) -> Result<Json<WantedPage>, ApiError> {
    const INVALID: ApiError = ApiError::Validation("acquisition.since_invalid");
    let Query(WantedParams { since }) = params.map_err(|_| INVALID)?;
    let since = match since {
        Some(raw) => raw
            .parse::<i64>()
            .ok()
            .filter(|seq| *seq >= 0)
            .ok_or(INVALID)?,
        None => 0,
    };
    let now = state.clock.now();
    let page = state.db.wanted_albums(since, now).await?;
    Ok(Json(WantedPage {
        version: VERSION,
        orders: page
            .albums
            .into_iter()
            .map(|a| WantedOrder::new(a, now))
            .collect(),
        next: page.next.to_string(),
        more: page.more,
    }))
}

/// How far the service is with an album. `not_found` and `failed` end
/// nothing: the album stays on the wishlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ReportStatus)]
pub enum ReportStatusDto {
    /// Taken on.
    Accepted,
    Searching,
    Downloading,
    Importing,
    /// The files are where the music server finds them. The album arrives
    /// once the music server has it.
    Delivered,
    NotFound,
    Failed,
}

impl From<ReportStatusDto> for ReportStatus {
    fn from(s: ReportStatusDto) -> Self {
        match s {
            ReportStatusDto::Accepted => Self::Accepted,
            ReportStatusDto::Searching => Self::Searching,
            ReportStatusDto::Downloading => Self::Downloading,
            ReportStatusDto::Importing => Self::Importing,
            ReportStatusDto::Delivered => Self::Delivered,
            ReportStatusDto::NotFound => Self::NotFound,
            ReportStatusDto::Failed => Self::Failed,
        }
    }
}

impl From<ReportStatus> for ReportStatusDto {
    fn from(s: ReportStatus) -> Self {
        match s {
            ReportStatus::Accepted => Self::Accepted,
            ReportStatus::Searching => Self::Searching,
            ReportStatus::Downloading => Self::Downloading,
            ReportStatus::Importing => Self::Importing,
            ReportStatus::Delivered => Self::Delivered,
            ReportStatus::NotFound => Self::NotFound,
            ReportStatus::Failed => Self::Failed,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusReport {
    status: ReportStatusDto,
    /// Fraction 0–1; read with `downloading` only.
    #[schema(minimum = 0, maximum = 1)]
    progress: Option<f64>,
    /// A short text for admins, shown as one line of plain text; at most
    /// 200 characters. Members never see it.
    #[schema(max_length = 200)]
    message: Option<String>,
}

/// Where the order stands in Starr, whatever was reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = OrderState)]
pub enum OrderStateDto {
    /// Still wanted; the report was taken.
    Open,
    /// The music server has it, or an admin said so. Nothing left to do.
    Arrived,
    /// No longer wanted from this service. Stop working on it.
    Withdrawn,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReportTaken {
    order: OrderStateDto,
}

/// EXPERIMENTAL. Report how far a service you run is with an album. The
/// last report counts, in whatever order they come; without one for 24
/// hours the album counts as open again. A report never finishes a request:
/// the music server does. Needs the service's key (`Authorization:
/// Bearer`), not a session; at most 120 calls a minute.
#[utoipa::path(post, path = "/api/v1/acquisition/wanted/{id}/status", tag = "acquisition",
    params(("id" = i64, Path, description = "ID of an order from the list")),
    request_body = StatusReport,
    responses(
        (status = 200, body = ReportTaken),
        (status = 401, description = "`auth.unauthenticated` (no key, or not the current one)", body = ErrorBody),
        (status = 404, description = "`acquisition.order_not_found`", body = ErrorBody),
        (status = 413, description = "`acquisition.report_too_large`", body = ErrorBody),
        (status = 422, description = "`acquisition.report_invalid` (not a report: unknown status or field, no JSON), `acquisition.progress_invalid`, `acquisition.message_too_long`", body = ErrorBody),
        (status = 429, description = "`acquisition.too_many_requests`; `Retry-After` says when to go on", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn report_status(
    _key: ServiceKey,
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Result<Json<StatusReport>, JsonRejection>,
) -> Result<Json<ReportTaken>, ApiError> {
    // Never the rejection itself: it quotes what was sent.
    let Json(body) = body.map_err(|rejection| {
        if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::TooLarge("acquisition.report_too_large")
        } else {
            ApiError::Validation("acquisition.report_invalid")
        }
    })?;
    let report = ServiceReport::new(
        body.status.into(),
        body.progress,
        body.message.as_deref(),
        state.clock.now(),
    )
    .map_err(|invalid| {
        ApiError::Validation(match invalid {
            InvalidReport::Progress => "acquisition.progress_invalid",
            InvalidReport::TextTooLong => "acquisition.message_too_long",
        })
    })?;
    // An ID that is no number reads like any other unknown one.
    let order = match id.parse() {
        Ok(id) => state.db.report_on_order(id, &report).await?,
        Err(_) => None,
    }
    .ok_or(ApiError::NotFound("acquisition.order_not_found"))?;
    if order == OrderState::Open && report.status == ReportStatus::Delivered {
        // The report is taken: that Starr looks later is no failure of it.
        match starr_worker::look_for_delivered(&state.db, state.clock.now()).await {
            Ok(()) => state.wake.notify_one(),
            Err(err) => tracing::warn!(error = %err, "asking for an early inventory.sync failed"),
        }
    }
    Ok(Json(ReportTaken {
        order: match order {
            OrderState::Open => OrderStateDto::Open,
            OrderState::Arrived => OrderStateDto::Arrived,
            OrderState::Withdrawn => OrderStateDto::Withdrawn,
        },
    }))
}
