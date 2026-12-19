//! Importing the plays a music server recorded for a member's account:
//! `/api/v1/me/plays/import/servers`. The member enters user name and
//! password of that account once, the job `listening.import` logs in with
//! them, and they are deleted. The account may be any whose password the
//! member knows: some people have two.
//!
//! The login goes to the worker only, sealed, and for an hour at most
//! (ADR 0010). Nothing here logs, audits or answers with it.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, PoisonError};

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use chrono::{DateTime, TimeDelta, Utc};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::json;
use starr_core::adapters::Version;
use starr_core::categories::RoleKind;
use starr_core::members::Category;
use starr_db::play_imports::Offered;
use starr_worker::adapters;
use starr_worker::secrets::seal_play_login;
use url::Url;
use utoipa::ToSchema;

use super::common;
use super::error::{ApiError, ErrorBody};
use super::my_play_import::{PlayImportInfo, delete_upload, enqueue};
use super::my_services::has_public_category;
use crate::AppState;
use crate::auth::MemberSession;

/// Longest user name and password in characters.
const MAX_LOGIN_CHARS: usize = 1024;

/// Logins one member may have Starr try per [`LIMIT_WINDOW`].
const LOGINS_PER_MEMBER: usize = 5;

/// Logins of all members together per [`LIMIT_WINDOW`].
const LOGINS: usize = 20;

const LIMIT_WINDOW: TimeDelta = TimeDelta::hours(1);

/// The logins members asked for within the last hour. Without a limit a
/// member could have Starr guess other people's passwords. In memory: one
/// web process answers members, and a restart may start over. The worker
/// spaces the logins out besides.
#[derive(Debug, Default)]
pub(crate) struct PlayLoginLimits(Mutex<VecDeque<(i64, DateTime<Utc>)>>);

impl PlayLoginLimits {
    /// Count a login of `member`, or refuse it.
    fn spend(&self, member: i64, now: DateTime<Utc>) -> Result<(), ApiError> {
        let mut logins = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // One from the future is left from before the clock was set back.
        logins.retain(|(_, at)| *at <= now && now - *at < LIMIT_WINDOW);
        let oldest_of = |mine: &dyn Fn(i64) -> bool, limit: usize| {
            let mut times = logins.iter().filter(|(m, _)| mine(*m)).map(|(_, at)| *at);
            let oldest = times.next()?;
            (times.count() + 1 >= limit).then_some(oldest)
        };
        let blocked =
            oldest_of(&|m| m == member, LOGINS_PER_MEMBER).max(oldest_of(&|_| true, LOGINS));
        if let Some(oldest) = blocked {
            let left = (oldest + LIMIT_WINDOW - now).num_seconds().max(1);
            return Err(ApiError::RateLimited {
                code: "plays.import_too_many_logins",
                retry_after: u32::try_from(left).unwrap_or(u32::MAX),
            });
        }
        logins.push_back((member, now));
        Ok(())
    }
}

/// A music server whose recorded plays a member can import.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlayServer {
    id: i64,
    /// As the admin named it.
    name: String,
    /// The server has to be updated before it can hand out its plays; an
    /// import from it is refused.
    too_old: bool,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlayServers {
    servers: Vec<PlayServer>,
}

/// The login of an account on a music server.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlayServerLogin {
    /// The `id` of one of the member's servers.
    service_id: i64,
    /// User name of the account there, whatever the member is called in
    /// Starr.
    #[schema(value_type = String)]
    username: SecretString,
    #[schema(value_type = String, format = Password)]
    password: SecretString,
}

/// The servers the member may know about: those where a category of theirs
/// is watched or listened to, never because of the private one.
async fn servers(state: &AppState, member_id: i64) -> Result<Vec<PlayServer>, ApiError> {
    let entitlements = state.db.entitlements(member_id).await?;
    let enabled: Vec<Category> = state
        .db
        .list_categories()
        .await?
        .into_iter()
        .filter(|c| c.enabled)
        .map(|c| c.category)
        .collect();
    let mut categories: BTreeMap<i64, Vec<Category>> = BTreeMap::new();
    for role in state.db.list_roles(None).await? {
        if role.kind == RoleKind::Consume {
            let of_service = categories.entry(role.service_instance_id).or_default();
            of_service.push(role.category);
        }
    }
    let mut servers = Vec::new();
    for (id, categories) in categories {
        if !has_public_category(categories.into_iter(), &entitlements, &enabled) {
            continue;
        }
        let Some(service) = state.db.get_service(id).await? else {
            continue;
        };
        let Some(since) = adapters::play_history_since(&service.adapter_type) else {
            continue;
        };
        // As of the last check. One never checked gets the benefit of the
        // doubt: the job looks again before it sends the password.
        let version = service.detected_version.as_deref();
        let version = version.and_then(|v| v.parse::<Version>().ok());
        servers.push(PlayServer {
            id,
            name: service.name,
            too_old: version.is_some_and(|version| version < since),
        });
    }
    Ok(servers)
}

/// The music servers the member can import recorded plays from with the
/// password of their account there. Empty if there is none.
#[utoipa::path(get, path = "/api/v1/me/plays/import/servers", tag = "me",
    responses(
        (status = 200, body = PlayServers),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn list_play_servers(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<PlayServers>, ApiError> {
    let servers = servers(&state, session.subject.id).await?;
    Ok(Json(PlayServers { servers }))
}

/// Import all plays the music server recorded for an account, in the
/// background. There is nothing to confirm: entering the password starts
/// it. Whether the login works, how far it is and what came of it is in
/// `GET /api/v1/me/plays/import`.
///
/// It replaces an upload that waits for confirmation, and the result of an
/// earlier import. For a second account, do it again once the first is done.
#[utoipa::path(post, path = "/api/v1/me/plays/import/servers", tag = "me",
    request_body = PlayServerLogin,
    responses(
        (status = 202, body = PlayImportInfo),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 404, body = ErrorBody, description = "`services.not_found` (none of the member's servers)"),
        (status = 409, body = ErrorBody, description = "`plays.import_under_way` (one is waiting or running, from whatever source), `plays.import_server_too_old`"),
        (status = 422, body = ErrorBody, description = "`plays.import_login_incomplete` (user name or password is missing, empty or over 1,024 characters)"),
        (status = 429, body = ErrorBody, description = "`plays.import_too_many_logins` (5 an hour per member, 20 for all members; `Retry-After` in seconds)"),
        (status = 503, body = ErrorBody, description = "`services.secrets_unavailable` (the worker is not running yet)"),
    ))]
pub async fn import_from_server(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    body: Result<Json<PlayServerLogin>, JsonRejection>,
) -> Result<(StatusCode, Json<PlayImportInfo>), ApiError> {
    const UNDER_WAY: ApiError = ApiError::Conflict("plays.import_under_way");
    let member = session.subject.id;
    // Never the rejection itself: it quotes what was entered.
    let Ok(Json(body)) = body else {
        return Err(ApiError::Validation("plays.import_login_incomplete"));
    };
    let username = body.username.expose_secret().trim();
    for part in [username, body.password.expose_secret()] {
        if !(1..=MAX_LOGIN_CHARS).contains(&part.chars().count()) {
            return Err(ApiError::Validation("plays.import_login_incomplete"));
        }
    }
    let server = servers(&state, member)
        .await?
        .into_iter()
        .find(|server| server.id == body.service_id)
        .ok_or(ApiError::NotFound("services.not_found"))?;
    let service = state.db.get_service(server.id).await?;
    let base_url = service.and_then(|service| Url::parse(&service.base_url).ok());
    let base_url = base_url.ok_or(ApiError::NotFound("services.not_found"))?;
    if server.too_old {
        return Err(ApiError::Conflict("plays.import_server_too_old"));
    }
    let current = state.db.play_import(member).await?;
    if current.is_some_and(|import| import.state.is_under_way()) {
        return Err(UNDER_WAY);
    }
    let sealer = state.credential_sealer().await?;
    let now = state.clock.now();
    state.play_login_limits.spend(member, now)?;
    let login = seal_play_login(
        &sealer,
        member,
        server.id,
        &base_url,
        username,
        &body.password,
    )
    .map_err(|err| {
        tracing::error!(error = %err, "sealing a login for an import failed");
        ApiError::Internal
    })?;
    drop(body);
    // A task of its own: leaving the page must not stop it half way. The
    // audit entry comes first, so that no login goes without one.
    tokio::spawn(async move {
        let details = json!({ "serviceId": server.id });
        common::audit_session(
            &state,
            &session,
            "plays.import_from_server",
            None,
            Some(details),
        )
        .await?;
        match state
            .db
            .request_server_import(member, server.id, &login, now)
            .await?
        {
            Offered::Stored { import, replaced } => {
                delete_upload(&state, replaced);
                enqueue(&state).await?;
                let info = PlayImportInfo::of(&state, *import).await?;
                Ok((StatusCode::ACCEPTED, Json(info)))
            }
            Offered::UnderWay => Err(UNDER_WAY),
            Offered::MemberInactive => Err(ApiError::Unauthenticated),
        }
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logins_are_limited_per_member_and_for_all_together() {
        let limits = PlayLoginLimits::default();
        let start = DateTime::UNIX_EPOCH + TimeDelta::days(20_000);
        let wait = |member, at| match limits.spend(member, at) {
            Err(ApiError::RateLimited { retry_after, .. }) => Some(retry_after),
            other => {
                other.unwrap();
                None
            }
        };
        for minute in 0..5 {
            assert_eq!(wait(1, start + TimeDelta::minutes(minute)), None);
        }
        let later = start + TimeDelta::minutes(10);
        assert_eq!(wait(1, later), Some(50 * 60));
        for login in 0..15 {
            assert_eq!(wait(2 + login / 5, later), None);
        }
        assert_eq!(wait(9, later), Some(50 * 60));
        // Refused ones do not count, so the hour is over when it is over.
        let over = start + LIMIT_WINDOW;
        assert_eq!(wait(1, over), None);
        assert_eq!(wait(1, over), Some(60));
        // A clock set back blocks nobody.
        assert_eq!(wait(1, start - TimeDelta::hours(2)), None);
    }
}
