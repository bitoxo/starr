//! Announcements: admins tell members something under
//! `/api/v1/admin/announcements`; the strip on member pages reads its one
//! under `/api/v1/me/announcement`. The bell lists them with everything
//! else (`notifications`).
//!
//! What an admin writes is text and stays text. Members only ever get the
//! words of announcements meant for them, never who wrote them, who else
//! got them or which were taken back.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use starr_core::announcements::{self as rules, Audience, KEPT_FOR, MAX_LINK};
use starr_db::announcements::{
    AnnouncementRecord, AnnouncementText, NewAnnouncement, PickedMember, Sending,
};
use url::Url;
use utoipa::ToSchema;

use super::common::{CategoryDto, audit_session};
use super::error::{ApiError, ErrorBody};
use super::notifications::enqueue_due;
use super::requests::RequestOwner;
use crate::AppState;
use crate::auth::{AdminSession, MemberSession};

const KEY_MAX_CHARS: usize = 100;

/// Who gets an announcement: active members, all of them or some.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
#[schema(as = AnnouncementAudience)]
pub enum AudienceDto {
    Everybody,
    /// Those who may use one of these categories, as long as it is on. The
    /// private category is refused.
    Categories {
        categories: Vec<CategoryDto>,
    },
    /// These members, by id.
    Members {
        members: Vec<i64>,
    },
}

impl AudienceDto {
    fn check(self) -> Result<Audience, ApiError> {
        match self {
            Self::Everybody => Audience::Everybody,
            Self::Categories { categories } => Audience::Categories {
                categories: categories.into_iter().map(Into::into).collect(),
            },
            Self::Members { members } => Audience::Members { members },
        }
        .check()
        .ok_or(ApiError::Validation("announcements.audience"))
    }
}

impl From<Audience> for AudienceDto {
    fn from(audience: Audience) -> Self {
        match audience {
            Audience::Everybody => Self::Everybody,
            Audience::Categories { categories } => Self::Categories {
                categories: categories.into_iter().map(Into::into).collect(),
            },
            Audience::Members { members } => Self::Members { members },
        }
    }
}

/// An announcement to send.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SendAnnouncement {
    /// Made up by the sender, one per announcement (1 to 100 characters):
    /// sending the same again with the same key sends nothing.
    key: String,
    /// One line, at most 80 characters.
    title: String,
    /// Plain text with line breaks, at most 1,000 characters.
    text: String,
    /// `http` or `https`, at most 2,000 characters.
    link: Option<String>,
    audience: AudienceDto,
    /// Also by email, to those who did not switch that off.
    #[serde(default)]
    by_email: bool,
    /// Until when member pages show it, at most 180 days from now; absent:
    /// until the member closes it. The bell keeps it either way.
    ends_at: Option<DateTime<Utc>>,
}

/// An announcement as sent.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Announcement {
    id: i64,
    title: String,
    text: String,
    link: Option<String>,
    audience: AudienceDto,
    /// The members of the audience, if it is picked ones; without those
    /// deleted since.
    members: Vec<RequestOwner>,
    by_email: bool,
    ends_at: Option<DateTime<Utc>>,
    /// How many members got it.
    recipients: i64,
    /// To how many of them an email was planned as well.
    emails: i64,
    /// The admin's username.
    sent_by: String,
    sent_at: DateTime<Utc>,
    taken_back_by: Option<String>,
    taken_back_at: Option<DateTime<Utc>>,
}

impl Announcement {
    fn new(record: AnnouncementRecord, picked: &HashMap<(i64, i64), PickedMember>) -> Self {
        let members = match &record.audience {
            Audience::Members { members } => members
                .iter()
                .filter_map(|id| picked.get(&(record.id, *id)))
                .map(|m| RequestOwner {
                    id: m.id,
                    username: m.username.clone(),
                    display_name: m.display_name.clone(),
                })
                .collect(),
            _ => Vec::new(),
        };
        let (taken_back_by, taken_back_at) = record.taken_back.map(|t| (t.by, t.at)).unzip();
        Self {
            id: record.id,
            title: record.title,
            text: record.text,
            link: record.link,
            audience: record.audience.into(),
            members,
            by_email: record.by_email,
            ends_at: record.ends_at,
            recipients: record.recipients,
            emails: record.emails,
            sent_by: record.sent_by,
            sent_at: record.sent_at,
            taken_back_by,
            taken_back_at,
        }
    }
}

/// How many an audience is right now.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnnouncementReach {
    recipients: i64,
    /// Those of them an email would go to.
    emails: i64,
    /// An email server is set up and switched on.
    email_available: bool,
    /// They do not all read Starr in the same language.
    several_languages: bool,
}

/// What a member reads.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AnnouncementText)]
pub struct AnnouncementTextDto {
    id: i64,
    pub(super) title: String,
    /// Plain text with line breaks.
    text: String,
    /// `http` or `https`.
    link: Option<String>,
}

impl From<AnnouncementText> for AnnouncementTextDto {
    fn from(a: AnnouncementText) -> Self {
        Self {
            id: a.id,
            title: a.title,
            text: a.text,
            link: a.link,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CurrentAnnouncement {
    announcement: Option<AnnouncementTextDto>,
}

/// The link an admin gave: a web address without a login in it, which
/// could make it look like another one.
fn link(typed: Option<&str>) -> Result<Option<String>, ApiError> {
    let Some(typed) = typed.map(str::trim).filter(|l| !l.is_empty()) else {
        return Ok(None);
    };
    Url::parse(typed)
        .ok()
        .filter(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.has_host()
                && url.username().is_empty()
                && url.password().is_none()
        })
        .map(String::from)
        .filter(|url| url.len() <= MAX_LINK)
        .map(Some)
        .ok_or(ApiError::Validation("announcements.link"))
}

/// Every announcement of the last 180 days, the newest first.
#[utoipa::path(get, path = "/api/v1/admin/announcements", tag = "announcements",
    responses(
        (status = 200, body = Vec<Announcement>),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn list_announcements(
    _admin: AdminSession,
    State(state): State<AppState>,
) -> Result<Json<Vec<Announcement>>, ApiError> {
    let picked = state.db.picked_members().await?;
    let records = state.db.announcements().await?;
    Ok(Json(
        records
            .into_iter()
            .map(|r| Announcement::new(r, &picked))
            .collect(),
    ))
}

/// How many members an audience has now. Sends nothing.
#[utoipa::path(post, path = "/api/v1/admin/announcements/reach", tag = "announcements",
    request_body = AudienceDto,
    responses(
        (status = 200, body = AnnouncementReach),
        (status = 422, description = "`announcements.audience` (nobody named, or the private category)", body = ErrorBody),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn announcement_reach(
    _admin: AdminSession,
    State(state): State<AppState>,
    Json(audience): Json<AudienceDto>,
) -> Result<Json<AnnouncementReach>, ApiError> {
    let reach = state.db.announcement_reach(&audience.check()?).await?;
    Ok(Json(AnnouncementReach {
        recipients: reach.recipients,
        emails: reach.emails,
        email_available: state.db.email_channel_enabled().await?,
        several_languages: reach.languages > 1,
    }))
}

/// Send an announcement to everybody its audience has now.
#[utoipa::path(post, path = "/api/v1/admin/announcements", tag = "announcements",
    request_body = SendAnnouncement,
    responses(
        (status = 201, description = "Sent", body = Announcement),
        (status = 200, description = "This key sent the same before; nothing was sent again", body = Announcement),
        (status = 409, description = "`announcements.already_sent` (this key sent another one), `announcements.nobody` (the audience has no active member), `announcements.no_email_server`", body = ErrorBody),
        (status = 422, description = "`announcements.key`, `announcements.title`, `announcements.text`, `announcements.link`, `announcements.audience`, `announcements.end`", body = ErrorBody),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn send_announcement(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Json(body): Json<SendAnnouncement>,
) -> Result<(StatusCode, Json<Announcement>), ApiError> {
    if !(1..=KEY_MAX_CHARS).contains(&body.key.chars().count()) {
        return Err(ApiError::Validation("announcements.key"));
    }
    let title = rules::title(&body.title).ok_or(ApiError::Validation("announcements.title"))?;
    let text = rules::text(&body.text).ok_or(ApiError::Validation("announcements.text"))?;
    let link = link(body.link.as_deref())?;
    let audience = body.audience.check()?;
    let now = state.clock.now();
    if body
        .ends_at
        .is_some_and(|end| end <= now || end > now + KEPT_FOR)
    {
        return Err(ApiError::Validation("announcements.end"));
    }
    let new = NewAnnouncement {
        key: &body.key,
        title: &title,
        text: &text,
        link: link.as_deref(),
        audience: &audience,
        by_email: body.by_email,
        ends_at: body.ends_at,
    };
    let by = &session.subject.username;
    let (status, record) = match state.db.send_announcement(&new, by, now).await? {
        Sending::Sent(record) => (StatusCode::CREATED, record),
        Sending::Already(record) => (StatusCode::OK, record),
        Sending::KeyUsed => return Err(ApiError::Conflict("announcements.already_sent")),
        Sending::Nobody => return Err(ApiError::Conflict("announcements.nobody")),
        Sending::NoEmailServer => {
            return Err(ApiError::Conflict("announcements.no_email_server"));
        }
    };
    if status == StatusCode::CREATED {
        let details = json!({
            "announcementId": record.id,
            "recipients": record.recipients,
            "emails": record.emails,
        });
        audit_session(&state, &session, "announcement.sent", None, Some(details)).await?;
        enqueue_due(&state).await?;
    }
    let picked = state.db.picked_members().await?;
    Ok((status, Json(Announcement::new(record, &picked))))
}

/// Take an announcement back: it goes from every member's pages and list,
/// and emails not sent yet are not sent. Taking it back again changes
/// nothing.
#[utoipa::path(post, path = "/api/v1/admin/announcements/{id}/take-back", tag = "announcements",
    params(("id" = i64, Path, description = "`Announcement.id`")),
    responses(
        (status = 200, body = Announcement),
        (status = 404, description = "`announcements.not_found`", body = ErrorBody),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn take_back_announcement(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Announcement>, ApiError> {
    let (record, changed) = state
        .db
        .take_back_announcement(id, &session.subject.username, state.clock.now())
        .await?
        .ok_or(ApiError::NotFound("announcements.not_found"))?;
    if changed {
        let details = json!({ "announcementId": id });
        audit_session(
            &state,
            &session,
            "announcement.taken_back",
            None,
            Some(details),
        )
        .await?;
    }
    let picked = state.db.picked_members().await?;
    Ok(Json(Announcement::new(record, &picked)))
}

/// The announcement on top of the member's pages: the newest that has not
/// ended, unless they closed it.
#[utoipa::path(get, path = "/api/v1/me/announcement", tag = "announcements",
    responses(
        (status = 200, body = CurrentAnnouncement),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn current_announcement(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<CurrentAnnouncement>, ApiError> {
    let announcement = state
        .db
        .current_announcement(session.subject.id, state.clock.now())
        .await?
        .map(Into::into);
    Ok(Json(CurrentAnnouncement { announcement }))
}

/// Close an announcement on top of the member's pages, on every device and
/// for good. It stays in the bell, read. Again changes nothing.
#[utoipa::path(put, path = "/api/v1/me/announcement/{id}/dismissed", tag = "announcements",
    params(("id" = i64, Path, description = "`AnnouncementText.id`")),
    responses(
        (status = 204),
        (status = 404, description = "`announcements.not_found` (none, or not for this member)", body = ErrorBody),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn dismiss_announcement(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    if state
        .db
        .dismiss_announcement(session.subject.id, id, state.clock.now())
        .await?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound("announcements.not_found"))
    }
}
