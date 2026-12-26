//! Albums a member misses that `MusicBrainz` does not have yet:
//! `/api/v1/album-notes`. A note orders nothing; the job
//! `album-notes.check` looks for the album and requests it for everyone who
//! misses it once it is there ([`starr_worker::album_notes`]).
//!
//! Before noting, `…/similar` answers what the album may be: albums
//! `MusicBrainz` has by the artist, whatever their type, and albums others
//! noted. Members never learn who else misses one.
//!
//! What Deezer says about a noted album is read live with every answer and
//! kept nowhere. Notes made from it hold the Deezer ID only.

use std::collections::HashMap;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use starr_adapter_deezer::{Deezer, DeezerAlbum};
use starr_core::adapters::AdapterError;
use starr_core::album_notes::{MAX_TITLE, Refused, Released, Typed, line, similar};
use starr_core::catalog::{CatalogEntry, CatalogRef, ExternalId, MediaKind};
use starr_core::members::Category;
use starr_db::album_notes::{Facts, Miss, MissState, Note, NoteState, Noting};
use starr_db::deezer::DeezerKind;
use starr_worker::catalog::AnyCatalog;
use starr_worker::deezer_mapping::{Match, Resolver};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::catalog::{ReleaseTypeDto, adapter_error, open_catalog, open_error};
use super::common::audit_session;
use super::discover::{TitleCard, browsable, cards};
use super::error::{ApiError, ErrorBody};
use super::my_heard_artists::{ArtistCandidate, candidates};
use super::title_facts::GenreNames;
use crate::AppState;
use crate::auth::MemberSession;

/// Longest a list waits for Deezer: what is not read by then is shown
/// without a title.
const DEEZER_WAIT: Duration = Duration::from_secs(5);

/// Albums and notes offered before a new note is made.
const OFFERED: usize = 12;

/// Why a note has no title to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoTitleReason {
    /// Deezer does not answer now.
    Unreachable,
    /// Deezer no longer has the album.
    Gone,
    /// Deezer is no catalog of music any more.
    NoDeezer,
}

/// What is known about a noted album: typed by somebody, or read from
/// Deezer for this answer.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumNoteFacts {
    /// `null` while it cannot be read (`noTitle` says why).
    pub(crate) title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) no_title: Option<NoTitleReason>,
    pub(crate) release_type: Option<ReleaseTypeDto>,
    /// `YYYY`, `YYYY-MM` or `YYYY-MM-DD`.
    #[schema(example = "2026-11")]
    pub(crate) released: Option<String>,
    pub(crate) track_count: Option<u32>,
}

impl AlbumNoteFacts {
    fn typed(note: &Note) -> Self {
        Self {
            title: note.title.clone(),
            no_title: None,
            release_type: note.release_type.map(Into::into),
            released: note.released.map(|r| r.to_string()),
            track_count: note.track_count,
        }
    }

    fn missing(reason: NoTitleReason) -> Self {
        Self {
            no_title: Some(reason),
            ..Self::default()
        }
    }

    fn read(entry: CatalogEntry) -> Self {
        let facts = entry.album.unwrap_or_default();
        Self {
            title: Some(entry.title),
            no_title: None,
            release_type: facts.primary_type.map(Into::into),
            released: entry.release_date.map(|d| d.to_string()),
            track_count: facts.track_count,
        }
    }
}

/// Where a noted album stands for the member.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MyAlbumNoteState {
    /// Starr looks for it.
    Looking,
    /// It can be requested now, and is within the hour.
    Found,
    /// It can be requested now, but the member's quota is used up: it is
    /// requested as soon as there is room.
    OverQuota,
    /// It is in the library already.
    Available,
    /// An admin ended the note (`closedReason`, if they gave one).
    Closed,
}

/// An album the member misses.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyAlbumNote {
    id: i64,
    /// The artist's MBID.
    artist_id: String,
    artist: String,
    #[serde(flatten)]
    facts: AlbumNoteFacts,
    /// The Deezer album it was noted from, by the number in its id
    /// `deezer:<n>`.
    deezer_id: Option<u64>,
    state: MyAlbumNoteState,
    /// The album's MBID once it is found.
    album_id: Option<String>,
    closed_reason: Option<String>,
    /// Since when the member misses it.
    since: DateTime<Utc>,
}

impl MyAlbumNote {
    fn new(note: Note, miss: &Miss, facts: AlbumNoteFacts) -> Self {
        let state = match (miss.state, note.state) {
            (MissState::Available, _) => MyAlbumNoteState::Available,
            (MissState::Closed, _) | (_, NoteState::Closed) => MyAlbumNoteState::Closed,
            (_, NoteState::Open) => MyAlbumNoteState::Looking,
            (_, NoteState::Found) if miss.over_quota => MyAlbumNoteState::OverQuota,
            (_, NoteState::Found) => MyAlbumNoteState::Found,
        };
        Self {
            id: note.id,
            artist_id: note.artist.hyphenated().to_string(),
            artist: note.artist_name,
            facts,
            deezer_id: note.deezer_id,
            state,
            album_id: note.release_group.map(|g| g.hyphenated().to_string()),
            closed_reason: note.closed_reason,
            since: miss.since,
        }
    }
}

/// An album somebody noted, without saying who.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SimilarAlbumNote {
    id: i64,
    #[serde(flatten)]
    facts: AlbumNoteFacts,
    /// The member misses it already.
    mine: bool,
}

/// The artist of an album, as `MusicBrainz` has them.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumNoteArtist {
    /// MBID.
    id: String,
    name: String,
}

/// What a missing album may be.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SimilarAlbums {
    /// `null`: Starr does not know which artist of `MusicBrainz` the
    /// Deezer album is by. Ask with `artistId`
    /// (`/api/v1/album-notes/artists` finds them).
    artist: Option<AlbumNoteArtist>,
    /// The Deezer album asked for, read live.
    facts: Option<AlbumNoteFacts>,
    /// Albums of the artist with a similar title, also of types music
    /// otherwise hides, best fits first.
    albums: Vec<TitleCard>,
    /// Whether `MusicBrainz` answered; `false`: `albums` may lack some.
    checked: bool,
    /// Albums noted before that may be the same.
    notes: Vec<SimilarAlbumNote>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct SimilarAlbumsQuery {
    /// The artist's MBID; required without `deezerId`.
    artist_id: Option<String>,
    /// The title to compare; required without `deezerId`.
    title: Option<String>,
    /// A Deezer album, by the number in its id `deezer:<n>`.
    deezer_id: Option<u64>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct NoteArtistsQuery {
    /// The name to search for; required without `deezerId`.
    name: Option<String>,
    /// Search for the artist of this Deezer album instead.
    deezer_id: Option<u64>,
}

/// An album to note: `deezerId` alone, or a `title` with what else the
/// member knows.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NoteAlbum {
    /// The artist's MBID.
    artist_id: String,
    /// A Deezer album, by the number in its id `deezer:<n>`. Starr keeps
    /// that number and reads the rest when it shows the note.
    deezer_id: Option<u64>,
    /// At most 200 characters, no link.
    title: Option<String>,
    release_type: Option<ReleaseTypeDto>,
    /// `YYYY`, `YYYY-MM` or `YYYY-MM-DD`.
    released: Option<String>,
    track_count: Option<u32>,
    /// 8 to 14 digits.
    barcode: Option<String>,
    /// It is the same album as this one of `SimilarAlbums.notes`: miss that
    /// one too instead of making another note.
    join_note: Option<i64>,
}

pub(crate) fn mbid(raw: &str) -> Result<Uuid, ApiError> {
    Uuid::parse_str(raw).map_err(|_| ApiError::Validation("album_notes.artist"))
}

pub(crate) fn refused(refused: Refused) -> ApiError {
    ApiError::Validation(match refused {
        Refused::Title => "album_notes.title",
        Refused::Released => "album_notes.released",
        Refused::TrackCount => "album_notes.track_count",
        Refused::Barcode => "album_notes.barcode",
    })
}

/// Deezer while it is a catalog of music and can be opened.
async fn open_deezer(state: &AppState) -> Result<Option<Deezer>, ApiError> {
    let role =
        super::categories::music_catalog(state, starr_adapter_deezer::DESCRIPTOR.type_id).await?;
    let Some(role) = role else {
        return Ok(None);
    };
    Ok(match open_catalog(state, role.service_instance_id).await? {
        AnyCatalog::Deezer(deezer) => Some(deezer),
        _ => None,
    })
}

/// What is known about each of `notes`, by note: typed facts, else what
/// Deezer says now.
pub(crate) async fn facts_of(
    state: &AppState,
    notes: impl Iterator<Item = &Note>,
) -> Result<HashMap<i64, AlbumNoteFacts>, ApiError> {
    let mut facts = HashMap::new();
    let mut unread = HashMap::new();
    for note in notes {
        match note.deezer_id {
            Some(id) if note.title.is_none() => {
                unread.insert(note.id, id);
            }
            _ => {
                facts.insert(note.id, AlbumNoteFacts::typed(note));
            }
        }
    }
    if unread.is_empty() {
        return Ok(facts);
    }
    let deezer = match open_deezer(state).await {
        Ok(Some(deezer)) => deezer,
        Ok(None) => {
            let gone = |id| (id, AlbumNoteFacts::missing(NoTitleReason::NoDeezer));
            facts.extend(unread.into_keys().map(gone));
            return Ok(facts);
        }
        Err(ApiError::Internal) => return Err(ApiError::Internal),
        Err(_) => {
            let gone = |id| (id, AlbumNoteFacts::missing(NoTitleReason::Unreachable));
            facts.extend(unread.into_keys().map(gone));
            return Ok(facts);
        }
    };
    let mut reads = tokio::task::JoinSet::new();
    for (note, id) in &unread {
        let (note, id, deezer) = (*note, *id, deezer.clone());
        reads.spawn(async move { (note, deezer.album(id).await) });
    }
    let read_all = async {
        while let Some(read) = reads.join_next().await {
            let (note, answer) = read?;
            facts.insert(
                note,
                match answer {
                    Ok(album) => AlbumNoteFacts::read(album.details.entry),
                    Err(AdapterError::NotFound(_)) => AlbumNoteFacts::missing(NoTitleReason::Gone),
                    Err(_) => AlbumNoteFacts::missing(NoTitleReason::Unreachable),
                },
            );
        }
        Ok::<(), ApiError>(())
    };
    if let Ok(read) = tokio::time::timeout(DEEZER_WAIT, read_all).await {
        read?;
    }
    for note in unread.into_keys() {
        facts
            .entry(note)
            .or_insert_with(|| AlbumNoteFacts::missing(NoTitleReason::Unreachable));
    }
    Ok(facts)
}

/// The Deezer album a member looks at, read live.
async fn deezer_album(state: &AppState, id: u64) -> Result<(Deezer, DeezerAlbum), ApiError> {
    let deezer = open_deezer(state)
        .await?
        .ok_or(ApiError::NotFound("catalog.not_found"))?;
    let album = deezer.album(id).await.map_err(|e| adapter_error(&e))?;
    Ok((deezer, album))
}

/// Artist `id` with the name `MusicBrainz` has for them: as Starr recorded
/// it, else by a lookup.
async fn artist(state: &AppState, id: Uuid) -> Result<AlbumNoteArtist, ApiError> {
    let recorded = state
        .db
        .resolve_catalog_item(MediaKind::Artist, &[ExternalId::MbArtist(id)])
        .await?;
    let name = if let Some(item) = recorded {
        item.title
    } else {
        let service = state
            .catalog
            .musicbrainz_lookups(&state.db)
            .await
            .map_err(|err| open_error(None, err))?;
        let title = CatalogRef {
            kind: MediaKind::Artist,
            id: id.hyphenated().to_string(),
        };
        let details = service
            .catalog
            .artist_alone(&title)
            .await
            .map_err(|e| adapter_error(&e))?;
        details.entry.title
    };
    Ok(AlbumNoteArtist {
        id: id.hyphenated().to_string(),
        name,
    })
}

/// The `MusicBrainz` artist of a Deezer album, by the mapping Starr has or
/// finds; `None` when that is not certain.
async fn mapped_artist(
    state: &AppState,
    deezer: &Deezer,
    album: &DeezerAlbum,
) -> Result<Option<Uuid>, ApiError> {
    let Some(id) = album
        .artist
        .as_ref()
        .and_then(|a| starr_adapter_deezer::parse_id(&a.id))
    else {
        return Ok(None);
    };
    let known = state.db.deezer_mappings(DeezerKind::Artist, &[id]).await?;
    if let Some(mbid) = known.get(&id).and_then(|m| m.mbid) {
        return Ok(Some(mbid));
    }
    let Ok(service) = state.catalog.musicbrainz_lookups(&state.db).await else {
        return Ok(None);
    };
    let resolver = Resolver {
        db: &state.db,
        mb: &service.catalog,
        now: state.clock.now(),
    };
    Ok(match resolver.artist(deezer, id, &[]).await? {
        Match::Found(mbid) => Some(mbid),
        Match::NotFound | Match::Unknown => None,
    })
}

/// Open notes for albums of `artist` that may be the one called `title`,
/// or that have the same Deezer ID.
async fn similar_notes(
    state: &AppState,
    artist: Uuid,
    title: &str,
    deezer_id: Option<u64>,
) -> Result<Vec<(Note, AlbumNoteFacts)>, ApiError> {
    let notes = state.db.open_album_notes_of(artist).await?;
    let mut facts = facts_of(state, notes.iter()).await?;
    Ok(notes
        .into_iter()
        .filter_map(|note| {
            let facts = facts.remove(&note.id)?;
            let same = deezer_id.is_some() && note.deezer_id == deezer_id;
            let alike = facts.title.as_deref().is_some_and(|t| similar(title, t));
            (same || alike).then_some((note, facts))
        })
        .take(OFFERED)
        .collect())
}

/// What an album missing here may be: albums the artist has with a similar
/// title, hidden types included, and albums noted before.
#[utoipa::path(get, path = "/api/v1/album-notes/similar", tag = "album notes",
    params(SimilarAlbumsQuery),
    responses(
        (status = 200, body = SimilarAlbums),
        (status = 404, body = ErrorBody, description = "`discover.unavailable` (not entitled to music, or switched off), `catalog.not_found`"),
        (status = 409, body = ErrorBody, description = "`discover.not_ready`"),
        (status = 422, body = ErrorBody, description = "`album_notes.artist`, `album_notes.title`"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn similar_albums(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Query(query): Query<SimilarAlbumsQuery>,
) -> Result<Json<SimilarAlbums>, ApiError> {
    let member_id = session.subject.id;
    browsable(&state, member_id, Category::Music).await?;
    let mut artist_id = query.artist_id.as_deref().map(mbid).transpose()?;
    let (title, facts) = if let Some(id) = query.deezer_id {
        let (deezer, album) = deezer_album(&state, id).await?;
        if artist_id.is_none() {
            artist_id = mapped_artist(&state, &deezer, &album).await?;
        }
        let title = album.details.entry.title.clone();
        (title, Some(AlbumNoteFacts::read(album.details.entry)))
    } else {
        if artist_id.is_none() {
            return Err(ApiError::Validation("album_notes.artist"));
        }
        let title = line(query.title.as_deref().unwrap_or_default());
        if title.is_empty() || title.chars().count() > MAX_TITLE {
            return Err(ApiError::Validation("album_notes.title"));
        }
        (title, None)
    };
    let Some(artist_id) = artist_id else {
        return Ok(Json(SimilarAlbums {
            artist: None,
            facts,
            albums: Vec::new(),
            checked: false,
            notes: Vec::new(),
        }));
    };
    let artist = artist(&state, artist_id).await?;
    let service = state
        .catalog
        .musicbrainz_lookups(&state.db)
        .await
        .map_err(|err| open_error(None, err))?;
    let (entries, checked) = match service.catalog.albums_titled(artist_id, &title).await {
        Ok(entries) => (entries, true),
        Err(err) => {
            tracing::warn!(
                code = err.code(),
                "similar albums could not be searched for"
            );
            (Vec::new(), false)
        }
    };
    let entries: Vec<CatalogEntry> = entries
        .into_iter()
        .filter(|entry| similar(&title, &entry.title))
        .take(OFFERED)
        .collect();
    let mine: Vec<i64> = state
        .db
        .missed_albums(member_id)
        .await?
        .into_iter()
        .map(|(note, _)| note.id)
        .collect();
    let notes = similar_notes(&state, artist_id, &title, query.deezer_id)
        .await?
        .into_iter()
        .map(|(note, facts)| SimilarAlbumNote {
            id: note.id,
            facts,
            mine: mine.contains(&note.id),
        })
        .collect();
    Ok(Json(SimilarAlbums {
        artist: Some(artist),
        facts,
        albums: cards(&state, member_id, entries, &GenreNames::new()).await?,
        checked,
        notes,
    }))
}

/// Artists of `MusicBrainz` a missing album may be by.
#[utoipa::path(get, path = "/api/v1/album-notes/artists", tag = "album notes",
    params(NoteArtistsQuery),
    responses(
        (status = 200, body = Vec<ArtistCandidate>),
        (status = 404, body = ErrorBody, description = "`discover.unavailable` (not entitled to music, or switched off), `catalog.not_found`"),
        (status = 409, body = ErrorBody, description = "`discover.not_ready`"),
        (status = 422, body = ErrorBody, description = "`album_notes.artist`"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn note_artists(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Query(query): Query<NoteArtistsQuery>,
) -> Result<Json<Vec<ArtistCandidate>>, ApiError> {
    browsable(&state, session.subject.id, Category::Music).await?;
    let name = if let Some(id) = query.deezer_id {
        let (_, album) = deezer_album(&state, id).await?;
        album
            .details
            .entry
            .album
            .map_or_default(|facts| facts.artist_credit)
    } else {
        query.name.unwrap_or_default()
    };
    let name = line(&name);
    if name.is_empty() || name.chars().count() > MAX_TITLE {
        return Err(ApiError::Validation("album_notes.artist"));
    }
    let service = state
        .catalog
        .musicbrainz_lookups(&state.db)
        .await
        .map_err(|err| open_error(None, err))?;
    let hits = service
        .catalog
        .artists_named_unkept(&name)
        .await
        .map_err(|e| adapter_error(&e))?;
    Ok(Json(candidates(hits)))
}

/// The albums the member misses, newest first. Those that became requests
/// are among their requests.
#[utoipa::path(get, path = "/api/v1/album-notes", tag = "album notes",
    responses(
        (status = 200, body = Vec<MyAlbumNote>),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn list_my_album_notes(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<Vec<MyAlbumNote>>, ApiError> {
    let missed = state.db.missed_albums(session.subject.id).await?;
    let mut facts = facts_of(&state, missed.iter().map(|(note, _)| note)).await?;
    Ok(Json(
        missed
            .into_iter()
            .map(|(note, miss)| {
                let facts = facts.remove(&note.id).unwrap_or_default();
                MyAlbumNote::new(note, &miss, facts)
            })
            .collect(),
    ))
}

/// Note an album the member misses. Nothing is ordered: Starr looks for it
/// at `MusicBrainz` and requests it for the member, by their mode and
/// quota, once it is there.
#[utoipa::path(post, path = "/api/v1/album-notes", tag = "album notes",
    request_body = NoteAlbum,
    responses(
        (status = 201, body = MyAlbumNote),
        (status = 404, body = ErrorBody, description = "`discover.unavailable` (not entitled to music, or switched off), `catalog.not_found` (no such artist or Deezer album), `album_notes.not_found` (`joinNote` is not open, or another album)"),
        (status = 409, body = ErrorBody, description = "`album_notes.already` (the member misses it already), `album_notes.too_many` (10 at once), `discover.not_ready`"),
        (status = 422, body = ErrorBody, description = "`album_notes.artist`, `album_notes.title`, `album_notes.released`, `album_notes.track_count`, `album_notes.barcode`, `album_notes.either` (`deezerId` with typed facts)"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn note_album(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Json(body): Json<NoteAlbum>,
) -> Result<(StatusCode, Json<MyAlbumNote>), ApiError> {
    let member_id = session.subject.id;
    browsable(&state, member_id, Category::Music).await?;
    let artist_id = mbid(&body.artist_id)?;
    let typed = body.release_type.is_some()
        || body.released.is_some()
        || body.track_count.is_some()
        || body.barcode.is_some();
    let (facts, title) = match (body.deezer_id, &body.title) {
        (Some(_), Some(_)) => return Err(ApiError::Validation("album_notes.either")),
        (Some(_), None) if typed => return Err(ApiError::Validation("album_notes.either")),
        (Some(id), None) => {
            let (_, album) = deezer_album(&state, id).await?;
            (Facts::Deezer(id), album.details.entry.title)
        }
        (None, title) => {
            let typed = Typed::check(
                title.as_deref().unwrap_or_default(),
                body.release_type.map(Into::into),
                body.released.as_deref(),
                body.track_count,
                body.barcode.as_deref(),
            )
            .map_err(refused)?;
            let title = typed.title.clone();
            (Facts::Typed(typed), title)
        }
    };
    let artist = artist(&state, artist_id).await?;
    let now = state.clock.now();
    let noting = if let Some(join) = body.join_note {
        // Only one that was offered: a note's number is no way to learn
        // about or to join any other.
        let offered = similar_notes(&state, artist_id, &title, body.deezer_id).await?;
        if !offered.iter().any(|(note, _)| note.id == join) {
            return Err(ApiError::NotFound("album_notes.not_found"));
        }
        state.db.join_album_note(join, member_id, now).await?
    } else {
        state
            .db
            .note_album(member_id, (artist_id, &artist.name), &facts, now)
            .await?
    };
    let id = match noting {
        Noting::Noted(id) => id,
        Noting::Already => return Err(ApiError::Conflict("album_notes.already")),
        Noting::TooMany => return Err(ApiError::Conflict("album_notes.too_many")),
        Noting::Gone => return Err(ApiError::NotFound("album_notes.not_found")),
    };
    // The artist and the number of the note; what the album is called may
    // be Deezer's.
    audit_session(
        &state,
        &session,
        "album_note.create",
        Some(&artist.name),
        Some(json!({ "noteId": id, "joined": body.join_note.is_some() })),
    )
    .await?;
    let (note, miss) = state
        .db
        .missed_albums(member_id)
        .await?
        .into_iter()
        .find(|(note, _)| note.id == id)
        .ok_or(ApiError::NotFound("album_notes.not_found"))?;
    let facts = facts_of(&state, std::iter::once(&note))
        .await?
        .remove(&id)
        .unwrap_or_default();
    Ok((
        StatusCode::CREATED,
        Json(MyAlbumNote::new(note, &miss, facts)),
    ))
}

/// The member no longer misses the album, or has read how the note ended.
/// The note goes on for others who miss it.
#[utoipa::path(delete, path = "/api/v1/album-notes/{id}", tag = "album notes",
    params(("id" = i64, Path, description = "`MyAlbumNote.id`")),
    responses(
        (status = 204),
        (status = 404, body = ErrorBody, description = "`album_notes.not_found`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn withdraw_album_note(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let now = state.clock.now();
    if !state
        .db
        .withdraw_album_note(id, session.subject.id, now)
        .await?
    {
        return Err(ApiError::NotFound("album_notes.not_found"));
    }
    audit_session(
        &state,
        &session,
        "album_note.withdraw",
        None,
        Some(json!({ "noteId": id })),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `released` for a DTO.
pub(crate) fn released(released: Option<Released>) -> Option<String> {
    released.map(|r| r.to_string())
}
