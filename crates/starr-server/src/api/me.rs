//! Member self-service: `/api/v1/me` (profile), `/me/password`, `/me/sessions`,
//! `/me/quotas`, `/me/apps`, `/me/welcome`.

use std::collections::BTreeSet;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum_extra::extract::cookie::CookieJar;
use chrono::{DateTime, Utc};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use serde_json::json;
use starr_core::auth::SubjectKind;
use starr_core::jobs::Trigger;
use starr_core::library::ItemKind;
use starr_core::members::Category;
use starr_worker::apps::App;
use utoipa::ToSchema;

use super::common::{
    self, AppDto, CategoryDto, EntitlementDto, OwnUserIds, RequestModeDto, SessionDto, to_dtos,
};
use super::error::{ApiError, ErrorBody};
use crate::AppState;
use crate::auth::{Client, CookieScheme, MemberSession, Session, end_session};

/// The member's own profile.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    username: String,
    display_name: String,
    email: Option<String>,
    /// UI language code (`en` unless chosen).
    language: String,
    /// What the member may request, one entry per category that has
    /// requests (podcasts and audiobooks have none yet). Read-only here.
    entitlements: Vec<EntitlementDto>,
    /// Trailers play in the detail view, in `YouTube`'s player: starting
    /// one contacts `YouTube` and Google. An admin's choice.
    trailers_play_here: bool,
}

/// Fields a member may change; absent fields stay as they are. Unknown
/// fields (e.g. entitlements) are rejected.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateProfileRequest {
    /// Empty resets it to the username.
    display_name: Option<String>,
    /// UI language code; one of the languages the web UI ships.
    language: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChangePasswordRequest {
    #[schema(value_type = String, format = Password)]
    pub(super) current_password: SecretString,
    #[schema(value_type = String, format = Password)]
    pub(super) new_password: SecretString,
}

/// The member's allowance: one entry per category they may request in
/// that has a quota. Unlimited categories are left out.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyQuotas {
    quotas: Vec<MyQuota>,
}

/// The member's quota in one category and how much of it is used.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyQuota {
    category: CategoryDto,
    /// New units (movies, seasons, albums, scenes, podcasts) per `days`.
    limit: u16,
    days: u16,
    /// Counted units in the window ending now; may exceed `limit` when an
    /// admin approved requests over it.
    used: usize,
    /// When one more unit fits again; absent while one fits now.
    next_free_at: Option<DateTime<Utc>>,
    /// With `approval` every request waits for an admin anyway: the quota
    /// is information only.
    request_mode: RequestModeDto,
}

async fn profile(state: &AppState, session: &Session) -> Result<Profile, ApiError> {
    let member = state
        .db
        .get_member(session.subject.id)
        .await?
        .ok_or(ApiError::Unauthenticated)?;
    // The private category is named only through the gate.
    let adult = super::privacy::adult_open(state, session).await?;
    let language = state
        .db
        .ui_language(SubjectKind::Member, member.id)
        .await?
        .unwrap_or_else(|| common::DEFAULT_UI_LANGUAGE.to_owned());
    let entitlements = state
        .db
        .entitlements(member.id)
        .await?
        .into_iter()
        .filter(|e| {
            starr_core::categories::category_visible(e.category, adult)
                && starr_core::categories::has_request_flow(e.category)
        })
        .collect();
    Ok(Profile {
        entitlements: to_dtos(entitlements),
        username: member.username,
        display_name: member.display_name,
        email: member.email,
        language,
        trailers_play_here: state.trailers.is_on(&state.db).await,
    })
}

/// The logged-in member's profile.
#[utoipa::path(get, path = "/api/v1/me", tag = "me",
    responses(
        (status = 200, body = Profile),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn get_profile(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<Profile>, ApiError> {
    Ok(Json(profile(&state, &session).await?))
}

/// The logged-in member's request quotas: per category they may request in
/// (switched on for them and for the instance) and that has a quota (their own or the category default), the limit,
/// how much of it they used and when the next unit is free. Over the quota
/// a request waits for an admin; it is never refused. The private category
/// appears only through the privacy gate.
#[utoipa::path(get, path = "/api/v1/me/quotas", tag = "me",
    responses(
        (status = 200, body = MyQuotas),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn get_quotas(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<MyQuotas>, ApiError> {
    let adult = super::privacy::adult_open(&state, &session).await?;
    let now = state.clock.now();
    let mut quotas = Vec::new();
    for entitlement in state.db.entitlements(session.subject.id).await? {
        let category = entitlement.category;
        if !entitlement.enabled
            || !starr_core::categories::has_request_flow(category)
            || !starr_core::categories::category_visible(category, adult)
            || !state.db.category_state(category).await?.enabled
        {
            continue;
        }
        let usage = state
            .db
            .quota_usage(session.subject.id, category, now)
            .await?;
        let Some(quota) = usage.quota else { continue };
        quotas.push(MyQuota {
            category: category.into(),
            limit: quota.limit(),
            days: quota.days(),
            used: usage.used,
            next_free_at: usage.next_free_at,
            request_mode: entitlement.request_mode.into(),
        });
    }
    Ok(Json(MyQuotas { quotas }))
}

/// The apps "open in" can lead to for the member.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyApps {
    /// In the order they are offered.
    apps: Vec<AppDto>,
}

/// The apps the logged-in member could open titles in: those that work with
/// a service with a public URL in a category they may use. An app whose
/// links name the member's user on the service needs a linked account there.
/// The private category offers none. Which app a device uses is its own
/// choice and not stored here.
#[utoipa::path(get, path = "/api/v1/me/apps", tag = "me",
    responses(
        (status = 200, body = MyApps),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn get_apps(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<MyApps>, ApiError> {
    let member_id = session.subject.id;
    let users = OwnUserIds::load(&state, member_id).await?;
    let entitlements = state.db.entitlements(member_id).await?;
    let mut offered = BTreeSet::new();
    for instance in state.db.open_in_instances().await? {
        let kind = match instance.category {
            Category::Movies => ItemKind::Movie,
            Category::Series => ItemKind::Series,
            Category::Music => ItemKind::Album,
            Category::Podcasts | Category::Audiobooks | Category::Adult => continue,
        };
        let entitled = entitlements
            .iter()
            .any(|e| e.category == instance.category && e.enabled);
        if !entitled || !state.db.category_state(instance.category).await?.enabled {
            continue;
        }
        let has_account = users.on(instance.service_instance_id).is_some();
        offered.extend(App::ALL.into_iter().filter(|app| {
            app.serves(&instance.adapter_type, kind) && (has_account || !app.needs_account())
        }));
    }
    Ok(Json(MyApps {
        apps: offered.into_iter().map(Into::into).collect(),
    }))
}

/// Change the display name and/or the UI language.
#[utoipa::path(patch, path = "/api/v1/me", tag = "me",
    request_body = UpdateProfileRequest,
    responses(
        (status = 200, body = Profile),
        (status = 422, description = "`validation.display_name_invalid`, `validation.language`, unknown fields", body = ErrorBody),
    ))]
pub async fn update_profile(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Json(body): Json<UpdateProfileRequest>,
) -> Result<Json<Profile>, ApiError> {
    // Validate everything before changing anything.
    let name = body
        .display_name
        .as_deref()
        .map(|name| common::display_name(Some(name), &session.subject.username))
        .transpose()?;
    let language = body
        .language
        .as_deref()
        .map(common::ui_language)
        .transpose()?;
    if name.is_none() && language.is_none() {
        // Nothing to change, nothing to audit.
        return Ok(Json(profile(&state, &session).await?));
    }
    if let Some(name) = name {
        state
            .db
            .set_member_display_name(session.subject.id, &name)
            .await?;
    }
    if let Some(language) = language
        && !state
            .db
            .set_ui_language(SubjectKind::Member, session.subject.id, language)
            .await?
    {
        return Err(ApiError::Unauthenticated);
    }
    if language.is_some() && state.db.mix_setting(session.subject.id).await?.is_some() {
        // The playlists of their mixes are named in it.
        starr_worker::playlists::enqueue(&state.db, Trigger::Manual).await?;
        state.wake.notify_one();
    }
    common::audit_session(&state, &session, "member.profile_updated", None, None).await?;
    Ok(Json(profile(&state, &session).await?))
}

/// Dismiss the welcome for new members, on every device and for good
/// (`welcome` of `GET /api/v1/auth/me`). Dismissing it again changes nothing.
#[utoipa::path(delete, path = "/api/v1/me/welcome", tag = "me",
    responses(
        (status = 204, description = "The welcome is gone"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn dismiss_welcome(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    state.db.dismiss_welcome(session.subject.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Change the password. Requires the current one; ends all other sessions.
/// Wrong current passwords count against the login throttle. Accounts in
/// services that use the Starr password get the new one (signs out their
/// devices); see `GET /api/v1/me/services`.
#[utoipa::path(post, path = "/api/v1/me/password", tag = "me",
    request_body = ChangePasswordRequest,
    responses(
        (status = 204, description = "Password changed; other sessions ended"),
        (status = 422, description = "`auth.current_password_invalid`, `auth.password_too_short`, `auth.password_too_long`", body = ErrorBody),
        (status = 429, description = "`auth.too_many_attempts`", body = ErrorBody),
    ))]
pub async fn change_password(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    client: Client,
    Json(body): Json<ChangePasswordRequest>,
) -> Result<StatusCode, ApiError> {
    let hash = state.db.member_password_hash(session.subject.id).await?;
    if !common::verify_password(
        &state,
        &client,
        &session.subject.username,
        hash,
        body.current_password,
    )
    .await?
    {
        return Err(ApiError::Validation("auth.current_password_invalid"));
    }

    common::new_password(&body.new_password)?;
    let (new_hash, password) = common::hash_keeping(&state, body.new_password).await?;
    let generation = state
        .db
        .change_member_password(session.subject.id, &new_hash, &session.token_hash)
        .await?;
    super::my_services::offer_after_set(&state, session.subject.id, generation, &password).await;
    drop(password);
    common::audit_session(
        &state,
        &session,
        "member.password_changed",
        None,
        Some(json!({ "ip": client.ip })),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Where the member is logged in, most recently used first.
#[utoipa::path(get, path = "/api/v1/me/sessions", tag = "me",
    responses((status = 200, body = Vec<SessionDto>)))]
pub async fn list_sessions(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<Vec<SessionDto>>, ApiError> {
    let sessions = state
        .db
        .subject_sessions(SubjectKind::Member, session.subject.id)
        .await?;
    Ok(Json(
        sessions
            .into_iter()
            .map(|s| SessionDto::new(s, &session.token_hash))
            .collect(),
    ))
}

/// End one of the member's sessions.
#[utoipa::path(delete, path = "/api/v1/me/sessions/{id}", tag = "me",
    params(("id" = i64, Path)),
    responses(
        (status = 204, description = "Session ended"),
        (status = 404, description = "`session.not_found`", body = ErrorBody),
    ))]
pub async fn revoke_session(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    if !state
        .db
        .delete_subject_session(SubjectKind::Member, session.subject.id, id)
        .await?
    {
        return Err(ApiError::NotFound("session.not_found"));
    }
    common::audit_session(&state, &session, "member.session_revoked", None, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Log out everywhere: ends all of the member's sessions, this one included,
/// and clears the session cookie.
#[utoipa::path(delete, path = "/api/v1/me/sessions", tag = "me",
    responses((status = 204, description = "All sessions ended; session cookie cleared")))]
pub async fn revoke_all_sessions(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Result<(StatusCode, CookieJar), ApiError> {
    state
        .db
        .delete_subject_sessions(SubjectKind::Member, session.subject.id)
        .await?;
    common::audit_session(&state, &session, "member.logged_out_everywhere", None, None).await?;
    let scheme = CookieScheme::for_request(&headers, state.settings.behind_proxy);
    let (jar, _) = end_session(&state, jar, &headers, scheme).await?;
    Ok((StatusCode::NO_CONTENT, jar))
}
