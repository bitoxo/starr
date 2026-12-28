//! The services an admin runs for the wishlist (admins only): their names,
//! keys and order, and how they are. What they do with a key is in
//! [`super::acquisition`].

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};
use starr_core::turns::{ServiceRole, WishedQuality};
use starr_db::acquisition_services::{AcquisitionService, ServiceChange};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::common;
use super::error::{ApiError, ErrorBody};
use super::services::validate_name;
use crate::AppState;
use crate::auth::AdminSession;
use crate::auth::crypto::{hash_token, new_token};

const NOT_FOUND: ApiError = ApiError::NotFound("acquisition.service_not_found");

pub(super) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_acquisition_services, add_acquisition_service))
        .routes(routes!(order_acquisition_services))
        .routes(routes!(get_music_quality, set_music_quality))
        .routes(routes!(
            change_acquisition_service,
            remove_acquisition_service
        ))
        .routes(routes!(replace_acquisition_key))
}

/// What a service does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AcquisitionRole)]
pub enum RoleDto {
    /// Gets wanted albums and brings files.
    Adapter,
    /// Gets delivered albums only, tags and sorts them; one at most.
    Sorter,
}

impl From<RoleDto> for ServiceRole {
    fn from(role: RoleDto) -> Self {
        match role {
            RoleDto::Adapter => Self::Adapter,
            RoleDto::Sorter => Self::Sorter,
        }
    }
}

impl From<ServiceRole> for RoleDto {
    fn from(role: ServiceRole) -> Self {
        match role {
            ServiceRole::Adapter => Self::Adapter,
            ServiceRole::Sorter => Self::Sorter,
        }
    }
}

/// How a service is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AcquisitionServiceState)]
pub enum ServiceStateDto {
    /// An admin paused it: it gets nothing new.
    Paused,
    /// It has not used its key yet.
    New,
    /// It has not called for a day, the sorter for ten minutes.
    Silent,
    /// It says that it needs the admin (`message`).
    Attention,
    Connected,
}

impl ServiceStateDto {
    fn of(service: &AcquisitionService, up_since: DateTime<Utc>, now: DateTime<Utc>) -> Self {
        if service.paused {
            Self::Paused
        } else if service.last_used_at.is_none() {
            Self::New
        } else if service.silent(up_since, now) {
            Self::Silent
        } else if service.needs_attention().is_some() {
            Self::Attention
        } else {
            Self::Connected
        }
    }
}

/// A service the admin runs, without its key.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AcquisitionService)]
pub struct AcquisitionServiceDto {
    id: i64,
    name: String,
    role: RoleDto,
    state: ServiceStateDto,
    /// What it needs, in its own words: one line of plain text.
    message: Option<String>,
    /// Its own version, as it says.
    version: Option<String>,
    key_created_at: DateTime<Utc>,
    /// To the minute; absent until its first call.
    last_used_at: Option<DateTime<Utc>>,
    /// Albums it has right now.
    orders: u32,
}

impl AcquisitionServiceDto {
    pub(super) fn state(&self) -> ServiceStateDto {
        self.state
    }

    /// `up_since`: when Starr started.
    pub(super) fn new(
        service: AcquisitionService,
        up_since: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Self {
        let state = ServiceStateDto::of(&service, up_since, now);
        let (version, message) = service
            .hello
            .map_or((None, None), |hello| (hello.version, hello.text));
        Self {
            id: service.id,
            name: service.name,
            role: service.role.into(),
            state,
            message,
            version,
            key_created_at: service.key_created_at,
            last_used_at: service.last_used_at,
            orders: service.orders,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewAcquisitionService {
    /// One line, at most 64 characters; not taken by another one.
    #[schema(max_length = 64)]
    name: String,
    role: RoleDto,
}

/// A service with its new key, which is shown only in this answer.
#[derive(Debug, Serialize, ToSchema)]
pub struct AcquisitionKeyCreated {
    id: i64,
    key: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcquisitionServiceChange {
    /// A new name; absent to keep it.
    #[schema(max_length = 64)]
    name: Option<String>,
    /// Paused, it gets nothing new; what it has begun it may finish.
    paused: Option<bool>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AcquisitionServiceOrder {
    /// All adapters, the first to be asked first.
    ids: Vec<i64>,
}

/// In which quality the services an admin runs shall get music.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = MusicQuality)]
pub enum QualityDto {
    /// The best there is, whatever that is.
    Best,
    /// Lossless, or nothing.
    Lossless,
    /// Compressed, to save space.
    Compact,
}

impl From<WishedQuality> for QualityDto {
    fn from(q: WishedQuality) -> Self {
        match q {
            WishedQuality::Best => Self::Best,
            WishedQuality::Lossless => Self::Lossless,
            WishedQuality::Compact => Self::Compact,
        }
    }
}

impl From<QualityDto> for WishedQuality {
    fn from(q: QualityDto) -> Self {
        match q {
            QualityDto::Best => Self::Best,
            QualityDto::Lossless => Self::Lossless,
            QualityDto::Compact => Self::Compact,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MusicQualitySetting {
    quality: QualityDto,
}

/// In which quality music is wanted: every adapter is told.
#[utoipa::path(get, path = "/api/v1/admin/acquisition-services/quality", tag = "acquisition",
    responses(
        (status = 200, body = MusicQualitySetting),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn get_music_quality(
    _admin: AdminSession,
    State(state): State<AppState>,
) -> Result<Json<MusicQualitySetting>, ApiError> {
    let quality = state.db.music_quality().await?.into();
    Ok(Json(MusicQualitySetting { quality }))
}

/// Choose in which quality music is wanted, from now on.
#[utoipa::path(put, path = "/api/v1/admin/acquisition-services/quality", tag = "acquisition",
    request_body = MusicQualitySetting,
    responses(
        (status = 204, description = "Chosen"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn set_music_quality(
    admin: AdminSession,
    State(state): State<AppState>,
    Json(setting): Json<MusicQualitySetting>,
) -> Result<StatusCode, ApiError> {
    let quality = WishedQuality::from(setting.quality);
    state.db.set_music_quality(quality).await?;
    let action = "acquisition_service.quality_set";
    let target = Some(quality.as_str());
    common::audit(&state, &admin.0.subject, action, target, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The services an admin runs: the adapters in the order in which they are
/// asked, then the sorter.
#[utoipa::path(get, path = "/api/v1/admin/acquisition-services", tag = "acquisition",
    responses(
        (status = 200, body = Vec<AcquisitionServiceDto>),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn list_acquisition_services(
    _admin: AdminSession,
    State(state): State<AppState>,
) -> Result<Json<Vec<AcquisitionServiceDto>>, ApiError> {
    let now = state.clock.now();
    let services = state.db.acquisition_services().await?;
    Ok(Json(
        services
            .into_iter()
            .map(|service| AcquisitionServiceDto::new(service, state.up_since, now))
            .collect(),
    ))
}

/// Let a service in with a key of its own (needs a fresh elevation). An
/// adapter comes last in the order.
#[utoipa::path(post, path = "/api/v1/admin/acquisition-services", tag = "acquisition",
    request_body = NewAcquisitionService,
    responses(
        (status = 201, body = AcquisitionKeyCreated),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin), `auth.elevation_required`", body = ErrorBody),
        (status = 409, description = "`services.name_taken`, `acquisition.sorter_taken`", body = ErrorBody),
        (status = 422, description = "`validation.service_name`", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn add_acquisition_service(
    admin: AdminSession,
    State(state): State<AppState>,
    Json(new): Json<NewAcquisitionService>,
) -> Result<(StatusCode, Json<AcquisitionKeyCreated>), ApiError> {
    common::require_elevation(&state, &admin.0)?;
    let name = validate_name(&new.name)?;
    let key = new_token();
    let hash = hash_token(key.expose_secret());
    let id = state
        .db
        .add_acquisition_service(name, new.role.into(), &hash, state.clock.now())
        .await?;
    let action = "acquisition_service.added";
    common::audit(&state, &admin.0.subject, action, Some(name), None).await?;
    Ok((
        StatusCode::CREATED,
        Json(AcquisitionKeyCreated {
            id,
            key: key.expose_secret().to_owned(),
        }),
    ))
}

/// Give a service a new key (needs a fresh elevation). The one before stops
/// working at once.
#[utoipa::path(post, path = "/api/v1/admin/acquisition-services/{id}/key", tag = "acquisition",
    params(("id" = i64, Path, description = "Id of a service an admin runs")),
    responses(
        (status = 201, body = AcquisitionKeyCreated),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin), `auth.elevation_required`", body = ErrorBody),
        (status = 404, description = "`acquisition.service_not_found`", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn replace_acquisition_key(
    admin: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<(StatusCode, Json<AcquisitionKeyCreated>), ApiError> {
    common::require_elevation(&state, &admin.0)?;
    let key = new_token();
    let hash = hash_token(key.expose_secret());
    let name = state
        .db
        .replace_acquisition_key(id, &hash, state.clock.now())
        .await?
        .ok_or(NOT_FOUND)?;
    let action = "acquisition_service.key_replaced";
    common::audit(&state, &admin.0.subject, action, Some(&name), None).await?;
    Ok((
        StatusCode::CREATED,
        Json(AcquisitionKeyCreated {
            id,
            key: key.expose_secret().to_owned(),
        }),
    ))
}

/// Rename, pause or resume a service. Pausing hands the albums it has not
/// begun to the next one.
#[utoipa::path(patch, path = "/api/v1/admin/acquisition-services/{id}", tag = "acquisition",
    params(("id" = i64, Path, description = "Id of a service an admin runs")),
    request_body = AcquisitionServiceChange,
    responses(
        (status = 204, description = "Changed"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 404, description = "`acquisition.service_not_found`", body = ErrorBody),
        (status = 409, description = "`services.name_taken`", body = ErrorBody),
        (status = 422, description = "`validation.service_name`", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn change_acquisition_service(
    admin: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<AcquisitionServiceChange>,
) -> Result<StatusCode, ApiError> {
    let change = ServiceChange {
        name: body.name.as_deref().map(validate_name).transpose()?,
        paused: body.paused,
    };
    let name = state
        .db
        .change_acquisition_service(id, change, state.clock.now())
        .await?
        .ok_or(NOT_FOUND)?;
    for (changed, action) in [
        (change.name.is_some(), "acquisition_service.renamed"),
        (change.paused == Some(true), "acquisition_service.paused"),
        (change.paused == Some(false), "acquisition_service.resumed"),
    ] {
        if changed {
            common::audit(&state, &admin.0.subject, action, Some(&name), None).await?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Set the order in which the adapters are asked. An album stays with the
/// adapter that has it.
#[utoipa::path(put, path = "/api/v1/admin/acquisition-services/order", tag = "acquisition",
    request_body = AcquisitionServiceOrder,
    responses(
        (status = 204, description = "In this order"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 409, description = "`acquisition.services_changed` (not exactly the adapters there are)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn order_acquisition_services(
    admin: AdminSession,
    State(state): State<AppState>,
    Json(order): Json<AcquisitionServiceOrder>,
) -> Result<StatusCode, ApiError> {
    if !state.db.order_acquisition_services(&order.ids).await? {
        return Err(ApiError::Conflict("acquisition.services_changed"));
    }
    let action = "acquisition_service.reordered";
    common::audit(&state, &admin.0.subject, action, None, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Remove a service. Its key stops working at once, and the albums it has
/// go to the next one.
#[utoipa::path(delete, path = "/api/v1/admin/acquisition-services/{id}", tag = "acquisition",
    params(("id" = i64, Path, description = "Id of a service an admin runs")),
    responses(
        (status = 204, description = "Its key opens nothing any more"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 404, description = "`acquisition.service_not_found`", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn remove_acquisition_service(
    admin: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let name = state
        .db
        .remove_acquisition_service(id, state.clock.now())
        .await?
        .ok_or(NOT_FOUND)?;
    let action = "acquisition_service.removed";
    common::audit(&state, &admin.0.subject, action, Some(&name), None).await?;
    Ok(StatusCode::NO_CONTENT)
}
