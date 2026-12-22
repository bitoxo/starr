//! A member's own mixes: `/api/v1/me/mixes` (turn on and off, how they
//! stand), `/me/mixes/{family}` (one kind) and the `/cover` of one of its
//! mixes. The worker builds them
//! (`mixes.build`) and keeps them as playlists in the member's account on
//! the music server (`playlists.write`).
//!
//! Only for the member, like their plays ([`super::my_plays`]): an admin
//! session is refused, and the audit log says that mixes were turned on or
//! off, never what is in them.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use starr_core::auth::SubjectKind;
use starr_core::jobs::Trigger;
use starr_core::language::Language;
use starr_db::DbError;
use starr_db::mixes::{MixSetting, MixView, TargetState, TurnedOn};
use starr_mix::{Family, MIN_ARTISTS, MIN_PLAYS};
use starr_worker::mixes::{self, Shortage};
use starr_worker::{mix_covers, playlists};
use utoipa::ToSchema;

use super::common;
use super::error::{ApiError, ErrorBody};
use super::images::not_modified;
use super::my_listening::time_zone;
use crate::AppState;
use crate::auth::MemberSession;

/// Whether Starr can keep mixes for the member.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MixAvailability {
    Available,
    /// The member does not have music in Starr.
    NoMusic,
    /// No connected music server that Starr can keep playlists on.
    NoServer,
    /// The member has no account there that Starr knows of.
    NoAccount,
}

/// A kind of mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MixFamily {
    /// What they keep playing at the moment.
    OnRepeat,
    /// What they played in an earlier time.
    BackThen,
    /// What they play at this time of the day.
    YourDay,
    /// Up to five, one for each corner of their taste, new every day. Each
    /// has its own `slot`; they are turned on and off together.
    YourMixes,
    /// Songs in the library they never played, another selection every week.
    NeverHeard,
    /// An artist they play a lot and those they play beside them, another
    /// artist every week.
    AroundArtist,
}

impl From<Family> for MixFamily {
    fn from(family: Family) -> Self {
        match family {
            Family::OnRepeat => Self::OnRepeat,
            Family::BackThen => Self::BackThen,
            Family::YourDay => Self::YourDay,
            Family::YourMix(_) => Self::YourMixes,
            Family::NeverHeard => Self::NeverHeard,
            Family::AroundArtist => Self::AroundArtist,
        }
    }
}

impl MixFamily {
    /// Its mixes as the engine and the database know them.
    fn families(self) -> Vec<Family> {
        Family::ALL
            .into_iter()
            .filter(|family| Self::from(*family) == self)
            .collect()
    }
}

/// The slot of a family's mix: `None` of a kind that has one.
fn slot_of(family: Family) -> Option<u8> {
    match family {
        Family::YourMix(slot) => Some(slot.number()),
        Family::OnRepeat
        | Family::BackThen
        | Family::YourDay
        | Family::NeverHeard
        | Family::AroundArtist => None,
    }
}

/// How a mix stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MixState {
    Off,
    /// On; the playlist is still to come.
    Waiting,
    /// The playlist is in the member's account.
    InApp,
    /// On, but there is too little to make one of: see `shortage`.
    TooLittle,
    /// The member changed the playlist, so it is theirs. The mix is off.
    LetGo,
    /// The member deleted the playlist. The mix is off.
    Deleted,
    /// Off; the playlist is still to be removed.
    Removing,
}

/// What is missing for a mix. Either the first two or the last two are set.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MixShortage {
    /// What the member heard of the tracks in the library.
    plays: Option<MixFigure>,
    artists: Option<MixFigure>,
    /// Tracks that fit this mix.
    tracks: Option<MixFigure>,
}

#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MixFigure {
    found: usize,
    needed: usize,
}

impl From<Shortage> for MixShortage {
    fn from(shortage: Shortage) -> Self {
        let figure = |found, needed| Some(MixFigure { found, needed });
        match shortage {
            Shortage::Heard { plays, artists } => Self {
                plays: figure(plays, MIN_PLAYS),
                artists: figure(artists, MIN_ARTISTS),
                tracks: None,
            },
            Shortage::Tracks { found, needed } => Self {
                plays: None,
                artists: None,
                tracks: figure(found, needed),
            },
        }
    }
}

/// One of the member's mixes.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyMix {
    family: MixFamily,
    /// Which of the kind's mixes, from 1, for a kind that has several (Your
    /// mixes); `null` for the others. A mix keeps its slot, and so its
    /// playlist, from day to day.
    slot: Option<u8>,
    /// The member's choice; it counts while mixes are on.
    enabled: bool,
    state: MixState,
    /// The title in the member's language; it says what the mix is about. Of
    /// a playlist the member changed or deleted, the one Starr gave it.
    title: Option<String>,
    /// When the mix in the app was put together.
    built_at: Option<DateTime<Utc>>,
    /// Tracks of the playlist.
    tracks: Option<u32>,
    shortage: Option<MixShortage>,
    /// Of a mix in the app: another value stands for another cover, see
    /// `GET /api/v1/me/mixes/{family}/cover` (with `slot` where there is one).
    cover_version: Option<String>,
    /// The music server could not be reached or is not to be written to at
    /// the moment; Starr tries again by itself.
    delayed: bool,
}

/// Names no title: what a member listens to stays out of logs.
impl std::fmt::Debug for MyMix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MyMix(..)")
    }
}

/// The member's mixes.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyMixes {
    availability: MixAvailability,
    on: bool,
    /// Since when they are on.
    since: Option<DateTime<Utc>>,
    /// The IANA time zone their days and weeks follow.
    time_zone: Option<String>,
    /// All kinds, in the order to show them; a kind with several mixes once
    /// for each slot, in order.
    mixes: Vec<MyMix>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MixTimeZone {
    /// IANA name of the browser's time zone, e.g. `Europe/Vienna`.
    time_zone: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetMix {
    enabled: bool,
}

#[derive(Debug, Deserialize)]
pub struct CoverQuery {
    slot: Option<u8>,
}

async fn availability(state: &AppState, member: i64) -> Result<MixAvailability, DbError> {
    let db = &state.db;
    Ok(if !mixes::may_have_music(db, member).await? {
        MixAvailability::NoMusic
    } else if mixes::services(db).await?.is_empty() {
        MixAvailability::NoServer
    } else if mixes::accounts(db, member).await?.is_empty() {
        MixAvailability::NoAccount
    } else {
        MixAvailability::Available
    })
}

/// A member's mixes as stored.
struct Stored {
    setting: Option<MixSetting>,
    families: Vec<String>,
    views: Vec<MixView>,
    language: Language,
}

impl Stored {
    async fn of(state: &AppState, member: i64) -> Result<Self, DbError> {
        let db = &state.db;
        let language = db.ui_language(SubjectKind::Member, member).await?;
        Ok(Self {
            setting: db.mix_setting(member).await?,
            families: db.mix_families(member).await?,
            views: db.mix_views(member).await?,
            language: Language::or_default(language.as_deref()),
        })
    }

    /// How the mix stands and where; with accounts on several servers, in
    /// the one where it is furthest along.
    fn mix(&self, family: Family) -> (MyMix, Option<&MixView>) {
        let enabled = self.families.iter().any(|name| name == family.as_str());
        let on = self.setting.is_some() && enabled;
        let best = self
            .views
            .iter()
            .filter(|view| view.family == family.as_str())
            .map(|view| (my_mix(family, enabled, on, view, self.language), Some(view)))
            .min_by_key(|(mix, _)| rank(mix.state));
        best.unwrap_or_else(|| {
            let mix = MyMix {
                family: family.into(),
                slot: slot_of(family),
                enabled,
                state: if on { MixState::Waiting } else { MixState::Off },
                title: None,
                built_at: None,
                tracks: None,
                shortage: None,
                cover_version: None,
                delayed: false,
            };
            (mix, None)
        })
    }
}

async fn my_mixes(state: &AppState, member: i64) -> Result<MyMixes, ApiError> {
    let stored = Stored::of(state, member).await?;
    let setting = stored.setting.as_ref();
    Ok(MyMixes {
        availability: availability(state, member).await?,
        on: setting.is_some(),
        since: setting.map(|setting| setting.since),
        time_zone: setting.map(|setting| setting.time_zone.clone()),
        mixes: Family::ALL.map(|family| stored.mix(family).0).into(),
    })
}

const fn rank(state: MixState) -> u8 {
    match state {
        MixState::InApp => 0,
        MixState::Removing => 1,
        MixState::Waiting => 2,
        MixState::TooLittle => 3,
        MixState::LetGo => 4,
        MixState::Deleted => 5,
        MixState::Off => 6,
    }
}

fn my_mix(family: Family, enabled: bool, on: bool, view: &MixView, language: Language) -> MyMix {
    let shortage: Option<Shortage> = view
        .shortage
        .as_deref()
        .and_then(|shortage| serde_json::from_str(shortage).ok());
    let state = match view.state {
        TargetState::LetGo => MixState::LetGo,
        TargetState::Deleted => MixState::Deleted,
        TargetState::Kept if !on => {
            if view.in_app {
                MixState::Removing
            } else {
                MixState::Off
            }
        }
        TargetState::Kept if shortage.is_some() => MixState::TooLittle,
        TargetState::Kept if view.in_app => MixState::InApp,
        TargetState::Kept => MixState::Waiting,
    };
    let in_app = state == MixState::InApp;
    let edition = view.edition.as_ref().filter(|_| in_app);
    let about = edition.and_then(mixes::about);
    let title = match state {
        MixState::LetGo | MixState::Deleted | MixState::Removing => view.written_name.clone(),
        MixState::InApp => about
            .as_ref()
            .map(|about| about.title(language))
            .or_else(|| view.written_name.clone()),
        MixState::Off | MixState::Waiting | MixState::TooLittle => None,
    };
    MyMix {
        family: family.into(),
        slot: slot_of(family),
        enabled,
        state,
        title,
        built_at: edition.map(|edition| edition.built_at),
        tracks: view.written_tracks.filter(|_| in_app),
        shortage: shortage
            .filter(|_| state == MixState::TooLittle)
            .map(Into::into),
        cover_version: edition.filter(|_| about.is_some()).map(|edition| {
            let built_at = edition.built_at.timestamp_millis();
            format!("{built_at}-{}", language.code())
        }),
        delayed: view.trouble.as_deref().is_some_and(playlists::is_held_up)
            && matches!(state, MixState::Waiting | MixState::Removing),
    }
}

/// The logged-in member's mixes: whether Starr can keep any for them, what
/// they turned on, and how each one stands.
#[utoipa::path(get, path = "/api/v1/me/mixes", tag = "me",
    responses(
        (status = 200, body = MyMixes),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn get_my_mixes(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<MyMixes>, ApiError> {
    Ok(Json(my_mixes(&state, session.subject.id).await?))
}

/// The cover of one of the member's mixes, drawn on request in their
/// language. The playlist in their app gets the same one, if the music
/// server takes covers.
#[utoipa::path(get, path = "/api/v1/me/mixes/{family}/cover", tag = "me",
    params(
        ("family" = MixFamily, Path, description = "Which kind of mix"),
        ("slot" = Option<u8>, Query, description = "Which of the kind's mixes, for a kind that has several (`yourMixes`); without it, the first"),
        ("v" = Option<String>, Query, description = "`coverVersion` of the mix. It changes nothing in the answer; with it, a page loads a new cover at once"),
    ),
    responses(
        (status = 200, description = "PNG, 1000 × 1000 px; for this member's browser only (`Cache-Control: private, no-cache`, with an `ETag`)", content_type = "image/png"),
        (status = 304, description = "The browser's copy is current"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 404, description = "`mixes.cover_not_found`: the mix is not in the member's app", body = ErrorBody),
    ))]
pub async fn get_mix_cover(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(family): Path<MixFamily>,
    Query(query): Query<CoverQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let families = family.families();
    let family = match query.slot {
        None => families.first().copied(),
        Some(slot) => families
            .into_iter()
            .find(|family| slot_of(*family) == Some(slot)),
    };
    let Some(family) = family else {
        return Err(ApiError::NotFound("mixes.cover_not_found"));
    };
    let stored = Stored::of(&state, session.subject.id).await?;
    let (mix, view) = stored.mix(family);
    let edition = view.and_then(|view| view.edition.as_ref());
    let Some(edition) = edition.filter(|_| mix.cover_version.is_some()) else {
        return Err(ApiError::NotFound("mixes.cover_not_found"));
    };
    let image = match mix_covers::of_edition(edition, stored.language).await {
        Ok(Some(image)) => image,
        Ok(None) => return Err(ApiError::NotFound("mixes.cover_not_found")),
        Err(err) => {
            tracing::error!(error = %err, "a cover could not be drawn");
            return Err(ApiError::Internal);
        }
    };
    let etag = format!("\"{}\"", URL_SAFE_NO_PAD.encode(Sha256::digest(&image)));
    let mut res = if not_modified(&headers, &etag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        ([(header::CONTENT_TYPE, "image/png")], image).into_response()
    };
    let headers = res.headers_mut();
    // Asked for anew each time: the next person at this browser may be
    // another one.
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-cache"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Ok(etag) = HeaderValue::from_str(&etag) {
        headers.insert(header::ETAG, etag);
    }
    Ok(res)
}

/// Turn mixes on: Starr builds them regularly and keeps them as private
/// playlists in the member's account on the music server. While they are on,
/// this only notes the time zone.
#[utoipa::path(put, path = "/api/v1/me/mixes", tag = "me",
    request_body = MixTimeZone,
    responses(
        (status = 200, body = MyMixes),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 409, description = "`mixes.unavailable`: see `availability`", body = ErrorBody),
        (status = 422, description = "`validation.time_zone`", body = ErrorBody),
    ))]
pub async fn turn_mixes_on(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Json(body): Json<MixTimeZone>,
) -> Result<Json<MyMixes>, ApiError> {
    let member = session.subject.id;
    time_zone(&body.time_zone)?;
    if state.db.mix_setting(member).await?.is_none()
        && availability(&state, member).await? != MixAvailability::Available
    {
        return Err(ApiError::Conflict("mixes.unavailable"));
    }
    let families = Family::ALL.map(Family::as_str);
    let turned = state
        .db
        .turn_mixes_on(member, &body.time_zone, &families, state.clock.now())
        .await?;
    if turned == TurnedOn::Now {
        common::audit_session(&state, &session, "mixes.on", None, None).await?;
    }
    if turned != TurnedOn::Unchanged {
        mixes::enqueue(&state.db, member, Trigger::Manual).await?;
        state.wake.notify_one();
    }
    Ok(Json(my_mixes(&state, member).await?))
}

/// Note the time zone of the member's browser, so that days and weeks stay
/// theirs. Changes nothing while mixes are off.
#[utoipa::path(patch, path = "/api/v1/me/mixes", tag = "me",
    request_body = MixTimeZone,
    responses(
        (status = 200, body = MyMixes),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 422, description = "`validation.time_zone`", body = ErrorBody),
    ))]
pub async fn set_mix_time_zone(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Json(body): Json<MixTimeZone>,
) -> Result<Json<MyMixes>, ApiError> {
    let member = session.subject.id;
    time_zone(&body.time_zone)?;
    let now = state.clock.now();
    if state
        .db
        .set_mix_time_zone(member, &body.time_zone, now)
        .await?
    {
        mixes::enqueue(&state.db, member, Trigger::Manual).await?;
        state.wake.notify_one();
    }
    Ok(Json(my_mixes(&state, member).await?))
}

/// Turn mixes off. Starr removes its playlists, except those the member
/// changed: right away, or as soon as the music server can be written to.
/// Turning them off again changes nothing.
#[utoipa::path(delete, path = "/api/v1/me/mixes", tag = "me",
    responses(
        (status = 200, body = MyMixes),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn turn_mixes_off(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<MyMixes>, ApiError> {
    let member = session.subject.id;
    if state.db.turn_mixes_off(member, state.clock.now()).await? {
        common::audit_session(&state, &session, "mixes.off", None, None).await?;
        playlists::enqueue(&state.db, Trigger::Manual).await?;
        state.wake.notify_one();
    }
    Ok(Json(my_mixes(&state, member).await?))
}

/// Turn one kind of mix on or off, all of its mixes. Turned on, it also
/// starts anew where the member changed or deleted a playlist.
#[utoipa::path(put, path = "/api/v1/me/mixes/{family}", tag = "me",
    params(("family" = MixFamily, Path, description = "Which mix")),
    request_body = SetMix,
    responses(
        (status = 200, body = MyMixes),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 409, description = "`mixes.off`: turn mixes on first", body = ErrorBody),
    ))]
pub async fn set_mix(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(family): Path<MixFamily>,
    Json(body): Json<SetMix>,
) -> Result<Json<MyMixes>, ApiError> {
    let member = session.subject.id;
    let families: Vec<&str> = family.families().into_iter().map(Family::as_str).collect();
    let enabled = state.db.mix_families(member).await?;
    let changes = families
        .iter()
        .any(|family| enabled.iter().any(|name| name == family) != body.enabled);
    if !state
        .db
        .set_mix_family(member, &families, body.enabled, state.clock.now())
        .await?
    {
        return Err(ApiError::Conflict("mixes.off"));
    }
    if changes {
        common::audit_session(&state, &session, "mixes.changed", None, None).await?;
    }
    if body.enabled {
        mixes::enqueue(&state.db, member, Trigger::Manual).await?;
    } else {
        playlists::enqueue(&state.db, Trigger::Manual).await?;
    }
    state.wake.notify_one();
    Ok(Json(my_mixes(&state, member).await?))
}

/// The member's plays are deleted, and so are the mixes made of them.
pub(super) async fn end(state: &AppState, member: i64) -> Result<bool, DbError> {
    let was_on = state.db.delete_mixes(member, state.clock.now()).await?;
    playlists::enqueue(&state.db, Trigger::Manual).await?;
    state.wake.notify_one();
    Ok(was_on)
}
