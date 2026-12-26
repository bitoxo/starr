//! The podcast page for members: what the podcast directory (iTunes) says
//! about a podcast, a link to its Apple Podcasts page, and whether it is in
//! a podcasts library (Audiobookshelf), matched by iTunes id or the hash of
//! its feed URL; never by name. Members request a podcast here: one unit,
//! no seasons; after approval Starr subscribes it in Audiobookshelf.
//!
//! Details come from the podcasts category's default catalog in the web
//! process and are recorded in the shared catalog (by iTunes id and feed
//! hash; the feed URL itself is not kept or shown). Artwork is a reference
//! for `/api/v1/images/itunes/{size}/{ref}`.

use axum::Json;
use axum::extract::{Path, State};
use chrono::NaiveDate;
use serde::Serialize;
use starr_core::catalog::MediaKind;
use starr_core::members::Category;
use utoipa::ToSchema;

use super::catalog::{MediaKindDto, file_name};
use super::common::{CategoryDto, OpenInLink, OwnUserIds, open_in_links};
use super::discover::{browsable, podcast_keys};
use super::error::{ApiError, ErrorBody};
use super::journey::{MemberRequests, UnitJourney};
use super::requests::{
    AvailabilityDto, Record, member_title_status, record_title, source_target, title_ref_or_404,
};
use super::title_facts::Attribution;
use crate::AppState;
use crate::auth::MemberSession;

/// A podcast as its page shows it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // independent facts shown to the member
pub struct PodcastDetails {
    /// The iTunes id, as in `TitleCard.id`.
    id: String,
    category: CategoryDto,
    title: String,
    /// Who publishes it, as the directory names them.
    author: String,
    /// Artwork reference for `/api/v1/images/itunes/{size}/{ref}`.
    poster: Option<String>,
    /// Genre names as the directory files it (without "Podcasts").
    genres: Vec<String>,
    /// Episodes the directory lists.
    episode_count: Option<u32>,
    /// The newest episode's date.
    release_date: Option<NaiveDate>,
    /// The directory marks it explicit.
    explicit: bool,
    /// The podcast's Apple Podcasts page (https on `apple.com` only).
    store_url: Option<String>,
    /// In a library mapped to podcasts (Audiobookshelf).
    in_library: bool,
    /// For the member: new, requested, available (in the library or the
    /// request is ready to listen to).
    status: AvailabilityDto,
    requested_by_me: bool,
    /// The journeys of the member's open requests for it (one unit).
    journeys: Vec<UnitJourney>,
    /// Requests can be made in the podcasts category right now.
    requestable: bool,
    /// Where it can be opened (consume services with a public URL).
    open_in: Vec<OpenInLink>,
    /// Credits for what is shown (the directory's data and artwork).
    attributions: Vec<Attribution>,
}

/// A podcast from the directory with whether it is in a podcasts library.
/// Side effect: opening it records it in the shared catalog cache.
#[utoipa::path(get, path = "/api/v1/podcasts/{id}", tag = "discover",
    params(("id" = String, Path, description = "The podcast's iTunes id, as in `TitleCard.id`")),
    responses(
        (status = 200, body = PodcastDetails),
        (status = 404, body = ErrorBody, description = "`discover.unavailable` (not entitled to podcasts, or switched off), `catalog.not_found` (no podcast with that id)"),
        (status = 409, body = ErrorBody, description = "`discover.not_ready` (switched on, but Discover is not ready there)"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable` (also while the directory asks Starr to slow down)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn podcast_details(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<PodcastDetails>, ApiError> {
    let title = title_ref_or_404(MediaKind::Podcast, &id)?;
    browsable(&state, session.subject.id, Category::Podcasts).await?;
    let member_id = session.subject.id;
    let (details, item) = record_title(&state, Category::Podcasts, &title, Record::IfStale).await?;
    let entry = details.entry;
    let keys = podcast_keys(&entry);
    let in_library = !state.db.podcasts_present(&keys).await?.is_empty();
    let found = member_title_status(&state, member_id, &title).await?;
    let journeys = MemberRequests::load(&state, member_id, Some(item.id))
        .await?
        .title(MediaKindDto::Podcast, &title.id);
    let requestable = source_target(&state, Category::Podcasts).await?.is_some();
    let open_in = open_in_links(state.db.podcast_links(&keys).await?, &OwnUserIds::default());
    let podcast = entry.podcast.unwrap_or_default();
    Ok(Json(PodcastDetails {
        id: title.id,
        category: Category::Podcasts.into(),
        title: entry.title,
        author: podcast.author,
        poster: file_name(entry.poster),
        genres: podcast.genres,
        episode_count: podcast.episode_count,
        release_date: entry.release_date,
        explicit: podcast.explicit,
        store_url: podcast.store_url,
        in_library,
        // In the library, unless Starr turned off its auto-download (then
        // partly available and requestable again).
        status: if in_library && !found.fetch_stopped {
            AvailabilityDto::Available
        } else {
            found.status.into()
        },
        requested_by_me: found.requested_by_me,
        journeys,
        requestable,
        open_in,
        attributions: vec![Attribution::apple_podcasts()],
    }))
}
