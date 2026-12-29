//! EXPERIMENTAL: an admin says that an album is another edition than the
//! sorter took it for. The same audio gets the names and tags of that one.
//!
//! Which editions the files can be only the sorter can say, as it has the
//! files: so it is asked first, and the admin chooses from its answer.

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use starr_core::sorting::{OtherEdition, OtherEditions};
use starr_db::library_scans::ServerScan;
use starr_db::sorter_corrections::{Look, Said, kept_until};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::corrections::{CorrectionTaken, INVALID, NOT_FOUND, log, taken};
use super::error::{ApiError, ErrorBody};
use super::requests::admin_actor;
use super::sorting::{NamesDto, SortingEdition, editions};
use crate::AppState;
use crate::auth::AdminSession;

pub(super) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(get_editions, look_for_editions))
        .routes(routes!(choose_other_edition))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EditionsState {
    /// The sorter was not asked about the files as they are now.
    None,
    /// The sorter has not answered yet.
    Asked,
    Known,
    /// The sorter cannot say; `code` says why.
    Refused,
}

/// Which editions the files of an album can be.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumEditions {
    state: EditionsState,
    /// `own_files` (there is audio in the folder that the sorter did not put
    /// there: it cannot say what that is), `changed` (somebody changed the
    /// files, or gave them other names), `gone` or `no_editions` (`MusicBrainz`
    /// has none of the album).
    code: Option<String>,
    /// The state of the files: goes with your choice.
    run: Option<String>,
    /// The release ID of the edition the files are now.
    there: Option<String>,
    /// The likeliest first; up to 10.
    editions: Vec<PossibleEdition>,
    /// Files would return from the bin (`added`): the last day it has all of
    /// them. Afterwards their tracks are missing.
    until: Option<NaiveDate>,
    /// `false` when the catalog did not answer in time: titles, dates,
    /// countries and formats are missing then.
    editions_known: bool,
}

/// An edition, and what comes of choosing it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PossibleEdition {
    edition: SortingEdition,
    /// The files are this one now.
    current: bool,
    /// Tracks it has, and how many of them there is a file for.
    tracks: u32,
    fit: u32,
    /// Tracks without a file: the album would lack them.
    missing: NamesDto,
    /// Files that are no track of it: they would go to the bin.
    left: NamesDto,
    /// Files that would come into the folder. They were set aside before, or
    /// have been in the bin since another edition was chosen.
    added: u32,
    /// Files that would get another name.
    renamed: u32,
    /// Files that would get another title, number or disc.
    retitled: u32,
    /// What members may lose on each music server.
    lost: Vec<EditionLoss>,
}

/// What a music server may not know any more once the files have other names
/// and tags.
#[derive(Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EditionLoss {
    server: String,
    /// Files that lose their stars and play counts.
    stars_and_counts: u32,
    /// Files that disappear from playlists.
    playlist_entries: u32,
    /// The star of the album.
    album_star: bool,
}

/// By what each kind of server was measured to know a file: the path or the
/// release track ID, which every edition has its own of (Navidrome); the path
/// or else the names (Jellyfin); the names (Emby). Playlists of the last two
/// go by the path.
fn lost(adapter: &str, offer: &OtherEdition) -> (u32, u32, bool) {
    let left = offer.left.count;
    let stays = offer.fit.saturating_sub(offer.added);
    let renamed = left + offer.renamed;
    match adapter {
        "navidrome" => (renamed, renamed, offer.renamed >= stays),
        "jellyfin" => (left + offer.renamed.min(offer.retitled), renamed, false),
        "emby" => (left + offer.retitled, renamed, offer.retitled > 0),
        // Nobody knows: whatever is different.
        _ => {
            let all = left + (offer.renamed + offer.retitled).min(stays);
            (all, all, true)
        }
    }
}

impl PossibleEdition {
    fn new(
        offer: OtherEdition,
        there: Option<Uuid>,
        edition: SortingEdition,
        servers: &[ServerScan],
    ) -> Self {
        let current = there == Some(offer.edition);
        let servers = servers.iter().filter(|_| !current).map(|server| {
            let (stars_and_counts, playlist_entries, album_star) =
                lost(&server.adapter_type, &offer);
            EditionLoss {
                server: server.name.clone(),
                stars_and_counts,
                playlist_entries,
                album_star,
            }
        });
        Self {
            lost: servers.collect(),
            edition,
            current,
            tracks: offer.tracks,
            fit: offer.fit,
            missing: offer.missing.into(),
            left: offer.left.into(),
            added: offer.added,
            renamed: offer.renamed,
            retitled: offer.retitled,
        }
    }
}

/// Which editions the files of an album can be, and what comes of choosing
/// one. Ask the sorter first.
#[utoipa::path(get, path = "/api/v1/admin/acquisitions/{id}/editions", tag = "requests",
    params(("id" = i64, Path, description = "Acquisition id")),
    responses(
        (status = 200, body = AlbumEditions),
        (status = 404, body = ErrorBody, description = "`acquisitions.not_found`: no sorter had it"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn get_editions(
    _: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<AlbumEditions>, ApiError> {
    let found = state.db.editions_of(id).await?.ok_or(NOT_FOUND)?;
    let run = found.run.map(|run| run.to_string());
    let answer = |state, code| AlbumEditions {
        state,
        code,
        run,
        there: None,
        editions: Vec::new(),
        until: None,
        editions_known: true,
    };
    let OtherEditions {
        there,
        day,
        editions: offers,
    } = match found.look {
        Look::None => return Ok(Json(answer(EditionsState::None, None))),
        Look::Asked => return Ok(Json(answer(EditionsState::Asked, None))),
        Look::Refused(code) => return Ok(Json(answer(EditionsState::Refused, Some(code)))),
        Look::Known(found) => found,
    };
    let known = editions(&state, found.release_group).await;
    let editions_known = known.is_some();
    let mut known = known.unwrap_or_default();
    let servers = state.db.server_scans(state.clock.now()).await?;
    let offers = offers.into_iter().map(|offer| {
        let edition = SortingEdition::new(offer.edition, known.remove(&offer.edition));
        PossibleEdition::new(offer, there, edition, &servers)
    });
    Ok(Json(AlbumEditions {
        there: there.map(|there| there.to_string()),
        editions: offers.collect(),
        until: day.as_deref().and_then(kept_until),
        editions_known,
        ..answer(EditionsState::Known, None)
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LookForEditions {
    /// `run` of the files as you saw them (`files` of the request).
    #[schema(value_type = String)]
    run: Uuid,
}

/// Ask the sorter which editions the files of an album can be. It moves
/// nothing for that, and answers after its current step: read the answer
/// here until `state` is no longer `asked`.
#[utoipa::path(post, path = "/api/v1/admin/acquisitions/{id}/editions", tag = "requests",
    params(("id" = i64, Path, description = "Acquisition id")),
    request_body = LookForEditions,
    responses(
        (status = 202, description = "It is asked"),
        (status = 404, body = ErrorBody, description = "`acquisitions.not_found` (also when a download service gets it)"),
        (status = 409, body = ErrorBody, description = "`acquisitions.no_sorter`, `acquisitions.outdated` (`run` is of an earlier state), `acquisitions.files_in_use` (the sorter is at work on a delivery), `acquisitions.correction_open` (it has not done what was said before)"),
        (status = 422, body = ErrorBody, description = "`acquisitions.correction_invalid`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn look_for_editions(
    _: AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    body: Result<Json<LookForEditions>, JsonRejection>,
) -> Result<axum::http::StatusCode, ApiError> {
    let Json(body) = body.map_err(|_| INVALID)?;
    let said = state.db.look_for_editions(id, body.run).await?;
    taken(&state, said).await?;
    Ok(axum::http::StatusCode::ACCEPTED)
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChooseOtherEdition {
    /// `run` of the answer you chose from.
    #[schema(value_type = String)]
    run: Uuid,
    /// The release ID of one of its editions.
    #[schema(value_type = String)]
    edition: Uuid,
}

/// Say that the files of an album are another edition, one of those the
/// sorter named. The same audio gets the names and tags of that one; files
/// that are no track of it go to the bin; files that were set aside come in
/// if they are one. The request stays as it is, and nothing is fetched for
/// tracks that are missing. Later deliveries of the album are compared with
/// this edition. `POST …/put-back` undoes it.
#[utoipa::path(post, path = "/api/v1/admin/acquisitions/{id}/edition", tag = "requests",
    params(("id" = i64, Path, description = "Acquisition id")),
    request_body = ChooseOtherEdition,
    responses(
        (status = 200, body = CorrectionTaken, description = "What members may lose is with the edition (`GET …/editions`); here it is what every change of files may cost"),
        (status = 404, body = ErrorBody, description = "`acquisitions.not_found` (also when a download service gets it)"),
        (status = 409, body = ErrorBody, description = "`acquisitions.edition_not_offered` (the sorter did not name it for these files: ask it again), `acquisitions.edition_already_there`, `acquisitions.no_sorter`, `acquisitions.outdated`, `acquisitions.files_in_use`, `acquisitions.correction_open`"),
        (status = 422, body = ErrorBody, description = "`acquisitions.correction_invalid`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn choose_other_edition(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    body: Result<Json<ChooseOtherEdition>, JsonRejection>,
) -> Result<Json<CorrectionTaken>, ApiError> {
    let Json(body) = body.map_err(|_| INVALID)?;
    let (actor, now) = (admin_actor(&session), state.clock.now());
    let said = state
        .db
        .choose_other_edition(id, body.run, body.edition, actor, now)
        .await?;
    let taken = taken(&state, said).await?;
    if let Said::Taken { .. } = said {
        let edition = Some(("edition", body.edition.to_string().into()));
        log(&state, &session.subject, "acquisition.edition", id, edition).await?;
    }
    Ok(Json(taken))
}

#[cfg(test)]
mod tests {
    use starr_core::sorting::Names;

    use super::*;

    /// As measured: Navidrome by the path, Jellyfin by path or names, Emby by
    /// names; playlists of the last two by the path.
    #[test]
    fn each_server_loses_what_it_knew_the_files_by() {
        let offer = |left, renamed, retitled| OtherEdition {
            edition: Uuid::nil(),
            tracks: 12,
            fit: 10,
            missing: Names::default(),
            left: Names {
                count: left,
                first: Vec::new(),
            },
            added: 2,
            renamed,
            retitled,
            plan: "p".to_owned(),
        };
        // Same names of the files, and same titles: nobody loses anything.
        for server in ["navidrome", "jellyfin", "emby"] {
            assert_eq!(lost(server, &offer(0, 0, 0)), (0, 0, false), "{server}");
        }
        assert_eq!(lost("navidrome", &offer(1, 3, 0)), (4, 4, false));
        assert_eq!(lost("jellyfin", &offer(1, 3, 0)), (1, 4, false));
        assert_eq!(lost("emby", &offer(1, 3, 0)), (1, 4, false));
        // All of the eight that stay.
        assert_eq!(lost("navidrome", &offer(0, 8, 8)), (8, 8, true));
        assert_eq!(lost("jellyfin", &offer(0, 8, 8)), (8, 8, false));
        assert_eq!(lost("emby", &offer(0, 0, 8)), (8, 0, true));
    }
}
