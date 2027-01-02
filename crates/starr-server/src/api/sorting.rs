//! EXPERIMENTAL: what the sorter needs to know from the admin. It sorts
//! what is clear by itself; about the rest it asks a question, and the
//! admin answers with one of the editions it names, or lets it put the old
//! files it names into the bin.
//!
//! Every answer names the question it is for. A question is answered once,
//! and it is another one as soon as the files are, so an answer that comes
//! late, twice or from an old page does nothing.

use std::collections::HashMap;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use starr_adapter_musicbrainz::ALL_EDITION_PAGES;
use starr_core::editions::Edition;
use starr_core::sorting::{Candidate, Findings, Names, Replacement};
use starr_db::acquisition_sorting::{Answer, Answered, PastDelivery, Sorting};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::acquisition::ReportStatusDto;
use super::common::audit;
use super::decisions::SorterDelivery;
use super::error::{ApiError, ErrorBody};
use crate::AppState;
use crate::auth::AdminSession;

const NOT_FOUND: ApiError = ApiError::NotFound("sorting.not_found");

pub(super) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(get_sorting))
        .routes(routes!(choose_edition))
        .routes(routes!(replace_files))
}

/// Up to 20 names, and how many there are.
#[derive(Debug, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = SortingNames)]
pub struct NamesDto {
    count: u32,
    first: Vec<String>,
}

impl From<Names> for NamesDto {
    fn from(names: Names) -> Self {
        Self {
            count: names.count,
            first: names.first,
        }
    }
}

impl From<NamesDto> for Names {
    fn from(names: NamesDto) -> Self {
        Self {
            count: names.count,
            first: names.first,
        }
    }
}

/// Where the sorter is with an album's files.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumSorting {
    /// The number of the delivery, counted for this album.
    delivery: i64,
    /// `delivered` until the sorter begins.
    status: ReportStatusDto,
    /// Why, with `unclear` and `rejected`.
    code: Option<String>,
    /// The sorter's own words, in English.
    message: Option<String>,
    reported_at: Option<DateTime<Utc>>,
    /// What the admin can decide now; absent when there is nothing.
    question: Option<SortingQuestion>,
    /// The admin's last answer for these files.
    decision: Option<SortingDecision>,
    /// Every delivery for the album that is remembered, the first one first,
    /// with what was decided about it. The last can be the one above.
    deliveries: Vec<SorterDelivery>,
    /// The files in question were sent back as this delivery. No service
    /// brought anything better, so the admin can take them as they are, or
    /// start the album over.
    revived: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SortingQuestion {
    /// Goes with the answer.
    id: String,
    /// There was an answer already, but the files have changed since: it was
    /// not carried out.
    changed: bool,
    /// Editions to choose from, the likeliest first; up to 10. Empty when
    /// the edition is not in question.
    candidates: Vec<SortingCandidate>,
    /// Old files that are in the way and may be replaced.
    replacement: Option<SortingReplacement>,
    /// `false` when the catalog did not answer in time: titles, dates, countries and
    /// formats are missing then.
    editions_known: bool,
}

/// An edition and what tells it from the others; only the ID is always there.
#[derive(Debug, Default, Serialize, ToSchema)]
pub struct SortingEdition {
    /// Its release ID at `MusicBrainz`.
    id: String,
    title: Option<String>,
    /// `1997`, `1997-06` or `1997-06-16`.
    date: Option<String>,
    /// Two letters, or `XW` for the whole world.
    country: Option<String>,
    /// `Official`, `Promotion`, `Bootleg`, … as `MusicBrainz` spells it.
    status: Option<String>,
    barcode: Option<String>,
    /// One for each medium: `CD`, `Digital Media`, …
    formats: Vec<String>,
}

/// An edition, and what comes of choosing it.
#[derive(Debug, Serialize, ToSchema)]
pub struct SortingCandidate {
    edition: SortingEdition,
    /// Tracks it has.
    tracks: u32,
    /// Files that are one of them.
    fit: u32,
    /// Tracks without a file: the album would lack them.
    missing: NamesDto,
    /// Files that are no track of it: they would stay in the incoming
    /// folder.
    left: NamesDto,
    /// Why the sorter does not take it unasked: a code of `unclear`.
    reason: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SortingReplacement {
    /// The edition the new files are. They have all of its tracks.
    edition: SortingEdition,
    /// In the music folder.
    folder: String,
    count: usize,
    /// The names of all files that go to the bin, below `folder`. An old
    /// cover stays if there turns out to be no new one.
    files: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SortingDecision {
    /// The edition chosen, by its release ID.
    edition: Option<String>,
    /// Old files may go; ends with the sorter's next answer.
    replace: bool,
    at: Option<DateTime<Utc>>,
}

/// EXPERIMENTAL. What the sorter found about an album's files and what the
/// admin can decide.
#[utoipa::path(get, path = "/api/v1/admin/acquisitions/{id}/sorting", tag = "requests",
    params(("id" = i64, Path, description = "Acquisition id")),
    responses(
        (status = 200, body = AlbumSorting),
        (status = 404, body = ErrorBody, description = "`sorting.not_found`: the sorter does not have it, or is done"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn get_sorting(
    _: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<AlbumSorting>, ApiError> {
    state.db.settle_answers(state.clock.now()).await?;
    let found = state.db.sorting(id).await?.ok_or(NOT_FOUND)?;
    let editions = match &found.question {
        Some((_, asked)) if !asked.candidates.is_empty() || asked.replacement.is_some() => {
            editions(&state, found.release_group).await
        }
        _ => Some(HashMap::new()),
    };
    let past = state.db.past_deliveries(&[id]).await?;
    Ok(Json(AlbumSorting::new(found, past, editions)))
}

/// How long the admin waits for the titles and dates of the editions. Many of
/// them can take minutes; what was read by then is at hand the next time.
const EDITIONS_WAIT: Duration = Duration::from_secs(10);

/// The album's editions by ID; `None` if they cannot be read now. The sorter
/// asked for them before, so mostly they are at hand.
pub(super) async fn editions(
    state: &AppState,
    album: Option<Uuid>,
) -> Option<HashMap<Uuid, Edition>> {
    let musicbrainz = state.catalog.musicbrainz_lookups(&state.db).await.ok()?;
    let reading = musicbrainz.catalog.editions(album?, ALL_EDITION_PAGES);
    let Ok(found) = tokio::time::timeout(EDITIONS_WAIT, reading).await else {
        tracing::info!("the editions the sorter asks about take too long to read");
        return None;
    };
    let found = found.inspect_err(|err| {
        tracing::warn!(error = %err, "cannot read the editions the sorter asks about");
    });
    Some(
        found
            .ok()?
            .editions
            .into_iter()
            .map(|e| (e.id, e))
            .collect(),
    )
}

impl AlbumSorting {
    fn new(
        found: Sorting,
        past: Vec<PastDelivery>,
        editions: Option<HashMap<Uuid, Edition>>,
    ) -> Self {
        let editions_known = editions.is_some();
        let mut editions = editions.unwrap_or_default();
        let decided = found.edition.is_some() || found.replace;
        Self {
            delivery: found.delivery,
            status: found.status.into(),
            code: found.code,
            message: found.text,
            reported_at: found.at,
            question: found
                .question
                .map(|(id, asked)| SortingQuestion::new(id, asked, &mut editions, editions_known)),
            decision: decided.then(|| SortingDecision {
                edition: found.edition.map(|edition| edition.to_string()),
                replace: found.replace,
                at: found.decided_at,
            }),
            deliveries: past.into_iter().map(Into::into).collect(),
            revived: found.revived,
        }
    }
}

impl SortingQuestion {
    fn new(
        id: String,
        asked: Findings,
        editions: &mut HashMap<Uuid, Edition>,
        editions_known: bool,
    ) -> Self {
        let mut edition = |id: Uuid| SortingEdition::new(id, editions.remove(&id));
        Self {
            id,
            changed: asked.changed,
            candidates: asked
                .candidates
                .into_iter()
                .map(|candidate: Candidate| SortingCandidate {
                    edition: edition(candidate.edition),
                    tracks: candidate.tracks,
                    fit: candidate.fit,
                    missing: candidate.missing.into(),
                    left: candidate.left.into(),
                    reason: candidate.reason,
                })
                .collect(),
            replacement: asked
                .replacement
                .map(|old: Replacement| SortingReplacement {
                    edition: edition(old.edition),
                    folder: old.folder,
                    count: old.files.len(),
                    files: old.files,
                }),
            editions_known,
        }
    }
}

impl SortingEdition {
    pub(super) fn new(id: Uuid, known: Option<Edition>) -> Self {
        let id = id.to_string();
        let Some(known) = known else {
            return Self {
                id,
                ..Self::default()
            };
        };
        Self {
            id,
            title: Some(known.title),
            date: known.date,
            country: known.country,
            status: known.status,
            barcode: known.barcode,
            formats: known.media.into_iter().filter_map(|m| m.format).collect(),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChooseEdition {
    /// The ID of the question.
    question: String,
    /// The release ID of one of its candidates.
    edition: String,
}

/// EXPERIMENTAL. Say which edition an album's files are, one of those the
/// sorter names. It tries again by itself and takes this one; files that are
/// no track of it stay in the incoming folder. For later deliveries of the
/// album it counts more than any other edition, but enough of the files have
/// to fit it.
#[utoipa::path(put, path = "/api/v1/admin/acquisitions/{id}/sorting/edition", tag = "requests",
    params(("id" = i64, Path, description = "Acquisition id")),
    request_body = ChooseEdition,
    responses(
        (status = 204, description = "The sorter tries again"),
        (status = 404, body = ErrorBody, description = "`sorting.not_found`: the sorter does not have it, or is done"),
        (status = 409, body = ErrorBody, description = "`sorting.outdated`: answered already, or the sorter asks something else by now; read it again"),
        (status = 422, body = ErrorBody, description = "`sorting.edition_not_offered`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn choose_edition(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ChooseEdition>,
) -> Result<StatusCode, ApiError> {
    const NOT_OFFERED: ApiError = ApiError::Validation("sorting.edition_not_offered");
    let edition = Uuid::parse_str(&body.edition).map_err(|_| NOT_OFFERED)?;
    let date = edition_date(&state, id, edition).await?;
    let answer = Answer::Edition { id: edition, date };
    let by = &session.subject.username;
    let (title, _) = tell_sorter(&state, id, &body.question, answer, by, NOT_OFFERED).await?;
    audit(
        &state,
        &session.subject,
        "sorting.choose_edition",
        Some(&title),
        Some(json!({ "acquisitionId": id, "edition": edition })),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReplaceFiles {
    /// The ID of the question that lists the old files.
    question: String,
}

/// EXPERIMENTAL. Take the new files and put the old ones, which the question
/// lists, into the bin for 30 days. This is for exactly these files, once:
/// if any of them has changed, or there is one more, the sorter replaces
/// nothing and asks again.
#[utoipa::path(post, path = "/api/v1/admin/acquisitions/{id}/sorting/replace", tag = "requests",
    params(("id" = i64, Path, description = "Acquisition id")),
    request_body = ReplaceFiles,
    responses(
        (status = 204, description = "The sorter tries again"),
        (status = 404, body = ErrorBody, description = "`sorting.not_found`: the sorter does not have it, or is done"),
        (status = 409, body = ErrorBody, description = "`sorting.outdated` (answered already, or the sorter asks something else by now; read it again), `sorting.nothing_to_replace` (the question lists no old files)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn replace_files(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ReplaceFiles>,
) -> Result<StatusCode, ApiError> {
    let none = ApiError::Conflict("sorting.nothing_to_replace");
    let (title, old) = tell_sorter(
        &state,
        id,
        &body.question,
        Answer::Replace,
        &session.subject.username,
        none,
    )
    .await?;
    let old = old.map(|old| json!({ "folder": old.folder, "files": old.files.len() }));
    audit(
        &state,
        &session.subject,
        "sorting.replace",
        Some(&title),
        Some(json!({ "acquisitionId": id, "replaced": old })),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// How long an answer waits for the date of the edition. The dialog has read
/// them, so mostly they are at hand.
const DATE_WAIT: Duration = Duration::from_secs(2);

/// When `edition` of the album came out, as far as it can be read now: the
/// history names it by that.
async fn edition_date(
    state: &AppState,
    id: i64,
    edition: Uuid,
) -> Result<Option<String>, ApiError> {
    let album = state.db.sorting(id).await?.ok_or(NOT_FOUND)?.release_group;
    let Ok(known) = tokio::time::timeout(DATE_WAIT, editions(state, album)).await else {
        tracing::info!("the history does not say when the chosen edition came out: too slow");
        return Ok(None);
    };
    let known = known.unwrap_or_default();
    Ok(known.get(&edition).and_then(|e| e.date.clone()))
}

/// The album's title, and what is to be replaced.
async fn tell_sorter(
    state: &AppState,
    id: i64,
    question: &str,
    answer: Answer,
    by: &str,
    not_offered: ApiError,
) -> Result<(String, Option<Replacement>), ApiError> {
    let title = state.db.sorting(id).await?.ok_or(NOT_FOUND)?.title;
    let now = state.clock.now();
    match state
        .db
        .answer_sorter(id, question, answer, by, now)
        .await?
    {
        Answered::Taken(replacement) => Ok((title, replacement)),
        Answered::NotFound => Err(NOT_FOUND),
        Answered::Outdated => Err(ApiError::Conflict("sorting.outdated")),
        Answered::NotOffered => Err(not_offered),
    }
}
