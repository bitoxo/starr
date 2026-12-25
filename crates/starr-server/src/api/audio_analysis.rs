//! The sound analysis (`audio.analyse`): the admins' switch, its part of the
//! day and how far it is. It covers every music server that hands out its
//! files. Counts only: nothing here names a track.
//!
//! It only reads from the servers, so a service with paused writes is
//! measured all the same.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use starr_core::audio::AnalysisSetting;
use starr_core::members::Category;
use starr_worker::audio_analysis::{self, Problem, State as Doing};
use utoipa::ToSchema;

use super::common;
use super::error::{ApiError, ErrorBody};
use super::my_listening::time_zone;
use crate::AppState;
use crate::auth::AdminSession;

/// What the analysis is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AudioAnalysisState {
    Off,
    /// On, but no connected music server hands out its files.
    NoServer,
    /// On, but Starr has not read the list of tracks yet.
    NoTracks,
    Running,
    /// For `opensAt`; if that is past, a run begins shortly.
    Waiting,
    /// It is time, but `problem` keeps it from going on. Tried again every
    /// quarter of an hour.
    Stuck,
    /// Every track is measured or left alone. New and changed ones follow by
    /// themselves.
    Done,
}

impl From<Doing> for AudioAnalysisState {
    fn from(state: Doing) -> Self {
        match state {
            Doing::Off => Self::Off,
            Doing::NoServer => Self::NoServer,
            Doing::NoTracks => Self::NoTracks,
            Doing::Running => Self::Running,
            Doing::Waiting => Self::Waiting,
            Doing::Stuck => Self::Stuck,
            Doing::Done => Self::Done,
        }
    }
}

/// Why the last run ended early.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AudioAnalysisProblem {
    /// A music server does not answer or does not hand out its files.
    Server,
    /// A music server refuses Starr's login.
    Login,
    /// Too little disk space in Starr's data directory, or it cannot be
    /// written.
    Disk,
    /// Starr's own analysis does not start or fails with every track.
    Analysis,
}

impl From<Problem> for AudioAnalysisProblem {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Server => Self::Server,
            Problem::Login => Self::Login,
            Problem::Disk => Self::Disk,
            Problem::Analysis => Self::Analysis,
        }
    }
}

/// How many tracks; `total` is the sum of the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AudioAnalysisTracks {
    total: u64,
    measured: u64,
    waiting: u64,
    /// Left alone until their file changes: it cannot be read, or measuring
    /// it failed three times.
    unreadable: u64,
    /// The part of the day is too short to measure them.
    too_long: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AudioAnalysis {
    on: bool,
    /// Time of the day, `HH:MM`.
    #[schema(example = "01:00")]
    start: String,
    /// On the next day unless later than `start`.
    #[schema(example = "06:00")]
    end: String,
    /// IANA name of the time zone `start` and `end` are meant in; `null`
    /// until it was turned on once.
    time_zone: Option<String>,
    state: AudioAnalysisState,
    /// When the part of the day begins (or began, while it lasts) in which it
    /// goes on; `null` while it is off.
    opens_at: Option<DateTime<Utc>>,
    /// When that ends.
    closes_at: Option<DateTime<Utc>>,
    problem: Option<AudioAnalysisProblem>,
    tracks: AudioAnalysisTracks,
    /// About how many more nights (its parts of the day, an open one
    /// included) it takes, at the pace of the last runs. `null` until about
    /// an hour was measured, while a `problem` keeps it from going on, and
    /// when nothing is left; never 0.
    nights_left: Option<u32>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetAudioAnalysis {
    on: bool,
    /// Time of the day, `HH:MM`.
    #[schema(example = "01:00")]
    start: String,
    /// On the next day unless later than `start`; never the same.
    #[schema(example = "06:00")]
    end: String,
    /// IANA name of the time zone they are meant in.
    #[schema(example = "Europe/Vienna")]
    time_zone: String,
}

/// Minutes after midnight of `HH:MM`.
fn minutes(text: &str) -> Option<u16> {
    let (hours, minutes) = text.split_once(':')?;
    let number = |text: &str, below: u16| {
        let digits = text.len() == 2 && text.bytes().all(|b| b.is_ascii_digit());
        text.parse::<u16>().ok().filter(|n| digits && *n < below)
    };
    Some(number(hours, 24)? * 60 + number(minutes, 60)?)
}

fn clock(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

async fn answer(state: &AppState) -> Result<Json<AudioAnalysis>, ApiError> {
    let setting = state.db.analysis_setting().await?;
    let status = audio_analysis::status(&state.db, state.clock.now()).await?;
    let counts = status.counts;
    Ok(Json(AudioAnalysis {
        on: setting.on,
        start: clock(setting.start),
        end: clock(setting.end),
        time_zone: setting.time_zone,
        state: status.state.into(),
        opens_at: status.window.map(|window| window.from),
        closes_at: status.window.map(|window| window.until),
        problem: status.problem.map(Into::into),
        tracks: AudioAnalysisTracks {
            total: counts.total,
            measured: counts.measured,
            waiting: counts.waiting(),
            unreadable: counts.unreadable,
            too_long: counts.too_long,
        },
        nights_left: status.nights_left,
    }))
}

/// Whether Starr measures how the tracks sound, when, and how far it is.
#[utoipa::path(get, path = "/api/v1/audio-analysis", tag = "services",
    responses(
        (status = 200, body = AudioAnalysis),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn get_audio_analysis(
    _admin: AdminSession,
    State(state): State<AppState>,
) -> Result<Json<AudioAnalysis>, ApiError> {
    answer(&state).await
}

/// Turn the sound analysis on or off, or change its part of the day. While it
/// is on, Starr reads every track from the music server once and keeps
/// figures about it. Turning it off stops it within seconds and keeps what was
/// measured.
#[utoipa::path(put, path = "/api/v1/audio-analysis", tag = "services",
    request_body = SetAudioAnalysis,
    responses(
        (status = 200, body = AudioAnalysis),
        (status = 409, body = ErrorBody, description = "`audio_analysis.unavailable`: it cannot be turned on without a music server that hands out its files"),
        (status = 422, body = ErrorBody, description = "`validation.time_of_day` (not `HH:MM`, or start and end are the same), `validation.time_zone`, unknown fields"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn set_audio_analysis(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Json(body): Json<SetAudioAnalysis>,
) -> Result<Json<AudioAnalysis>, ApiError> {
    let invalid = ApiError::Validation("validation.time_of_day");
    let (Some(start), Some(end)) = (minutes(&body.start), minutes(&body.end)) else {
        return Err(invalid);
    };
    if start == end {
        return Err(invalid);
    }
    time_zone(&body.time_zone)?;
    let before = state.db.analysis_setting().await?;
    if body.on && !before.on && audio_analysis::services(&state.db).await?.is_empty() {
        return Err(ApiError::Conflict("audio_analysis.unavailable"));
    }
    let setting = AnalysisSetting {
        on: body.on,
        start,
        end,
        time_zone: Some(body.time_zone),
    };
    if setting != before {
        state.db.set_analysis_setting(&setting).await?;
        let action = match (before.on, setting.on) {
            (false, true) => "audio_analysis.on",
            (true, false) => "audio_analysis.off",
            _ => "audio_analysis.change",
        };
        let details = json!({ "start": clock(start), "end": clock(end),
            "timeZone": setting.time_zone });
        common::audit(&state, &session.subject, action, None, Some(details)).await?;
        if setting.on {
            // The list may be missing, or from a release that did not note
            // when a file changes.
            starr_worker::enqueue_track_sync(&state.db).await?;
            if setting.open_window(state.clock.now()).is_some() {
                audio_analysis::enqueue(&state.db).await?;
            }
            state.wake.notify_one();
        }
    }
    answer(&state).await
}

/// Dismiss the hint in the Inbox that there is a sound analysis
/// (`soundAnalysisHint` of `GET /api/v1/admin/attention`), for all admins and
/// for good. Dismissing it again changes nothing.
#[utoipa::path(delete, path = "/api/v1/audio-analysis/hint", tag = "services",
    responses(
        (status = 204, description = "The hint is gone"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn dismiss_audio_analysis_hint(
    _admin: AdminSession,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    state.db.dismiss_analysis_hint().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Whether to tell the admins that there is a sound analysis: nobody ever
/// turned it on, set its hours or dismissed the hint, music is on, and a
/// music server that hands out its files works.
pub(crate) async fn hint(state: &AppState) -> Result<bool, ApiError> {
    if state.db.analysis_setting().await?.time_zone.is_some()
        || state.db.analysis_hint_dismissed().await?
        || !state.db.category_state(Category::Music).await?.enabled
    {
        return Ok(false);
    }
    for id in audio_analysis::services(&state.db).await? {
        if let Some(service) = state.db.get_service(id).await?
            && service.last_check_at.is_some()
            && service.last_error.is_none()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_of_day_has_four_digits() {
        assert_eq!(minutes("00:00"), Some(0));
        assert_eq!(minutes("23:59"), Some(1_439));
        assert_eq!(clock(65), "01:05");
        for bad in [
            "", "1:00", "24:00", "12:60", "12", "+1:00", "12:0a", "012:00",
        ] {
            assert_eq!(minutes(bad), None, "{bad}");
        }
    }
}
