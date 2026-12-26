//! The albums members noted as missing, for admins:
//! `/api/v1/admin/album-notes`. They say which album of `MusicBrainz` one
//! is, correct it, join two notes of one album, or end one. Requests come
//! from the job `album-notes.check` alone.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use starr_core::adapters::AdapterError;
use starr_core::album_notes::{MAX_REASON, Typed, line};
use starr_core::catalog::{Catalog, CatalogRef, MediaKind};
use starr_db::album_notes::{Candidate, FoundBy, MissState, NoteRecord, NoteState, Reopening};
use starr_db::deezer::DeezerKind;
use starr_worker::album_notes::{candidate, enqueue};
use starr_worker::deezer_mapping::deezer_url;
use utoipa::ToSchema;
use uuid::Uuid;

use super::album_notes::{AlbumNoteFacts, facts_of, refused, released};
use super::catalog::{ReleaseTypeDto, adapter_error, open_error};
use super::common::audit_session;
use super::error::{ApiError, ErrorBody};
use super::requests::RequestOwner;
use crate::AppState;
use crate::auth::{AdminSession, Session};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlbumNoteState {
    /// Looked for: daily for a month, then weekly.
    Open,
    /// `MusicBrainz` has it (`album`).
    Found,
    /// Ended by an admin.
    Closed,
}

/// Where the album stands for one of those who miss it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlbumNoteMemberState {
    Waiting,
    /// Found, but their quota is used up.
    OverQuota,
    /// It is their request now.
    Requested,
    /// It was in the library already.
    Available,
    /// The note was closed.
    Closed,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumNoteMember {
    member: RequestOwner,
    state: AlbumNoteMemberState,
    since: DateTime<Utc>,
}

/// What led to an album.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlbumFoundBy {
    /// The Deezer page the note was made from.
    Deezer,
    /// The barcode somebody typed.
    Barcode,
    /// Artist and title only.
    Title,
    /// An admin named it.
    Admin,
}

/// An album of `MusicBrainz` that a noted one is, or may be.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedAlbum {
    /// Its MBID.
    id: String,
    title: String,
    artist: String,
    release_type: Option<ReleaseTypeDto>,
    /// `YYYY`, `YYYY-MM` or `YYYY-MM-DD`.
    released: Option<String>,
    found_by: AlbumFoundBy,
}

impl From<&Candidate> for SuggestedAlbum {
    fn from(c: &Candidate) -> Self {
        Self {
            id: c.release_group.hyphenated().to_string(),
            title: c.title.clone(),
            artist: c.artist_name.clone(),
            release_type: c.release_type.map(Into::into),
            released: released(c.released),
            found_by: match c.found_by {
                FoundBy::Deezer => AlbumFoundBy::Deezer,
                FoundBy::Barcode => AlbumFoundBy::Barcode,
                FoundBy::Title => AlbumFoundBy::Title,
                FoundBy::Admin => AlbumFoundBy::Admin,
            },
        }
    }
}

/// An album members miss.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminAlbumNote {
    id: i64,
    /// The artist's MBID.
    artist_id: String,
    artist: String,
    #[serde(flatten)]
    facts: AlbumNoteFacts,
    /// As somebody typed it; Deezer's is not shown.
    barcode: Option<String>,
    /// The Deezer page the note was made from.
    deezer_url: Option<String>,
    state: AlbumNoteState,
    /// Who misses it, the longest first.
    members: Vec<AlbumNoteMember>,
    /// Open: albums it may be, for an admin to confirm or refuse.
    suggestions: Vec<SuggestedAlbum>,
    /// Found: the album it is.
    album: Option<SuggestedAlbum>,
    found_at: Option<DateTime<Utc>>,
    closed_reason: Option<String>,
    /// Open: when Starr looks for it next.
    next_check_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

impl AdminAlbumNote {
    pub(crate) fn new(record: NoteRecord, facts: AlbumNoteFacts) -> Self {
        let NoteRecord {
            note,
            members,
            candidates,
        } = record;
        let open = note.state == NoteState::Open;
        Self {
            id: note.id,
            artist_id: note.artist.hyphenated().to_string(),
            artist: note.artist_name,
            facts,
            barcode: note.barcode,
            deezer_url: note.deezer_id.map(|id| deezer_url(DeezerKind::Album, id)),
            state: match note.state {
                NoteState::Open => AlbumNoteState::Open,
                NoteState::Found => AlbumNoteState::Found,
                NoteState::Closed => AlbumNoteState::Closed,
            },
            suggestions: candidates
                .iter()
                .filter(|c| open && !c.refused)
                .map(Into::into)
                .collect(),
            album: candidates
                .iter()
                .find(|c| Some(c.release_group) == note.release_group)
                .map(Into::into),
            members: members
                .into_iter()
                .map(|m| AlbumNoteMember {
                    state: match m.state {
                        MissState::Waiting if m.over_quota => AlbumNoteMemberState::OverQuota,
                        MissState::Waiting => AlbumNoteMemberState::Waiting,
                        MissState::Requested => AlbumNoteMemberState::Requested,
                        MissState::Available => AlbumNoteMemberState::Available,
                        MissState::Closed => AlbumNoteMemberState::Closed,
                    },
                    since: m.since,
                    member: RequestOwner {
                        id: m.member_id,
                        username: m.username,
                        display_name: m.display_name,
                    },
                })
                .collect(),
            found_at: note.found_at,
            closed_reason: note.closed_reason,
            next_check_at: open.then_some(note.next_check_at),
            created_at: note.created_at,
        }
    }

    /// Of an open note with a suggestion, without asking Deezer what it is
    /// called there.
    pub(crate) fn unread(record: NoteRecord) -> Self {
        let facts = AlbumNoteFacts {
            title: record.note.title.clone(),
            release_type: record.note.release_type.map(Into::into),
            released: released(record.note.released),
            track_count: record.note.track_count,
            no_title: None,
        };
        Self::new(record, facts)
    }

    pub(crate) fn since(&self) -> DateTime<Utc> {
        self.created_at
    }

    pub(crate) fn id(&self) -> i64 {
        self.id
    }
}

/// What came of the notes, counted on this server and sent nowhere. Two
/// notes of one album count once.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumNoteNumbers {
    made: i64,
    /// `MusicBrainz` had them after all.
    found: i64,
    found_within_30_days: i64,
    found_within_90_days: i64,
    open: i64,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminAlbumNotes {
    /// Open ones, those with a suggestion first and the oldest first; then
    /// at most 100 that were found or closed, the latest first.
    notes: Vec<AdminAlbumNote>,
    numbers: AlbumNoteNumbers,
}

/// What an admin says the album is called; replaces what was typed.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CorrectAlbumNote {
    /// At most 200 characters, no link.
    title: String,
    release_type: Option<ReleaseTypeDto>,
    /// `YYYY`, `YYYY-MM` or `YYYY-MM-DD`.
    released: Option<String>,
    track_count: Option<u32>,
    /// 8 to 14 digits.
    barcode: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JoinAlbumNotes {
    /// The open note, by the same artist, that stays.
    into: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloseAlbumNote {
    /// Read by those who miss it; at most 500 characters.
    reason: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MatchAlbumNote {
    /// The album at `MusicBrainz`: its MBID, or the address of its page or
    /// of a release of it.
    #[schema(
        example = "https://musicbrainz.org/release-group/00000000-0000-0000-0000-000000000000"
    )]
    album: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RefuseAlbum {
    /// The MBID of a suggested album.
    album_id: String,
}

/// The albums members miss, and what came of such notes.
#[utoipa::path(get, path = "/api/v1/admin/album-notes", tag = "album notes",
    responses(
        (status = 200, body = AdminAlbumNotes),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn list_album_notes(
    _admin: AdminSession,
    State(state): State<AppState>,
) -> Result<Json<AdminAlbumNotes>, ApiError> {
    let records = state.db.album_notes().await?;
    // A found one is called what MusicBrainz calls it.
    let unread = records
        .iter()
        .filter(|r| r.note.state != NoteState::Found)
        .map(|r| &r.note);
    let mut facts = facts_of(&state, unread).await?;
    let numbers = state.db.album_note_numbers().await?;
    Ok(Json(AdminAlbumNotes {
        notes: records
            .into_iter()
            .map(|record| match facts.remove(&record.note.id) {
                Some(facts) => AdminAlbumNote::new(record, facts),
                None => AdminAlbumNote::unread(record),
            })
            .collect(),
        numbers: AlbumNoteNumbers {
            made: numbers.made,
            found: numbers.found,
            found_within_30_days: numbers.found_within_30_days,
            found_within_90_days: numbers.found_within_90_days,
            open: numbers.open,
        },
    }))
}

/// What an admin did to a note. Its artist and number say which one.
async fn audited(
    state: &AppState,
    session: &Session,
    action: &str,
    id: i64,
    mut details: serde_json::Value,
) -> Result<StatusCode, ApiError> {
    let artist = state.db.album_note(id).await?.map(|n| n.artist_name);
    if let Some(details) = details.as_object_mut() {
        details.insert("noteId".to_owned(), id.into());
    }
    audit_session(state, session, action, artist.as_deref(), Some(details)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Why nothing was done to note `id`: there is none, or not an open one.
async fn not_open(state: &AppState, id: i64) -> Result<ApiError, ApiError> {
    Ok(if state.db.album_note(id).await?.is_some() {
        ApiError::Conflict("album_notes.not_open")
    } else {
        ApiError::NotFound("album_notes.not_found")
    })
}

/// Say what the album of an open note is called. It is looked for anew;
/// suggestions for what it was called before go.
#[utoipa::path(put, path = "/api/v1/admin/album-notes/{id}", tag = "album notes",
    params(("id" = i64, Path, description = "`AdminAlbumNote.id`")),
    request_body = CorrectAlbumNote,
    responses(
        (status = 204),
        (status = 404, body = ErrorBody, description = "`album_notes.not_found`"),
        (status = 409, body = ErrorBody, description = "`album_notes.not_open`"),
        (status = 422, body = ErrorBody, description = "`album_notes.title`, `album_notes.released`, `album_notes.track_count`, `album_notes.barcode`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn correct_album_note(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<CorrectAlbumNote>,
) -> Result<StatusCode, ApiError> {
    let typed = Typed::check(
        &body.title,
        body.release_type.map(Into::into),
        body.released.as_deref(),
        body.track_count,
        body.barcode.as_deref(),
    )
    .map_err(refused)?;
    let now = state.clock.now();
    if !state.db.correct_album_note(id, &typed, now).await? {
        return Err(not_open(&state, id).await?);
    }
    audited(&state, &session, "album_note.correct", id, json!({})).await
}

/// Two open notes by one artist are the same album: everyone who misses
/// this one misses `into` from now on.
#[utoipa::path(post, path = "/api/v1/admin/album-notes/{id}/join", tag = "album notes",
    params(("id" = i64, Path, description = "`AdminAlbumNote.id`")),
    request_body = JoinAlbumNotes,
    responses(
        (status = 204),
        (status = 404, body = ErrorBody, description = "`album_notes.not_found`"),
        (status = 409, body = ErrorBody, description = "`album_notes.not_open` (one of them is not, or they are by different artists)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn join_album_notes(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<JoinAlbumNotes>,
) -> Result<StatusCode, ApiError> {
    let now = state.clock.now();
    if !state.db.merge_album_notes(id, body.into, now).await? {
        return Err(not_open(&state, id).await?);
    }
    let details = json!({ "into": body.into });
    audited(&state, &session, "album_note.join", id, details).await
}

/// End an open note. Those who miss the album read the reason.
#[utoipa::path(post, path = "/api/v1/admin/album-notes/{id}/close", tag = "album notes",
    params(("id" = i64, Path, description = "`AdminAlbumNote.id`")),
    request_body = CloseAlbumNote,
    responses(
        (status = 204),
        (status = 404, body = ErrorBody, description = "`album_notes.not_found`"),
        (status = 409, body = ErrorBody, description = "`album_notes.not_open`"),
        (status = 422, body = ErrorBody, description = "`album_notes.reason`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn close_album_note(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<CloseAlbumNote>,
) -> Result<StatusCode, ApiError> {
    let reason = line(body.reason.as_deref().unwrap_or_default());
    if reason.chars().count() > MAX_REASON {
        return Err(ApiError::Validation("album_notes.reason"));
    }
    let reason = (!reason.is_empty()).then_some(reason);
    let now = state.clock.now();
    if !state
        .db
        .close_album_note(id, reason.as_deref(), now)
        .await?
    {
        return Err(not_open(&state, id).await?);
    }
    let details = json!({ "reason": reason });
    audited(&state, &session, "album_note.close", id, details).await
}

/// Say which album of `MusicBrainz` an open note is, a suggested one or
/// any other: it is requested for everyone who misses it.
#[utoipa::path(post, path = "/api/v1/admin/album-notes/{id}/match", tag = "album notes",
    params(("id" = i64, Path, description = "`AdminAlbumNote.id`")),
    request_body = MatchAlbumNote,
    responses(
        (status = 204),
        (status = 404, body = ErrorBody, description = "`album_notes.not_found`"),
        (status = 409, body = ErrorBody, description = "`album_notes.not_open`"),
        (status = 422, body = ErrorBody, description = "`album_notes.unknown_album` (no link to an album or release `MusicBrainz` has)"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn match_album_note(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<MatchAlbumNote>,
) -> Result<StatusCode, ApiError> {
    const UNKNOWN: ApiError = ApiError::Validation("album_notes.unknown_album");
    let named = parse_album(&body.album).ok_or(UNKNOWN)?;
    let mb = state
        .catalog
        .musicbrainz_lookups(&state.db)
        .await
        .map_err(|err| open_error(None, err))?
        .catalog;
    let unknown = |err: AdapterError| match err {
        AdapterError::NotFound(_) => UNKNOWN,
        err => adapter_error(&err),
    };
    let group = match named {
        Named::Album(group) => group,
        Named::Release(release) => mb.release_group_of(release).await.map_err(unknown)?,
    };
    let title = CatalogRef {
        kind: MediaKind::Album,
        id: group.hyphenated().to_string(),
    };
    let details = mb.details(&title, "en-US").await.map_err(unknown)?;
    let album = candidate(&details.entry, FoundBy::Admin).ok_or(UNKNOWN)?;
    let now = state.clock.now();
    if !state.db.album_note_found(id, &album, now).await? {
        return Err(not_open(&state, id).await?);
    }
    enqueue(&state.db).await?;
    state.wake.notify_one();
    let details = json!({ "releaseGroup": title.id });
    audited(&state, &session, "album_note.match", id, details).await
}

/// A suggested album is not the one; it is not suggested again.
#[utoipa::path(post, path = "/api/v1/admin/album-notes/{id}/refuse", tag = "album notes",
    params(("id" = i64, Path, description = "`AdminAlbumNote.id`")),
    request_body = RefuseAlbum,
    responses(
        (status = 204),
        (status = 404, body = ErrorBody, description = "`album_notes.not_found` (no such suggestion)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn refuse_suggested_album(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<RefuseAlbum>,
) -> Result<StatusCode, ApiError> {
    const NONE: ApiError = ApiError::NotFound("album_notes.not_found");
    let group = Uuid::parse_str(&body.album_id).map_err(|_| NONE)?;
    let now = state.clock.now();
    if !state.db.refuse_album(id, group, now).await? {
        return Err(NONE);
    }
    let details = json!({ "releaseGroup": group.hyphenated().to_string() });
    audited(&state, &session, "album_note.refuse", id, details).await
}

/// A note was found or closed by mistake: Starr looks for the album again,
/// and never takes it for the same wrong one.
#[utoipa::path(post, path = "/api/v1/admin/album-notes/{id}/reopen", tag = "album notes",
    params(("id" = i64, Path, description = "`AdminAlbumNote.id`")),
    responses(
        (status = 204),
        (status = 404, body = ErrorBody, description = "`album_notes.not_found` (no such note, or it is open)"),
        (status = 409, body = ErrorBody, description = "`album_notes.request_stands` (a request it became has to be revoked or rejected first)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn reopen_album_note(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    match state.db.reopen_album_note(id, state.clock.now()).await? {
        Reopening::Reopened => audited(&state, &session, "album_note.reopen", id, json!({})).await,
        Reopening::RequestStands => Err(ApiError::Conflict("album_notes.request_stands")),
        Reopening::Gone => Err(ApiError::NotFound("album_notes.not_found")),
    }
}

/// What an admin named.
#[derive(Debug, PartialEq, Eq)]
enum Named {
    Album(Uuid),
    Release(Uuid),
}

/// An MBID, or the address of an album or release at `MusicBrainz` (a
/// mirror's too: only the MBID is read from it).
fn parse_album(raw: &str) -> Option<Named> {
    let raw = raw.trim();
    if let Ok(id) = Uuid::parse_str(raw) {
        return Some(Named::Album(id));
    }
    let path = raw.split(['?', '#']).next()?;
    let mut parts = path
        .split('/')
        .skip_while(|p| !matches!(*p, "release-group" | "release"));
    let kind = parts.next()?;
    let id = Uuid::parse_str(parts.next()?).ok()?;
    Some(if kind == "release" {
        Named::Release(id)
    } else {
        Named::Album(id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_album_is_named_by_id_or_address() {
        const ID: &str = "00000000-0000-0000-0000-0000000000b1";
        let id = Uuid::parse_str(ID).ok();
        let album = id.map(Named::Album);
        assert_eq!(parse_album(&format!(" {ID} ")), album);
        for tail in ["", "/", "/tags", "?x=release", "#top"] {
            let link = format!("https://musicbrainz.org/release-group/{ID}{tail}");
            assert_eq!(parse_album(&link), album, "{link}");
        }
        let release = format!("https://beta.musicbrainz.org/release/{ID}/cover-art");
        assert_eq!(parse_album(&release), id.map(Named::Release));
        for bad in [
            String::new(),
            "Night Harbour".to_owned(),
            format!("https://musicbrainz.org/artist/{ID}"),
            "https://musicbrainz.org/release-group/".to_owned(),
        ] {
            assert_eq!(parse_album(&bad), None, "{bad}");
        }
    }
}
