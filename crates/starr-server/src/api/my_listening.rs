//! What a member's own music plays add up to: `/api/v1/me/plays/summary`
//! (the whole history) and `/me/plays/top` (one year or all of them).
//!
//! Guarded like [`super::my_plays`]: only for the member, or an admin in the
//! view of the member they are linked to.

use axum::Json;
use axum::extract::{Query, State};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use starr_core::listening::{Favourite, Heard, TimeZone};
use utoipa::{IntoParams, ToSchema};

use super::error::{ApiError, ErrorBody};
use crate::AppState;
use crate::auth::MemberSession;

/// How many songs, albums and artists `GET /me/plays/top` names.
const TOP: usize = 6;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub struct SummaryParams {
    /// The member's time zone by its IANA name, e.g. `Europe/Vienna`: it
    /// decides in which year a play was.
    time_zone: String,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub struct TopParams {
    /// The member's time zone by its IANA name, e.g. `Europe/Vienna`: it
    /// decides in which year and hour a play was.
    time_zone: String,
    /// Only this year; absent: all years.
    year: Option<i32>,
}

/// The oldest play that counts.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyFirstPlay {
    played_at: DateTime<Utc>,
    title: String,
    artist: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyListeningYear {
    year: i32,
    plays: u64,
    ms_heard: u64,
}

/// A member's whole listening history. A play from Spotify counts from 30
/// seconds heard; a music server decides itself what it reports. Times are
/// the time heard where the source says it, else the track's length.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyListeningSummary {
    /// Plays that count: at most `plays` of `GET /api/v1/me/plays`.
    plays: u64,
    ms_heard: u64,
    /// Different songs: the same title by the same artist is one, whatever
    /// album and source it came from.
    songs: u64,
    artists: u64,
    /// `null` without a play that counts.
    first_play: Option<MyFirstPlay>,
    /// Every year from the first with a play to the last, those without one
    /// included.
    years: Vec<MyListeningYear>,
}

/// A song or an album with how often it was played.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyTopTitle {
    title: String,
    artist: String,
    plays: u64,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyTopArtist {
    name: String,
    plays: u64,
}

/// What a member played most in a period, and when. Counts as
/// `MyListeningSummary` does.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyTopPlays {
    plays: u64,
    ms_heard: u64,
    /// At most six, the most played first; so are albums and artists.
    songs: Vec<MyTopTitle>,
    albums: Vec<MyTopTitle>,
    artists: Vec<MyTopArtist>,
    /// Milliseconds heard by weekday (seven, Monday first) and hour of the
    /// day (24).
    week: Vec<Vec<u64>>,
}

/// `Debug` without the names: what a member listens to stays out of logs.
macro_rules! nameless_debug {
    ($($type:ident),+) => {$(
        impl std::fmt::Debug for $type {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($type), "(..)"))
            }
        }
    )+};
}
nameless_debug!(MyFirstPlay, MyTopTitle, MyTopArtist);

fn time_zone(name: &str) -> Result<TimeZone, ApiError> {
    TimeZone::parse(name).ok_or(ApiError::Validation("validation.time_zone"))
}

fn titles(favourites: Vec<Favourite>) -> Vec<MyTopTitle> {
    favourites
        .into_iter()
        .map(|favourite| MyTopTitle {
            title: favourite.name,
            artist: favourite.artist,
            plays: favourite.heard.plays,
        })
        .collect()
}

/// What all of the logged-in member's music plays add up to: hours, songs,
/// artists, the first play, and the hours of every year.
#[utoipa::path(get, path = "/api/v1/me/plays/summary", tag = "me", params(SummaryParams),
    responses(
        (status = 200, body = MyListeningSummary),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 422, description = "`validation.time_zone`: unknown", body = ErrorBody),
    ))]
pub async fn get_listening_summary(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Query(params): Query<SummaryParams>,
) -> Result<Json<MyListeningSummary>, ApiError> {
    let zone = time_zone(&params.time_zone)?;
    let summary = state
        .db
        .listening_summary(session.subject.id, &zone)
        .await?;
    Ok(Json(MyListeningSummary {
        plays: summary.heard.plays,
        ms_heard: summary.heard.milliseconds,
        songs: summary.songs,
        artists: summary.artists,
        first_play: summary.first_play.map(|first| MyFirstPlay {
            played_at: first.played_at,
            title: first.title,
            artist: first.artist,
        }),
        years: summary
            .years
            .into_iter()
            .map(|(year, heard)| MyListeningYear {
                year,
                plays: heard.plays,
                ms_heard: heard.milliseconds,
            })
            .collect(),
    }))
}

/// The songs, albums and artists the logged-in member played most in one
/// year or in all of them, and at which hours of the week they listened. A
/// year without plays gives empty lists.
#[utoipa::path(get, path = "/api/v1/me/plays/top", tag = "me", params(TopParams),
    responses(
        (status = 200, body = MyTopPlays),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 422, description = "`validation.time_zone`: unknown", body = ErrorBody),
    ))]
pub async fn get_top_plays(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Query(params): Query<TopParams>,
) -> Result<Json<MyTopPlays>, ApiError> {
    let zone = time_zone(&params.time_zone)?;
    let period = state
        .db
        .listening_period(session.subject.id, &zone, params.year, TOP)
        .await?;
    let mut total = Heard::default();
    for hour in period.week.as_flattened() {
        total.add(*hour);
    }
    Ok(Json(MyTopPlays {
        plays: total.plays,
        ms_heard: total.milliseconds,
        songs: titles(period.songs),
        albums: titles(period.albums),
        artists: period
            .artists
            .into_iter()
            .map(|artist| MyTopArtist {
                name: artist.name,
                plays: artist.heard.plays,
            })
            .collect(),
        week: period
            .week
            .iter()
            .map(|day| day.iter().map(|hour| hour.milliseconds).collect())
            .collect(),
    }))
}
