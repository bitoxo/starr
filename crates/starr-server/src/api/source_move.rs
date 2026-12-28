//! Moving the open albums after the source of music changed: from the
//! service before to the wishlist, or from the wishlist to the service.

use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::json;
use starr_core::categories::WISHLIST;
use starr_core::members::Category;
use starr_db::requests::moves::{Movable, NotMoved};
use utoipa::ToSchema;

use super::categories::{audit, parse_category};
use super::error::{ApiError, ErrorBody};
use super::requests::{admin_actor, enqueue_submit, source_target};
use crate::AppState;
use crate::auth::AdminSession;

/// Where open albums can move: to what is the source of music now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MoveTo {
    Wishlist,
    Service,
}

/// The open albums that stand somewhere else than at the source of music.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SourceMove {
    /// Absent while music has no source.
    to: Option<MoveTo>,
    /// The service on the other side of the wishlist: where the albums
    /// stand now, or go to. Absent when it was removed from Starr.
    service: Option<String>,
    /// Albums that would move.
    albums: u32,
    /// Albums that stay where they are: downloading, or partly there. One
    /// the service has every track of, but no music server shows, moves.
    staying: u32,
    /// Albums the worker is moving to the wishlist now.
    moving: u32,
    /// Everything the source needs to take them is set.
    ready: bool,
    /// Albums the last move left where they were, and why.
    not_moved: Vec<NotMovedAlbum>,
}

/// An album that stayed with its service when it should have moved.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotMovedAlbum {
    artist: String,
    title: String,
    /// `in_progress` (it is loading there, or partly there), `writes_paused`,
    /// `not_ours` (monitored there, not switched on by Starr),
    /// `still_monitored`, `stop_unconfirmed` (the service did not answer to
    /// the stop), `no_music_server` (none for the wishlist),
    /// `no_natural_key`, or a code of a service that does not answer.
    code: String,
    /// The reason in the service's or Starr's words.
    detail: Option<String>,
    at: DateTime<Utc>,
}

impl From<NotMoved> for NotMovedAlbum {
    fn from(n: NotMoved) -> Self {
        Self {
            artist: n.artist,
            title: n.title,
            code: n.stayed.code,
            detail: n.stayed.detail,
            at: n.stayed.at,
        }
    }
}

/// `category`, if it can have the wishlist as its source.
fn with_wishlist(category: &str) -> Result<Category, ApiError> {
    match parse_category(category)? {
        Category::Music => Ok(Category::Music),
        _ => Err(ApiError::Validation("categories.adapter_unsuited")),
    }
}

async fn offer(state: &AppState) -> Result<SourceMove, ApiError> {
    let source = state.db.category_source(Category::Music).await?;
    let ready = source_target(state, Category::Music).await?.is_some();
    let (to, movable, service) = match source {
        None => (None, Movable::default(), None),
        Some(role) if role.adapter_type == WISHLIST => {
            let mut movable = state.db.movable_to_wishlist().await?;
            let service = movable.services.take();
            (Some(MoveTo::Wishlist), movable, service)
        }
        Some(role) => (
            Some(MoveTo::Service),
            state.db.movable_from_wishlist().await?,
            Some(role.service_name),
        ),
    };
    Ok(SourceMove {
        to,
        service,
        albums: movable.albums,
        staying: movable.staying,
        moving: movable.moving,
        ready,
        not_moved: movable.not_moved.into_iter().map(Into::into).collect(),
    })
}

/// The open albums an admin can move to the current source of music after a
/// change between a service and the wishlist, and how the last move went.
#[utoipa::path(get, path = "/api/v1/categories/{category}/source/move", tag = "categories",
    params(("category" = String, Path, description = "`music`")),
    responses(
        (status = 200, body = SourceMove),
        (status = 404, body = ErrorBody, description = "`categories.not_found`"),
        (status = 422, body = ErrorBody, description = "`categories.adapter_unsuited` (not music)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn get_source_move(
    _admin: AdminSession,
    State(state): State<AppState>,
    Path(category): Path<String>,
) -> Result<Json<SourceMove>, ApiError> {
    with_wishlist(&category)?;
    Ok(Json(offer(&state).await?))
}

/// Move the open albums to the current source of music. To the wishlist the
/// worker moves them one artist at a time: it first stops what Starr
/// switched on in the service, and leaves an album where it is, with the
/// reason in `notMoved`, when that does not work or the album is loading
/// already. From the wishlist they are submitted like newly approved ones.
/// Requests, quotas and follows stay as they are; members are not told.
#[utoipa::path(post, path = "/api/v1/categories/{category}/source/move", tag = "categories",
    params(("category" = String, Path, description = "`music`")),
    responses(
        (status = 200, body = SourceMove),
        (status = 404, body = ErrorBody, description = "`categories.not_found`"),
        (status = 409, body = ErrorBody, description = "`requests.category_not_ready` (no source, or its profile or folder is not set)"),
        (status = 422, body = ErrorBody, description = "`categories.adapter_unsuited` (not music)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn move_open(
    admin: AdminSession,
    State(state): State<AppState>,
    Path(category): Path<String>,
) -> Result<Json<SourceMove>, ApiError> {
    let category = with_wishlist(&category)?;
    let now = state.clock.now();
    let (Some(role), Some(target)) = (
        state.db.category_source(category).await?,
        source_target(&state, category).await?,
    ) else {
        return Err(ApiError::Conflict("requests.category_not_ready"));
    };
    let albums = if role.adapter_type == WISHLIST {
        state
            .db
            .request_moves(&admin.0.subject.username, now)
            .await?
    } else {
        state
            .db
            .move_from_wishlist(&target, admin_actor(&admin.0), now)
            .await?
    };
    if albums > 0 {
        audit(
            &state,
            &admin,
            "categories.source_move",
            category,
            &json!({ "to": role.service_name, "albums": albums }),
        )
        .await?;
        enqueue_submit(&state).await?;
    }
    Ok(Json(offer(&state).await?))
}
