//! A member's own music plays: `/api/v1/me/plays` (status, delete) and
//! `/me/plays/token` (turn receiving on and off). The plays themselves
//! arrive at [`crate::listenbrainz`], past ones through
//! [`super::my_play_import`].
//!
//! Only for the member; an admin session is refused. An admin's member view
//! is their own profile (linking needs the member's password) and works.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use secrecy::ExposeSecret;
use serde::Serialize;
use utoipa::ToSchema;

use super::common;
use super::error::{ApiError, ErrorBody};
use super::my_play_import::delete_upload;
use crate::AppState;
use crate::auth::MemberSession;
use crate::auth::crypto::{hash_token, new_token};
use crate::listenbrainz::ADDRESS_PATH;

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
    /// When the newest stored play was played.
    last_played_at: Option<DateTime<Utc>>,
    /// Stored plays; they stay when receiving is turned off.
    plays: u64,
    /// The newest play imported from Spotify: how far that history
    /// reaches. `null` without one.
    spotify_until: Option<DateTime<Utc>>,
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
    let token = state.db.play_token(session.subject.id).await?;
    let totals = state.db.play_totals(session.subject.id).await?;
    Ok(Json(MyPlays {
        receiving: token.is_some(),
        address: address(&state),
        created_at: token.map(|t| t.created_at),
        last_used_at: token.and_then(|t| t.last_used_at),
        last_played_at: totals.last_played_at,
        plays: totals.plays,
        spotify_until: state.db.spotify_until(session.subject.id).await?,
    }))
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
/// too. Receiving stays on or off as it is.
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
        // First, so that it adds nothing to what is deleted below.
        delete_upload(&state, state.db.end_play_import(member).await?);
        if state.db.play_totals(member).await?.plays > 0 {
            common::audit_session(&state, &session, "plays.deleted", None, None).await?;
            state.db.delete_plays(member).await?;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await?
}
