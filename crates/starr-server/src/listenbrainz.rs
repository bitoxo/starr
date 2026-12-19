//! The address a member's music server sends plays to, in the language of
//! `ListenBrainz`: `GET /listenbrainz/1/validate-token` and
//! `POST /listenbrainz/1/submit-listens`.
//!
//! Outside `/api/` because the protocol fixes the paths below the address,
//! and therefore outside the session and origin guards: nothing here reads
//! a cookie. Each request authenticates with a member's play token
//! (`Authorization: Token …`), which is good for adding plays to that
//! member's history and for nothing else. The body is not read before the
//! token is accepted.
//!
//! Errors have the protocol's shape (`{"code": 400, "error": "…"}`) and, like
//! the logs, never repeat what was sent.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequest, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use chrono::{DateTime, TimeDelta, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use starr_db::DbError;
use starr_db::plays::{Play, PlayTokenOwner, Recorded, Song};
use uuid::Uuid;

use crate::AppState;
use crate::auth::crypto::{TokenHash, hash_token};

/// The path of the address a member enters in their music server, which
/// appends `validate-token` and `submit-listens`.
pub const ADDRESS_PATH: &str = "/listenbrainz/1/";

/// A hundred listens with long names and many artists stay well below.
const MAX_BODY_BYTES: usize = 256 * 1024;

const MAX_LISTENS: usize = 100;

/// Longest artist, title or album in characters (classical works with all
/// their performers get long). A longer album counts as missing.
const MAX_TEXT_CHARS: usize = 500;

/// Longest list of single artists or their IDs. A longer one counts as
/// missing: a choir's members are no reason to lose the play.
const MAX_ARTISTS: usize = 100;

/// Longest list of single artists in characters, all names together.
const MAX_ARTIST_NAMES_CHARS: usize = 2000;

/// 2000-01-01: no play is older, a player without a clock says 1970.
const EARLIEST_PLAY: i64 = 946_684_800;

/// How far ahead the music server's clock may be.
const MAX_CLOCK_AHEAD: TimeDelta = TimeDelta::hours(1);

/// What a member may send per [`RATE_WINDOW`]: each request and each listen
/// of an import counts. Nobody plays that much; it leaves room for a music
/// server that catches up after Starr was away.
const RATE_LIMIT: usize = 300;

const RATE_WINDOW: TimeDelta = TimeDelta::minutes(1);

/// Seconds until the limit starts over (the protocol's own header).
const RESET_IN: &str = "x-ratelimit-reset-in";

/// The two endpoints; every other path below `/listenbrainz` is not found
/// instead of falling through to the web UI's page.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/listenbrainz/1/validate-token",
            get(validate_token).fallback(method_not_allowed),
        )
        .route(
            "/listenbrainz/1/submit-listens",
            post(submit_listens)
                .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
                .fallback(method_not_allowed),
        )
        .route("/listenbrainz", any(not_found))
        .route("/listenbrainz/", any(not_found))
        .route("/listenbrainz/{*rest}", any(not_found))
}

/// A refusal in the protocol's shape.
#[derive(Debug)]
enum Refusal {
    InvalidToken,
    RateLimited { reset_in: i64 },
    TooLarge,
    Invalid(&'static str),
    Internal,
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        let (status, error) = match &self {
            Self::InvalidToken => (StatusCode::UNAUTHORIZED, "Invalid authorization token."),
            Self::RateLimited { .. } => (StatusCode::TOO_MANY_REQUESTS, "Too many requests."),
            Self::TooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "The request is too large."),
            Self::Invalid(error) => (StatusCode::BAD_REQUEST, *error),
            Self::Internal => (StatusCode::INTERNAL_SERVER_ERROR, "Internal error."),
        };
        let mut res = error_response(status, error);
        if let Self::RateLimited { reset_in } = self {
            res.headers_mut().insert(RESET_IN, reset_in.into());
        }
        res
    }
}

impl From<DbError> for Refusal {
    fn from(err: DbError) -> Self {
        tracing::error!(error = %err, "database error while receiving plays");
        Self::Internal
    }
}

fn error_response(status: StatusCode, error: &str) -> Response {
    let body = json!({ "code": status.as_u16(), "error": error });
    (status, Json(body)).into_response()
}

async fn not_found() -> Response {
    error_response(StatusCode::NOT_FOUND, "Not found.")
}

async fn method_not_allowed() -> Response {
    error_response(StatusCode::METHOD_NOT_ALLOWED, "Method not allowed.")
}

/// How much each member sent in their current window. In memory: one web
/// process serves this address, and a restart may start over.
#[derive(Debug, Default)]
pub struct PlayLimits(Mutex<HashMap<i64, Window>>);

#[derive(Debug)]
struct Window {
    since: DateTime<Utc>,
    used: usize,
}

impl PlayLimits {
    fn spend(&self, member_id: i64, amount: usize, now: DateTime<Utc>) -> Result<(), Refusal> {
        let mut windows = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let window = windows.entry(member_id).or_insert(Window {
            since: now,
            used: 0,
        });
        // Also starts over when the clock was set back.
        if !(TimeDelta::zero()..RATE_WINDOW).contains(&(now - window.since)) {
            *window = Window {
                since: now,
                used: 0,
            };
        }
        if window.used + amount > RATE_LIMIT {
            let left = RATE_WINDOW - (now - window.since);
            return Err(Refusal::RateLimited {
                reset_in: left.num_seconds().max(1),
            });
        }
        window.used += amount;
        Ok(())
    }
}

/// The token of `Authorization: Token …`; `None` without one.
fn presented_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("token"))
        .map(|(_, token)| token.trim())
        .filter(|token| !token.is_empty())
}

/// The member a token belongs to, with the token's hash.
async fn authenticate(
    state: &AppState,
    token: &str,
) -> Result<(PlayTokenOwner, TokenHash), Refusal> {
    let hash = hash_token(token);
    let now = state.clock.now();
    let owner = state
        .db
        .use_play_token(&hash, now)
        .await?
        .ok_or(Refusal::InvalidToken)?;
    state.play_limits.spend(owner.member_id, 1, now)?;
    Ok((owner, hash))
}

/// Whether the token works, and whose it is. A token that does not work is
/// an answer here, not an error: music servers show "invalid token" for it,
/// but an internal error for a 401.
async fn validate_token(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, Refusal> {
    let token =
        presented_token(&headers).ok_or(Refusal::Invalid("An authorization token is needed."))?;
    let owner = match authenticate(&state, token).await {
        Ok((owner, _)) => owner,
        Err(Refusal::InvalidToken) => {
            return Ok(Json(json!({
                "code": 200,
                "message": "Token invalid.",
                "valid": false,
            })));
        }
        Err(refusal) => return Err(refusal),
    };
    Ok(Json(json!({
        "code": 200,
        "message": "Token valid.",
        "valid": true,
        "user_name": owner.username,
    })))
}

/// Store the plays of a submission, all or none. "Now playing" is answered
/// and dropped.
async fn submit_listens(
    State(state): State<AppState>,
    req: Request,
) -> Result<Json<Value>, Refusal> {
    let (owner, token_hash) = authenticate(
        &state,
        presented_token(req.headers()).ok_or(Refusal::InvalidToken)?,
    )
    .await?;
    let body = Bytes::from_request(req, &state).await.map_err(|err| {
        if err.status() == StatusCode::PAYLOAD_TOO_LARGE {
            Refusal::TooLarge
        } else {
            Refusal::Invalid("The request could not be read.")
        }
    })?;
    // The parser's message may quote the body: not passed on.
    let submission: Submission = serde_json::from_slice(&body)
        .map_err(|_| Refusal::Invalid("The request is not a valid submission."))?;
    let now = state.clock.now();
    let plays = submission.plays(now)?;
    if !plays.is_empty() {
        // The request itself counted as the first.
        state
            .play_limits
            .spend(owner.member_id, plays.len() - 1, now)?;
        match state.db.record_plays(&token_hash, &plays).await? {
            Recorded::Stored => {}
            Recorded::InvalidToken => return Err(Refusal::InvalidToken),
            Recorded::Full => return Err(Refusal::Invalid("The listening history is full.")),
        }
    }
    Ok(Json(json!({ "status": "ok" })))
}

#[derive(Deserialize)]
struct Submission {
    listen_type: ListenType,
    payload: Vec<Listen>,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum ListenType {
    Single,
    Import,
    PlayingNow,
}

#[derive(Deserialize)]
struct Listen {
    /// Unix time in seconds; absent for "now playing".
    listened_at: Option<i64>,
    track_metadata: TrackMetadata,
}

#[derive(Deserialize)]
struct TrackMetadata {
    artist_name: String,
    track_name: String,
    #[serde(default)]
    release_name: Value,
    additional_info: Option<AdditionalInfo>,
}

/// Details a player may leave out. An unusable one counts as missing: it is
/// no reason to lose the play.
#[derive(Default, Deserialize)]
#[serde(default)]
struct AdditionalInfo {
    tracknumber: Value,
    duration_ms: Value,
    recording_mbid: Value,
    release_mbid: Value,
    release_group_mbid: Value,
    artist_names: Value,
    artist_mbids: Value,
}

impl Submission {
    /// The plays to store; none for "now playing".
    fn plays(self, now: DateTime<Utc>) -> Result<Vec<Play>, Refusal> {
        if self.listen_type == ListenType::PlayingNow {
            return Ok(Vec::new());
        }
        if self.payload.is_empty() {
            return Err(Refusal::Invalid("The submission has no listen."));
        }
        if self.listen_type == ListenType::Single && self.payload.len() > 1 {
            return Err(Refusal::Invalid(
                "A single submission has exactly one listen.",
            ));
        }
        if self.payload.len() > MAX_LISTENS {
            return Err(Refusal::Invalid("Too many listens in one submission."));
        }
        self.payload
            .into_iter()
            .map(|listen| listen.play(now))
            .collect()
    }
}

impl Listen {
    fn play(self, now: DateTime<Utc>) -> Result<Play, Refusal> {
        let played_at = self
            .listened_at
            .filter(|at| *at >= EARLIEST_PLAY)
            .and_then(|at| DateTime::from_timestamp(at, 0))
            .filter(|at| *at <= now + MAX_CLOCK_AHEAD)
            .ok_or(Refusal::Invalid("listened_at is missing or implausible."))?;
        let track = self.track_metadata;
        let info = track.additional_info.unwrap_or_default();
        Ok(Play {
            played_at,
            song: Song {
                artist: text(&track.artist_name)?
                    .ok_or(Refusal::Invalid("artist_name is empty."))?,
                title: text(&track.track_name)?.ok_or(Refusal::Invalid("track_name is empty."))?,
                album: text(track.release_name.as_str().unwrap_or_default()).unwrap_or_default(),
                track_number: positive(&info.tracknumber),
                duration_ms: positive(&info.duration_ms),
                recording_mbid: mbid(&info.recording_mbid),
                release_mbid: mbid(&info.release_mbid),
                release_group_mbid: mbid(&info.release_group_mbid),
                artist_names: artist_names(&info.artist_names),
                artist_mbids: list(&info.artist_mbids, mbid),
            },
        })
    }
}

/// Trimmed; `None` when nothing is left.
fn text(value: &str) -> Result<Option<String>, Refusal> {
    let value = value.trim();
    if value.chars().count() > MAX_TEXT_CHARS {
        return Err(Refusal::Invalid("A name is too long."));
    }
    Ok((!value.is_empty()).then(|| value.to_owned()))
}

fn positive(value: &Value) -> Option<u32> {
    let number = u32::try_from(value.as_u64()?).ok()?;
    (number > 0).then_some(number)
}

fn mbid(value: &Value) -> Option<String> {
    Uuid::parse_str(value.as_str()?)
        .ok()
        .map(|id| id.hyphenated().to_string())
}

/// A list about the single artists, read with `entry`. An unusable entry
/// keeps its place, so names and IDs stay side by side.
fn list(value: &Value, entry: fn(&Value) -> Option<String>) -> Vec<Option<String>> {
    let entries = value.as_array().map_or_default(Vec::as_slice);
    if entries.len() > MAX_ARTISTS {
        return Vec::new();
    }
    entries.iter().map(entry).collect()
}

/// All names or, when they are too long together, none.
fn artist_names(value: &Value) -> Vec<Option<String>> {
    let names = list(value, |name| {
        let name = name.as_str()?.trim();
        (!name.is_empty()).then(|| name.to_owned())
    });
    let chars: usize = names.iter().flatten().map(|n| n.chars().count()).sum();
    if chars > MAX_ARTIST_NAMES_CHARS {
        return Vec::new();
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_starts_over_after_a_minute_or_when_the_clock_was_set_back() {
        let limits = PlayLimits::default();
        let start = DateTime::UNIX_EPOCH + TimeDelta::days(20_000);
        let reset_in = |at| match limits.spend(1, 1, at) {
            Err(Refusal::RateLimited { reset_in }) => Some(reset_in),
            _ => None,
        };
        assert!(limits.spend(1, RATE_LIMIT, start).is_ok());
        assert_eq!(reset_in(start), Some(60));
        assert_eq!(reset_in(start + TimeDelta::milliseconds(59_900)), Some(1));
        assert!(limits.spend(2, 1, start).is_ok(), "per member");
        assert_eq!(reset_in(start + RATE_WINDOW), None);

        assert!(limits.spend(3, RATE_LIMIT, start).is_ok());
        assert!(limits.spend(3, 1, start - TimeDelta::hours(1)).is_ok());
    }
}
