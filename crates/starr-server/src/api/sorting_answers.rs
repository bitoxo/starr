//! EXPERIMENTAL: several answers at once to what the sorter asks, which can
//! be undone for ten seconds; and trying once more what it could not sort.
//! One answer at a time, and letting old files go, is in [`super::sorting`]
//! and [`super::corrections`].

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::json;
use starr_db::sorter_answers::{Heard, UNDO_WITHIN, Word};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::common::audit;
use super::error::{ApiError, ErrorBody};
use crate::AppState;
use crate::auth::AdminSession;

const INVALID: ApiError = ApiError::Validation("sorting.answers_invalid");

/// Answers in one call.
const MAX_ANSWERS: usize = 200;

pub(super) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(give_answers))
        .routes(routes!(undo_answers))
        .routes(routes!(sort_again))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SortingAnswers {
    /// 1 to 200, each about another album.
    answers: Vec<SortingAnswer>,
}

/// `take`: the files are this edition, one of the question's candidates.
/// `again`: they are another album; the service that brought them gets it
/// again. `keep_old`: the old files named in the question stay and are right,
/// and the album is there with them; the new ones are not needed.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(tag = "answer", rename_all = "snake_case", deny_unknown_fields)]
pub enum SortingAnswer {
    Take {
        #[serde(rename = "acquisitionId")]
        acquisition_id: i64,
        /// The ID of the question.
        question: String,
        /// The release ID of the edition.
        #[schema(value_type = String)]
        edition: Uuid,
    },
    Again {
        #[serde(rename = "acquisitionId")]
        acquisition_id: i64,
        /// The number of the delivery that is asked about.
        delivery: i64,
    },
    KeepOld {
        #[serde(rename = "acquisitionId")]
        acquisition_id: i64,
        /// The ID of the question.
        question: String,
    },
}

impl From<SortingAnswer> for (i64, Word) {
    fn from(answer: SortingAnswer) -> Self {
        match answer {
            SortingAnswer::Take {
                acquisition_id,
                question,
                edition,
            } => (acquisition_id, Word::Take { question, edition }),
            SortingAnswer::Again {
                acquisition_id,
                delivery,
            } => (acquisition_id, Word::Again { delivery }),
            SortingAnswer::KeepOld {
                acquisition_id,
                question,
            } => (acquisition_id, Word::KeepOld { question }),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SortingAnswersTaken {
    /// One for each answer, in their order.
    results: Vec<SortingAnswerResult>,
    /// For all that were taken; absent when none was.
    undo: Option<SortingUndo>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SortingAnswerResult {
    acquisition_id: i64,
    result: SortingAnswerOutcome,
    /// With `impossible`: `sorting.edition_not_offered`,
    /// `sorting.no_old_files`, `acquisitions.correction_open` (the sorter has
    /// not done what was said before) or `acquisitions.files_in_use`.
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'static str>,
}

/// `outdated`: somebody answered already, or the sorter asks something else
/// by now, or nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum SortingAnswerOutcome {
    Taken,
    Outdated,
    Impossible,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SortingUndo {
    /// For `DELETE /api/v1/admin/sorting/answers/{id}`.
    id: String,
    /// So long from now.
    seconds: i64,
}

impl SortingAnswerResult {
    const fn new(acquisition_id: i64, heard: Heard) -> Self {
        use SortingAnswerOutcome::{Impossible, Outdated, Taken};
        let (result, code) = match heard {
            Heard::Taken => (Taken, None),
            Heard::Outdated => (Outdated, None),
            Heard::NotOffered => (Impossible, Some("sorting.edition_not_offered")),
            Heard::NoOldFiles => (Impossible, Some("sorting.no_old_files")),
            Heard::Open => (Impossible, Some("acquisitions.correction_open")),
            Heard::InUse => (Impossible, Some("acquisitions.files_in_use")),
        };
        Self {
            acquisition_id,
            result,
            code,
        }
    }
}

/// EXPERIMENTAL. Answer what the sorter asks about several albums. Each
/// answer stands for itself: one that comes too late holds up no other. They
/// count after ten seconds, whether or not anybody asks again; until then
/// they can be undone, nobody is asked about these albums, and the sorter
/// does nothing with them. An answer comes to nothing if its question has
/// changed by then.
#[utoipa::path(post, path = "/api/v1/admin/sorting/answers", tag = "requests",
    request_body = SortingAnswers,
    responses(
        (status = 200, body = SortingAnswersTaken),
        (status = 422, body = ErrorBody, description = "`sorting.answers_invalid`: none was taken"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn give_answers(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    body: Result<Json<SortingAnswers>, JsonRejection>,
) -> Result<Json<SortingAnswersTaken>, ApiError> {
    let Json(body) = body.map_err(|_| INVALID)?;
    if !(1..=MAX_ANSWERS).contains(&body.answers.len()) {
        return Err(INVALID);
    }
    let answers: Vec<(i64, Word)> = body.answers.into_iter().map(Into::into).collect();
    let id = Uuid::new_v4();
    let by = &session.subject.username;
    let clock = || state.clock.now();
    let heard = state.db.keep_answers(&answers, by, id, clock).await?;
    let undo = heard.contains(&Heard::Taken).then(|| SortingUndo {
        id: id.to_string(),
        seconds: UNDO_WITHIN.num_seconds(),
    });
    let results = answers.iter().zip(heard);
    Ok(Json(SortingAnswersTaken {
        results: results
            .map(|((id, _), heard)| SortingAnswerResult::new(*id, heard))
            .collect(),
        undo,
    }))
}

/// EXPERIMENTAL. Undo the answers given in one call, within ten seconds. The
/// questions are open again, as they were.
#[utoipa::path(delete, path = "/api/v1/admin/sorting/answers/{id}", tag = "requests",
    params(("id" = String, Path, description = "`undo.id` of the answers")),
    responses(
        (status = 204, description = "None of them counts"),
        (status = 409, body = ErrorBody, description = "`sorting.too_late`: they count by now, or were undone before"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn undo_answers(
    _: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    const TOO_LATE: ApiError = ApiError::Conflict("sorting.too_late");
    let id = Uuid::parse_str(&id).map_err(|_| TOO_LATE)?;
    if state.db.undo_answers(id, state.clock.now()).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(TOO_LATE)
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SortAgain {
    /// Only this album, whatever kept the sorter from sorting it.
    acquisition_id: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SortedAgain {
    /// So many are tried again.
    albums: u64,
}

/// EXPERIMENTAL. Let the sorter try again what it could not sort, once the
/// cause is gone. Without an album: all whose folder it did not find, and
/// what it waits with because of a fault it told, such as a full disk. It
/// also goes on by itself: it looks for a missing folder every 30 seconds,
/// and tries again 1 to 30 minutes after another fault.
#[utoipa::path(post, path = "/api/v1/admin/sorting/retry", tag = "requests",
    request_body = SortAgain,
    responses(
        (status = 200, body = SortedAgain),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn sort_again(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Json(body): Json<SortAgain>,
) -> Result<Json<SortedAgain>, ApiError> {
    let only = body.acquisition_id;
    let albums = state.db.sort_again(only, state.clock.now()).await?;
    if albums > 0 {
        let details = json!({ "acquisitionId": only, "albums": albums });
        audit(
            &state,
            &session.subject,
            "sorting.retry",
            None,
            Some(details),
        )
        .await?;
    }
    Ok(Json(SortedAgain { albums }))
}
