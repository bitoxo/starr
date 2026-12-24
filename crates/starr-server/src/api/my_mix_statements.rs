//! What a member says about artists in their mixes:
//! `/api/v1/me/mixes/statements`. "Not this artist" and "that was a phase",
//! stated at a track of a mix, listed and taken back.
//!
//! Only for the member, like the mixes themselves ([`super::my_mixes`]): an
//! admin session is refused. Nothing of it is in the audit log.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use starr_core::jobs::Trigger;
use starr_db::mix_statements::{MixStatement, StatementKind};
use starr_db::mixes::StoredEdition;
use starr_mix::{Artist, ArtistKey};
use starr_worker::mixes;
use utoipa::ToSchema;

use super::error::{ApiError, ErrorBody};
use crate::AppState;
use crate::auth::MemberSession;

/// What a member says about an artist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MixStatementKind {
    /// In none of my mixes, whoever else is credited, until I take it back.
    /// Their tracks go from the current mixes at once.
    NotThisArtist,
    /// What I played of them up to now does not count for my mixes; what I
    /// play from now on does. Counts from the next edition of each mix.
    Phase,
}

impl From<StatementKind> for MixStatementKind {
    fn from(kind: StatementKind) -> Self {
        match kind {
            StatementKind::NotArtist => Self::NotThisArtist,
            StatementKind::Phase => Self::Phase,
        }
    }
}

impl From<MixStatementKind> for StatementKind {
    fn from(kind: MixStatementKind) -> Self {
        match kind {
            MixStatementKind::NotThisArtist => Self::NotArtist,
            MixStatementKind::Phase => Self::Phase,
        }
    }
}

/// An artist credited on a track of a mix.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MixArtist {
    /// Stands for the artist, on every track and in every mix. Not an ID of
    /// any catalog.
    id: String,
    name: String,
}

impl MixArtist {
    fn new(key: &str, name: String) -> Self {
        // Shorter than the whole hash, and long enough for one library.
        let hash = Sha256::digest(key);
        Self {
            id: URL_SAFE_NO_PAD.encode(&hash[..12]),
            name,
        }
    }
}

/// Everyone credited on each of an edition's tracks, by `track.id`.
pub(super) async fn credited(
    state: &AppState,
    service_id: i64,
    edition: &StoredEdition,
) -> Result<HashMap<i64, Vec<(MixArtist, String)>>, ApiError> {
    let artists = mixes::artists(&state.db, service_id, edition)
        .await
        .map_err(|err| {
            tracing::error!(error = %err, "the artists of a mix could not be read");
            ApiError::Internal
        })?;
    let named = |artist: Artist| {
        let key = json(&artist.key)?;
        Ok((MixArtist::new(&key, artist.name), key))
    };
    artists
        .into_iter()
        .map(|(track, artists)| {
            let artists: Result<_, ApiError> = artists.into_iter().map(named).collect();
            Ok((track, artists?))
        })
        .collect()
}

fn json(key: &ArtistKey) -> Result<String, ApiError> {
    serde_json::to_string(key).map_err(|err| {
        tracing::error!(error = %err, "an artist could not be written as JSON");
        ApiError::Internal
    })
}

/// Something the member said.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyMixStatement {
    id: i64,
    kind: MixStatementKind,
    artist: MixArtist,
    stated_at: DateTime<Utc>,
}

impl From<MixStatement> for MyMixStatement {
    fn from(statement: MixStatement) -> Self {
        Self {
            id: statement.id,
            kind: statement.kind.into(),
            artist: MixArtist::new(&statement.artist, statement.artist_name),
            stated_at: statement.stated_at,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StateAboutArtist {
    kind: MixStatementKind,
    /// `id` of a track in one of the member's mixes.
    track: i64,
    /// `id` of one of the track's `artists`; needed only if there are
    /// several.
    artist: Option<String>,
}

/// What the member said about artists in their mixes and did not take back,
/// the latest first.
#[utoipa::path(get, path = "/api/v1/me/mixes/statements", tag = "me",
    responses(
        (status = 200, body = Vec<MyMixStatement>),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn list_mix_statements(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<Vec<MyMixStatement>>, ApiError> {
    let said = state.db.mix_statements(session.subject.id).await?;
    Ok(Json(said.into_iter().map(Into::into).collect()))
}

/// Say something about an artist of a track in one of the member's mixes.
/// The history, the insights and the follows stay as they are.
///
/// `notThisArtist` takes the artist's tracks from the current mixes at once,
/// in the background and without filling up; a mix with hardly anything left,
/// or around that artist, is made anew. `phase` counts from the next edition;
/// said again, it lasted until now.
#[utoipa::path(post, path = "/api/v1/me/mixes/statements", tag = "me",
    request_body = StateAboutArtist,
    responses(
        (status = 201, body = MyMixStatement),
        (status = 200, body = MyMixStatement, description = "Said before"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 404, description = "`mixes.track_not_found`: no mix of the member has this track", body = ErrorBody),
        (status = 422, description = "`mixes.artist_unclear`: `artist` is missing though the track has several, is none of them, or the track names nobody", body = ErrorBody),
    ))]
pub async fn state_about_artist(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Json(body): Json<StateAboutArtist>,
) -> Result<(StatusCode, Json<MyMixStatement>), ApiError> {
    let member = session.subject.id;
    let Some((edition, service_id)) = state.db.mix_edition_with(member, body.track).await? else {
        return Err(ApiError::NotFound("mixes.track_not_found"));
    };
    let mut credited = credited(&state, service_id, &edition).await?;
    let mut artists = credited.remove(&body.track).unwrap_or_default();
    match &body.artist {
        Some(id) => artists.retain(|(artist, _)| artist.id == *id),
        None if artists.len() > 1 => artists.clear(),
        None => {}
    }
    let Some((artist, key)) = artists.pop() else {
        return Err(ApiError::Validation("mixes.artist_unclear"));
    };
    let kind = body.kind.into();
    let (statement, is_new) = state
        .db
        .state_about_artist(member, kind, &key, &artist.name, state.clock.now())
        .await?;
    if is_new {
        settle(&state, member, kind).await?;
    }
    let status = if is_new {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(statement.into())))
}

/// Take a statement back. A mix that lost tracks to it, or was made anew,
/// is as it was before, in the background, unless its next edition has come
/// since. All else counts from the next edition.
#[utoipa::path(delete, path = "/api/v1/me/mixes/statements/{id}", tag = "me",
    params(("id" = i64, Path, description = "The statement's `id`")),
    responses(
        (status = 204, description = "Taken back"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 404, description = "`mixes.statement_not_found`", body = ErrorBody),
    ))]
pub async fn take_back_mix_statement(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let member = session.subject.id;
    let taken = state
        .db
        .take_back_statement(member, id, state.clock.now())
        .await?;
    let Some(kind) = taken else {
        return Err(ApiError::NotFound("mixes.statement_not_found"));
    };
    settle(&state, member, kind).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Have the current mixes brought in line, if the statement is about them,
/// and mixes are on.
async fn settle(state: &AppState, member: i64, kind: StatementKind) -> Result<(), ApiError> {
    if kind == StatementKind::NotArtist && state.db.mix_setting(member).await?.is_some() {
        mixes::enqueue(&state.db, member, Trigger::Manual).await?;
        state.wake.notify_one();
    }
    Ok(())
}
