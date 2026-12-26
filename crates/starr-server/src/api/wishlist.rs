//! The wishlist (admins): approved albums that wait for the music server
//! to have them, when the admin gets music without a download service.
//! Choosing it is part of the music category (`…/source/wishlist`).

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use starr_db::wishlist::WishlistEntry;
use utoipa::ToSchema;

use super::catalog::{ReleaseTypeDto, SecondaryTypeDto, file_name};
use super::discover::DatePrecisionDto;
use super::error::{ApiError, ErrorBody};
use super::requests::{AcquisitionStateDto, RequestOwner};
use crate::AppState;
use crate::auth::AdminSession;

/// An album on the wishlist.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WishlistAlbum {
    id: i64,
    artist: String,
    title: String,
    /// Reference for `/api/v1/images/caa/{size}/{ref}`.
    cover: Option<String>,
    primary_type: Option<ReleaseTypeDto>,
    secondary_types: Vec<SecondaryTypeDto>,
    release_date: Option<NaiveDate>,
    /// Only the month or year of `release_date` is known; absent for a full
    /// date.
    release_date_precision: Option<DatePrecisionDto>,
    /// `false` only when it is known to come out later.
    released: bool,
    /// `pending`, `submitted` (on the list), `partially_available` (the
    /// music server has some of its tracks) or `failed`.
    state: AcquisitionStateDto,
    /// Failed: why it could not be put on the list.
    last_error: Option<String>,
    /// When the first request for it was approved.
    since: DateTime<Utc>,
    /// The open requests for it, oldest first; what `POST
    /// /api/v1/admin/requests/revoke` takes to withdraw it.
    requests: Vec<WishlistRequestDto>,
    /// The album at `MusicBrainz`; absent when it is not known there.
    musicbrainz_url: Option<String>,
}

/// An open request for an album on the wishlist.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = WishlistRequest)]
pub struct WishlistRequestDto {
    id: i64,
    member: RequestOwner,
    /// Other albums the request still stands for (waiting, on the list or
    /// in the library): withdrawing the request ends them too.
    other_albums: u32,
}

impl WishlistAlbum {
    fn new(e: WishlistEntry, today: NaiveDate) -> Self {
        Self {
            id: e.id,
            artist: e.artist,
            title: e.title,
            cover: file_name(e.poster_path),
            primary_type: e.primary_type.map(Into::into),
            secondary_types: e.secondary_types.into_iter().map(Into::into).collect(),
            release_date: e.release_date,
            release_date_precision: DatePrecisionDto::of(e.date_precision),
            released: e.release_date.is_none_or(|d| d <= today),
            state: e.state.into(),
            last_error: e.last_error,
            since: e.since,
            requests: e
                .requests
                .into_iter()
                .map(|r| WishlistRequestDto {
                    id: r.id,
                    other_albums: r.other_albums,
                    member: RequestOwner {
                        id: r.member_id,
                        username: r.username,
                        display_name: r.display_name,
                    },
                })
                .collect(),
            musicbrainz_url: e
                .release_group
                .map(|rg| format!("https://musicbrainz.org/release-group/{rg}")),
        }
    }
}

/// The albums members wait for that the music server does not have (all
/// of) yet, those waiting longest first. Empty while music has another
/// source, except for albums that were on the list before: they stay until
/// they arrive or are withdrawn.
#[utoipa::path(get, path = "/api/v1/admin/wishlist", tag = "requests",
    responses(
        (status = 200, body = Vec<WishlistAlbum>),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn list_wishlist(
    _admin: AdminSession,
    State(state): State<AppState>,
) -> Result<Json<Vec<WishlistAlbum>>, ApiError> {
    let today = state.clock.now().date_naive();
    Ok(Json(
        state
            .db
            .wishlist()
            .await?
            .into_iter()
            .map(|e| WishlistAlbum::new(e, today))
            .collect(),
    ))
}
