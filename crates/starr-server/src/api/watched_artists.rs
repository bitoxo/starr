//! The artists a service looks for new albums of by itself (Lidarr), and
//! following them in Starr instead: for an admin who gives that service up.
//!
//! Reading takes the service's key, which only the worker opens: the list is
//! what the worker read last, and a refresh queues a read. Nothing is written
//! to the service.

use std::collections::{HashMap, HashSet};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use starr_core::catalog::VARIOUS_ARTISTS;
use starr_core::members::MemberStatus;
use starr_db::invitations::PresetArtist;
use starr_db::services::ServiceInstance;
use utoipa::ToSchema;
use uuid::Uuid;

use super::catalog::ListsQueued;
use super::common;
use super::error::{ApiError, ErrorBody};
use super::follows;
use crate::AppState;
use crate::auth::{AdminSession, Session};

/// Why an artist cannot be followed instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum WatchedArtistObstacle {
    /// The service has no `MusicBrainz` artist ID for it.
    NoMusicbrainzId,
    /// "Various Artists" is nobody to follow.
    VariousArtists,
    /// Not among the artists read last from the service.
    NotListed,
    /// Starr could not store the follow; trying again may help.
    NotStored,
}

/// An artist the service looks for new albums of.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WatchedArtistDto {
    name: String,
    /// The `MusicBrainz` artist ID; absent when the service has none.
    mbid: Option<String>,
    /// How many active members follow the artist in Starr.
    followers: u32,
    /// Why it cannot be followed; absent when it can.
    obstacle: Option<WatchedArtistObstacle>,
}

/// The artists a service looks for new albums of, as last read.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WatchedArtistsDto {
    /// By name.
    artists: Vec<WatchedArtistDto>,
    /// Last successful read; absent if there was none yet.
    pub(super) fetched_at: Option<DateTime<Utc>>,
    /// Error code of the last read, if it failed; `artists` are then those
    /// of the last successful one.
    pub(super) error: Option<String>,
    attempted_at: Option<DateTime<Utc>>,
    /// Since when an admin is done with them: those that matter are
    /// followed, the others are left on purpose. Absent while nobody said so
    /// (`PUT …/watched-artists/settled`).
    pub(super) settled_at: Option<DateTime<Utc>>,
    /// Who said so.
    pub(super) settled_by: Option<String>,
}

impl WatchedArtistsDto {
    /// How many there are, how many of them somebody follows, and how many
    /// nobody can.
    pub(super) fn counts(&self) -> (usize, usize, usize) {
        let count =
            |of: fn(&WatchedArtistDto) -> bool| self.artists.iter().filter(|a| of(a)).count();
        (
            self.artists.len(),
            count(|a| a.obstacle.is_none() && a.followers > 0),
            count(|a| a.obstacle.is_some()),
        )
    }
}

/// Whether an admin is done with the watched artists.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettleWatchedArtists {
    /// `false` takes it back.
    settled: bool,
}

/// Which artists to follow, and for whom.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FollowWatchedArtists {
    /// The member who follows them from now on.
    member_id: i64,
    /// The `mbid` of listed artists.
    mbids: Vec<String>,
}

/// What came of following one artist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum WatchedArtistOutcome {
    /// The member follows the artist since now.
    Followed,
    /// The member followed the artist before; nothing changed.
    AlreadyFollowing,
    /// See `obstacle`.
    NotPossible,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WatchedArtistResult {
    mbid: String,
    outcome: WatchedArtistOutcome,
    /// Only with `notPossible`.
    obstacle: Option<WatchedArtistObstacle>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WatchedArtistsFollowed {
    /// One for each artist asked for, in that order, repeated ones once.
    results: Vec<WatchedArtistResult>,
}

/// Service `id`, if it looks for new albums of artists by itself.
async fn watching_service(state: &AppState, id: i64) -> Result<ServiceInstance, ApiError> {
    let service = state
        .db
        .get_service(id)
        .await?
        .ok_or(ApiError::NotFound("services.not_found"))?;
    if starr_worker::adapters::watches_artists(&service.adapter_type) {
        Ok(service)
    } else {
        Err(ApiError::Validation("services.watches_no_artists"))
    }
}

fn obstacle(mbid: Option<Uuid>) -> Option<WatchedArtistObstacle> {
    match mbid {
        None => Some(WatchedArtistObstacle::NoMusicbrainzId),
        Some(VARIOUS_ARTISTS) => Some(WatchedArtistObstacle::VariousArtists),
        Some(_) => None,
    }
}

/// The artists a service (Lidarr) looks for new albums of by itself, as last
/// read, with how many members follow each in Starr. Artists that are in the
/// service only because of a request are left out: it does not look for new
/// albums of those. Before the first read the list is empty and `fetchedAt`
/// absent: `POST …/watched-artists/refresh` reads it.
#[utoipa::path(get, path = "/api/v1/services/{id}/watched-artists", tag = "services",
    params(("id" = i64, Path, description = "Service id")),
    responses(
        (status = 200, body = WatchedArtistsDto),
        (status = 404, body = ErrorBody, description = "`services.not_found`"),
        (status = 422, body = ErrorBody, description = "`services.watches_no_artists` (not Lidarr)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn list_watched_artists(
    _admin: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<WatchedArtistsDto>, ApiError> {
    watching_service(&state, id).await?;
    Ok(Json(read(&state, id).await?))
}

/// The artists service `id` watches, as last read.
pub(super) async fn read(state: &AppState, id: i64) -> Result<WatchedArtistsDto, ApiError> {
    let Some(read) = state.db.watched_artists(id).await? else {
        return Ok(WatchedArtistsDto {
            artists: Vec::new(),
            fetched_at: None,
            error: None,
            attempted_at: None,
            settled_at: None,
            settled_by: None,
        });
    };
    let followers = state.db.artist_followers().await?;
    let mut artists = read.artists;
    artists.sort_by_cached_key(|a| (a.name.to_lowercase(), a.mbid));
    let (settled_at, settled_by) = read.settled.map(|s| (s.at, s.by)).unzip();
    Ok(WatchedArtistsDto {
        artists: artists
            .into_iter()
            .map(|a| WatchedArtistDto {
                name: a.name,
                mbid: a.mbid.map(|id| id.hyphenated().to_string()),
                followers: a
                    .mbid
                    .and_then(|id| followers.get(&id).copied())
                    .unwrap_or(0),
                obstacle: obstacle(a.mbid),
            })
            .collect(),
        fetched_at: read.fetched_at,
        error: read.error,
        attempted_at: Some(read.attempted_at),
        settled_at,
        settled_by,
    })
}

/// Say that the artists the service watches are dealt with: those that matter
/// are followed in Starr, the others are left on purpose. Or take it back. It
/// follows and unfollows nobody, and the service stays as it is; a later read
/// does not change it.
#[utoipa::path(put, path = "/api/v1/services/{id}/watched-artists/settled", tag = "services",
    params(("id" = i64, Path, description = "Service id")),
    request_body = SettleWatchedArtists,
    responses(
        (status = 200, body = WatchedArtistsDto),
        (status = 404, body = ErrorBody, description = "`services.not_found`"),
        (status = 409, body = ErrorBody, description = "`services.artists_not_read` (nobody ever had them read)"),
        (status = 422, body = ErrorBody, description = "`services.watches_no_artists` (not Lidarr)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn settle_watched_artists(
    AdminSession(admin): AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<SettleWatchedArtists>,
) -> Result<Json<WatchedArtistsDto>, ApiError> {
    let service = watching_service(&state, id).await?;
    let by = body.settled.then_some(admin.subject.username.as_str());
    let now = state.clock.now();
    if !state.db.settle_watched_artists(id, by, now).await? {
        return Err(ApiError::Conflict("services.artists_not_read"));
    }
    common::audit(
        &state,
        &admin.subject,
        "services.watched_artists_settled",
        Some(&service.name),
        Some(json!({ "settled": body.settled })),
    )
    .await?;
    Ok(Json(read(&state, id).await?))
}

/// Read the artists the service looks for new albums of again (in the
/// worker, one request to the service); follow the job, then fetch the list.
#[utoipa::path(post, path = "/api/v1/services/{id}/watched-artists/refresh", tag = "services",
    params(("id" = i64, Path, description = "Service id")),
    responses(
        (status = 202, body = ListsQueued, description = "Queued; if a read is already pending, that job"),
        (status = 404, body = ErrorBody, description = "`services.not_found`"),
        (status = 422, body = ErrorBody, description = "`services.watches_no_artists` (not Lidarr)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn refresh_watched_artists(
    _admin: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<(StatusCode, Json<ListsQueued>), ApiError> {
    watching_service(&state, id).await?;
    let job_id = starr_worker::sources::enqueue_watched_artists(&state.db, id).await?;
    state.wake.notify_one();
    Ok((StatusCode::ACCEPTED, Json(ListsQueued { job_id })))
}

/// Follow artists the service watches for one member, from today on: what is
/// first released today or later is asked for in the member's name with their
/// request mode, nothing released before. The service itself stays as it is.
/// No catalog is read here; the background jobs read the artists bit by bit.
/// Repeating it is safe: who is followed already stays followed as before.
#[utoipa::path(post, path = "/api/v1/services/{id}/watched-artists/follows", tag = "services",
    params(("id" = i64, Path, description = "Service id")),
    request_body = FollowWatchedArtists,
    responses(
        (status = 200, body = WatchedArtistsFollowed),
        (status = 404, body = ErrorBody, description = "`services.not_found`, `member.not_found`"),
        (status = 409, body = ErrorBody, description = "`member.not_active`, `requests.category_not_ready` (music takes no requests now)"),
        (status = 422, body = ErrorBody, description = "`services.watches_no_artists` (not Lidarr), `requests.not_entitled` (the member may not request music); no artist is followed"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn follow_watched_artists(
    AdminSession(admin): AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<FollowWatchedArtists>,
) -> Result<Json<WatchedArtistsFollowed>, ApiError> {
    let service = watching_service(&state, id).await?;
    let member = state
        .db
        .get_member(body.member_id)
        .await?
        .ok_or(ApiError::NotFound("member.not_found"))?;
    if member.status != MemberStatus::Active {
        return Err(ApiError::Conflict("member.not_active"));
    }
    follows::may_follow_artists(&state, member.id).await?;
    let listed: HashMap<Uuid, String> = state
        .db
        .watched_artists(id)
        .await?
        .map_or_else(Vec::new, |read| read.artists)
        .into_iter()
        .filter_map(|a| Some((a.mbid?, a.name)))
        .collect();
    let (mut results, wanted) = sort_out(body.mbids, &listed);
    // A task of its own: leaving the page must not stop it half way.
    let followed = tokio::spawn(async move {
        follow_for(
            &state,
            &admin,
            &service.name,
            (member.id, &member.username),
            &wanted,
        )
        .await
    })
    .await?;
    let mut followed = followed.into_iter();
    for result in results.iter_mut().filter(|r| r.obstacle.is_none()) {
        match followed.next().flatten() {
            Some(true) => result.outcome = WatchedArtistOutcome::Followed,
            Some(false) => result.outcome = WatchedArtistOutcome::AlreadyFollowing,
            None => result.obstacle = Some(WatchedArtistObstacle::NotStored),
        }
    }
    Ok(Json(WatchedArtistsFollowed { results }))
}

/// One result for each different artist in `mbids`, `notPossible` for now,
/// and the artists to follow: those whose result has no obstacle, in the same
/// order.
fn sort_out(
    mbids: Vec<String>,
    listed: &HashMap<Uuid, String>,
) -> (Vec<WatchedArtistResult>, Vec<PresetArtist>) {
    let mut seen = HashSet::new();
    let mut results = Vec::new();
    let mut wanted = Vec::new();
    for raw in mbids {
        let id = Uuid::parse_str(&raw).ok();
        let mbid = id.map_or(raw, |id| id.hyphenated().to_string());
        if !seen.insert(mbid.clone()) {
            continue;
        }
        let name = id.and_then(|id| listed.get(&id));
        let obstacle = match name {
            None => Some(WatchedArtistObstacle::NotListed),
            Some(_) => obstacle(id),
        };
        if obstacle.is_none() {
            wanted.push(PresetArtist {
                mbid: mbid.clone(),
                name: name.cloned(),
            });
        }
        results.push(WatchedArtistResult {
            mbid,
            outcome: WatchedArtistOutcome::NotPossible,
            obstacle,
        });
    }
    (results, wanted)
}

/// Follow `artists` for the member and note it in the audit log: how many,
/// not whom. The follows are stored by then: an entry that cannot be written
/// is logged instead, and the admin still learns what happened.
async fn follow_for(
    state: &AppState,
    admin: &Session,
    service: &str,
    (member_id, username): (i64, &str),
    artists: &[PresetArtist],
) -> Vec<Option<bool>> {
    let followed = follows::follow_watched_artists(state, member_id, artists).await;
    let created = followed.iter().filter(|new| **new == Some(true)).count();
    if created > 0
        && let Err(err) = common::audit(
            state,
            &admin.subject,
            "follow.create_watched",
            Some(username),
            Some(json!({ "service": service, "artistsFollowed": created })),
        )
        .await
    {
        tracing::error!(
            admin = %admin.subject.username,
            member = member_id,
            follows = created,
            code = err.code(),
            "following watched artists for a member is missing in the audit log"
        );
    }
    followed
}
