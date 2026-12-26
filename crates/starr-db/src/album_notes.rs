//! Albums members miss that `MusicBrainz` does not have (yet), who misses
//! them, and which albums of `MusicBrainz` they may be
//! ([`starr_core::album_notes`] has the rules).
//!
//! A note made from a Deezer page holds the Deezer ID and nothing else of
//! Deezer's; every other one holds what somebody typed. A note orders
//! nothing: [`Database::create_request`] with
//! [`RequestFollow::Noted`](crate::requests::RequestFollow::Noted) turns it
//! into a request, member by member, and settles it in the same
//! transaction.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use sqlx::SqliteConnection;
use starr_core::album_notes::{MAX_WAITING, Released, Typed};
use starr_core::catalog::ReleaseType;
use starr_core::members::MemberStatus;
use uuid::Uuid;

use crate::{Database, DbError, parse_ts, readable, readable_one, ts, unknown};

/// Notes that ended, as an admin's list shows them at most.
const ENDED_SHOWN: i64 = 100;

/// Where a note stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteState {
    /// Looked for regularly.
    Open,
    /// `MusicBrainz` has it; those who miss it get their requests.
    Found,
    /// Ended by an admin.
    Closed,
}

impl NoteState {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Found => "found",
            Self::Closed => "closed",
        }
    }

    fn parse(raw: &str) -> Result<Self, DbError> {
        [Self::Open, Self::Found, Self::Closed]
            .into_iter()
            .find(|s| s.as_str() == raw)
            .ok_or_else(|| unknown("album note state", raw))
    }
}

/// What led to an album of `MusicBrainz`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundBy {
    /// Its Deezer ID, by a link or by the barcode Deezer lists.
    Deezer,
    /// The barcode somebody typed.
    Barcode,
    /// Artist and title only.
    Title,
    /// An admin named it.
    Admin,
}

impl FoundBy {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Deezer => "deezer",
            Self::Barcode => "barcode",
            Self::Title => "title",
            Self::Admin => "admin",
        }
    }

    fn parse(raw: &str) -> Result<Self, DbError> {
        [Self::Deezer, Self::Barcode, Self::Title, Self::Admin]
            .into_iter()
            .find(|by| by.as_str() == raw)
            .ok_or_else(|| unknown("way to an album", raw))
    }
}

/// What a note is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Facts {
    /// The album of this Deezer ID, everything else read live.
    Deezer(u64),
    Typed(Typed),
}

/// A noted album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub id: i64,
    /// The artist's MBID and name.
    pub artist: Uuid,
    pub artist_name: String,
    /// What was typed; no title for a note that only has a Deezer ID.
    pub title: Option<String>,
    pub release_type: Option<ReleaseType>,
    pub released: Option<Released>,
    pub track_count: Option<u32>,
    pub barcode: Option<String>,
    pub deezer_id: Option<u64>,
    pub state: NoteState,
    /// The album it turned out to be, once found.
    pub release_group: Option<Uuid>,
    pub found_at: Option<DateTime<Utc>>,
    pub closed_reason: Option<String>,
    pub next_check_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    /// What a run read is out of date once this moved.
    pub updated_at: DateTime<Utc>,
}

/// Where a noted album stands for one of those who miss it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissState {
    Waiting,
    /// It is their request now.
    Requested,
    /// It was there already.
    Available,
    /// An admin closed the note.
    Closed,
}

impl MissState {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Requested => "requested",
            Self::Available => "available",
            Self::Closed => "closed",
        }
    }

    fn parse(raw: &str) -> Result<Self, DbError> {
        [
            Self::Waiting,
            Self::Requested,
            Self::Available,
            Self::Closed,
        ]
        .into_iter()
        .find(|s| s.as_str() == raw)
        .ok_or_else(|| unknown("state of a missed album", raw))
    }
}

/// Somebody who misses an album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Miss {
    pub note_id: i64,
    pub member_id: i64,
    pub username: String,
    pub display_name: String,
    pub member_status: MemberStatus,
    pub state: MissState,
    /// Found, but waiting for room in the member's quota.
    pub over_quota: bool,
    pub request_id: Option<i64>,
    pub since: DateTime<Utc>,
}

/// An album of `MusicBrainz` that may be a noted one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub release_group: Uuid,
    pub found_by: FoundBy,
    pub title: String,
    pub artist_name: String,
    pub release_type: Option<ReleaseType>,
    pub released: Option<Released>,
    /// An admin said it is not the one.
    pub refused: bool,
}

/// A note as an admin sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteRecord {
    pub note: Note,
    pub members: Vec<Miss>,
    pub candidates: Vec<Candidate>,
}

/// How many notes there were and what came of them. Joined notes count once.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct NoteNumbers {
    pub made: i64,
    pub found: i64,
    pub found_within_30_days: i64,
    pub found_within_90_days: i64,
    pub open: i64,
}

/// What came of noting an album or joining a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Noting {
    Noted(i64),
    /// The member misses it already.
    Already,
    /// They miss [`MAX_WAITING`] albums.
    TooMany,
    /// The note to join is not open any more.
    Gone,
}

/// What came of reopening a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reopening {
    Reopened,
    /// One of its requests still stands: it has to be revoked first.
    RequestStands,
    /// No such note, or it is open.
    Gone,
}

/// Selects notes `e`; the rest of the statement is given.
macro_rules! notes {
    ($rest:literal) => {
        concat!(
            "SELECT e.id, e.mb_artist, e.artist_name, e.title, e.release_type, e.released,
                 e.track_count, e.barcode, e.deezer_id, e.state, e.release_group, e.found_at,
                 e.closed_reason, e.next_check_at, e.created_at, e.updated_at
             FROM album_entry e ",
            $rest
        )
    };
}

/// Selects who misses what (`m`, member `p`); the rest is given.
macro_rules! misses {
    ($rest:literal) => {
        concat!(
            "SELECT m.entry_id, m.member_id, p.username, p.display_name, p.status, m.state,
                 m.over_quota, m.request_id, m.created_at
             FROM album_entry_member m JOIN member p ON p.id = m.member_id ",
            $rest
        )
    };
}

#[derive(sqlx::FromRow)]
struct NoteRow {
    id: i64,
    mb_artist: String,
    artist_name: String,
    title: Option<String>,
    release_type: Option<String>,
    released: Option<String>,
    track_count: Option<i64>,
    barcode: Option<String>,
    deezer_id: Option<i64>,
    state: String,
    release_group: Option<String>,
    found_at: Option<String>,
    closed_reason: Option<String>,
    next_check_at: String,
    created_at: String,
    updated_at: String,
}

fn uuid(raw: &str) -> Result<Uuid, DbError> {
    Uuid::parse_str(raw).map_err(|_| DbError::InvalidData(format!("invalid mbid `{raw}`")))
}

fn text(id: Uuid) -> String {
    id.hyphenated().to_string()
}

/// A type this binary does not know is none.
fn release_type(raw: Option<String>) -> Option<ReleaseType> {
    let raw = raw?;
    ReleaseType::ALL.into_iter().find(|t| t.as_str() == raw)
}

impl TryFrom<NoteRow> for Note {
    type Error = DbError;

    fn try_from(r: NoteRow) -> Result<Self, DbError> {
        Ok(Self {
            id: r.id,
            artist: uuid(&r.mb_artist)?,
            artist_name: r.artist_name,
            title: r.title,
            release_type: release_type(r.release_type),
            released: r.released.as_deref().and_then(Released::parse),
            track_count: r.track_count.and_then(|n| u32::try_from(n).ok()),
            barcode: r.barcode,
            deezer_id: r.deezer_id.and_then(|id| u64::try_from(id).ok()),
            state: NoteState::parse(&r.state)?,
            release_group: r.release_group.as_deref().map(uuid).transpose()?,
            found_at: r.found_at.as_deref().map(parse_ts).transpose()?,
            closed_reason: r.closed_reason,
            next_check_at: parse_ts(&r.next_check_at)?,
            created_at: parse_ts(&r.created_at)?,
            updated_at: parse_ts(&r.updated_at)?,
        })
    }
}

#[derive(sqlx::FromRow)]
struct MissRow {
    entry_id: i64,
    member_id: i64,
    username: String,
    display_name: String,
    status: String,
    state: String,
    over_quota: bool,
    request_id: Option<i64>,
    created_at: String,
}

impl TryFrom<MissRow> for Miss {
    type Error = DbError;

    fn try_from(r: MissRow) -> Result<Self, DbError> {
        Ok(Self {
            note_id: r.entry_id,
            member_id: r.member_id,
            username: r.username,
            display_name: r.display_name,
            member_status: MemberStatus::parse(&r.status)
                .ok_or_else(|| unknown("member status", &r.status))?,
            state: MissState::parse(&r.state)?,
            over_quota: r.over_quota,
            request_id: r.request_id,
            since: parse_ts(&r.created_at)?,
        })
    }
}

#[derive(sqlx::FromRow)]
struct CandidateRow {
    entry_id: i64,
    release_group: String,
    found_by: String,
    title: String,
    artist_name: String,
    release_type: Option<String>,
    released: Option<String>,
    refused_at: Option<String>,
}

impl TryFrom<CandidateRow> for (i64, Candidate) {
    type Error = DbError;

    fn try_from(r: CandidateRow) -> Result<Self, DbError> {
        Ok((
            r.entry_id,
            Candidate {
                release_group: uuid(&r.release_group)?,
                found_by: FoundBy::parse(&r.found_by)?,
                title: r.title,
                artist_name: r.artist_name,
                release_type: release_type(r.release_type),
                released: r.released.as_deref().and_then(Released::parse),
                refused: r.refused_at.is_some(),
            },
        ))
    }
}

/// Why member `member_id` cannot miss another album, if so.
async fn hindered(
    conn: &mut SqliteConnection,
    note_id: Option<i64>,
    member_id: i64,
) -> Result<Option<Noting>, DbError> {
    let (waiting, already): (i64, bool) = sqlx::query_as(
        "SELECT COUNT(*), coalesce(MAX(entry_id = ?2), 0) FROM album_entry_member
         WHERE member_id = ?1 AND state = 'waiting'",
    )
    .bind(member_id)
    .bind(note_id)
    .fetch_one(conn)
    .await?;
    Ok(if already {
        Some(Noting::Already)
    } else if waiting >= i64::from(MAX_WAITING) {
        Some(Noting::TooMany)
    } else {
        None
    })
}

async fn miss(
    conn: &mut SqliteConnection,
    note_id: i64,
    member_id: i64,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO album_entry_member (entry_id, member_id, created_at) VALUES (?, ?, ?)",
    )
    .bind(note_id)
    .bind(member_id)
    .bind(ts(now))
    .execute(conn)
    .await?;
    Ok(())
}

/// Open notes nobody misses any more end.
async fn end_unmissed(conn: &mut SqliteConnection, now: DateTime<Utc>) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE album_entry SET state = 'withdrawn', updated_at = ?
         WHERE state = 'open'
           AND NOT EXISTS (SELECT 1 FROM album_entry_member m WHERE m.entry_id = album_entry.id)",
    )
    .bind(ts(now))
    .execute(conn)
    .await?;
    Ok(())
}

/// What the member missed goes with them.
pub(crate) async fn forget_member(
    conn: &mut SqliteConnection,
    member_id: i64,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query("DELETE FROM album_entry_member WHERE member_id = ?")
        .bind(member_id)
        .execute(&mut *conn)
        .await?;
    end_unmissed(conn, now).await
}

/// The noted album is the member's request `request_id` now, in the
/// transaction that creates it.
pub(crate) async fn requested(
    conn: &mut SqliteConnection,
    note_id: i64,
    member_id: i64,
    request_id: i64,
) -> Result<(), DbError> {
    let done = sqlx::query(
        "UPDATE album_entry_member SET state = 'requested', request_id = ?, over_quota = 0
         WHERE entry_id = ? AND member_id = ? AND state = 'waiting'
           AND EXISTS (SELECT 1 FROM album_entry e WHERE e.id = entry_id AND e.state = 'found')",
    )
    .bind(request_id)
    .bind(note_id)
    .bind(member_id)
    .execute(conn)
    .await?;
    if done.rows_affected() == 1 {
        Ok(())
    } else {
        Err(DbError::NoteEnded)
    }
}

async fn store_candidate(
    conn: &mut SqliteConnection,
    note_id: i64,
    candidate: &Candidate,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO album_entry_candidate (entry_id, release_group, found_by, title,
             artist_name, release_type, released, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (entry_id, release_group) DO NOTHING",
    )
    .bind(note_id)
    .bind(text(candidate.release_group))
    .bind(candidate.found_by.as_str())
    .bind(&candidate.title)
    .bind(&candidate.artist_name)
    .bind(candidate.release_type.map(ReleaseType::as_str))
    .bind(candidate.released.map(|r| r.to_string()))
    .bind(ts(now))
    .execute(conn)
    .await?;
    Ok(())
}

impl Database {
    /// Note that `member_id` misses the album `facts` describe, by `artist`
    /// (MBID and name). It is looked for from now on.
    pub async fn note_album(
        &self,
        member_id: i64,
        artist: (Uuid, &str),
        facts: &Facts,
        now: DateTime<Utc>,
    ) -> Result<Noting, DbError> {
        let (typed, deezer_id) = match facts {
            Facts::Typed(typed) => (Some(typed), None),
            Facts::Deezer(id) => (None, Some(i64::try_from(*id))),
        };
        let deezer_id = deezer_id
            .transpose()
            .map_err(|_| DbError::InvalidData("invalid deezer id".to_owned()))?;
        let mut tx = self.begin_write().await?;
        let same: Option<(i64,)> = sqlx::query_as(
            "SELECT e.id FROM album_entry e JOIN album_entry_member m ON m.entry_id = e.id
             WHERE m.member_id = ? AND m.state = 'waiting' AND e.deezer_id = ?",
        )
        .bind(member_id)
        .bind(deezer_id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(refused) = hindered(&mut tx, same.map(|(id,)| id), member_id).await? {
            return Ok(refused);
        }
        let (id,): (i64,) = sqlx::query_as(
            "INSERT INTO album_entry (mb_artist, artist_name, title, release_type, released,
                 track_count, barcode, deezer_id, next_check_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?9) RETURNING id",
        )
        .bind(text(artist.0))
        .bind(artist.1)
        .bind(typed.map(|t| &t.title))
        .bind(typed.and_then(|t| t.release_type).map(ReleaseType::as_str))
        .bind(typed.and_then(|t| t.released).map(|r| r.to_string()))
        .bind(typed.and_then(|t| t.track_count))
        .bind(typed.and_then(|t| t.barcode.as_ref()))
        .bind(deezer_id)
        .bind(ts(now))
        .fetch_one(&mut *tx)
        .await?;
        miss(&mut tx, id, member_id, now).await?;
        tx.commit().await?;
        Ok(Noting::Noted(id))
    }

    /// Note that `member_id` misses the album of open note `id` too.
    pub async fn join_album_note(
        &self,
        id: i64,
        member_id: i64,
        now: DateTime<Utc>,
    ) -> Result<Noting, DbError> {
        let mut tx = self.begin_write().await?;
        if let Some(refused) = hindered(&mut tx, Some(id), member_id).await? {
            return Ok(refused);
        }
        let open: Option<(i64,)> =
            sqlx::query_as("SELECT id FROM album_entry WHERE id = ? AND state = 'open'")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        if open.is_none() {
            return Ok(Noting::Gone);
        }
        miss(&mut tx, id, member_id, now).await?;
        tx.commit().await?;
        Ok(Noting::Noted(id))
    }

    /// The member no longer misses the album of note `id`, or read how it
    /// ended. False if they did not miss it.
    pub async fn withdraw_album_note(
        &self,
        id: i64,
        member_id: i64,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let done = sqlx::query(
            "DELETE FROM album_entry_member
             WHERE entry_id = ? AND member_id = ? AND state != 'requested'",
        )
        .bind(id)
        .bind(member_id)
        .execute(&mut *tx)
        .await?;
        end_unmissed(&mut tx, now).await?;
        tx.commit().await?;
        Ok(done.rows_affected() == 1)
    }

    /// The albums `member_id` misses, newest first; without those that
    /// became requests.
    pub async fn missed_albums(&self, member_id: i64) -> Result<Vec<(Note, Miss)>, DbError> {
        let misses: Vec<MissRow> = sqlx::query_as(misses!(
            "WHERE m.member_id = ? AND m.state != 'requested'
             ORDER BY m.created_at DESC, m.entry_id DESC"
        ))
        .bind(member_id)
        .fetch_all(self.pool())
        .await?;
        let notes: Vec<NoteRow> = sqlx::query_as(notes!(
            "JOIN album_entry_member m ON m.entry_id = e.id
             WHERE m.member_id = ? AND m.state != 'requested'"
        ))
        .bind(member_id)
        .fetch_all(self.pool())
        .await?;
        let mut notes: BTreeMap<i64, Note> = readable(notes.into_iter().map(Note::try_from))?
            .into_iter()
            .map(|n| (n.id, n))
            .collect();
        Ok(readable(misses.into_iter().map(Miss::try_from))?
            .into_iter()
            .filter_map(|m| Some((notes.remove(&m.note_id)?, m)))
            .collect())
    }

    /// The open notes of albums by `artist`, the oldest first.
    pub async fn open_album_notes_of(&self, artist: Uuid) -> Result<Vec<Note>, DbError> {
        let rows: Vec<NoteRow> = sqlx::query_as(notes!(
            "WHERE e.mb_artist = ? AND e.state = 'open' ORDER BY e.id"
        ))
        .bind(text(artist))
        .fetch_all(self.pool())
        .await?;
        readable(rows.into_iter().map(Note::try_from))
    }

    pub async fn album_note(&self, id: i64) -> Result<Option<Note>, DbError> {
        let row: Option<NoteRow> = sqlx::query_as(notes!("WHERE e.id = ?"))
            .bind(id)
            .fetch_optional(self.pool())
            .await?;
        readable_one(row.map(Note::try_from))
    }

    /// At most `limit` notes due at `now`, the longest due first: open ones
    /// to look for, found ones somebody still waits for a request of.
    pub async fn due_album_notes(
        &self,
        now: DateTime<Utc>,
        limit: u32,
    ) -> Result<Vec<Note>, DbError> {
        let rows: Vec<NoteRow> = sqlx::query_as(notes!(
            "WHERE e.next_check_at <= ?
               AND (e.state = 'open'
                 OR (e.state = 'found' AND EXISTS (SELECT 1 FROM album_entry_member m
                         WHERE m.entry_id = e.id AND m.state = 'waiting')))
             ORDER BY e.next_check_at, e.id LIMIT ?"
        ))
        .bind(ts(now))
        .bind(limit)
        .fetch_all(self.pool())
        .await?;
        readable(rows.into_iter().map(Note::try_from))
    }

    pub async fn has_due_album_notes(&self, now: DateTime<Utc>) -> Result<bool, DbError> {
        Ok(!self.due_album_notes(now, 1).await?.is_empty())
    }

    /// `note` was looked at; again at `next`. Changed meanwhile, it stays
    /// due as it is.
    pub async fn album_note_checked(
        &self,
        note: &Note,
        next: DateTime<Utc>,
    ) -> Result<(), DbError> {
        sqlx::query("UPDATE album_entry SET next_check_at = ? WHERE id = ? AND updated_at = ?")
            .bind(ts(next))
            .bind(note.id)
            .bind(ts(note.updated_at))
            .execute(self.pool())
            .await?;
        Ok(())
    }

    /// Look for the open notes of `artist` at the next run: something of
    /// theirs came out.
    pub async fn recheck_album_notes(
        &self,
        artist: Uuid,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE album_entry SET next_check_at = min(next_check_at, ?1), updated_at = ?1
             WHERE mb_artist = ?2 AND state = 'open'",
        )
        .bind(ts(now))
        .bind(text(artist))
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// An admin says that open note `id` is `album`, refused before or not.
    /// Those who miss it get their requests at the next run. False if it is
    /// not open any more.
    pub async fn album_note_found(
        &self,
        id: i64,
        album: &Candidate,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        self.note_is(id, None, album, now).await
    }

    /// Something that identifies `note` leads to `album`. False if an admin
    /// changed the note since it was read, or refused the album.
    pub async fn album_note_identified(
        &self,
        note: &Note,
        album: &Candidate,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        self.note_is(note.id, Some(note.updated_at), album, now)
            .await
    }

    async fn note_is(
        &self,
        id: i64,
        read: Option<DateTime<Utc>>,
        album: &Candidate,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let done = sqlx::query(
            "UPDATE album_entry SET state = 'found', release_group = ?1, found_by = ?2,
                 found_at = ?3, next_check_at = ?3, updated_at = ?3
             WHERE id = ?4 AND state = 'open'
               AND (?5 IS NULL OR (updated_at = ?5 AND NOT EXISTS (
                   SELECT 1 FROM album_entry_candidate c WHERE c.entry_id = ?4
                     AND c.release_group = ?1 AND c.refused_at IS NOT NULL)))",
        )
        .bind(text(album.release_group))
        .bind(album.found_by.as_str())
        .bind(ts(now))
        .bind(id)
        .bind(read.map(ts))
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            return Ok(false);
        }
        store_candidate(&mut tx, id, album, now).await?;
        sqlx::query(
            "UPDATE album_entry_candidate SET refused_at = NULL
             WHERE entry_id = ? AND release_group = ?",
        )
        .bind(id)
        .bind(text(album.release_group))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Suggest `albums` for `note`, unless it changed since it was read. One
    /// that is suggested or refused already stays as it is.
    pub async fn suggest_albums(
        &self,
        note: &Note,
        albums: &[Candidate],
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        let mut tx = self.begin_write().await?;
        let (same,): (bool,) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM album_entry
                 WHERE id = ? AND updated_at = ? AND state = 'open')",
        )
        .bind(note.id)
        .bind(ts(note.updated_at))
        .fetch_one(&mut *tx)
        .await?;
        if !same {
            return Ok(());
        }
        for album in albums {
            store_candidate(&mut tx, note.id, album, now).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// `release_group` is not the album of open note `id`, and is not
    /// suggested again. False without such a suggestion.
    pub async fn refuse_album(
        &self,
        id: i64,
        release_group: Uuid,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let done = sqlx::query(
            "UPDATE album_entry_candidate SET refused_at = ?1
             WHERE entry_id = ?2 AND release_group = ?3 AND refused_at IS NULL
               AND EXISTS (SELECT 1 FROM album_entry e WHERE e.id = ?2 AND e.state = 'open')",
        )
        .bind(ts(now))
        .bind(id)
        .bind(text(release_group))
        .execute(self.pool())
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// The albums suggested and refused for each of notes `ids`.
    pub async fn album_candidates(
        &self,
        ids: &[i64],
    ) -> Result<BTreeMap<i64, Vec<Candidate>>, DbError> {
        let rows: Vec<CandidateRow> = sqlx::query_as(
            "SELECT entry_id, release_group, found_by, title, artist_name, release_type,
                 released, refused_at
             FROM album_entry_candidate WHERE entry_id IN (SELECT value FROM json_each(?))
             ORDER BY created_at, release_group",
        )
        .bind(serde_json::to_string(ids)?)
        .fetch_all(self.pool())
        .await?;
        let mut found: BTreeMap<i64, Vec<Candidate>> = BTreeMap::new();
        for (id, candidate) in readable(rows.into_iter().map(TryInto::try_into))? {
            found.entry(id).or_default().push(candidate);
        }
        Ok(found)
    }

    /// Who still waits for the album of note `id`, the longest first.
    pub async fn waiting_for_album(&self, id: i64) -> Result<Vec<Miss>, DbError> {
        let rows: Vec<MissRow> = sqlx::query_as(misses!(
            "WHERE m.entry_id = ? AND m.state = 'waiting' ORDER BY m.created_at, m.member_id"
        ))
        .bind(id)
        .fetch_all(self.pool())
        .await?;
        readable(rows.into_iter().map(Miss::try_from))
    }

    /// The member no longer waits for the album of note `id`: it is there,
    /// or they have asked for it (`request_id`).
    pub async fn settle_missed_album(
        &self,
        id: i64,
        member_id: i64,
        request_id: Option<i64>,
    ) -> Result<(), DbError> {
        let state = if request_id.is_some() {
            MissState::Requested
        } else {
            MissState::Available
        };
        sqlx::query(
            "UPDATE album_entry_member SET state = ?, request_id = ?, over_quota = 0
             WHERE entry_id = ? AND member_id = ? AND state = 'waiting'",
        )
        .bind(state.as_str())
        .bind(request_id)
        .bind(id)
        .bind(member_id)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Whether the member waits for room in their quota.
    pub async fn missed_album_over_quota(
        &self,
        id: i64,
        member_id: i64,
        over: bool,
    ) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE album_entry_member SET over_quota = ? WHERE entry_id = ? AND member_id = ?",
        )
        .bind(over)
        .bind(id)
        .bind(member_id)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// The member's request for album `catalog_item_id`, which note `note_id`
    /// turned out to be, that stands or was made since they miss it, whatever
    /// became of it (a follow was faster, say). One from before an admin
    /// reopened the note does not count.
    pub async fn asked_for_album(
        &self,
        note_id: i64,
        member_id: i64,
        catalog_item_id: i64,
    ) -> Result<Option<i64>, DbError> {
        let row: Option<(i64,)> = sqlx::query_as(
            "SELECT r.id FROM request_item i JOIN request r ON r.id = i.request_id
             JOIN album_entry_member m ON m.entry_id = ?1 AND m.member_id = i.member_id
             JOIN album_entry e ON e.id = m.entry_id
             WHERE i.member_id = ?2 AND i.catalog_item_id = ?3
               AND (i.decision IN ('pending_approval', 'approved')
                 OR r.created_at >= max(m.created_at, coalesce(e.reopened_at, '')))
             ORDER BY r.id DESC LIMIT 1",
        )
        .bind(note_id)
        .bind(member_id)
        .bind(catalog_item_id)
        .fetch_optional(self.pool())
        .await?;
        Ok(row.map(|(id,)| id))
    }

    /// A follow of theirs has requested one of `albums`, all of which `note`
    /// may be, since they miss it: that request takes the note's place for
    /// those members. If nobody else misses the album, the note is found.
    /// False if nobody misses it any more; a note that changed since it was
    /// read stays as it is.
    pub async fn followed_instead(
        &self,
        note: &Note,
        albums: &[Candidate],
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let groups: Vec<String> = albums.iter().map(|c| text(c.release_group)).collect();
        let mut tx = self.begin_write().await?;
        // The member, their latest such request, and its album.
        let done: Vec<(i64, i64, String)> = sqlx::query_as(
            "SELECT m.member_id, max(r.id), k.value
             FROM album_entry e
             JOIN album_entry_member m ON m.entry_id = e.id AND m.state = 'waiting'
             JOIN request r ON r.member_id = m.member_id AND r.follow_id IS NOT NULL
               AND r.created_at >= max(m.created_at, coalesce(e.reopened_at, ''))
             JOIN request_item i ON i.request_id = r.id
             JOIN catalog_key k ON k.catalog_item_id = i.catalog_item_id
               AND k.scheme = 'mb_release_group'
               AND k.value IN (SELECT value FROM json_each(?))
             WHERE e.id = ? AND e.updated_at = ? AND e.state = 'open'
             GROUP BY m.member_id",
        )
        .bind(serde_json::to_string(&groups)?)
        .bind(note.id)
        .bind(ts(note.updated_at))
        .fetch_all(&mut *tx)
        .await?;
        let (waiting,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM album_entry_member WHERE entry_id = ? AND state = 'waiting'",
        )
        .bind(note.id)
        .fetch_one(&mut *tx)
        .await?;
        let others = waiting > i64::try_from(done.len()).unwrap_or(i64::MAX);
        let Some((_, _, album)) = done.first() else {
            return Ok(others);
        };
        if !others {
            sqlx::query(
                "UPDATE album_entry SET state = 'found', release_group = ?1, found_by = ?2,
                     found_at = ?3, updated_at = ?3
                 WHERE id = ?4",
            )
            .bind(album)
            .bind(FoundBy::Title.as_str())
            .bind(ts(now))
            .bind(note.id)
            .execute(&mut *tx)
            .await?;
            // Reopened, it is refused like any other wrong one.
            if let Some(chosen) = albums.iter().find(|c| text(c.release_group) == *album) {
                store_candidate(&mut tx, note.id, chosen, now).await?;
            }
        }
        for (member_id, request_id, _) in &done {
            // An open note only lists who still waits.
            let sql = if others {
                "DELETE FROM album_entry_member
                 WHERE entry_id = ?1 AND member_id = ?2 AND ?3 IS NOT NULL"
            } else {
                "UPDATE album_entry_member SET state = 'requested', request_id = ?3
                 WHERE entry_id = ?1 AND member_id = ?2"
            };
            sqlx::query(sql)
                .bind(note.id)
                .bind(member_id)
                .bind(request_id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(others)
    }

    /// `MusicBrainz` no longer has the album found note `id` turned out to
    /// be: it is looked for again for those who still wait.
    pub async fn album_note_lost(
        &self,
        id: i64,
        next: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        let mut tx = self.begin_write().await?;
        for sql in [
            "DELETE FROM album_entry_candidate WHERE entry_id = ?1 AND release_group =
                 (SELECT release_group FROM album_entry WHERE id = ?1 AND state = 'found')",
            "DELETE FROM album_entry_member WHERE entry_id = ?1 AND state != 'waiting'
               AND EXISTS (SELECT 1 FROM album_entry WHERE id = ?1 AND state = 'found')",
        ] {
            sqlx::query(sql).bind(id).execute(&mut *tx).await?;
        }
        sqlx::query(
            "UPDATE album_entry SET state = 'open', release_group = NULL, found_by = NULL,
                 found_at = NULL, next_check_at = ?, updated_at = ?
             WHERE id = ? AND state = 'found'",
        )
        .bind(ts(next))
        .bind(ts(now))
        .bind(id)
        .execute(&mut *tx)
        .await?;
        end_unmissed(&mut tx, now).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// What admins do.
impl Database {
    /// Every open note, those with a suggestion first, then found and
    /// closed ones, the newest first (at most 100 of them).
    pub async fn album_notes(&self) -> Result<Vec<NoteRecord>, DbError> {
        let rows: Vec<NoteRow> = sqlx::query_as(notes!(
            "WHERE e.state = 'open' OR e.id IN (SELECT id FROM album_entry
                 WHERE state IN ('found', 'closed') ORDER BY updated_at DESC LIMIT ?)
             ORDER BY e.state != 'open',
                 iif(e.state = 'open', NOT EXISTS (SELECT 1 FROM album_entry_candidate c
                     WHERE c.entry_id = e.id AND c.refused_at IS NULL), 0),
                 iif(e.state = 'open', e.created_at, NULL), e.updated_at DESC, e.id"
        ))
        .bind(ENDED_SHOWN)
        .fetch_all(self.pool())
        .await?;
        self.note_records(rows).await
    }

    /// The open notes an admin has to decide about: with a suggestion that
    /// is not refused.
    pub async fn suggested_album_notes(&self) -> Result<Vec<NoteRecord>, DbError> {
        let rows: Vec<NoteRow> = sqlx::query_as(notes!(
            "WHERE e.state = 'open' AND EXISTS (SELECT 1 FROM album_entry_candidate c
                 WHERE c.entry_id = e.id AND c.refused_at IS NULL)
             ORDER BY e.id"
        ))
        .fetch_all(self.pool())
        .await?;
        self.note_records(rows).await
    }

    async fn note_records(&self, rows: Vec<NoteRow>) -> Result<Vec<NoteRecord>, DbError> {
        let notes = readable(rows.into_iter().map(Note::try_from))?;
        let ids: Vec<i64> = notes.iter().map(|n| n.id).collect();
        let mut candidates = self.album_candidates(&ids).await?;
        let misses: Vec<MissRow> = sqlx::query_as(misses!(
            "WHERE m.entry_id IN (SELECT value FROM json_each(?))
             ORDER BY m.created_at, m.member_id"
        ))
        .bind(serde_json::to_string(&ids)?)
        .fetch_all(self.pool())
        .await?;
        let mut members: BTreeMap<i64, Vec<Miss>> = BTreeMap::new();
        for miss in readable(misses.into_iter().map(Miss::try_from))? {
            members.entry(miss.note_id).or_default().push(miss);
        }
        Ok(notes
            .into_iter()
            .map(|note| NoteRecord {
                members: members.remove(&note.id).unwrap_or_default(),
                candidates: candidates.remove(&note.id).unwrap_or_default(),
                note,
            })
            .collect())
    }

    /// An admin says what the album of open note `id` is called, in place of
    /// what was typed and of the Deezer ID. It is looked for anew; suggestions for the old facts go, refused ones stay
    /// refused. False if it is not open.
    pub async fn correct_album_note(
        &self,
        id: i64,
        typed: &Typed,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let done = sqlx::query(
            "UPDATE album_entry SET title = ?1, release_type = ?2, released = ?3,
                 track_count = ?4, barcode = ?5, deezer_id = NULL, next_check_at = ?6, updated_at = ?6
             WHERE id = ?7 AND state = 'open'",
        )
        .bind(&typed.title)
        .bind(typed.release_type.map(ReleaseType::as_str))
        .bind(typed.released.map(|r| r.to_string()))
        .bind(typed.track_count)
        .bind(&typed.barcode)
        .bind(ts(now))
        .bind(id)
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            return Ok(false);
        }
        sqlx::query("DELETE FROM album_entry_candidate WHERE entry_id = ? AND refused_at IS NULL")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Open note `from` is the same album as open note `into`, by the same
    /// artist: those who miss it move over, as does what helps to find it
    /// and `into` lacks. False if there are no two such notes.
    pub async fn merge_album_notes(
        &self,
        from: i64,
        into: i64,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        if from == into {
            return Ok(false);
        }
        let mut tx = self.begin_write().await?;
        let done = sqlx::query(
            "UPDATE album_entry SET
                 deezer_id = coalesce(album_entry.deezer_id, f.deezer_id),
                 barcode = coalesce(album_entry.barcode, f.barcode),
                 created_at = min(album_entry.created_at, f.created_at),
                 reopened_at = coalesce(max(album_entry.reopened_at, f.reopened_at),
                     album_entry.reopened_at, f.reopened_at),
                 next_check_at = ?3, updated_at = ?3
             FROM album_entry f
             WHERE album_entry.id = ?2 AND album_entry.state = 'open'
               AND f.id = ?1 AND f.state = 'open' AND f.mb_artist = album_entry.mb_artist",
        )
        .bind(from)
        .bind(into)
        .bind(ts(now))
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            return Ok(false);
        }
        for sql in [
            // Whoever misses both misses it since the first.
            "INSERT INTO album_entry_member (entry_id, member_id, created_at)
             SELECT ?2, member_id, created_at FROM album_entry_member WHERE entry_id = ?1
             ON CONFLICT (entry_id, member_id)
             DO UPDATE SET created_at = min(created_at, excluded.created_at)",
            "DELETE FROM album_entry_member WHERE entry_id = ?1 AND ?2 > 0",
            // What was refused for one stays refused.
            "INSERT INTO album_entry_candidate
             SELECT ?2, release_group, found_by, title, artist_name, release_type, released,
                 refused_at, created_at
             FROM album_entry_candidate WHERE entry_id = ?1
             ON CONFLICT (entry_id, release_group)
             DO UPDATE SET refused_at = coalesce(refused_at, excluded.refused_at)",
            "UPDATE album_entry SET state = 'merged', merged_into = ?2 WHERE id = ?1",
        ] {
            sqlx::query(sql)
                .bind(from)
                .bind(into)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// End open note `id`; those who miss it read `reason`. False if it is
    /// not open.
    pub async fn close_album_note(
        &self,
        id: i64,
        reason: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let done = sqlx::query(
            "UPDATE album_entry SET state = 'closed', closed_reason = ?, updated_at = ?
             WHERE id = ? AND state = 'open'",
        )
        .bind(reason)
        .bind(ts(now))
        .bind(id)
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            return Ok(false);
        }
        sqlx::query(
            "UPDATE album_entry_member SET state = 'closed'
             WHERE entry_id = ? AND state = 'waiting'",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Note `id` was found or closed by mistake: it is looked for again for
    /// everyone who missed it, and the album it was taken for is refused.
    pub async fn reopen_album_note(
        &self,
        id: i64,
        now: DateTime<Utc>,
    ) -> Result<Reopening, DbError> {
        let mut tx = self.begin_write().await?;
        let note: Option<(Option<String>, bool)> = sqlx::query_as(
            "SELECT release_group, EXISTS (SELECT 1 FROM album_entry_member m
                 JOIN request_item i ON i.request_id = m.request_id
                 JOIN catalog_key k ON k.catalog_item_id = i.catalog_item_id
                   AND k.scheme = 'mb_release_group' AND k.value = e.release_group
                 WHERE m.entry_id = e.id AND i.decision IN ('pending_approval', 'approved'))
             FROM album_entry e WHERE e.id = ? AND e.state IN ('found', 'closed')
               AND EXISTS (SELECT 1 FROM album_entry_member m WHERE m.entry_id = e.id)",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let release_group = match note {
            None => return Ok(Reopening::Gone),
            Some((_, true)) => return Ok(Reopening::RequestStands),
            Some((release_group, false)) => release_group,
        };
        sqlx::query(
            "UPDATE album_entry_candidate SET refused_at = ?
             WHERE entry_id = ? AND release_group = ?",
        )
        .bind(ts(now))
        .bind(id)
        .bind(release_group)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE album_entry SET state = 'open', release_group = NULL, found_by = NULL,
                 found_at = NULL, closed_reason = NULL, next_check_at = ?1, updated_at = ?1,
                 reopened_at = ?1
             WHERE id = ?2",
        )
        .bind(ts(now))
        .bind(id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE album_entry_member SET state = 'waiting', request_id = NULL, over_quota = 0
             WHERE entry_id = ?",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Reopening::Reopened)
    }

    pub async fn album_note_numbers(&self) -> Result<NoteNumbers, DbError> {
        Ok(sqlx::query_as(
            "SELECT COUNT(*) AS made, COUNT(found_at) AS found,
                 COUNT(iif(julianday(found_at) - julianday(created_at) <= 30, 1, NULL))
                     AS found_within_30_days,
                 COUNT(iif(julianday(found_at) - julianday(created_at) <= 90, 1, NULL))
                     AS found_within_90_days,
                 COUNT(iif(state = 'open', 1, NULL)) AS open
             FROM album_entry WHERE state != 'merged'",
        )
        .fetch_one(self.pool())
        .await?)
    }
}

#[cfg(test)]
#[path = "album_notes_tests.rs"]
mod tests;
