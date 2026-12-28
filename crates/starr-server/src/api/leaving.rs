//! The way out of Lidarr as one answer: what is done, what is still open and
//! what it waits for, each with the facts behind it.
//!
//! Nothing is noted down for it: every step is read from what the pages and
//! guards it belongs to go by, so it opens again when that changes. The one
//! exception is the admin's word that the watched artists are dealt with.

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::Serialize;
use starr_core::categories::{RoleKind, WISHLIST};
use starr_core::members::Category;
use starr_core::turns::ServiceRole;
use starr_db::requests::moves::{Elsewhere, Standing};
use starr_db::wishlist::Arrival;
use utoipa::ToSchema;

use super::acquisition_services::{AcquisitionServiceDto, ServiceStateDto};
use super::error::{ApiError, ErrorBody};
use super::services::OpenRequests;
use super::watched_artists::{self, WatchedArtistsDto};
use crate::AppState;
use crate::auth::AdminSession;

/// A step on the way out of Lidarr.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LeavingStepName {
    /// A music server is connected and was read: it alone tells that an
    /// album has arrived.
    MusicServer,
    /// A service of the admin's brings the albums. Optional: without one the
    /// admin brings them.
    Adapters,
    /// A service of the admin's tags and sorts what was brought. Optional.
    Sorter,
    /// Music uses the wishlist instead of Lidarr.
    Wishlist,
    /// An album was asked for, brought and shown by the music server.
    FirstAlbum,
    /// No album waits at Lidarr any more.
    OpenAlbums,
    /// The artists Lidarr watches are followed in Starr, or left on purpose.
    WatchedArtists,
    /// Lidarr is no longer connected to Starr.
    RemoveLidarr,
}

/// How a step stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LeavingStatus {
    Done,
    /// The admin can do it now.
    Open,
    /// The set-up works without it.
    NotNeeded,
    /// Other steps come first (`blockedBy`).
    Blocked,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeavingStep {
    step: LeavingStepName,
    status: LeavingStatus,
    /// The steps to do first; empty unless `blocked`.
    blocked_by: Vec<LeavingStepName>,
}

/// An album that went the whole way since music uses the wishlist.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeavingArrival {
    artist: String,
    title: String,
    at: DateTime<Utc>,
    /// The services that had it, " / " between several; absent when the
    /// admin brought it.
    adapters: Option<String>,
}

impl From<Arrival> for LeavingArrival {
    fn from(a: Arrival) -> Self {
        Self {
            artist: a.artist,
            title: a.title,
            at: a.at,
            adapters: a.adapters,
        }
    }
}

/// Whether an open album can leave its service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LeavingAlbumState {
    /// It moves when the admin asks for it
    /// (`POST /api/v1/categories/music/source/move`), once music uses the
    /// wishlist.
    CanMove,
    /// It is moving now.
    Moving,
    /// The service is loading it, or has a part of it: it stays until that
    /// is done.
    Loading,
    /// The music server shows a part of it: it stays until the rest is
    /// there, or the request is withdrawn.
    PartlyThere,
}

/// An open album that stands somewhere else than on the wishlist.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeavingAlbum {
    artist: String,
    title: String,
    /// Absent when its service was removed from Starr.
    service: Option<String>,
    state: LeavingAlbumState,
    /// The service has every track of it, but no music server shows it: it
    /// moves without being loaded again.
    complete: bool,
    /// Why the last move left it there: a `code` of `notMoved` in
    /// `GET /api/v1/categories/music/source/move`.
    code: Option<String>,
    /// The reason in the service's or Starr's words.
    detail: Option<String>,
}

impl From<Elsewhere> for LeavingAlbum {
    fn from(album: Elsewhere) -> Self {
        let (code, detail) = album
            .stayed
            .map_or((None, None), |s| (Some(s.code), s.detail));
        Self {
            artist: album.artist,
            title: album.title,
            service: album.service,
            state: match album.standing {
                Standing::CanMove => LeavingAlbumState::CanMove,
                Standing::Moving => LeavingAlbumState::Moving,
                Standing::Loading => LeavingAlbumState::Loading,
                Standing::PartlyThere => LeavingAlbumState::PartlyThere,
            },
            complete: album.complete,
            code,
            detail,
        }
    }
}

/// The artists a Lidarr looks for new albums of by itself, as numbers.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeavingArtists {
    /// Last successful read; absent if there was none yet.
    fetched_at: Option<DateTime<Utc>>,
    /// Error code of the last read, if it failed.
    error: Option<String>,
    total: u32,
    /// Followed in Starr by at least one active member.
    followed: u32,
    /// Followed by nobody, although Starr could.
    left: u32,
    /// Cannot be followed in Starr (no `MusicBrainz` ID, "Various Artists").
    unfollowable: u32,
    /// An admin said that they are dealt with, whatever is left.
    settled_at: Option<DateTime<Utc>>,
    settled_by: Option<String>,
}

impl LeavingArtists {
    fn new(read: &WatchedArtistsDto) -> Self {
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let (total, followed, unfollowable) = read.counts();
        Self {
            fetched_at: read.fetched_at,
            error: read.error.clone(),
            total: count(total),
            followed: count(followed),
            left: count(total - followed - unfollowable),
            unfollowable: count(unfollowable),
            settled_at: read.settled_at,
            settled_by: read.settled_by.clone(),
        }
    }

    /// Nobody has to look at them any more.
    fn dealt_with(&self) -> bool {
        self.settled_at.is_some() || self.fetched_at.is_some() && self.left == 0
    }
}

/// A Lidarr that is still connected.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeavingLidarr {
    /// Its service id.
    id: i64,
    name: String,
    /// What would fail if it were removed now, as in
    /// `GET /api/v1/services/{id}/removal`; empty without any.
    open: Vec<OpenRequests>,
    artists: LeavingArtists,
}

/// The way out of Lidarr: the steps in the order an admin does them, and
/// what is known about each.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeavingLidarrState {
    steps: Vec<LeavingStep>,
    /// The names of the music servers (step `music_server`).
    music_servers: Vec<String>,
    /// When one of them was last read; absent before the first time.
    library_read_at: Option<DateTime<Utc>>,
    /// The services that bring albums (step `adapters`).
    adapters: Vec<AcquisitionServiceDto>,
    /// The service that sorts (step `sorter`); absent without one.
    sorter: Option<AcquisitionServiceDto>,
    /// The name of the service music uses instead of the wishlist (step
    /// `wishlist`); absent on the wishlist and without a source.
    source: Option<String>,
    /// The last album that went the whole way (step `first_album`).
    first_album: Option<LeavingArrival>,
    /// What still waits elsewhere, by artist (step `open_albums`).
    open_albums: Vec<LeavingAlbum>,
    /// Every Lidarr still connected (steps `watched_artists` and
    /// `remove_lidarr`).
    lidarr: Vec<LeavingLidarr>,
}

/// `Done` if `done`, else open, or blocked by those of `first` that are not
/// done.
fn step(name: LeavingStepName, done: bool, first: &[(LeavingStepName, bool)]) -> LeavingStep {
    let blocked_by: Vec<LeavingStepName> = first
        .iter()
        .filter(|(_, first_done)| !done && !first_done)
        .map(|(step, _)| *step)
        .collect();
    LeavingStep {
        step: name,
        status: if done {
            LeavingStatus::Done
        } else if blocked_by.is_empty() {
            LeavingStatus::Open
        } else {
            LeavingStatus::Blocked
        },
        blocked_by,
    }
}

/// A step the set-up works without: only what is there has to work.
fn optional(name: LeavingStepName, services: &[AcquisitionServiceDto]) -> LeavingStep {
    let connected = services
        .iter()
        .any(|s| s.state() == ServiceStateDto::Connected);
    let mut found = step(name, connected, &[]);
    if services.is_empty() {
        found.status = LeavingStatus::NotNeeded;
    }
    found
}

fn steps(state: &LeavingLidarrState, on_wishlist: bool) -> Vec<LeavingStep> {
    use LeavingStepName as Step;
    let server = state.library_read_at.is_some();
    let nothing_open = state.open_albums.is_empty();
    let artists = state.lidarr.iter().all(|l| l.artists.dealt_with());
    let nothing_fails = state.lidarr.iter().all(|l| l.open.is_empty());
    let mut watched = step(Step::WatchedArtists, artists, &[]);
    if state.lidarr.is_empty() {
        watched.status = LeavingStatus::NotNeeded;
    }
    vec![
        step(Step::MusicServer, server, &[]),
        optional(Step::Adapters, &state.adapters),
        optional(Step::Sorter, state.sorter.as_slice()),
        step(Step::Wishlist, on_wishlist, &[(Step::MusicServer, server)]),
        step(
            Step::FirstAlbum,
            state.first_album.is_some(),
            &[(Step::Wishlist, on_wishlist)],
        ),
        // While music still uses Lidarr, the next request opens it again.
        step(
            Step::OpenAlbums,
            on_wishlist && nothing_open,
            &[(Step::Wishlist, on_wishlist)],
        ),
        watched,
        step(
            Step::RemoveLidarr,
            state.lidarr.is_empty(),
            &[
                (Step::Wishlist, on_wishlist),
                (Step::OpenAlbums, nothing_fails),
                (Step::WatchedArtists, artists),
            ],
        ),
    ]
}

/// The way out of Lidarr, step by step. Changes nothing, and asks no service:
/// `watched-artists/refresh` of a Lidarr reads its artists. A step that was
/// done opens again when what it stands for is gone.
///
/// `remove_lidarr` is `open` once nothing fails or is forgotten when Lidarr
/// goes. It does not wait for `first_album`: that one shows that the new way
/// works before anything is moved, but nothing is lost without it.
#[utoipa::path(get, path = "/api/v1/admin/leaving-lidarr", tag = "services",
    responses(
        (status = 200, body = LeavingLidarrState),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn get_leaving_lidarr(
    _admin: AdminSession,
    State(state): State<AppState>,
) -> Result<Json<LeavingLidarrState>, ApiError> {
    let db = &state.db;
    let now = state.clock.now();
    let roles = db.list_roles(Some(Category::Music)).await?;
    let source = roles.iter().find(|r| r.kind == RoleKind::Source);
    let on_wishlist = source.is_some_and(|r| r.adapter_type == WISHLIST);
    let (adapters, sorters): (Vec<_>, Vec<_>) = db
        .acquisition_services()
        .await?
        .into_iter()
        .partition(|s| s.role == ServiceRole::Adapter);
    let dto = |service| AcquisitionServiceDto::new(service, state.up_since, now);
    let mut lidarr = Vec::new();
    for service in db.list_services().await? {
        if !starr_worker::adapters::watches_artists(&service.adapter_type) {
            continue;
        }
        let open = db.open_at_service(service.id).await?;
        let artists = watched_artists::read(&state, service.id).await?;
        lidarr.push(LeavingLidarr {
            id: service.id,
            name: service.name,
            open: open.into_iter().map(Into::into).collect(),
            artists: LeavingArtists::new(&artists),
        });
    }
    let mut found = LeavingLidarrState {
        steps: Vec::new(),
        music_servers: roles
            .iter()
            .filter(|r| r.kind == RoleKind::Consume)
            .map(|r| r.service_name.clone())
            .collect(),
        library_read_at: db.category_library_read_at(Category::Music).await?,
        adapters: adapters.into_iter().map(dto).collect(),
        sorter: sorters.into_iter().next().map(dto),
        source: source
            .filter(|_| !on_wishlist)
            .map(|r| r.service_name.clone()),
        first_album: db.last_arrival().await?.map(Into::into),
        open_albums: db
            .open_elsewhere()
            .await?
            .into_iter()
            .map(Into::into)
            .collect(),
        lidarr,
    };
    found.steps = steps(&found, on_wishlist);
    Ok(Json(found))
}
