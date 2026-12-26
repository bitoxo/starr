//! Song search (`/api/v1/search/songs`): a member types a song and finds
//! the album, EP or single it is on. Apart from the search over titles, so
//! a slow or failing song search never holds those up. A song is only a
//! way to an album: it has no id, no page and no request of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use axum::Json;
use axum::extract::{Query, State};
use serde::{Deserialize, Serialize};
use starr_adapter_deezer::parse_id;
use starr_core::catalog::{CatalogEntry, SongHit};
use starr_core::members::Category;
use starr_core::requests::Availability;
use starr_db::requests::TitlePresence;
use starr_worker::catalog::AnyCatalog;
use tokio::time::{Instant, timeout_at};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::catalog::{adapter_error, open_catalog};
use super::discover::{BrowsableCatalog, SEARCH_MAX_CHARS, TitleCard, browsable, cards};
use super::error::{ApiError, ErrorBody};
use super::requests::title_ref;
use super::title_facts::GenreNames;
use crate::AppState;
use crate::auth::MemberSession;

/// Album reads one song search makes for a missing track count at most, and
/// the longest they may take in all.
const COUNT_READS: usize = 4;
const COUNT_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SongSearchParams {
    /// A song title, best with its artist (at most 200 characters).
    query: String,
}

/// A song and the album it opens.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SongCard {
    title: String,
    /// The artist credit as the catalog prints it.
    artist: String,
    /// The release the song is found on, the artist's own before samplers,
    /// with the member's status of it.
    album: TitleCard,
    /// Another release with this song that is completely in the library,
    /// when `album` is not; only where it is known by its `MusicBrainz` ID.
    available_on: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SongPage {
    items: Vec<SongCard>,
}

/// Songs by title, at most ten, each with the album, EP or single it is
/// on.
#[utoipa::path(
    get,
    path = "/api/v1/search/songs",
    tag = "discover",
    params(SongSearchParams),
    responses(
        (status = 200, body = SongPage, description = "Empty for blank text and when no song is found. Depending on the music catalogs a title is only found together with its artist"),
        (status = 404, body = ErrorBody, description = "`discover.unavailable`: music is off or not for this member"),
        (status = 409, body = ErrorBody, description = "`discover.not_ready`: music is not set up yet"),
        (status = 422, body = ErrorBody, description = "`validation.search_query`"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable`, `catalog.credentials_invalid`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn search_songs(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Query(params): Query<SongSearchParams>,
) -> Result<Json<SongPage>, ApiError> {
    let text = params.query.trim();
    if text.chars().count() > SEARCH_MAX_CHARS {
        return Err(ApiError::Validation("validation.search_query"));
    }
    let member_id = session.subject.id;
    let music = browsable(&state, member_id, Category::Music).await?;
    if text.is_empty() {
        return Ok(Json(SongPage { items: Vec::new() }));
    }
    let (catalog, mut songs) = find(&state, &music, text).await?;
    let deezer = mapped_albums(&state, &songs).await?;
    for song in &mut songs {
        // Deezer albums MusicBrainz is known to have behave as MusicBrainz's.
        starr_worker::deezer_mapping::swap_in_mbids(&state.db, &mut song.releases).await?;
    }
    let release_groups: Vec<Uuid> = songs
        .iter()
        .flat_map(|s| &s.releases)
        .filter_map(release_group)
        .collect();
    let present = match state
        .db
        .album_presence(Category::Music, &release_groups)
        .await?
    {
        TitlePresence::Albums(albums) => albums.into_keys().collect(),
        _ => BTreeSet::new(),
    };
    count_tracks(&catalog, &mut songs, &present, &deezer).await;
    let albums: Vec<CatalogEntry> = songs
        .iter()
        .filter_map(|s| s.releases.first().cloned())
        .collect();
    // One card per album, in order; an album without one is skipped.
    let mut albums = cards(&state, member_id, albums, &GenreNames::new())
        .await?
        .into_iter()
        .peekable();
    let mut items = Vec::with_capacity(songs.len());
    for song in songs {
        let Some((first, others)) = song.releases.split_first() else {
            continue;
        };
        let Some(album) = albums.next_if(|card| card.id() == first.item.id) else {
            continue;
        };
        let available_on = if album.is_available() {
            None
        } else {
            available_on(&state, member_id, others, &present).await?
        };
        items.push(SongCard {
            title: song.title,
            artist: song.artist,
            album,
            available_on,
        });
    }
    Ok(Json(SongPage { items }))
}

/// Songs from Deezer whenever it is one of music's catalogs, whatever its
/// priority (it finds a song by its title alone and knows what is
/// popular), else from `MusicBrainz`, which also answers when Deezer
/// fails.
async fn find(
    state: &AppState,
    music: &BrowsableCatalog,
    text: &str,
) -> Result<(AnyCatalog, Vec<SongHit>), ApiError> {
    let musicbrainz = (!music.deezer_alone()).then_some(music.instance_id);
    let mut failure = None;
    for catalog in music.charts.into_iter().chain(musicbrainz) {
        let err = match open_catalog(state, catalog).await {
            Ok(catalog) => match catalog.songs(text).await {
                Ok(songs) => return Ok((catalog, songs)),
                Err(err) => adapter_error(&err),
            },
            Err(err) => err,
        };
        failure.get_or_insert(err);
    }
    Err(failure.unwrap_or(ApiError::Unavailable("catalog.unavailable")))
}

fn release_group(album: &CatalogEntry) -> Option<Uuid> {
    Uuid::parse_str(&album.item.id).ok()
}

/// The Deezer id of every album of `songs` mapped to a release group.
async fn mapped_albums(
    state: &AppState,
    songs: &[SongHit],
) -> Result<BTreeMap<Uuid, u64>, ApiError> {
    let ids: Vec<u64> = songs
        .iter()
        .flat_map(|s| &s.releases)
        .filter_map(|r| parse_id(&r.item.id))
        .collect();
    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mbids = state.db.deezer_mbids(&ids, &[]).await?;
    Ok(mbids
        .into_iter()
        .map(|((_, id), mbid)| (mbid, id))
        .collect())
}

/// The track count of the albums in the library (`present`) that Deezer's
/// song hits name without one: the album's own read, at most
/// [`COUNT_READS`] within [`COUNT_WAIT`]. Without a count an album is
/// "partially available", even when all of it is there.
async fn count_tracks(
    catalog: &AnyCatalog,
    songs: &mut [SongHit],
    present: &BTreeSet<Uuid>,
    deezer: &BTreeMap<Uuid, u64>,
) {
    let AnyCatalog::Deezer(catalog) = catalog else {
        return;
    };
    let uncounted = |album: &CatalogEntry| {
        release_group(album)
            .filter(|rg| present.contains(rg))
            .filter(|_| album.album.as_ref().is_none_or(|a| a.track_count.is_none()))
    };
    let mut wanted: Vec<Uuid> = Vec::new();
    for rg in songs.iter().flat_map(|s| &s.releases).filter_map(uncounted) {
        if wanted.len() < COUNT_READS && !wanted.contains(&rg) {
            wanted.push(rg);
        }
    }
    let deadline = Instant::now() + COUNT_WAIT;
    let mut counts = BTreeMap::new();
    for rg in wanted {
        let Some(id) = deezer.get(&rg) else {
            continue;
        };
        match timeout_at(deadline, catalog.album(*id)).await {
            Ok(Ok(album)) => {
                counts.insert(rg, album.details.entry.album.and_then(|a| a.track_count));
            }
            Ok(Err(err)) => {
                tracing::warn!(error = %err, "an album's track count could not be read");
            }
            Err(_) => break,
        }
    }
    for album in songs.iter_mut().flat_map(|s| &mut s.releases) {
        if let Some(count) = uncounted(album).and_then(|rg| counts.get(&rg)) {
            album.album.get_or_insert_default().track_count = *count;
        }
    }
}

/// The title of the first of `releases` that is completely in the library.
async fn available_on(
    state: &AppState,
    member_id: i64,
    releases: &[CatalogEntry],
    present: &BTreeSet<Uuid>,
) -> Result<Option<String>, ApiError> {
    // A `deezer:` id is in no library.
    for release in releases
        .iter()
        .filter(|r| release_group(r).is_some_and(|rg| present.contains(&rg)))
    {
        let Some(title) = title_ref(release.item.kind, &release.item.id) else {
            continue;
        };
        let tracks = release.album.as_ref().and_then(|a| a.track_count);
        let found = super::music::album_status(state, member_id, &title, tracks).await?;
        if found.status == Availability::Available {
            return Ok(Some(release.title.clone()));
        }
    }
    Ok(None)
}
