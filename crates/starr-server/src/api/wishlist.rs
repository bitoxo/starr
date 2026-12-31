//! The wishlist (admins): approved albums that wait for the music server
//! to have them, when the admin gets music without a download service.
//! Choosing it is part of the music category (`…/source/wishlist`).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use starr_core::service_report::{LibraryLook, ServiceReport};
use starr_db::requests::by_hand::{Marked, Unmarked};
use starr_db::wishlist::WishlistEntry;
use utoipa::ToSchema;

use super::acquisition::ReportStatusDto;
use super::album_matches::MatchedAlbum;
use super::catalog::{ReleaseTypeDto, SecondaryTypeDto, file_name};
use super::common::audit;
use super::discover::DatePrecisionDto;
use super::error::{ApiError, ErrorBody};
use super::journey::TracksThereDto;
use super::requests::{AcquisitionStateDto, RequestOwner, admin_actor};
use super::stations::{AlbumWhereabouts, StationFacts};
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
    /// music server has some of its tracks), `failed`, or `available` for
    /// one marked as arrived (`marked`).
    state: AcquisitionStateDto,
    /// Failed: why it could not be put on the list.
    last_error: Option<String>,
    /// Marked as arrived by an admin; Starr does not recognise it on the
    /// music server.
    marked: Option<MarkedDto>,
    /// `marked` because of this album on a music server, which has no
    /// `MusicBrainz` ID. Taking the mark back (`DELETE …/arrived`) also says
    /// that it is another album.
    matched: Option<MatchedAlbum>,
    /// When the first request for it was approved.
    since: DateTime<Utc>,
    /// The open requests for it, oldest first; what `POST
    /// /api/v1/admin/requests/revoke` takes to withdraw it.
    requests: Vec<WishlistRequestDto>,
    /// `partially_available`: how many of its tracks are there; absent while
    /// that is not known.
    tracks: Option<TracksThereDto>,
    /// Where it is, who has it and what comes next.
    whereabouts: Option<AlbumWhereabouts>,
    /// What was reported on it last; work on it (`accepted`, `searching`,
    /// `downloading`, `importing`, `failed`) for 24 hours. It says nothing
    /// about `state`.
    report: Option<WishlistReport>,
    /// Since when the files are said to be in place. Outlives `report`;
    /// absent once work on the album begins anew.
    delivered_at: Option<DateTime<Utc>>,
    /// Delivered, and no music server shows any of it though they have
    /// scanned since (`scanned_at`): usually the files have no `MusicBrainz` tags. Where
    /// Starr does not know that, once it was delivered an hour ago or longer
    /// and a library was read since; the server may not have scanned.
    not_recognised: bool,
    /// When the music servers began to scan their files, if that was after
    /// these were in place and Starr read the libraries since; absent where
    /// it does not know that.
    scanned_at: Option<DateTime<Utc>>,
    /// It goes on only if an admin does something: it could not be put on
    /// the list, `report` is `failed`, `unclear` or `rejected`, or
    /// `not_recognised`. Every album the Inbox sends the admin for is one.
    needs_attention: bool,
    /// Its release-group ID at `MusicBrainz`.
    release_group: Option<String>,
    /// The album at `MusicBrainz`; absent when it is not known there.
    musicbrainz_url: Option<String>,
}

/// The last report of a service the admin runs.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WishlistReport {
    status: ReportStatusDto,
    /// Downloading: fraction 0–1, if reported.
    progress: Option<f64>,
    /// `unclear`, `rejected`: why, as a short word.
    code: Option<String>,
    /// The service's own words, one line of plain text.
    message: Option<String>,
    at: DateTime<Utc>,
}

impl From<ServiceReport> for WishlistReport {
    fn from(r: ServiceReport) -> Self {
        Self {
            status: r.status.into(),
            progress: r.progress,
            code: r.code,
            message: r.text,
            at: r.at,
        }
    }
}

/// Who marked an album as arrived, and when.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = WishlistMark)]
pub struct MarkedDto {
    /// The admin's username; "Starr" if it was matched without asking
    /// (`matched.automatic`).
    by: String,
    at: DateTime<Utc>,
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

/// `false` only for an album known to come out later.
pub(super) fn released(date: Option<NaiveDate>, now: DateTime<Utc>) -> bool {
    date.is_none_or(|d| d <= now.date_naive())
}

impl WishlistAlbum {
    /// `look`: how far what Starr knows of the music servers goes back.
    fn new(
        e: WishlistEntry,
        whereabouts: Option<AlbumWhereabouts>,
        look: LibraryLook,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            not_recognised: e.not_recognised(look, now),
            scanned_at: e
                .delivered_at
                .filter(|at| look.scanned_since(*at))
                .and(look.scanned_at),
            needs_attention: e.needs_attention(look, now),
            delivered_at: e.delivered_at,
            id: e.id,
            artist: e.artist,
            title: e.title,
            cover: file_name(e.poster_path),
            primary_type: e.primary_type.map(Into::into),
            secondary_types: e.secondary_types.into_iter().map(Into::into).collect(),
            release_date: e.release_date,
            release_date_precision: DatePrecisionDto::of(e.date_precision),
            released: released(e.release_date, now),
            state: e.state.into(),
            last_error: e.last_error,
            matched: e.matched.map(Into::into),
            marked: e.marked.map(|m| MarkedDto { by: m.by, at: m.at }),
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
            whereabouts,
            tracks: e.tracks.map(Into::into),
            report: e.report.filter(|r| r.counts(now)).map(Into::into),
            release_group: e.release_group.map(|rg| rg.to_string()),
            musicbrainz_url: e
                .release_group
                .map(|rg| format!("https://musicbrainz.org/release-group/{rg}")),
        }
    }
}

/// The albums members wait for that the music server does not have (all
/// of) yet, those waiting longest first. Empty while music has another
/// source, except for albums that were on the list before: they stay until
/// they arrive or are withdrawn. Albums an admin marked as arrived are
/// listed too, as `available`, until Starr recognises them.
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
    let now = state.clock.now();
    let facts = StationFacts::read(&state).await?;
    let look = state.db.music_look().await?;
    Ok(Json(
        state
            .db
            .wishlist()
            .await?
            .into_iter()
            .map(|e| {
                let whereabouts = facts.of(&e);
                WishlistAlbum::new(e, whereabouts, look, now)
            })
            .collect(),
    ))
}

/// Mark an album as arrived by hand: the music server has it, but Starr does
/// not recognise it there (no `MusicBrainz` tags, or an edition with fewer
/// tracks). It counts as available from then on, whatever Starr reads from
/// the music server, and its members are told once. If it has arrived, but a
/// service looks for better files, that ends.
#[utoipa::path(post, path = "/api/v1/admin/wishlist/{id}/arrived", tag = "requests",
    params(("id" = i64, Path, description = "Id of an album on the wishlist")),
    responses(
        (status = 204, description = "Available"),
        (status = 404, description = "`wishlist.not_listed` (not on the wishlist, or arrived already)", body = ErrorBody),
        (status = 409, description = "`acquisitions.correction_open` (the sorter is about to move its files)", body = ErrorBody),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn mark_arrived(
    admin: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let actor = admin_actor(&admin.0);
    let marked = state.db.mark_arrived(id, actor, state.clock.now()).await?;
    let title = match marked {
        Marked::Done { title } => title,
        Marked::NotListed => return Err(ApiError::NotFound("wishlist.not_listed")),
        Marked::FilesMove => return Err(ApiError::Conflict("acquisitions.correction_open")),
    };
    let action = "wishlist.mark_arrived";
    audit(&state, &admin.0.subject, action, Some(&title), None).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Take the mark of an album back: it stands on the wishlist again. Nobody
/// is told. Not once Starr recognises it on the music server. An album it was
/// matched with is not matched with it again.
#[utoipa::path(delete, path = "/api/v1/admin/wishlist/{id}/arrived", tag = "requests",
    params(("id" = i64, Path, description = "Id of an album marked as arrived")),
    responses(
        (status = 204, description = "On the wishlist again"),
        (status = 404, description = "`wishlist.not_marked`", body = ErrorBody),
        (status = 409, description = "`wishlist.recognised` (the music server has it)", body = ErrorBody),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn unmark_arrived(
    admin: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let unmarked = state
        .db
        .unmark_arrived(id, admin_actor(&admin.0), state.clock.now())
        .await?;
    match unmarked {
        Unmarked::Done { title } => {
            let action = "wishlist.unmark_arrived";
            audit(&state, &admin.0.subject, action, Some(&title), None).await?;
            Ok(StatusCode::NO_CONTENT)
        }
        Unmarked::NotMarked => Err(ApiError::NotFound("wishlist.not_marked")),
        Unmarked::Recognised => Err(ApiError::Conflict("wishlist.recognised")),
    }
}
