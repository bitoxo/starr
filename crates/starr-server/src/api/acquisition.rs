//! EXPERIMENTAL: the interface for the services an admin runs. Each reads
//! the albums of the wishlist that it has and reports how far it is; Starr
//! calls nobody and hands out no more than what the album is. The calls take
//! the service's own key ([`crate::auth::service_key`]), which admins manage
//! in [`super::acquisition_services`].
//!
//! A report decides who has an album next and what is shown, and nothing
//! else: an album has arrived when the music server has it, or an admin says
//! so.

use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, FromRequest, Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use starr_adapter_musicbrainz::{ALL_EDITION_PAGES, EDITION_PAGES};
use starr_core::adapters::AdapterError;
use starr_core::editions::{Credit, Edition, Editions};
use starr_core::service_report::{Again, Hello, InvalidReport, ReportStatus, ServiceReport};
use starr_core::sorting::{Candidate, Findings, Replacement, SortedAlbum, check_decisions};
use starr_core::turns::ServiceRole;
use starr_db::acquisition_interface::{OrderState, WantedAlbum};
use starr_db::acquisition_services::Caller;
use starr_db::acquisition_sorting::{Decision, SorterWord};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::{OpenApiRouter, UtoipaMethodRouterExt};
use utoipa_axum::routes;
use uuid::Uuid;

use super::acquisition_services::{QualityDto, RoleDto};
use super::catalog::{ReleaseTypeDto, SecondaryTypeDto, adapter_error, open_error};
use super::corrections::{self, BriefDto, CorrectionDto, EditionTaskDto, HoldsDto, OldFilesDto};
use super::decisions::{DeliveredDto, SorterDecisionDto};
use super::discover::DatePrecisionDto;
use super::error::{ApiError, ErrorBody};
use super::images;
use super::sorting::NamesDto;
use super::wishlist::released;
use crate::AppState;
use crate::auth::service_key::ServiceKey;

/// The version of the interface, in every list. It goes up when something
/// a service relies on changes; a new field alone does not raise it.
const VERSION: u32 = 2;
/// Albums whose editions are read in a minute, for all services together:
/// at three requests each, half of what `MusicBrainz` allows.
const EDITION_READS_PER_MINUTE: usize = 10;
/// Of those for one service, so that none uses up what the others need.
const EDITION_READS_PER_SERVICE: usize = 5;
/// What the requests for the rest of an album's many editions count for.
const MORE_EDITIONS: usize = (ALL_EDITION_PAGES - EDITION_PAGES) / EDITION_PAGES;
/// Of an album that is not known at `MusicBrainz`.
const NO_EDITIONS: Editions = Editions {
    artists: Vec::new(),
    editions: Vec::new(),
    complete: true,
};

/// A report with the longest text stays far below.
const MAX_REPORT_BYTES: usize = 16 * 1024;
/// One of a sorter, which can name every old file of an album.
const MAX_SORTER_REPORT_BYTES: usize = 256 * 1024;
/// Large enough for a full screen, and not for every file to grow by
/// megabytes.
const COVER_SIZE: &str = "1200";

pub(super) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(acquisition_hello).layer(DefaultBodyLimit::max(MAX_REPORT_BYTES)))
        .routes(routes!(list_wanted))
        .routes(routes!(get_wanted))
        .routes(routes!(get_corrected_album))
        .routes(routes!(list_open))
        .routes(routes!(get_cover))
        .routes(routes!(report_status))
}

/// How a service is, as it says itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AcquisitionHelloState)]
pub enum HelloStateDto {
    Ready,
    /// It needs the admin; `message` says what for.
    Attention,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AcquisitionHello {
    /// Its own version, at most 40 characters.
    #[schema(max_length = 40)]
    version: Option<String>,
    state: HelloStateDto,
    /// With `attention`: what the admin has to do, as one line of plain
    /// text; at most 200 characters.
    #[schema(max_length = 200)]
    message: Option<String>,
}

/// What Starr knows the service as.
#[derive(Debug, Serialize, ToSchema)]
pub struct AcquisitionWelcome {
    /// The version of this interface.
    #[schema(example = 2)]
    version: u32,
    /// The name the admin gave it.
    name: String,
    role: RoleDto,
    /// The admin paused it: it gets nothing new.
    paused: bool,
}

/// EXPERIMENTAL. A service you run says which version it is and whether it
/// needs the admin, who reads that beside its name. What it said last
/// counts. Needs the service's key (`Authorization: Bearer`), not a session;
/// at most 120 calls a minute.
#[utoipa::path(post, path = "/api/v1/acquisition/hello", tag = "acquisition",
    request_body = AcquisitionHello,
    responses(
        (status = 200, body = AcquisitionWelcome),
        (status = 401, description = "`auth.unauthenticated` (no key, or not a current one)", body = ErrorBody),
        (status = 413, description = "`acquisition.report_too_large`", body = ErrorBody),
        (status = 422, description = "`acquisition.report_invalid` (unknown state or field, no JSON), `acquisition.message_too_long`", body = ErrorBody),
        (status = 429, description = "`acquisition.too_many_requests`; `Retry-After` says when to go on", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn acquisition_hello(
    ServiceKey(caller): ServiceKey,
    State(state): State<AppState>,
    body: Result<Json<AcquisitionHello>, JsonRejection>,
) -> Result<Json<AcquisitionWelcome>, ApiError> {
    let Json(body) = body.map_err(|rejection| refused(&rejection))?;
    let hello = Hello::new(
        body.version.as_deref(),
        body.state == HelloStateDto::Attention,
        body.message.as_deref(),
    )
    .map_err(invalid)?;
    let name = state
        .db
        .acquisition_hello(caller.id, &hello)
        .await?
        // Removed since its key was checked.
        .ok_or(ApiError::Unauthenticated)?;
    Ok(Json(AcquisitionWelcome {
        version: VERSION,
        name,
        role: caller.role.into(),
        paused: caller.paused,
    }))
}

/// Never the rejection itself: it quotes what was sent.
fn refused(rejection: &JsonRejection) -> ApiError {
    if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
        ApiError::TooLarge("acquisition.report_too_large")
    } else {
        ApiError::Validation("acquisition.report_invalid")
    }
}

fn invalid(why: InvalidReport) -> ApiError {
    ApiError::Validation(match why {
        InvalidReport::Progress => "acquisition.progress_invalid",
        InvalidReport::TextTooLong => "acquisition.message_too_long",
        InvalidReport::Code => "acquisition.code_invalid",
        InvalidReport::Findings => "acquisition.report_invalid",
    })
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct WantedParams {
    /// `next` of the last answer, to get only what came since. Without it
    /// the whole list.
    since: Option<String>,
}

/// Albums the service has, up to 100.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WantedPage {
    /// The version of this interface.
    #[schema(example = 2)]
    version: u32,
    orders: Vec<WantedOrder>,
    /// Pass this as `since` to continue here. Opaque: do not compute with
    /// it.
    next: String,
    /// There are more right now: ask again at once.
    more: bool,
    /// For the sorter only: what to do in the music folder, on every page.
    /// It stays here until the sorter says what came of it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    corrections: Vec<CorrectionDto>,
    /// For the sorter only, on every page: albums that may be another
    /// edition than they were sorted as.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    other_editions: Vec<EditionTaskDto>,
}

/// An album that is wanted. It says what the album is, and never who wants
/// it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WantedOrder {
    /// Starr's ID of the order: the same as long as Starr knows the album.
    id: i64,
    /// Its release-group ID at `MusicBrainz`; absent when it is not known
    /// there.
    release_group: Option<String>,
    /// As the album is credited, with all of its artists: `A & B`.
    artist: String,
    title: String,
    primary_type: Option<ReleaseTypeDto>,
    secondary_types: Vec<SecondaryTypeDto>,
    /// May be in the future.
    release_date: Option<NaiveDate>,
    /// Only the month or year of `release_date` is known; absent for a full
    /// date.
    release_date_precision: Option<DatePrecisionDto>,
    /// `false` only when it is known to come out later. Such an album is
    /// not given out; one a service has begun can still get a later date.
    released: bool,
    /// How many tracks it should have; absent when not known. Of an album
    /// that is there in part, as many as the edition the sorter found.
    tracks: Option<u32>,
    /// How many of its tracks the music server has already (with several
    /// servers, the one with the most).
    tracks_on_server: u32,
    /// In which quality the admin wants music. With `lossless` or
    /// `compact` anything else counts as not found.
    quality: QualityDto,
    /// What was reported last while the service had it: for a sorter
    /// `delivered` until it reports itself. Absent when it is new.
    status: Option<ReportStatusDto>,
    /// What the service delivered last was not it: bring something else.
    again: Option<AgainDto>,
    /// For the sorter only: the number of the delivery, which goes with
    /// every report on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    delivery: Option<i64>,
    /// For the sorter only: the admin's last answer about this delivery;
    /// absent without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    decision: Option<DecisionDto>,
    /// For the sorter only: the release ID of the edition the admin chose
    /// for an earlier delivery. It counts more than any other.
    #[serde(skip_serializing_if = "Option::is_none")]
    earlier_edition: Option<String>,
    /// For the sorter only: lengths that files of other services had, which
    /// were sent back for it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    earlier_lengths: Vec<EarlierLengthDto>,
    /// For the sorter only: no service brought anything better, so the
    /// files that were sent back as this delivery are in question again.
    /// They are where the sorter put them; it asks about them, and does not
    /// send them back once more.
    #[serde(skip_serializing_if = "Option::is_none")]
    revived: Option<i64>,
}

/// How long a recording was in files another service brought.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AcquisitionEarlierLength)]
pub struct EarlierLengthDto {
    /// Its ID at `MusicBrainz`.
    recording: String,
    length_ms: u32,
}

/// What the admin decided about a delivery.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = AcquisitionDecision)]
pub struct DecisionDto {
    /// Goes with every report from now on.
    id: String,
    /// The state of the files it is for, as the sorter called it. For any
    /// other it does not count.
    basis: String,
    /// The release ID of the edition to take.
    edition: Option<String>,
    /// The sorter's own token: the old files it named for it go to the bin.
    replace: Option<String>,
}

impl From<Decision> for DecisionDto {
    fn from(decision: Decision) -> Self {
        Self {
            id: decision.id,
            basis: decision.basis,
            edition: decision.edition.map(|edition| edition.to_string()),
            replace: decision.replace,
        }
    }
}

/// Why the last delivery did not do.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = AcquisitionAgain)]
pub struct AgainDto {
    reason: AgainReasonDto,
    /// More about it, as one line of plain text.
    message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AcquisitionAgainReason)]
pub enum AgainReasonDto {
    WrongAlbum,
    /// Tracks are missing.
    Incomplete,
}

impl From<Again> for AgainReasonDto {
    fn from(reason: Again) -> Self {
        match reason {
            Again::WrongAlbum => Self::WrongAlbum,
            Again::Incomplete => Self::Incomplete,
        }
    }
}

impl WantedOrder {
    fn new(a: WantedAlbum, quality: QualityDto, now: DateTime<Utc>) -> Self {
        let (delivery, decision) = a.sorting.unzip();
        Self {
            delivery,
            decision: decision.flatten().map(Into::into),
            earlier_edition: a.earlier.edition.map(|edition| edition.to_string()),
            earlier_lengths: a
                .earlier
                .lengths
                .into_iter()
                .map(|(recording, length_ms)| EarlierLengthDto {
                    recording: recording.to_string(),
                    length_ms,
                })
                .collect(),
            revived: a.earlier.revived,
            id: a.id,
            release_group: a.release_group.map(|rg| rg.to_string()),
            artist: a.artist,
            title: a.title,
            primary_type: a.primary_type.map(Into::into),
            secondary_types: a.secondary_types.into_iter().map(Into::into).collect(),
            release_date: a.release_date,
            release_date_precision: DatePrecisionDto::of(a.date_precision),
            released: released(a.release_date, now),
            tracks: a.tracks,
            tracks_on_server: a.tracks_on_server,
            quality,
            status: a.status.map(Into::into),
            again: a.again.map(|(reason, message)| AgainDto {
                reason: reason.into(),
                message,
            }),
        }
    }
}

/// EXPERIMENTAL. The approved albums that a service you run has:
/// with `since` those it got since that answer, without it all. An album is
/// with one service at a time, and with an adapter until it reports
/// `delivered`, `not_found` or `unavailable`, or nothing for 24 hours. A
/// sorter has what was delivered. Needs the service's key (`Authorization:
/// Bearer`), not a session; at most 120 calls a minute.
#[utoipa::path(get, path = "/api/v1/acquisition/wanted", tag = "acquisition",
    params(WantedParams),
    responses(
        (status = 200, body = WantedPage),
        (status = 401, description = "`auth.unauthenticated` (no key, or not a current one)", body = ErrorBody),
        (status = 422, description = "`acquisition.since_invalid`", body = ErrorBody),
        (status = 429, description = "`acquisition.too_many_requests`; `Retry-After` says when to go on", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn list_wanted(
    ServiceKey(caller): ServiceKey,
    State(state): State<AppState>,
    params: Result<Query<WantedParams>, QueryRejection>,
) -> Result<Json<WantedPage>, ApiError> {
    const INVALID: ApiError = ApiError::Validation("acquisition.since_invalid");
    let Query(WantedParams { since }) = params.map_err(|_| INVALID)?;
    let since = match since {
        Some(raw) => raw
            .parse::<i64>()
            .ok()
            .filter(|seq| *seq >= 0)
            .ok_or(INVALID)?,
        None => 0,
    };
    let now = state.clock.now();
    let page = state.db.wanted_albums(caller, since, now).await?;
    let quality = state.db.music_quality().await?.into();
    Ok(Json(WantedPage {
        version: VERSION,
        corrections: corrections::open(&state, caller).await?,
        other_editions: corrections::editions(&state, caller).await?,
        orders: page
            .albums
            .into_iter()
            .map(|a| WantedOrder::new(a, quality, now))
            .collect(),
        next: page.next.to_string(),
        more: page.more,
    }))
}

/// The orders a sorter may start on.
#[derive(Debug, Serialize, ToSchema)]
pub struct OpenOrders {
    /// The version of this interface.
    #[schema(example = 2)]
    version: u32,
    /// IDs of orders, whoever has them.
    ids: Vec<i64>,
    /// IDs of orders an adapter loaded that nobody has now, and that no sorter
    /// ever had, or whose files an admin sent back although nobody wants the
    /// album any more: what lies in their folders is left over, and may be put
    /// away once it has not changed for a day. Ask again right before.
    abandoned: Vec<i64>,
}

/// EXPERIMENTAL. For the sorter: the orders it may take files for, also
/// files that no adapter brought. Those it has, and those that no adapter
/// has begun to load. When it reports `sorting` on one, it has the album.
/// Empty but for its own while it is paused. Also those whose folder nobody
/// needs any more. Needs the sorter's key
/// (`Authorization: Bearer`), not a session; at most 120 calls a minute.
#[utoipa::path(get, path = "/api/v1/acquisition/open", tag = "acquisition",
    responses(
        (status = 200, body = OpenOrders),
        (status = 401, description = "`auth.unauthenticated` (no key, or not a current one)", body = ErrorBody),
        (status = 403, description = "`auth.forbidden`: not the sorter", body = ErrorBody),
        (status = 429, description = "`acquisition.too_many_requests`; `Retry-After` says when to go on", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn list_open(
    ServiceKey(caller): ServiceKey,
    State(state): State<AppState>,
) -> Result<Json<OpenOrders>, ApiError> {
    if caller.role != ServiceRole::Sorter {
        return Err(ApiError::Forbidden);
    }
    let now = state.clock.now();
    let orders = state.db.sorter_orders(caller, now).await?;
    Ok(Json(OpenOrders {
        version: VERSION,
        ids: orders.open,
        abandoned: orders.abandoned,
    }))
}

/// One artist of a credit, in the credit's order.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = AcquisitionCredit)]
pub struct CreditDto {
    /// The artist's ID at `MusicBrainz`.
    id: String,
    /// As credited here.
    name: String,
    /// What stands between this artist and the next, spaces included.
    join: String,
}

/// An edition of an album (`MusicBrainz`: release).
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = AcquisitionEdition)]
pub struct EditionDto {
    /// Its release ID at `MusicBrainz`.
    id: String,
    title: String,
    /// `1997`, `1997-06` or `1997-06-16`, as far as it is known.
    date: Option<String>,
    /// Two letters, or `XW` for the whole world.
    country: Option<String>,
    /// `Official`, `Promotion`, `Bootleg`, … as `MusicBrainz` spells it.
    status: Option<String>,
    /// EAN or UPC.
    barcode: Option<String>,
    /// How many tracks it has on all its media.
    tracks: usize,
    media: Vec<MediumDto>,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = AcquisitionMedium)]
pub struct MediumDto {
    /// From 1.
    position: u32,
    /// `CD`, `Digital Media`, `DVD-Video`, … as `MusicBrainz` spells it. Not
    /// every one holds music.
    format: Option<String>,
    tracks: Vec<EditionTrackDto>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AcquisitionTrack)]
pub struct EditionTrackDto {
    /// The ID of the track on this edition at `MusicBrainz`.
    id: String,
    /// Its recording ID: the same on every edition the recording is on.
    recording: Option<String>,
    /// From 1, on its medium.
    position: u32,
    title: String,
    length_ms: Option<u32>,
    /// Empty where they are the album's.
    artists: Vec<CreditDto>,
}

/// An order with everything Starr knows about the album.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WantedDetails {
    /// The version of this interface.
    #[schema(example = 2)]
    version: u32,
    order: WantedOrder,
    /// The album's artists; empty when it is not known at `MusicBrainz`.
    artists: Vec<CreditDto>,
    /// The editions there are, the likeliest first: with as many tracks as
    /// the order says, then official ones, then the earliest.
    editions: Vec<EditionDto>,
    /// `false` when there are more editions than listed here: Starr reads
    /// about 100 of a usual album, and about 500 for the sorter.
    editions_complete: bool,
    #[serde(flatten)]
    brief: BriefDto,
}

fn credits(credits: Vec<Credit>) -> Vec<CreditDto> {
    credits
        .into_iter()
        .map(|c| CreditDto {
            id: c.id.to_string(),
            name: c.name,
            join: c.join,
        })
        .collect()
}

impl From<Edition> for EditionDto {
    fn from(e: Edition) -> Self {
        Self {
            tracks: e.tracks(),
            id: e.id.to_string(),
            title: e.title,
            date: e.date,
            country: e.country,
            status: e.status,
            barcode: e.barcode,
            media: e
                .media
                .into_iter()
                .map(|m| MediumDto {
                    position: m.position,
                    format: m.format,
                    tracks: m
                        .tracks
                        .into_iter()
                        .map(|t| EditionTrackDto {
                            id: t.id.to_string(),
                            recording: t.recording.map(|r| r.to_string()),
                            position: t.position,
                            title: t.title,
                            length_ms: t.length_ms,
                            artists: credits(t.artists),
                        })
                        .collect(),
                })
                .collect(),
        }
    }
}

/// EXPERIMENTAL. One album the service has, with its editions and their
/// tracks: what to compare files with. Read from `MusicBrainz`, so ask once
/// for an album you work on, not for the whole list. Needs the service's key
/// (`Authorization: Bearer`), not a session; at most 5 calls a minute, and
/// 10 for all services together. For the sorter, an album with more than
/// about 100 editions counts as 4 and can take minutes.
#[utoipa::path(get, path = "/api/v1/acquisition/wanted/{id}", tag = "acquisition",
    params(("id" = i64, Path, description = "ID of an order from the list")),
    responses(
        (status = 200, body = WantedDetails),
        (status = 401, description = "`auth.unauthenticated` (no key, or not a current one)", body = ErrorBody),
        (status = 404, description = "`acquisition.order_not_found` (also when another service has it)", body = ErrorBody),
        (status = 409, description = "`requests.category_not_ready` (Starr has no `MusicBrainz`)", body = ErrorBody),
        (status = 429, description = "`acquisition.too_many_requests`; `Retry-After` says when to go on", body = ErrorBody),
        (status = 503, description = "`catalog.unavailable`: try again later", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn get_wanted(
    ServiceKey(caller): ServiceKey,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<WantedDetails>, ApiError> {
    let now = state.clock.now();
    let album = match id.parse() {
        Ok(id) => state.db.wanted_album(caller, id, now).await?,
        Err(_) => None,
    }
    .ok_or(ApiError::NotFound("acquisition.order_not_found"))?;
    let brief = if caller.role == ServiceRole::Sorter {
        state.db.sorter_brief(album.id, now).await?.into()
    } else {
        BriefDto::default()
    };
    details(&state, caller, album, brief).await
}

/// EXPERIMENTAL. For the sorter: the album of one of the `otherEditions` in
/// its list, with its editions and their tracks, as for an order. Needs the
/// sorter's key (`Authorization: Bearer`), not a session, and counts as a
/// read of an order's editions.
#[utoipa::path(get, path = "/api/v1/acquisition/corrections/{id}", tag = "acquisition",
    params(("id" = String, Path, description = "ID of one of `otherEditions`")),
    responses(
        (status = 200, body = WantedDetails),
        (status = 401, description = "`auth.unauthenticated` (no key, or not a current one)", body = ErrorBody),
        (status = 403, description = "`auth.forbidden`: not the sorter", body = ErrorBody),
        (status = 404, description = "`acquisition.correction_not_found` (also when it is closed)", body = ErrorBody),
        (status = 409, description = "`requests.category_not_ready` (Starr has no `MusicBrainz`)", body = ErrorBody),
        (status = 429, description = "`acquisition.too_many_requests`; `Retry-After` says when to go on", body = ErrorBody),
        (status = 503, description = "`catalog.unavailable`: try again later", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn get_corrected_album(
    ServiceKey(caller): ServiceKey,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<WantedDetails>, ApiError> {
    if caller.role != ServiceRole::Sorter {
        return Err(ApiError::Forbidden);
    }
    let album = match id.parse() {
        Ok(id) => state.db.album_to_correct(caller, id).await?,
        Err(_) => None,
    }
    .ok_or(ApiError::NotFound("acquisition.correction_not_found"))?;
    details(&state, caller, album, BriefDto::default()).await
}

async fn details(
    state: &AppState,
    caller: Caller,
    album: WantedAlbum,
    brief: BriefDto,
) -> Result<Json<WantedDetails>, ApiError> {
    let mut found = match album.release_group {
        Some(release_group) => read_editions(state, caller, release_group).await?,
        None => NO_EDITIONS,
    };
    found.sort(album.tracks);
    let quality = state.db.music_quality().await?.into();
    Ok(Json(WantedDetails {
        version: VERSION,
        order: WantedOrder::new(album, quality, state.clock.now()),
        artists: credits(found.artists),
        editions: found.editions.into_iter().map(Into::into).collect(),
        editions_complete: found.complete,
        brief,
    }))
}

/// EXPERIMENTAL. For the sorter: the front cover of an album it has, a JPEG
/// or PNG of up to 1200 pixels from the Cover Art Archive, as the sorter
/// cannot reach the internet. An album is sorted without one if this does not
/// work. Needs the sorter's key (`Authorization: Bearer`), not a session; at
/// most 120 calls a minute.
#[utoipa::path(get, path = "/api/v1/acquisition/wanted/{id}/cover", tag = "acquisition",
    params(("id" = i64, Path, description = "ID of an order from the list")),
    responses(
        (status = 200, description = "The image", content_type = "image/jpeg", body = Vec<u8>),
        (status = 401, description = "`auth.unauthenticated` (no key, or not a current one)", body = ErrorBody),
        (status = 403, description = "`auth.forbidden`: not the sorter", body = ErrorBody),
        (status = 404, description = "`acquisition.order_not_found`, `images.not_found` (it has no cover)", body = ErrorBody),
        (status = 429, description = "`acquisition.too_many_requests`; `Retry-After` says when to go on", body = ErrorBody),
        (status = 503, description = "`images.unavailable`, `images.upstream_unavailable`", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn get_cover(
    ServiceKey(caller): ServiceKey,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    if caller.role != ServiceRole::Sorter {
        return Err(ApiError::Forbidden);
    }
    let now = state.clock.now();
    let album = match id.parse() {
        Ok(id) => state.db.wanted_album(caller, id, now).await?,
        Err(_) => None,
    }
    .ok_or(ApiError::NotFound("acquisition.order_not_found"))?;
    let release_group = album
        .release_group
        .ok_or(ApiError::NotFound("images.not_found"))?
        .to_string();
    images::cover(&state, COVER_SIZE, &release_group, &HeaderMap::new()).await
}

/// The editions of an album, from a share of the `MusicBrainz` budget that
/// leaves enough for members. Only the sorter needs all there are.
async fn read_editions(
    state: &AppState,
    caller: Caller,
    release_group: Uuid,
) -> Result<Editions, ApiError> {
    spend_edition_reads(state, caller.id, 1)?;
    let musicbrainz = state
        .catalog
        .musicbrainz_lookups(&state.db)
        .await
        .map_err(|err| open_error(None, err))?;
    let read = async |pages| match musicbrainz.catalog.editions(release_group, pages).await {
        // Gone at `MusicBrainz` since it was requested.
        Err(AdapterError::NotFound(_)) => Ok(NO_EDITIONS),
        found => found.map_err(|err| adapter_error(&err)),
    };
    let found = read(EDITION_PAGES).await?;
    if found.complete || caller.role != ServiceRole::Sorter {
        return Ok(found);
    }
    spend_edition_reads(state, caller.id, MORE_EDITIONS)?;
    // What was just read is in the cache.
    read(ALL_EDITION_PAGES).await
}

fn spend_edition_reads(state: &AppState, service: i64, amount: usize) -> Result<(), ApiError> {
    for (sender, amount, limit) in [
        // First whether enough are left for all, which uses none: to be
        // refused for the others costs a service nothing of its own.
        (None, 0, EDITION_READS_PER_MINUTE - amount),
        (Some(service), amount, EDITION_READS_PER_SERVICE),
        (None, amount, EDITION_READS_PER_MINUTE),
    ] {
        state
            .edition_limits
            .spend(sender, amount, limit, state.clock.now())
            .map_err(|retry_after| ApiError::RateLimited {
                code: "acquisition.too_many_requests",
                retry_after,
            })?;
    }
    Ok(())
}

/// How far a service is with an album. Nothing here ends a request: the
/// album stays wanted until the music server has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ReportStatus)]
pub enum ReportStatusDto {
    /// Taken on.
    Accepted,
    Searching,
    Downloading,
    Importing,
    /// Adapter: the files are complete and in place. They go to the sorter;
    /// without one the music server has to find them.
    Delivered,
    /// Adapter: nothing found now. The album goes to the next one.
    NotFound,
    /// Adapter: it can never get this album. It goes to the next one.
    Unavailable,
    /// Adapter: something went wrong, and it will try again.
    Failed,
    /// Sorter: it works on the files.
    Sorting,
    /// Sorter: the files are where the music server finds them.
    Sorted,
    /// Sorter: an admin has to say what the files are (`code`).
    Unclear,
    /// Sorter: the files cannot be sorted (`code`).
    Rejected,
    /// Sorter: back to the adapter, with `code` `wrong_album` or
    /// `incomplete`.
    Returned,
}

impl From<ReportStatusDto> for ReportStatus {
    fn from(s: ReportStatusDto) -> Self {
        match s {
            ReportStatusDto::Accepted => Self::Accepted,
            ReportStatusDto::Searching => Self::Searching,
            ReportStatusDto::Downloading => Self::Downloading,
            ReportStatusDto::Importing => Self::Importing,
            ReportStatusDto::Delivered => Self::Delivered,
            ReportStatusDto::NotFound => Self::NotFound,
            ReportStatusDto::Unavailable => Self::Unavailable,
            ReportStatusDto::Failed => Self::Failed,
            ReportStatusDto::Sorting => Self::Sorting,
            ReportStatusDto::Sorted => Self::Sorted,
            ReportStatusDto::Unclear => Self::Unclear,
            ReportStatusDto::Rejected => Self::Rejected,
            ReportStatusDto::Returned => Self::Returned,
        }
    }
}

impl From<ReportStatus> for ReportStatusDto {
    fn from(s: ReportStatus) -> Self {
        match s {
            ReportStatus::Accepted => Self::Accepted,
            ReportStatus::Searching => Self::Searching,
            ReportStatus::Downloading => Self::Downloading,
            ReportStatus::Importing => Self::Importing,
            ReportStatus::Delivered => Self::Delivered,
            ReportStatus::NotFound => Self::NotFound,
            ReportStatus::Unavailable => Self::Unavailable,
            ReportStatus::Failed => Self::Failed,
            ReportStatus::Sorting => Self::Sorting,
            ReportStatus::Sorted => Self::Sorted,
            ReportStatus::Unclear => Self::Unclear,
            ReportStatus::Rejected => Self::Rejected,
            ReportStatus::Returned => Self::Returned,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusReport {
    status: ReportStatusDto,
    /// Fraction 0–1; read with `downloading` only.
    #[schema(minimum = 0, maximum = 1)]
    progress: Option<f64>,
    /// Why, as a word of lowercase letters and `_`, at most 40 characters;
    /// needed, and read, with `unclear`, `rejected` and `returned` only.
    #[schema(max_length = 40)]
    code: Option<String>,
    /// A short text for admins, shown as one line of plain text; at most
    /// 200 characters. Members never see it.
    #[schema(max_length = 200)]
    message: Option<String>,
    /// Sorter only, and needed: `delivery` of the order. Left out only in a
    /// `sorting` for files nobody reported.
    delivery: Option<i64>,
    /// Sorter only: `decision.id` of the order, if it has one.
    decision: Option<String>,
    /// Sorter only, with `unclear`: what the admin can decide.
    findings: Option<FindingsDto>,
    /// Sorter only, with `sorted`: what is in the music folder now. Without
    /// it Starr expects as many tracks as the usual edition has.
    album: Option<SortedAlbumDto>,
    /// Sorter only, with `sorted` and `returned`: what it decided without
    /// asking; one of each kind at most.
    #[serde(default)]
    decisions: Vec<SorterDecisionDto>,
    /// Sorter only: the audio files as they came, before any was tagged.
    delivered: Option<DeliveredDto>,
    /// Sorter only, with `sorted`: what it can take back now. Also counts if
    /// the order is no longer the sorter's.
    holds: Option<HoldsDto>,
}

/// The album as it lies in the music folder now.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AcquisitionSortedAlbum)]
pub struct SortedAlbumDto {
    /// The release ID of the edition at `MusicBrainz`.
    #[schema(value_type = String)]
    edition: Uuid,
    /// Tracks the edition has.
    #[schema(minimum = 1)]
    tracks: u32,
    /// Those without a file; fewer than `tracks`.
    missing: NamesDto,
}

impl From<SortedAlbumDto> for SortedAlbum {
    fn from(album: SortedAlbumDto) -> Self {
        Self {
            edition: album.edition,
            tracks: album.tracks,
            missing: album.missing.into(),
        }
    }
}

/// What the sorter asks the admin. Names are plain text without control
/// characters.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AcquisitionFindings)]
pub struct FindingsDto {
    /// The state of the files, in up to 100 characters of the sorter's
    /// choice; comes back with the decision.
    basis: String,
    /// The admin had decided, but for another state of the files.
    #[serde(default)]
    changed: bool,
    /// Editions the admin may choose, the likeliest first; at most 10.
    candidates: Vec<CandidateDto>,
    replacement: Option<ReplacementDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AcquisitionCandidate)]
pub struct CandidateDto {
    /// Its release ID at `MusicBrainz`.
    #[schema(value_type = String)]
    edition: Uuid,
    /// When it came out: `1997`, `1997-06` or `1997-06-16`, if known.
    date: Option<String>,
    /// Tracks it has.
    tracks: u32,
    /// Files that are one of them.
    fit: u32,
    /// Tracks without a file.
    missing: NamesDto,
    /// Files that would stay in the incoming folder.
    left: NamesDto,
    /// Why it is not taken unasked: one of the codes of `unclear`.
    reason: String,
}

/// Old files that would go to the bin for the new ones.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AcquisitionReplacement)]
pub struct ReplacementDto {
    /// Comes back if the admin agrees; stands for exactly these files.
    token: String,
    /// The release ID of what the new files are.
    #[schema(value_type = String)]
    edition: Uuid,
    /// Below the music folder.
    folder: String,
    /// All of them: at most 1000, and 100000 bytes.
    files: Vec<String>,
}

impl From<FindingsDto> for Findings {
    fn from(found: FindingsDto) -> Self {
        Self {
            basis: found.basis,
            changed: found.changed,
            candidates: found
                .candidates
                .into_iter()
                .map(|candidate| Candidate {
                    edition: candidate.edition,
                    date: candidate.date,
                    tracks: candidate.tracks,
                    fit: candidate.fit,
                    missing: candidate.missing.into(),
                    left: candidate.left.into(),
                    reason: candidate.reason,
                })
                .collect(),
            replacement: found.replacement.map(|old| Replacement {
                token: old.token,
                edition: old.edition,
                folder: old.folder,
                files: old.files,
            }),
        }
    }
}

/// What a sorter says of the files it means. Others say nothing of it.
fn sorter_word(
    caller: ServiceRole,
    status: ReportStatus,
    body: StatusReport,
) -> Result<SorterWord, ApiError> {
    let word = SorterWord {
        delivery: body.delivery,
        decision: body.decision,
        findings: body.findings.map(Into::into),
        album: body.album.map(Into::into),
        holds: body.holds.map(Into::into),
        decisions: body.decisions.into_iter().map(Into::into).collect(),
        delivered: body.delivered.map(Into::into),
    };
    let fits = match caller {
        ServiceRole::Adapter => word == SorterWord::default(),
        ServiceRole::Sorter => {
            (word.delivery.is_some() || status == ReportStatus::Sorting)
                && (word.findings.is_none() || status == ReportStatus::Unclear)
                && (word.album.is_none() || status == ReportStatus::Sorted)
                && (word.holds.is_none() || status == ReportStatus::Sorted)
                && (word.delivered.is_none() || status != ReportStatus::Sorting)
        }
    };
    if !fits {
        return Err(ApiError::Validation("acquisition.report_invalid"));
    }
    if let Some(findings) = &word.findings {
        findings.check().map_err(invalid)?;
    }
    if let Some(album) = &word.album {
        album.check().map_err(invalid)?;
    }
    if let Some(holds) = &word.holds {
        holds.check().map_err(invalid)?;
    }
    check_decisions(&word.decisions, status).map_err(invalid)?;
    if let Some(delivered) = &word.delivered {
        delivered.check().map_err(invalid)?;
    }
    Ok(word)
}

/// Where the order stands in Starr, whatever was reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = OrderState)]
pub enum OrderStateDto {
    /// The report was taken.
    Open,
    /// The music server has it, or an admin said so. Nothing left to do.
    Arrived,
    /// This service does not have it (any more): nobody wants it, or
    /// another one has it. Stop working on it. For a sorter also: the report
    /// is about an earlier delivery, or the admin has decided since; read the
    /// order again.
    Withdrawn,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReportTaken {
    order: OrderStateDto,
    /// For the sorter, with `sorting`: as in the order, but as it is now. It
    /// asks right before old files go.
    #[serde(skip_serializing_if = "Option::is_none")]
    old_files: Option<OldFilesDto>,
}

/// EXPERIMENTAL. Report how far a service you run is with an album it has.
/// The last report counts; without one for 24 hours an adapter loses the
/// album to the next one. A report never finishes a request: the music
/// server does. Needs the service's key (`Authorization: Bearer`), not a
/// session; at most 120 calls a minute.
#[utoipa::path(post, path = "/api/v1/acquisition/wanted/{id}/status", tag = "acquisition",
    params(("id" = i64, Path, description = "ID of an order from the list")),
    request_body = StatusReport,
    responses(
        (status = 200, body = ReportTaken),
        (status = 401, description = "`auth.unauthenticated` (no key, or not a current one)", body = ErrorBody),
        (status = 404, description = "`acquisition.order_not_found`: the service never had such an order", body = ErrorBody),
        (status = 413, description = "`acquisition.report_too_large`", body = ErrorBody),
        (status = 422, description = "`acquisition.report_invalid` (not a report: unknown status or field, no JSON), `acquisition.status_of_other_role` (a status of the sorter from an adapter, or the other way round), `acquisition.progress_invalid`, `acquisition.code_invalid`, `acquisition.message_too_long`", body = ErrorBody),
        (status = 429, description = "`acquisition.too_many_requests`; `Retry-After` says when to go on", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn report_status(
    ServiceKey(caller): ServiceKey,
    State(state): State<AppState>,
    Path(id): Path<String>,
    mut request: Request,
) -> Result<Json<ReportTaken>, ApiError> {
    let longest = match caller.role {
        ServiceRole::Adapter => MAX_REPORT_BYTES,
        ServiceRole::Sorter => MAX_SORTER_REPORT_BYTES,
    };
    DefaultBodyLimit::max(longest).apply(&mut request);
    let body = Json::<StatusReport>::from_request(request, &state).await;
    let Json(body) = body.map_err(|rejection| refused(&rejection))?;
    let report = ServiceReport::new(
        body.status.into(),
        body.progress,
        body.code.as_deref(),
        body.message.as_deref(),
        state.clock.now(),
    )
    .map_err(invalid)?;
    if report.status.role() != caller.role {
        return Err(ApiError::Validation("acquisition.status_of_other_role"));
    }
    let word = sorter_word(caller.role, report.status, body)?;
    // An ID that is no number reads like any other unknown one.
    let id = id.parse().ok();
    let order = match id {
        Some(id) => state.db.report_on_order(caller, id, &report, &word).await?,
        None => None,
    }
    .ok_or(ApiError::NotFound("acquisition.order_not_found"))?;
    let old_files = match id {
        Some(id) if order == OrderState::Open && report.status == ReportStatus::Sorting => {
            state.db.old_files(id).await?.map(Into::into)
        }
        _ => None,
    };
    let in_place = matches!(
        report.status,
        ReportStatus::Delivered | ReportStatus::Sorted
    );
    if order == OrderState::Open && in_place {
        // The report is taken: that Starr looks later is no failure of it.
        match starr_worker::look_for_delivered(&state.db, state.clock.now()).await {
            Ok(()) => state.wake.notify_one(),
            Err(err) => tracing::warn!(error = %err, "asking for an early inventory.sync failed"),
        }
    }
    Ok(Json(ReportTaken {
        order: match order {
            OrderState::Open => OrderStateDto::Open,
            OrderState::Arrived => OrderStateDto::Arrived,
            OrderState::Withdrawn => OrderStateDto::Withdrawn,
        },
        old_files,
    }))
}
