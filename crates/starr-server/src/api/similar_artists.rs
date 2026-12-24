//! The row "Similar artists" of an artist page
//! (`/api/v1/artists/{id}/similar`), apart from the page itself, so a slow
//! or failing source never holds the page up.

use axum::Json;
use axum::extract::{Path, State};
use serde::Serialize;
use starr_core::catalog::MediaKind;
use starr_core::members::Category;
use utoipa::ToSchema;

use super::discover::{TitleCard, browsable, cards};
use super::error::{ApiError, ErrorBody};
use super::music::music_records;
use super::requests::title_ref_or_404;
use super::title_facts::GenreNames;
use crate::AppState;
use crate::auth::MemberSession;

/// Artists similar to an artist.
#[derive(Debug, Serialize, ToSchema)]
pub struct SimilarArtists {
    /// The closest first, at most twelve; empty when none are known.
    artists: Vec<TitleCard>,
}

/// Artists similar to an artist, each with their picture (as on their
/// page) and the member's status. The same for every member: the source is
/// asked by artist MBID only, and its answer kept for 30 days. Read apart
/// from the artist page, which does not wait for it.
#[utoipa::path(get, path = "/api/v1/artists/{id}/similar", tag = "discover",
    params(("id" = String, Path, description = "Artist MBID (lower case)")),
    responses(
        (status = 200, body = SimilarArtists),
        (status = 404, body = ErrorBody, description = "`discover.unavailable` (not entitled to music, or switched off), `catalog.not_found` (no artist MBID)"),
        (status = 409, body = ErrorBody, description = "`discover.not_ready` (switched on, but Discover is not ready there), `requests.category_not_ready` (no MusicBrainz service)"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable`: the similar artists cannot be read right now"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn similar_artists(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<SimilarArtists>, ApiError> {
    let member_id = session.subject.id;
    let title = title_ref_or_404(MediaKind::Artist, &id)?;
    browsable(&state, member_id, Category::Music).await?;
    let records = music_records(&state).await?;
    let found = records
        .catalog
        .similar_artists(&title)
        .await
        .map_err(|err| {
            tracing::warn!(error = %err, "similar artists cannot be read");
            ApiError::Unavailable("catalog.unavailable")
        })?;
    Ok(Json(SimilarArtists {
        artists: cards(&state, member_id, found, &GenreNames::new()).await?,
    }))
}
