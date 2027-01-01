//! EXPERIMENTAL: an admin takes back what was decided about an album. The
//! files are wrong, or not good enough; those from before shall be there
//! again; or a delivery that was sent back is taken after all.
//!
//! Only the sorter moves files. It reads what to do with its list of orders
//! and says what came of it; the admin hears at once that it will be done.

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use starr_core::auth::Subject;
use starr_core::sorting::{
    Corrected, CorrectionOutcome, HeldBin, Holds, Looked, OtherEdition, OtherEditions, SortedAlbum,
};
use starr_core::turns::ServiceRole;
use starr_db::acquisition_services::Caller;
use starr_db::sorter_corrections::{
    Brief, Fault, InPlace, MovesFiles, OpenCorrection, OpenEdition, PastCorrection, Said,
    kept_until,
};
use utoipa::ToSchema;
use utoipa_axum::router::{OpenApiRouter, UtoipaMethodRouterExt};
use utoipa_axum::routes;
use uuid::Uuid;

use super::acquisition::SortedAlbumDto;
use super::common::audit;
use super::error::{ApiError, ErrorBody};
use super::requests::admin_actor;
use super::sorting::NamesDto;
use crate::AppState;
use crate::auth::AdminSession;
use crate::auth::service_key::ServiceKey;

const MAX_BYTES: usize = 256 * 1024;

pub(super) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(report_wrong_album))
        .routes(routes!(put_album_back))
        .routes(routes!(report_correction).layer(DefaultBodyLimit::max(MAX_BYTES)))
}

/// What is wrong with the files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AlbumFault)]
pub enum FaultDto {
    /// They are another album. The request is open again, and nobody is
    /// notified.
    #[default]
    Wrong,
    /// They are the album, and better ones are wanted. They stay until those
    /// are there, and so does the request.
    Poor,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct WrongAlbumReport {
    #[serde(default)]
    reason: FaultDto,
    /// `run` of the files as you saw them (`files` of the request). With it
    /// the sorter moves wrong files to the bin, and old ones that were
    /// replaced by them return; without it no file is touched.
    #[schema(value_type = Option<String>)]
    run: Option<Uuid>,
    /// Instead of `run`: the number of the delivery the sorter asks about.
    /// Then it is said of that one only. If the sorter asks about another by
    /// now, or about none, or about files an admin put there, nothing changes
    /// (`acquisitions.outdated`).
    delivery: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PutBack {
    /// `run` of the files as you saw them. Needed without `delivery`.
    #[schema(value_type = Option<String>)]
    run: Option<Uuid>,
    /// Take this delivery, which was sent back, as it is. Without it, what
    /// went to the bin last returns, and what is there now goes there.
    delivery: Option<i64>,
}

/// When files move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FilesMove {
    /// The sorter does it once it is done with what it is doing.
    AfterThisStep,
    /// No file is moved for it.
    None,
}

/// What a music server does not give back when files change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LostKind {
    /// Stars, play counts and playlist entries that members gave the files
    /// that go.
    GivenSince,
    /// Entries in playlists, when files have other names than before.
    PlaylistEntries,
    /// The star of the album.
    AlbumStar,
    /// Everything, if the server is set to forget files that are missing.
    AllIfPurging,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LostOnServer {
    server: String,
    what: Vec<LostKind>,
}

/// Your word is taken.
#[derive(Debug, Serialize, ToSchema)]
pub struct CorrectionTaken {
    /// Its ID in the history of the request.
    correction: String,
    files: FilesMove,
    /// What members may lose for good. Empty when no file moves now.
    lost: Vec<LostOnServer>,
}

/// What each kind of server was measured to lose.
fn lost(adapter: &str) -> Vec<LostKind> {
    use LostKind::{AlbumStar, AllIfPurging, GivenSince, PlaylistEntries};
    match adapter {
        "jellyfin" => vec![GivenSince, PlaylistEntries],
        "emby" => vec![GivenSince, PlaylistEntries, AlbumStar],
        "navidrome" => vec![GivenSince, AllIfPurging],
        _ => vec![GivenSince],
    }
}

/// Say that the files of an album are not right. `wrong`: another album was
/// delivered; the service that brought it gets it again and is told so, the
/// second time the next one does. An album that counts as arrived, however
/// that came, is wanted again: the files your music server has of it don't
/// count until others were delivered. `poor`: the album stays available, and
/// a service looks for better files. Either way the same files are not taken
/// for this album again, whoever brings them. Nobody is notified.
#[utoipa::path(post, path = "/api/v1/admin/acquisitions/{id}/wrong-album", tag = "requests",
    params(("id" = i64, Path, description = "Acquisition id")),
    request_body = Option<WrongAlbumReport>,
    responses(
        (status = 200, body = CorrectionTaken),
        (status = 404, body = ErrorBody, description = "`acquisitions.not_found` (also when a download service gets it)"),
        (status = 409, body = ErrorBody, description = "`acquisitions.nothing_delivered`, `acquisitions.outdated` (`run` is of an earlier state, or the sorter doesn't ask about `delivery`), `acquisitions.files_in_use` (the sorter is at work on a delivery), `acquisitions.correction_open` (it has not done what was said before)"),
        (status = 422, body = ErrorBody, description = "`acquisitions.correction_invalid`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn report_wrong_album(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    body: Result<Option<Json<WrongAlbumReport>>, JsonRejection>,
) -> Result<Json<CorrectionTaken>, ApiError> {
    let body = body.map_err(|_| INVALID)?;
    let body = body.map_or_default(|Json(body)| body);
    let (fault, action) = match body.reason {
        FaultDto::Wrong => (Fault::Wrong, "acquisition.wrong_album"),
        FaultDto::Poor => (Fault::Poor, "acquisition.poor_album"),
    };
    let actor = admin_actor(&session);
    let now = state.clock.now();
    let said = state
        .db
        .refuse_files_there(id, fault, body.run, body.delivery, actor, now);
    let taken = taken(&state, said.await?).await?;
    log(&state, &session.subject, action, id, None).await?;
    Ok(Json(taken))
}

/// Take back what was decided about the files of an album: what went to the
/// bin last returns and what is there now goes there, or a delivery that was
/// sent back is taken as it is. From then on these files are right for
/// Starr. Doing it again undoes it, as long as the bin has the others (30
/// days).
#[utoipa::path(post, path = "/api/v1/admin/acquisitions/{id}/put-back", tag = "requests",
    params(("id" = i64, Path, description = "Acquisition id")),
    request_body = PutBack,
    responses(
        (status = 200, body = CorrectionTaken),
        (status = 404, body = ErrorBody, description = "`acquisitions.not_found` (also when a download service gets it)"),
        (status = 409, body = ErrorBody, description = "`acquisitions.nothing_to_put_back` (nothing in the bin, or not for much longer; no sorter), `acquisitions.cannot_take` (nothing is known of the delivery that fits, or it is older than 28 days), `acquisitions.outdated`, `acquisitions.files_in_use`, `acquisitions.correction_open`"),
        (status = 422, body = ErrorBody, description = "`acquisitions.correction_invalid` (neither `run` nor `delivery`)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn put_album_back(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    body: Result<Json<PutBack>, JsonRejection>,
) -> Result<Json<CorrectionTaken>, ApiError> {
    let Json(body) = body.map_err(|_| INVALID)?;
    let (actor, now) = (admin_actor(&session), state.clock.now());
    let (said, action) = match (body.delivery, body.run) {
        (Some(delivery), run) => {
            let said = state.db.take_delivery(id, delivery, run, actor, now);
            (said.await?, "acquisition.take_delivery")
        }
        (None, Some(run)) => {
            let said = state.db.put_album_back(id, run, actor, now);
            (said.await?, "acquisition.put_back")
        }
        (None, None) => return Err(INVALID),
    };
    let taken = taken(&state, said).await?;
    let delivery = body.delivery.map(|delivery| ("delivery", delivery.into()));
    log(&state, &session.subject, action, id, delivery).await?;
    Ok(Json(taken))
}

pub(super) const INVALID: ApiError = ApiError::Validation("acquisitions.correction_invalid");
pub(super) const NOT_FOUND: ApiError = ApiError::NotFound("acquisitions.not_found");

pub(super) async fn taken(state: &AppState, said: Said) -> Result<CorrectionTaken, ApiError> {
    let (id, moves) = match said {
        Said::Taken { id, moves } => (id, moves),
        Said::NotFound => return Err(NOT_FOUND),
        Said::NothingDelivered => {
            return Err(ApiError::Conflict("acquisitions.nothing_delivered"));
        }
        Said::NothingToPutBack => {
            return Err(ApiError::Conflict("acquisitions.nothing_to_put_back"));
        }
        Said::Outdated => return Err(ApiError::Conflict("acquisitions.outdated")),
        Said::InUse => return Err(ApiError::Conflict("acquisitions.files_in_use")),
        Said::Open => return Err(ApiError::Conflict("acquisitions.correction_open")),
        Said::CannotTake => return Err(ApiError::Conflict("acquisitions.cannot_take")),
        Said::NoSorter => return Err(ApiError::Conflict("acquisitions.no_sorter")),
        Said::NotOffered => return Err(ApiError::Conflict("acquisitions.edition_not_offered")),
        Said::AlreadyThis => return Err(ApiError::Conflict("acquisitions.edition_already_there")),
    };
    let servers = if moves {
        state.db.server_scans(state.clock.now()).await?
    } else {
        Vec::new()
    };
    let servers = servers.into_iter().map(|server| LostOnServer {
        what: lost(&server.adapter_type),
        server: server.name,
    });
    Ok(CorrectionTaken {
        correction: id.to_string(),
        files: if moves {
            FilesMove::AfterThisStep
        } else {
            FilesMove::None
        },
        lost: servers.collect(),
    })
}

pub(super) async fn log(
    state: &AppState,
    subject: &Subject,
    action: &str,
    id: i64,
    about: Option<(&str, Value)>,
) -> Result<(), ApiError> {
    let found = state.db.list_acquisitions(Some(id), None).await?.pop();
    let title = found.ok_or(NOT_FOUND)?.title;
    let mut details = json!({ "acquisitionId": id });
    if let Some((name, value)) = about {
        details[name] = value;
    }
    audit(state, subject, action, Some(&title), Some(details)).await
}

/// What the sorter has to do in the music folder for an admin.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AcquisitionCorrection)]
pub struct CorrectionDto {
    id: String,
    order: i64,
    release_group: String,
    kind: CorrectionKindDto,
    /// The state of the album's folder it is for, as the sorter called it.
    run: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AcquisitionCorrectionKind)]
pub enum CorrectionKindDto {
    /// What the sorter put there goes to the bin; what it replaced returns.
    Wrong,
    /// What went to the bin last returns, whatever it is; what is there goes.
    PutBack,
}

impl From<OpenCorrection> for CorrectionDto {
    fn from(open: OpenCorrection) -> Self {
        Self {
            id: open.id.to_string(),
            order: open.acquisition_id,
            release_group: open.release_group.to_string(),
            kind: match open.word {
                MovesFiles::Wrong => CorrectionKindDto::Wrong,
                MovesFiles::PutBack => CorrectionKindDto::PutBack,
            },
            run: open.run.to_string(),
        }
    }
}

/// What the sorter `caller` has to do.
pub(super) async fn open(state: &AppState, caller: Caller) -> Result<Vec<CorrectionDto>, ApiError> {
    if caller.role != ServiceRole::Sorter {
        return Ok(Vec::new());
    }
    let open = state.db.open_corrections(caller).await?;
    Ok(open.into_iter().map(Into::into).collect())
}

/// An album that may be another edition than it was sorted as.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AcquisitionOtherEdition)]
pub struct EditionTaskDto {
    /// `GET /api/v1/acquisition/corrections/{id}` has the album and its
    /// editions, and the answer goes there too.
    id: String,
    order: i64,
    release_group: String,
    /// The state of the album's folder it is for, as the sorter called it.
    run: String,
    /// The files get the names and tags of this edition. Without it, the
    /// sorter only says which editions they can be, and moves nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    choose: Option<ChosenEditionDto>,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = AcquisitionChosenEdition)]
pub struct ChosenEditionDto {
    /// Its release ID.
    edition: String,
    /// The `plan` the sorter named for it: if anything else would come of it
    /// by now, no file is moved.
    plan: String,
}

impl From<OpenEdition> for EditionTaskDto {
    fn from(open: OpenEdition) -> Self {
        Self {
            id: open.id.to_string(),
            order: open.acquisition_id,
            release_group: open.release_group.to_string(),
            run: open.run.to_string(),
            choose: open.choose.map(|(edition, plan)| ChosenEditionDto {
                edition: edition.to_string(),
                plan,
            }),
        }
    }
}

/// Which albums the sorter `caller` has to look at or make another edition.
pub(super) async fn editions(
    state: &AppState,
    caller: Caller,
) -> Result<Vec<EditionTaskDto>, ApiError> {
    let open = state.db.open_editions(caller).await?;
    Ok(open.into_iter().map(Into::into).collect())
}

/// What an admin said about files for this album, for the sorter only.
#[derive(Debug, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AcquisitionBrief)]
pub struct BriefDto {
    /// Files that were refused for it before. If a service brings the same
    /// ones, they go back at once.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    refused: Vec<RefusedFilesDto>,
    /// An admin takes these files as they are.
    #[serde(skip_serializing_if = "Option::is_none")]
    take: Option<TakeDto>,
    /// Which files in the music folder may go for the new ones.
    #[serde(skip_serializing_if = "Option::is_none")]
    may_replace: Option<MayReplaceDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    old_files: Option<OldFilesDto>,
}

/// The sorter may decide by itself about old files that are in the way of a
/// delivery. Absent: an admin has a word on this album, and is asked.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = AcquisitionOldFiles)]
pub struct OldFilesDto {
    /// The kinds of all music servers (`navidrome`, `jellyfin`, `emby`): old
    /// files go only if members lose nothing on any of them. Empty: they may
    /// stay, but not go.
    servers: Vec<String>,
}

impl From<Vec<String>> for OldFilesDto {
    fn from(servers: Vec<String>) -> Self {
        Self { servers }
    }
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = AcquisitionRefusedFiles)]
pub struct RefusedFilesDto {
    /// `wrong` (then a part of them is, too), `poor` or `put_back` by an
    /// admin; `wrong_album` or `incomplete` by the sorter, for 30 days.
    reason: String,
    /// SHA-256 of each file without its tags.
    audio: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = AcquisitionTake)]
pub struct TakeDto {
    /// The release ID of the edition they are.
    edition: String,
    /// SHA-256 of each file without its tags: others are not meant.
    audio: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = AcquisitionMayReplace)]
pub struct MayReplaceDto {
    /// Those the sorter put there, in this state of the folder.
    run: String,
    /// Also for files that are no better.
    worse: bool,
}

impl From<Brief> for BriefDto {
    fn from(brief: Brief) -> Self {
        let refused = brief.refused.into_iter();
        Self {
            refused: refused
                .map(|files| RefusedFilesDto {
                    reason: files.reason,
                    audio: files.audio,
                })
                .collect(),
            take: brief.take.map(|(edition, audio)| TakeDto {
                edition: edition.to_string(),
                audio,
            }),
            may_replace: brief.may_replace.map(|(run, worse)| MayReplaceDto {
                run: run.to_string(),
                worse,
            }),
            old_files: brief.old_files.map(Into::into),
        }
    }
}

/// What the sorter can take back of an album.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AcquisitionHolds)]
pub struct HoldsDto {
    /// The state of the album's folder: another one after every change.
    #[schema(value_type = String)]
    run: Uuid,
    /// Old files went to the bin for those that are there now.
    #[serde(default)]
    replaced: bool,
    bin: Option<HeldBinDto>,
}

/// What went to the bin last.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AcquisitionHeldBin)]
pub struct HeldBinDto {
    day: NaiveDate,
    files: NamesDto,
    /// It is the audio that is in the folder too: only the names and tags
    /// are those of another edition.
    #[serde(default)]
    same: bool,
}

/// Which editions the files of an album can be.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AcquisitionEditionsFound)]
pub struct EditionsFoundDto {
    /// The release ID of the edition it was sorted as, if that is known.
    #[schema(value_type = Option<String>)]
    there: Option<Uuid>,
    /// The day the first file went to the bin that would return for one of
    /// them.
    day: Option<NaiveDate>,
    /// The likeliest first; up to 10.
    editions: Vec<EditionFoundDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AcquisitionEditionFound)]
pub struct EditionFoundDto {
    /// Its release ID.
    #[schema(value_type = String)]
    edition: Uuid,
    /// Tracks it has.
    tracks: u32,
    /// Tracks there is a file for.
    fit: u32,
    /// Tracks without a file.
    missing: NamesDto,
    /// Files in the folder that would go to the bin.
    left: NamesDto,
    /// Files that would come into the folder.
    #[serde(default)]
    added: u32,
    /// Files in the folder that would get another name.
    #[serde(default)]
    renamed: u32,
    /// Files in the folder that would get another title, number or disc.
    #[serde(default)]
    retitled: u32,
    /// The sorter's own word for everything that would happen; comes back
    /// with `choose`.
    #[schema(max_length = 100)]
    plan: String,
}

impl From<EditionsFoundDto> for OtherEditions {
    fn from(found: EditionsFoundDto) -> Self {
        let editions = found.editions.into_iter().map(|found| OtherEdition {
            edition: found.edition,
            tracks: found.tracks,
            fit: found.fit,
            missing: found.missing.into(),
            left: found.left.into(),
            added: found.added,
            renamed: found.renamed,
            retitled: found.retitled,
            plan: found.plan,
        });
        Self {
            there: found.there,
            day: found.day.map(|day| day.to_string()),
            editions: editions.collect(),
        }
    }
}

impl From<HoldsDto> for Holds {
    fn from(holds: HoldsDto) -> Self {
        Self {
            run: holds.run,
            replaced: holds.replaced,
            bin: holds.bin.map(|bin| HeldBin {
                day: bin.day.to_string(),
                files: bin.files.into(),
                same: bin.same,
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = CorrectionReportState)]
pub enum CorrectionStateDto {
    Done,
    /// No file was moved; `code` says why.
    Refused,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CorrectionReport {
    state: CorrectionStateDto,
    /// Needed with `refused`: `changed` (the files are not as they were),
    /// `gone` (they are no longer in the bin, or not in the folder),
    /// `name_taken` (another file has the name of one of them) or `own_files`
    /// (for another edition: audio is in the folder that the sorter did not
    /// put there).
    #[schema(max_length = 40)]
    code: Option<String>,
    /// With `done`: files that returned from the bin, or have new tags.
    #[serde(default)]
    returned: u32,
    /// With `done`: files that could not be moved.
    #[serde(default)]
    kept: NamesDto,
    /// With `done`: the album as it is there now, if that is known.
    album: Option<SortedAlbumDto>,
    holds: Option<HoldsDto>,
    /// With `done`, for one of `otherEditions` without `choose`: what the
    /// sorter found.
    editions: Option<EditionsFoundDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CorrectionReportTaken {
    /// `false`: it was closed before, and the report changed nothing.
    taken: bool,
}

/// EXPERIMENTAL. For the sorter: what came of one of the `corrections` or
/// `otherEditions` in its list. Needs the sorter's key (`Authorization: Bearer`), not a session;
/// at most 120 calls a minute.
#[utoipa::path(post, path = "/api/v1/acquisition/corrections/{id}", tag = "acquisition",
    params(("id" = String, Path, description = "ID of a correction from the list")),
    request_body = CorrectionReport,
    responses(
        (status = 200, body = CorrectionReportTaken),
        (status = 401, description = "`auth.unauthenticated` (no key, or not a current one)", body = ErrorBody),
        (status = 403, description = "`auth.forbidden`: not the sorter", body = ErrorBody),
        (status = 404, description = "`acquisition.correction_not_found`", body = ErrorBody),
        (status = 413, description = "`acquisition.report_too_large`", body = ErrorBody),
        (status = 422, description = "`acquisition.report_invalid`", body = ErrorBody),
        (status = 429, description = "`acquisition.too_many_requests`; `Retry-After` says when to go on", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn report_correction(
    ServiceKey(caller): ServiceKey,
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Result<Json<CorrectionReport>, JsonRejection>,
) -> Result<Json<CorrectionReportTaken>, ApiError> {
    const REFUSED: ApiError = ApiError::Validation("acquisition.report_invalid");
    if caller.role != ServiceRole::Sorter {
        return Err(ApiError::Forbidden);
    }
    let Json(body) = body.map_err(|rejection| match rejection.status() {
        StatusCode::PAYLOAD_TOO_LARGE => ApiError::TooLarge("acquisition.report_too_large"),
        _ => REFUSED,
    })?;
    let now = state.clock.now();
    let unknown = ApiError::NotFound("acquisition.correction_not_found");
    let Ok(id) = id.parse() else {
        return Err(unknown);
    };
    if let Some(found) = body.editions {
        let looked = Looked {
            found: Ok(found.into()),
            holds: body.holds.map(Into::into),
        };
        looked.check().map_err(|_| REFUSED)?;
        let taken = state.db.finish_look(id, &looked).await?.ok_or(unknown)?;
        return Ok(Json(CorrectionReportTaken { taken }));
    }
    let corrected = Corrected {
        outcome: match body.state {
            CorrectionStateDto::Refused => CorrectionOutcome::Refused(body.code.ok_or(REFUSED)?),
            CorrectionStateDto::Done => CorrectionOutcome::Done {
                returned: body.returned,
                kept: body.kept.into(),
                album: body.album.map(SortedAlbum::from),
            },
        },
        holds: body.holds.map(Into::into),
    };
    corrected.check().map_err(|_| REFUSED)?;
    let taken = match state.db.finish_correction(id, &corrected, now).await? {
        Some(taken) => taken,
        // It could not even look.
        None => match &corrected.outcome {
            CorrectionOutcome::Refused(code) => {
                let looked = Looked {
                    found: Err(code.clone()),
                    holds: corrected.holds.clone(),
                };
                state.db.finish_look(id, &looked).await?.ok_or(unknown)?
            }
            CorrectionOutcome::Done { .. } => return Err(unknown),
        },
    };
    let moved = matches!(corrected.outcome, CorrectionOutcome::Done { .. });
    if taken && moved {
        // The report is taken: that Starr looks later is no failure of it.
        match starr_worker::look_for_delivered(&state.db, now).await {
            Ok(()) => state.wake.notify_one(),
            Err(err) => tracing::warn!(error = %err, "asking for an early inventory.sync failed"),
        }
    }
    Ok(Json(CorrectionReportTaken { taken }))
}

/// The files of an album as the sorter left them, and what can be done.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumFiles {
    acquisition_id: i64,
    /// Goes with every word about these files, so that it is for them only.
    run: String,
    /// What can be put back.
    bin: Option<BinnedFiles>,
    /// An admin said that these files are right.
    kept_since: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BinnedFiles {
    files: NamesDto,
    /// The last day they can be put back.
    until: Option<NaiveDate>,
    /// It is the audio that is there now, with the names and tags of the
    /// edition it was before.
    same: bool,
}

impl From<InPlace> for AlbumFiles {
    fn from(there: InPlace) -> Self {
        Self {
            acquisition_id: there.acquisition_id,
            run: there.run.to_string(),
            bin: there.bin.map(|bin| BinnedFiles {
                until: kept_until(&bin.day),
                same: bin.same,
                files: bin.files.into(),
            }),
            kept_since: there.kept_since,
        }
    }
}

/// What an admin said about the files of an album, and what came of it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumCorrection {
    acquisition_id: i64,
    id: String,
    /// `wrong`, `poor`, `put_back`, `take` (`delivery`) or `edition`.
    kind: String,
    /// With `take`: the one that was wanted after all. With `wrong`: it was
    /// said of this one, about which the sorter asked, and it went back;
    /// absent if it was said of the files in the folder.
    delivery: Option<i64>,
    /// With `edition`: the release ID of the one that was chosen.
    edition: Option<String>,
    /// Who said so.
    by: String,
    at: DateTime<Utc>,
    /// `open`, `done`, `refused` (`code` says why, and no file was moved) or
    /// `ended` (something else was said since).
    state: String,
    code: Option<String>,
    /// Files that returned from the bin; with `edition`, files that are in
    /// the folder with their new tags.
    returned: Option<i64>,
    /// Files that could not be moved.
    kept: NamesDto,
    /// When files in the music folder changed for it.
    moved_at: Option<DateTime<Utc>>,
}

impl From<PastCorrection> for AlbumCorrection {
    fn from(past: PastCorrection) -> Self {
        Self {
            kept: past.kept().into(),
            acquisition_id: past.acquisition_id,
            id: past.id,
            kind: past.kind,
            delivery: past.delivery,
            edition: past.edition,
            by: past.by_name,
            at: past.at,
            state: past.state,
            code: past.code,
            returned: past.returned,
            moved_at: past.moved_at,
        }
    }
}
