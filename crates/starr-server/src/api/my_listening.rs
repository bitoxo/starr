//! What a member's own music plays add up to: `/api/v1/me/plays/summary`
//! (the whole history) and `/me/plays/top` (one year or all of them).
//!
//! Guarded like [`super::my_plays`]: only for the member, or an admin in the
//! view of the member they are linked to.

use axum::Json;
use axum::extract::{Query, State};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use starr_core::libraries;
use starr_core::listening::{Favourite, Heard, TimeZone};
use starr_core::members::Category;
use starr_db::play_insights::SummaryScope;
use utoipa::{IntoParams, ToSchema};

use super::error::{ApiError, ErrorBody};
use crate::AppState;
use crate::auth::MemberSession;

/// How many songs, albums and artists `GET /me/plays/top` names.
const TOP: usize = 6;

/// How many artists `GET /me/plays/summary` follows through the years.
const ARTISTS: usize = 8;

/// How many forgotten favourites it names.
const FORGOTTEN: usize = 6;

/// How many albums that are not in the library.
const MISSING: usize = 6;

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

/// An artist's time by year.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyArtistYears {
    name: String,
    /// Its `MusicBrainz` ID, where the plays name it and no other;
    /// `null` otherwise.
    mbid: Option<String>,
    /// Milliseconds heard in each of `years`, in the same order.
    ms_heard: Vec<u64>,
}

/// A song that was played often, but not lately.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyForgottenSong {
    title: String,
    artist: String,
    /// The artist's `MusicBrainz` ID, where the plays name it and no other;
    /// `null` otherwise.
    artist_mbid: Option<String>,
    plays: u64,
    last_played_at: DateTime<Utc>,
}

/// An album that was played often and that no music server of the household
/// has.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyMissingAlbum {
    title: String,
    artist: String,
    /// The song of it that was played most, to find the album by.
    song: String,
    /// How many different songs of it were heard, without those that are in
    /// the library.
    songs: usize,
    /// Plays of these songs, also where they came from a single.
    plays: u64,
    /// On how many days they were played, by the member's calendar.
    days: u64,
    last_played_at: DateTime<Utc>,
}

/// What was played on today's date in an earlier year.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyDay {
    year: i32,
    plays: u64,
    ms_heard: u64,
    first_played_at: DateTime<Utc>,
    last_played_at: DateTime<Utc>,
    /// The song played most that day.
    top: MyTopTitle,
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
    /// The artists heard longest, at most eight, the first one most.
    artist_years: Vec<MyArtistYears>,
    /// Songs with at least 20 plays and none in the last two years, at most
    /// six, the most played first. Empty with fewer than 20 different songs
    /// in those two years: Starr then hardly knows what was played lately.
    forgotten: Vec<MyForgottenSong>,
    /// Earlier years with plays on today's date, the latest first. On
    /// February 29 only leap years.
    on_this_day: Vec<MyDay>,
    /// Albums with at least 20 plays on five different days that are not in
    /// the library, at most six and two of one artist, the most played
    /// first. Without those the member requested or that are on their way.
    /// Empty without music for this member, and until Starr knows the tracks
    /// of every music server that lists them. Only what Starr has stored is
    /// looked at.
    missing_albums: Vec<MyMissingAlbum>,
}

/// A song or an album with how often it was played.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyTopTitle {
    title: String,
    artist: String,
    /// The artist's `MusicBrainz` ID, where the plays name it and no other;
    /// `null` otherwise.
    artist_mbid: Option<String>,
    plays: u64,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyTopArtist {
    name: String,
    /// Its `MusicBrainz` ID, where the plays name it and no other;
    /// `null` otherwise.
    mbid: Option<String>,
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
nameless_debug!(
    MyFirstPlay,
    MyTopTitle,
    MyTopArtist,
    MyArtistYears,
    MyForgottenSong,
    MyMissingAlbum
);

pub(super) fn time_zone(name: &str) -> Result<TimeZone, ApiError> {
    TimeZone::parse(name).ok_or(ApiError::Validation("validation.time_zone"))
}

fn title(favourite: Favourite) -> MyTopTitle {
    MyTopTitle {
        title: favourite.name,
        artist: favourite.artist,
        artist_mbid: favourite.artist_mbid,
        plays: favourite.heard.plays,
    }
}

fn titles(favourites: Vec<Favourite>) -> Vec<MyTopTitle> {
    favourites.into_iter().map(title).collect()
}

/// The music servers that say what is missing for a member: none without the
/// music category, whose library is not theirs to see.
async fn track_services(state: &AppState, member_id: i64) -> Result<Vec<i64>, ApiError> {
    let categories = state.db.list_categories().await?;
    let enabled: Vec<Category> = categories
        .into_iter()
        .filter(|c| c.enabled)
        .map(|c| c.category)
        .collect();
    let entitlements = state.db.entitlements(member_id).await?;
    if !libraries::entitled(&entitlements, &enabled, Category::Music) {
        return Ok(Vec::new());
    }
    Ok(starr_worker::track_services(&state.db).await?)
}

/// What all of the logged-in member's music plays add up to: hours, songs,
/// artists, the first play, the hours of every year, the artists through the
/// years, forgotten favourites, this day in earlier years, and often played
/// albums that are not in the library.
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
    let member_id = session.subject.id;
    let scope = SummaryScope {
        artists: ARTISTS,
        forgotten: FORGOTTEN,
        missing: MISSING,
        track_services: &track_services(&state, member_id).await?,
    };
    let summary = state
        .db
        .listening_summary(member_id, &zone, state.clock.now(), scope)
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
        artist_years: summary
            .artist_years
            .into_iter()
            .map(|artist| MyArtistYears {
                name: artist.name,
                mbid: artist.mbid,
                ms_heard: artist.milliseconds,
            })
            .collect(),
        forgotten: summary
            .forgotten
            .into_iter()
            .filter_map(|song| {
                Some(MyForgottenSong {
                    last_played_at: DateTime::from_timestamp(song.last_played_at, 0)?,
                    title: song.name,
                    artist: song.artist,
                    artist_mbid: song.artist_mbid,
                    plays: song.heard.plays,
                })
            })
            .collect(),
        on_this_day: summary
            .on_this_day
            .into_iter()
            .map(|day| MyDay {
                year: day.year,
                plays: day.heard.plays,
                ms_heard: day.heard.milliseconds,
                first_played_at: day.first_played_at,
                last_played_at: day.last_played_at,
                top: title(day.top),
            })
            .collect(),
        missing_albums: summary
            .missing
            .into_iter()
            .filter_map(|(album, days)| {
                Some(MyMissingAlbum {
                    last_played_at: DateTime::from_timestamp(album.last_played_at, 0)?,
                    title: album.title,
                    artist: album.artist,
                    song: album.song,
                    songs: album.songs,
                    plays: album.plays,
                    days,
                })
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
                mbid: artist.artist_mbid,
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
