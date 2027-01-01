//! Ordered albums and the albums without a `MusicBrainz` ID on a music
//! server that may be them, for admins. `GET /api/v1/admin/attention` lists
//! what is to be decided (`albumMatches`); here it is decided. What Starr
//! matched without asking is taken back like an album marked as arrived.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::Serialize;
use starr_core::album_match::{Difference, ListedAlbum, differences};
use starr_db::requests::album_matches::{Matched, OpenMatch};
use utoipa::ToSchema;

use super::catalog::{SecondaryTypeDto, file_name};
use super::common::audit;
use super::error::{ApiError, ErrorBody};
use super::requests::admin_actor;
use crate::AppState;
use crate::auth::AdminSession;

/// An album as a music server lists it, without a `MusicBrainz` ID.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServerAlbum {
    /// The music server; `null` once it was removed from Starr.
    service: Option<String>,
    artist: Option<String>,
    title: String,
    /// What the server says: may be the year of an edition.
    year: Option<u32>,
    tracks: Option<u32>,
}

impl ServerAlbum {
    fn new(service: Option<String>, album: ListedAlbum) -> Self {
        Self {
            service,
            artist: album.artist,
            title: album.title,
            year: album.year,
            tracks: album.tracks,
        }
    }
}

/// The album on the music server that an arrived order was matched with.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MatchedAlbum {
    /// Starr did it without asking an admin.
    automatic: bool,
    #[serde(flatten)]
    album: ServerAlbum,
}

impl From<Matched> for MatchedAlbum {
    fn from(m: Matched) -> Self {
        Self {
            automatic: m.automatic,
            album: ServerAlbum::new(m.service, m.album),
        }
    }
}

/// An album somebody asked for.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OrderedAlbum {
    artist: String,
    title: String,
    /// Reference for `/api/v1/images/caa/{size}/{ref}`.
    cover: Option<String>,
    secondary_types: Vec<SecondaryTypeDto>,
    /// Of its first release.
    year: Option<u32>,
    tracks: Option<u32>,
    musicbrainz_url: Option<String>,
}

/// In what the two albums differ, or one of them does not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlbumDifference {
    /// The wording of the title, or it is a live, remix or demo album and the
    /// title does not say so.
    Version,
    Year,
    Tracks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlbumMatchState {
    /// The listed album may be the ordered one.
    Suggested,
    /// It was, and the music server lists it no longer (often because its
    /// files were tagged anew). The order still counts as arrived.
    Vanished,
}

/// An ordered album and one on a music server, for an admin to decide.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumMatch {
    id: i64,
    state: AlbumMatchState,
    /// The same for all matches of one order.
    order_id: i64,
    ordered: OrderedAlbum,
    listed: ServerAlbum,
    /// Empty when everything agrees and Starr still asks, for example because
    /// another album or order fits as well, a part of the album is there
    /// under its ID, or a match of this order was refused before.
    differences: Vec<AlbumDifference>,
    since: DateTime<Utc>,
}

impl AlbumMatch {
    pub(super) const fn order_id(&self) -> i64 {
        self.order_id
    }

    pub(super) const fn since(&self) -> DateTime<Utc> {
        self.since
    }
}

impl From<OpenMatch> for AlbumMatch {
    fn from(m: OpenMatch) -> Self {
        Self {
            id: m.id,
            state: if m.vanished_at.is_some() {
                AlbumMatchState::Vanished
            } else {
                AlbumMatchState::Suggested
            },
            order_id: m.acquisition_id,
            differences: differences(&m.ordered, &m.listed)
                .into_iter()
                .map(|d| match d {
                    Difference::Version => AlbumDifference::Version,
                    Difference::Year => AlbumDifference::Year,
                    Difference::Tracks => AlbumDifference::Tracks,
                })
                .collect(),
            since: m.vanished_at.unwrap_or(m.found_at),
            ordered: OrderedAlbum {
                artist: m.ordered.artist,
                title: m.ordered.title,
                cover: file_name(m.poster_path),
                secondary_types: m
                    .ordered
                    .secondary_types
                    .into_iter()
                    .map(Into::into)
                    .collect(),
                year: m.ordered.year,
                tracks: m.ordered.tracks,
                musicbrainz_url: m
                    .release_group
                    .map(|rg| format!("https://musicbrainz.org/release-group/{rg}")),
            },
            listed: ServerAlbum::new(m.service, m.listed),
        }
    }
}

const NOT_OPEN: &str = "album_matches.not_open";

/// Say that the album on the music server is the ordered one: it has
/// arrived, and those who asked for it are told once. Of a `vanished` match:
/// the album is there all the same, and stays available.
#[utoipa::path(post, path = "/api/v1/admin/album-matches/{id}/confirm", tag = "requests",
    params(("id" = i64, Path, description = "`AlbumMatch.id`")),
    responses(
        (status = 204),
        (status = 404, description = "`album_matches.not_open` (decided already, or nobody waits for the album any more)", body = ErrorBody),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn confirm_album_match(
    admin: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let title = state
        .db
        .confirm_match(id, admin_actor(&admin.0), state.clock.now())
        .await?
        .ok_or(ApiError::NotFound(NOT_OPEN))?;
    let action = "album_match.confirm";
    audit(&state, &admin.0.subject, action, Some(&title), None).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Say that it is not the ordered one: this album is not offered for it
/// again, and Starr matches nothing else with it without asking. Of a
/// `vanished` match: the order waits for its album again; nobody is told.
#[utoipa::path(post, path = "/api/v1/admin/album-matches/{id}/refuse", tag = "requests",
    params(("id" = i64, Path, description = "`AlbumMatch.id`")),
    responses(
        (status = 204),
        (status = 404, description = "`album_matches.not_open` (decided already, or nobody waits for the album any more)", body = ErrorBody),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn refuse_album_match(
    admin: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let title = state
        .db
        .refuse_match(id, admin_actor(&admin.0), state.clock.now())
        .await?
        .ok_or(ApiError::NotFound(NOT_OPEN))?;
    let action = "album_match.refuse";
    audit(&state, &admin.0.subject, action, Some(&title), None).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Take a refusal back: the album is suggested again.
#[utoipa::path(delete, path = "/api/v1/admin/album-matches/{id}/refuse", tag = "requests",
    params(("id" = i64, Path, description = "`AlbumMatch.id` of a refused suggestion")),
    responses(
        (status = 204),
        (status = 404, description = "`album_matches.not_refused`", body = ErrorBody),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn unrefuse_album_match(
    admin: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let title = state
        .db
        .unrefuse_match(id, admin_actor(&admin.0), state.clock.now())
        .await?
        .ok_or(ApiError::NotFound("album_matches.not_refused"))?;
    let action = "album_match.unrefuse";
    audit(&state, &admin.0.subject, action, Some(&title), None).await?;
    Ok(StatusCode::NO_CONTENT)
}
