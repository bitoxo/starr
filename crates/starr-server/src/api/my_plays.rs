//! A member's own music plays: `/api/v1/me/plays` (status, delete) and
//! `/me/plays/token` (turn receiving on and off), and since when they wait
//! for a file from Spotify: `/me/plays/spotify-request`. The plays arrive at
//! [`crate::listenbrainz`], past ones through [`super::my_play_import`],
//! and all of them leave as a file through [`super::my_play_export`].
//!
//! Only for the member; an admin session is refused. An admin's member view
//! is their own profile (linking needs the member's password) and works.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, TimeDelta, Utc};
use secrecy::ExposeSecret;
use serde::Serialize;
use starr_db::plays::{PlaySource, PlayTokenInfo, PlayTotals};
use utoipa::ToSchema;

use super::common;
use super::error::{ApiError, ErrorBody};
use super::my_mixes;
use super::my_play_import::{delete_upload, discard_upload_in_progress};
use crate::AppState;
use crate::auth::MemberSession;
use crate::auth::crypto::{hash_token, new_token};
use crate::listenbrainz::ADDRESS_PATH;

/// How long no play may arrive before the member is told: long enough for a
/// holiday without music.
const QUIET_AFTER_PLAY: TimeDelta = TimeDelta::days(14);

/// The same after receiving was turned on, or on again with a new token.
const QUIET_AFTER_TOKEN: TimeDelta = TimeDelta::days(3);

/// Where stored plays came from.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MyPlaySource {
    /// Sent by the music server as they were played.
    Received,
    /// From an uploaded file.
    Spotify,
    /// Imported from an account on a music server.
    MusicServer,
    /// One this version of Starr does not know.
    Unknown,
}

impl From<PlaySource> for MyPlaySource {
    fn from(source: PlaySource) -> Self {
        match source {
            PlaySource::Received => Self::Received,
            PlaySource::Spotify => Self::Spotify,
            PlaySource::MusicServer => Self::MusicServer,
            PlaySource::Unknown => Self::Unknown,
        }
    }
}

/// The stored plays from one source.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyPlaysFrom {
    source: MyPlaySource,
    plays: u64,
    first_played_at: DateTime<Utc>,
    last_played_at: DateTime<Utc>,
}

/// Whether Starr receives the member's music plays, and how many it has.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyPlays {
    /// Plays are received: there is a token.
    receiving: bool,
    /// The `ListenBrainz` address to enter in the music server. Absolute
    /// when `STARR_PUBLIC_URL` is set, otherwise a path.
    address: String,
    /// When receiving was turned on (the current token).
    created_at: Option<DateTime<Utc>>,
    /// When the music server last used the current token, for a play or to
    /// test the connection; to the minute.
    last_used_at: Option<DateTime<Utc>>,
    /// When the oldest stored play was played.
    first_played_at: Option<DateTime<Utc>>,
    /// When the newest stored play was played.
    last_played_at: Option<DateTime<Utc>>,
    /// Stored plays; they stay when receiving is turned off.
    plays: u64,
    /// The newest play imported from Spotify: how far that history
    /// reaches. `null` without one.
    spotify_until: Option<DateTime<Utc>>,
    /// `plays` by where they came from; only sources with plays.
    sources: Vec<MyPlaysFrom>,
    /// When the member asked Spotify for their history, while they wait for
    /// the file. `null` if they don't.
    spotify_requested_at: Option<DateTime<Utc>>,
    /// Plays are received, but none has been for so long that the member's
    /// music app may not report them: the last `received` one is more than
    /// 14 days old, or there is none. Never within 3 days of `createdAt`.
    nothing_arrives: bool,
}

/// What to enter in the music server. The token is shown only here.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlayTokenCreated {
    /// Absolute when `STARR_PUBLIC_URL` is set, otherwise a path.
    address: String,
    /// Can only add plays to this member's history.
    token: String,
}

fn address(state: &AppState) -> String {
    let base = state
        .settings
        .public_url
        .as_ref()
        .map_or("", |u| u.as_str());
    format!("{}{ADDRESS_PATH}", base.trim_end_matches('/'))
}

/// See [`MyPlays::nothing_arrives`]. Only plays count: the token is also used
/// to test the connection and for what is playing now.
fn nothing_arrives(token: Option<PlayTokenInfo>, totals: &PlayTotals, now: DateTime<Utc>) -> bool {
    token.is_some_and(|token| {
        now - token.created_at > QUIET_AFTER_TOKEN
            && totals
                .last_from(PlaySource::Received)
                .is_none_or(|last| now - last > QUIET_AFTER_PLAY)
    })
}

/// Whether Starr receives the logged-in member's music plays, the address
/// for their music server and how many plays are stored. Never the token.
#[utoipa::path(get, path = "/api/v1/me/plays", tag = "me",
    responses(
        (status = 200, body = MyPlays),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn get_my_plays(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<MyPlays>, ApiError> {
    let member = session.subject.id;
    let token = state.db.play_token(member).await?;
    let totals = state.db.play_totals(member).await?;
    Ok(Json(MyPlays {
        receiving: token.is_some(),
        nothing_arrives: nothing_arrives(token, &totals, state.clock.now()),
        address: address(&state),
        created_at: token.map(|t| t.created_at),
        last_used_at: token.and_then(|t| t.last_used_at),
        first_played_at: totals.first_played_at,
        last_played_at: totals.last_played_at,
        plays: totals.plays,
        spotify_until: totals.spotify_until(),
        sources: totals
            .sources
            .into_iter()
            .map(|from| MyPlaysFrom {
                source: from.source.into(),
                plays: from.plays,
                first_played_at: from.first_played_at,
                last_played_at: from.last_played_at,
            })
            .collect(),
        spotify_requested_at: state.db.spotify_request(member).await?,
    }))
}

/// Note that the member has just asked Spotify for their streaming history.
/// Spotify takes days to send it; until then `GET /api/v1/me/plays` says
/// since when they wait. Doing it again starts the wait anew. Starr itself
/// asks Spotify for nothing.
#[utoipa::path(put, path = "/api/v1/me/plays/spotify-request", tag = "me",
    responses(
        (status = 204, description = "The member waits for Spotify"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn set_spotify_request(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    state
        .db
        .set_spotify_request(session.subject.id, state.clock.now())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The member no longer waits for a file from Spotify. Confirming an upload
/// and deleting all plays do the same. Doing it again changes nothing.
#[utoipa::path(delete, path = "/api/v1/me/plays/spotify-request", tag = "me",
    responses(
        (status = 204, description = "The member does not wait for Spotify"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn clear_spotify_request(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    state.db.clear_spotify_request(session.subject.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Turn on receiving plays: creates the token the member's music server
/// sends plays with. It is shown only in this answer and replaces an
/// earlier one, which stops working.
#[utoipa::path(post, path = "/api/v1/me/plays/token", tag = "me",
    responses(
        (status = 201, body = PlayTokenCreated),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn create_play_token(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<(StatusCode, Json<PlayTokenCreated>), ApiError> {
    let token = new_token();
    state
        .db
        .set_play_token(
            session.subject.id,
            &hash_token(token.expose_secret()),
            state.clock.now(),
        )
        .await?;
    common::audit_session(&state, &session, "plays.receiving_on", None, None).await?;
    Ok((
        StatusCode::CREATED,
        Json(PlayTokenCreated {
            address: address(&state),
            token: token.expose_secret().to_owned(),
        }),
    ))
}

/// Turn off receiving plays: the token stops working at once. Plays
/// received so far stay. Turning it off again changes nothing.
#[utoipa::path(delete, path = "/api/v1/me/plays/token", tag = "me",
    responses(
        (status = 204, description = "No token works any more"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn revoke_play_token(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    if state.db.delete_play_token(session.subject.id).await? {
        common::audit_session(&state, &session, "plays.receiving_off", None, None).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Delete all of the logged-in member's plays for good. An import ends
/// wherever it stands, and an upload waiting for confirmation is deleted
/// too, as is the note that the member waits for Spotify. Mixes end, and
/// Starr removes its playlists from the music server. Receiving stays on or
/// off as it is.
#[utoipa::path(delete, path = "/api/v1/me/plays", tag = "me",
    responses(
        (status = 204, description = "No play is stored any more"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn delete_my_plays(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    // A long history takes seconds and is deleted in parts. Leaving the page
    // must not stop it half way, so it runs as a task of its own; and the
    // audit entry comes first, so that no part goes without one.
    tokio::spawn(async move {
        let member = session.subject.id;
        // First, so that nothing is added to what is deleted below: neither
        // by an upload still arriving or being checked, nor by an import.
        discard_upload_in_progress(&state, member);
        delete_upload(&state, state.db.end_play_import(member).await?);
        state.db.clear_spotify_request(member).await?;
        if my_mixes::end(&state, member).await? {
            common::audit_session(&state, &session, "mixes.off", None, None).await?;
        }
        if state.db.play_totals(member).await?.plays > 0 {
            common::audit_session(&state, &session, "plays.deleted", None, None).await?;
            state.db.delete_plays(member).await?;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await?
}
