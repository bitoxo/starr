//! The wishlist (admins): approved albums that wait for the music server
//! to have them, when music has no download service. Nobody reads that word:
//! the web shows these albums as requests, picked by [`MusicShown`]. Choosing
//! it is part of the music category (`…/source/wishlist`).

use std::collections::BTreeSet;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use starr_core::service_report::{LibraryLook, ReportStatus, ServiceReport};
use starr_db::requests::by_hand::{Marked, Unmarked};
use starr_db::wishlist::{MatchAsked, WishlistEntry};
use utoipa::{IntoParams, ToSchema};

use super::acquisition::ReportStatusDto;
use super::album_matches::{AlbumMatchState, MatchedAlbum};
use super::catalog::{ReleaseTypeDto, SecondaryTypeDto};
use super::common::audit;
use super::discover::DatePrecisionDto;
use super::error::{ApiError, ErrorBody};
use super::journey::TracksThereDto;
use super::requests::{AcquisitionStateDto, RequestOwner, admin_actor};
use super::stations::{AlbumWhereabouts, StationFacts};
use crate::AppState;
use crate::auth::AdminSession;

/// An approved album without a download service.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WishlistAlbum {
    id: i64,
    artist: String,
    title: String,
    primary_type: Option<ReleaseTypeDto>,
    secondary_types: Vec<SecondaryTypeDto>,
    release_date: Option<NaiveDate>,
    /// Only the month or year of `release_date` is known; absent for a full
    /// date.
    release_date_precision: Option<DatePrecisionDto>,
    /// `false` only when it is known to come out later.
    released: bool,
    /// `pending`, `submitted` (wanted), `partially_available` (the
    /// music server has some of its tracks), `failed`, or `available` for
    /// one marked as arrived (`marked`).
    state: AcquisitionStateDto,
    /// Marked as arrived by an admin; Starr does not recognise it on the
    /// music server.
    marked: Option<MarkedDto>,
    /// `marked` because of this album on a music server, which has no
    /// `MusicBrainz` ID. Taking the mark back (`DELETE …/arrived`) also says
    /// that it is another album.
    matched: Option<MatchedAlbum>,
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
    /// An admin has to say whether an album on a music server is this one,
    /// or is still there: `albumMatches` of `GET /api/v1/admin/attention`
    /// has the question.
    match_asked: Option<AlbumMatchState>,
    /// When the music servers began to scan their files, if that was after
    /// these were in place and Starr read the libraries since; absent where
    /// it does not know that.
    scanned_at: Option<DateTime<Utc>>,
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

/// An open request for such an album.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = WishlistRequest)]
pub struct WishlistRequestDto {
    id: i64,
    member: RequestOwner,
}

/// Which albums without a download service are asked for.
#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MusicShown {
    /// Wanted, and not (all) there.
    Open,
    /// No service found it, or can get it, so far.
    NotFound,
    /// It goes on only if an admin does something: Starr could not take it
    /// over, `report` is `failed`, `unclear` or `rejected`, `notRecognised`,
    /// or `matchAsked`. Every album the Inbox sends the admin for is one.
    Attention,
    /// Open, and known to come out later.
    Upcoming,
    /// There because an admin said so (`marked`).
    ByHand,
    /// There because Starr matched it with an album that has no `MusicBrainz`
    /// ID (`matched.automatic`).
    Matched,
}

impl MusicShown {
    fn shows(self, e: &WishlistEntry, look: LibraryLook, now: DateTime<Utc>) -> bool {
        let matched = e.matched.as_ref().is_some_and(|m| m.automatic);
        match self {
            Self::Attention => e.needs_attention(look, now),
            Self::Matched => e.marked.is_some() && matched,
            Self::ByHand => e.marked.is_some() && !matched,
            _ if e.marked.is_some() => false,
            Self::Open => true,
            Self::NotFound => {
                // Delivered before says more, and is what needs doing.
                !e.not_recognised(look, now)
                    && e.report.as_ref().is_some_and(|r| {
                        r.counts(now)
                            && matches!(
                                r.status,
                                ReportStatus::NotFound | ReportStatus::Unavailable
                            )
                    })
            }
            Self::Upcoming => !released(e.release_date, now),
        }
    }

    /// Such albums and the requests with one; for one that is there by a word
    /// though nobody asks for it any more, those that did: the word can only
    /// be taken back there.
    pub(super) async fn shown(self, state: &AppState) -> Result<ShownMusic, ApiError> {
        let now = state.clock.now();
        let look = state.db.music_look().await?;
        let albums = state.db.wishlist().await?;
        let shown = || albums.iter().filter(|e| self.shows(e, look, now));
        let left: Vec<i64> = shown()
            .filter(|e| e.requests.is_empty())
            .map(|e| e.id)
            .collect();
        let mut requests = state.db.requests_that_had(&left).await?;
        requests.extend(shown().flat_map(|e| e.requests.iter().map(|r| r.id)));
        Ok(ShownMusic {
            requests,
            albums: shown().map(|e| e.id).collect(),
        })
    }
}

/// What [`MusicShown`] picks.
pub(super) struct ShownMusic {
    pub(super) requests: Vec<i64>,
    /// By acquisition.
    pub(super) albums: BTreeSet<i64>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query, rename_all = "camelCase")]
pub struct WishlistQuery {
    /// Only these; without it all of them.
    #[param(inline)]
    music: Option<MusicShown>,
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
            match_asked: e.match_asked.map(|asked| match asked {
                MatchAsked::Suggested => AlbumMatchState::Suggested,
                MatchAsked::Vanished => AlbumMatchState::Vanished,
            }),
            scanned_at: e
                .delivered_at
                .filter(|at| look.scanned_since(*at))
                .and(look.scanned_at),
            delivered_at: e.delivered_at,
            id: e.id,
            artist: e.artist,
            title: e.title,
            primary_type: e.primary_type.map(Into::into),
            secondary_types: e.secondary_types.into_iter().map(Into::into).collect(),
            release_date: e.release_date,
            release_date_precision: DatePrecisionDto::of(e.date_precision),
            released: released(e.release_date, now),
            state: e.state.into(),
            matched: e.matched.map(Into::into),
            marked: e.marked.map(|m| MarkedDto { by: m.by, at: m.at }),
            requests: e
                .requests
                .into_iter()
                .map(|r| WishlistRequestDto {
                    id: r.id,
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
/// of) yet, those waiting longest first. Empty while a download service gets
/// music, except for albums from before: they stay until they arrive or are
/// withdrawn. Albums an admin marked as arrived are
/// listed too, as `available`, until Starr recognises them.
#[utoipa::path(get, path = "/api/v1/admin/wishlist", tag = "requests",
    params(WishlistQuery),
    responses(
        (status = 200, body = Vec<WishlistAlbum>),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn list_wishlist(
    _admin: AdminSession,
    State(state): State<AppState>,
    Query(query): Query<WishlistQuery>,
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
            .filter(|e| query.music.is_none_or(|music| music.shows(e, look, now)))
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
    params(("id" = i64, Path, description = "`acquisitionId` of the album in its request")),
    responses(
        (status = 204, description = "Available"),
        (status = 404, description = "`wishlist.not_listed` (it has a download service, or arrived already)", body = ErrorBody),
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

/// Take the mark of an album back: it is wanted again. Nobody
/// is told. Not once Starr recognises it on the music server. An album it was
/// matched with is not matched with it again.
#[utoipa::path(delete, path = "/api/v1/admin/wishlist/{id}/arrived", tag = "requests",
    params(("id" = i64, Path, description = "Id of an album marked as arrived")),
    responses(
        (status = 204, description = "Wanted again"),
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
