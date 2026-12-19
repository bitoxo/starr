//! A member's import of past music plays: uploaded and checked, confirmed by
//! the member, then written by the job `listening.import`.
//!
//! One row per member. The job writes plays only while that row exists
//! ([`Database::import_plays`] checks it in the same transaction), so
//! removing the row ends an import for good: nothing arrives afterwards.
//! Files are named here but live in the data directory; whoever removes a
//! row deletes its file, and housekeeping what was missed.

use chrono::{DateTime, Utc};
use sqlx::{FromRow, SqliteConnection};
use starr_core::plays::{LeftOut, PlaySummary};

use crate::plays::{MAX_PLAYS_PER_MEMBER, Play, SOURCE_SPOTIFY, find_song, song_id};
use crate::{Database, DbError, parse_ts, ts};

/// Where an import stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportState {
    /// Checked; waits for the member to confirm or discard it.
    Checked,
    /// Confirmed; the job has not started on it.
    Waiting,
    /// The job is importing it, or was interrupted and starts over.
    Running,
    Done,
    /// Given up. Plays imported until then stay.
    Failed,
}

impl ImportState {
    const ALL: [Self; 5] = [
        Self::Checked,
        Self::Waiting,
        Self::Running,
        Self::Done,
        Self::Failed,
    ];

    const fn as_str(self) -> &'static str {
        match self {
            Self::Checked => "checked",
            Self::Waiting => "waiting",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    fn parse(value: &str) -> Result<Self, DbError> {
        Self::ALL
            .into_iter()
            .find(|state| state.as_str() == value)
            .ok_or_else(|| crate::unknown("import state", value))
    }

    /// Confirmed and not finished.
    #[must_use]
    pub const fn is_under_way(self) -> bool {
        matches!(self, Self::Waiting | Self::Running)
    }
}

/// A member's import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayImport {
    pub id: i64,
    pub member_id: i64,
    /// `None` once the upload is deleted.
    pub file: Option<String>,
    pub state: ImportState,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub summary: PlaySummary,
    /// How often the job started on it.
    pub attempts: u32,
    /// Plays looked at so far, of `summary.plays`.
    pub processed: u64,
    /// Plays the import added to the history.
    pub added: u64,
    /// Plays left out because the history is full.
    pub not_stored: u64,
}

impl PlayImport {
    /// Plays that were in the history before, or twice in the upload. Only
    /// meaningful once the import is done.
    #[must_use]
    pub fn already_there(&self) -> u64 {
        self.processed
            .saturating_sub(self.added)
            .saturating_sub(self.not_stored)
    }
}

/// What became of a checked upload ([`Database::offer_play_import`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offered {
    /// It waits for confirmation; the file of the upload it replaced.
    Stored {
        import: Box<PlayImport>,
        replaced: Option<String>,
    },
    /// Another import is under way; nothing changed.
    UnderWay,
    /// The member was suspended or deleted meanwhile; nothing changed.
    MemberInactive,
}

/// What became of an import the member discards
/// ([`Database::discard_play_import`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Discarded {
    /// There is none any more; the file to delete.
    Gone(Option<String>),
    /// It is under way; nothing changed.
    UnderWay,
}

/// A past play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastPlay {
    pub play: Play,
    /// `None` when the source does not say.
    pub ms_heard: Option<u32>,
    /// `None` when the source does not say.
    pub skipped: Option<bool>,
}

#[derive(FromRow)]
struct Row {
    id: i64,
    member_id: i64,
    file: Option<String>,
    state: String,
    created_at: String,
    finished_at: Option<String>,
    plays: i64,
    short_plays: i64,
    first_played_at: Option<i64>,
    last_played_at: Option<i64>,
    private_session: i64,
    not_music: i64,
    incomplete: i64,
    not_heard: i64,
    attempts: i64,
    processed: i64,
    added: i64,
    not_stored: i64,
}

fn count(value: i64) -> u64 {
    u64::try_from(value).unwrap_or_default()
}

fn int(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

impl Row {
    fn import(self) -> Result<PlayImport, DbError> {
        let time = |at: Option<i64>| at.and_then(|at| DateTime::from_timestamp(at, 0));
        Ok(PlayImport {
            id: self.id,
            member_id: self.member_id,
            file: self.file,
            state: ImportState::parse(&self.state)?,
            created_at: parse_ts(&self.created_at)?,
            finished_at: self.finished_at.as_deref().map(parse_ts).transpose()?,
            summary: PlaySummary {
                plays: count(self.plays),
                short_plays: count(self.short_plays),
                first_played_at: time(self.first_played_at),
                last_played_at: time(self.last_played_at),
                left_out: LeftOut {
                    private_session: count(self.private_session),
                    not_music: count(self.not_music),
                    incomplete: count(self.incomplete),
                    not_heard: count(self.not_heard),
                },
            },
            attempts: u32::try_from(self.attempts).unwrap_or(u32::MAX),
            processed: count(self.processed),
            added: count(self.added),
            not_stored: count(self.not_stored),
        })
    }
}

async fn import_of(
    conn: &mut SqliteConnection,
    member_id: i64,
) -> Result<Option<PlayImport>, DbError> {
    let row: Option<Row> = sqlx::query_as("SELECT * FROM play_import WHERE member_id = ?")
        .bind(member_id)
        .fetch_optional(conn)
        .await?;
    row.map(Row::import).transpose()
}

async fn delete_import(conn: &mut SqliteConnection, member_id: i64) -> Result<(), DbError> {
    sqlx::query("DELETE FROM play_import WHERE member_id = ?")
        .bind(member_id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Whether the member's history has this play.
async fn is_stored(
    conn: &mut SqliteConnection,
    member_id: i64,
    play: &Play,
) -> Result<bool, DbError> {
    let Some(song) = find_song(conn, &play.song).await? else {
        return Ok(false);
    };
    let (found,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM play WHERE member_id = ? AND played_at = ? AND song_id = ?)",
    )
    .bind(member_id)
    .bind(play.played_at.timestamp())
    .bind(song)
    .fetch_one(conn)
    .await?;
    Ok(found)
}

/// Plays that still fit into the member's history.
async fn room(conn: &mut SqliteConnection, member_id: i64) -> Result<u64, DbError> {
    let (stored,): (i64,) = sqlx::query_as("SELECT play_count FROM member WHERE id = ?")
        .bind(member_id)
        .fetch_one(conn)
        .await?;
    Ok(u64::from(MAX_PLAYS_PER_MEMBER).saturating_sub(count(stored)))
}

impl Database {
    /// Keep a checked upload of Spotify's history until its member confirms
    /// it. It replaces an earlier import unless that is under way.
    pub async fn offer_play_import(
        &self,
        member_id: i64,
        file: &str,
        summary: &PlaySummary,
        now: DateTime<Utc>,
    ) -> Result<Offered, DbError> {
        let mut tx = self.begin_write().await?;
        let before = import_of(&mut tx, member_id).await?;
        if before.as_ref().is_some_and(|i| i.state.is_under_way()) {
            tx.rollback().await?;
            return Ok(Offered::UnderWay);
        }
        let (active,): (bool,) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM member WHERE id = ? AND status = 'active')",
        )
        .bind(member_id)
        .fetch_one(&mut *tx)
        .await?;
        if !active {
            tx.rollback().await?;
            return Ok(Offered::MemberInactive);
        }
        delete_import(&mut tx, member_id).await?;
        let row: Row = sqlx::query_as(
            "INSERT INTO play_import
                 (member_id, source, file, state, created_at, plays, short_plays,
                  first_played_at, last_played_at,
                  private_session, not_music, incomplete, not_heard)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING *",
        )
        .bind(member_id)
        .bind(SOURCE_SPOTIFY)
        .bind(file)
        .bind(ImportState::Checked.as_str())
        .bind(ts(now))
        .bind(int(summary.plays))
        .bind(int(summary.short_plays))
        .bind(summary.first_played_at.map(|at| at.timestamp()))
        .bind(summary.last_played_at.map(|at| at.timestamp()))
        .bind(int(summary.left_out.private_session))
        .bind(int(summary.left_out.not_music))
        .bind(int(summary.left_out.incomplete))
        .bind(int(summary.left_out.not_heard))
        .fetch_one(&mut *tx)
        .await?;
        let import = Box::new(row.import()?);
        tx.commit().await?;
        Ok(Offered::Stored {
            import,
            replaced: before.and_then(|i| i.file),
        })
    }

    /// The member's import, finished ones included.
    pub async fn play_import(&self, member_id: i64) -> Result<Option<PlayImport>, DbError> {
        import_of(&mut *self.pool.acquire().await?, member_id).await
    }

    /// The member confirmed import `id`: the job may start on it. Also tells
    /// whether this call confirmed it; an import confirmed before is returned
    /// as it stands. `None` if the member has no import `id` (any more).
    pub async fn confirm_play_import(
        &self,
        member_id: i64,
        id: i64,
    ) -> Result<Option<(PlayImport, bool)>, DbError> {
        let confirmed = sqlx::query(
            "UPDATE play_import SET state = ? WHERE id = ? AND member_id = ? AND state = ?",
        )
        .bind(ImportState::Waiting.as_str())
        .bind(id)
        .bind(member_id)
        .bind(ImportState::Checked.as_str())
        .execute(&self.pool)
        .await?
        .rows_affected()
            == 1;
        let import = self.play_import(member_id).await?;
        Ok(import.filter(|i| i.id == id).map(|i| (i, confirmed)))
    }

    /// Remove the member's import unless it is under way: an upload that is
    /// not confirmed, or the result of a finished one.
    pub async fn discard_play_import(&self, member_id: i64) -> Result<Discarded, DbError> {
        let mut tx = self.begin_write().await?;
        let Some(import) = import_of(&mut tx, member_id).await? else {
            return Ok(Discarded::Gone(None));
        };
        if import.state.is_under_way() {
            return Ok(Discarded::UnderWay);
        }
        delete_import(&mut tx, member_id).await?;
        tx.commit().await?;
        Ok(Discarded::Gone(import.file))
    }

    /// Remove the member's import whatever its state. Once this returns, it
    /// adds no more plays. Returns the file to delete.
    pub async fn end_play_import(&self, member_id: i64) -> Result<Option<String>, DbError> {
        let row: Option<(Option<String>,)> =
            sqlx::query_as("DELETE FROM play_import WHERE member_id = ? RETURNING file")
                .bind(member_id)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.and_then(|(file,)| file))
    }

    /// Whether some import is confirmed and not finished.
    pub async fn has_play_imports_under_way(&self) -> Result<bool, DbError> {
        let (found,): (bool,) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM play_import
                 WHERE state IN ('waiting', 'running') AND source = ?)",
        )
        .bind(SOURCE_SPOTIFY)
        .fetch_one(&self.pool)
        .await?;
        Ok(found)
    }

    /// Start on the next confirmed import, or start over on an interrupted
    /// one (only the one active worker calls this). One that failed less
    /// often goes first, so a broken one does not hold up the others.
    /// Imports from a source a newer release added are left alone.
    pub async fn start_play_import(&self) -> Result<Option<PlayImport>, DbError> {
        let row: Option<Row> = sqlx::query_as(
            "UPDATE play_import
             SET state = 'running', attempts = attempts + 1, processed = 0, not_stored = 0
             WHERE id = (SELECT id FROM play_import
                 WHERE state IN ('waiting', 'running') AND source = ?
                 ORDER BY attempts, id LIMIT 1)
             RETURNING *",
        )
        .bind(SOURCE_SPOTIFY)
        .fetch_optional(&self.pool)
        .await?;
        row.map(Row::import).transpose()
    }

    /// The job was stopped from outside while on import `id`: that start does
    /// not count.
    pub async fn return_play_import_attempt(&self, id: i64) -> Result<(), DbError> {
        sqlx::query("UPDATE play_import SET attempts = max(attempts - 1, 0) WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// How many plays still fit into the member's history.
    pub async fn play_room(&self, member_id: i64) -> Result<u64, DbError> {
        room(&mut *self.pool.acquire().await?, member_id).await
    }

    /// Those of `plays` the member's history does not have.
    pub async fn missing_plays(
        &self,
        member_id: i64,
        plays: Vec<PastPlay>,
    ) -> Result<Vec<Play>, DbError> {
        let mut conn = self.pool.acquire().await?;
        let mut missing = Vec::new();
        for PastPlay { play, .. } in plays {
            if !is_stored(&mut conn, member_id, &play).await? {
                missing.push(play);
            }
        }
        Ok(missing)
    }

    /// Add plays to the history of the member of running import `id`, in one
    /// transaction with its progress. Plays before `from`, and those that no
    /// longer fit into the history, are only counted. A play that is stored
    /// already changes nothing. False if the import is gone: nothing was
    /// stored, and the caller must stop.
    pub async fn import_plays(
        &self,
        id: i64,
        plays: &[PastPlay],
        from: Option<DateTime<Utc>>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let import: Option<(i64, i64)> = sqlx::query_as(
            "SELECT member_id, source FROM play_import WHERE id = ? AND state = 'running'",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((member_id, source)) = import else {
            return Ok(false);
        };
        let room = room(&mut tx, member_id).await?;
        let (mut added, mut not_stored) = (0, 0);
        for PastPlay {
            play,
            ms_heard,
            skipped,
        } in plays
        {
            if added >= room || from.is_some_and(|from| play.played_at < from) {
                if !is_stored(&mut tx, member_id, play).await? {
                    not_stored += 1;
                }
                continue;
            }
            let song = song_id(&mut tx, &play.song).await?;
            added += sqlx::query(
                "INSERT INTO play (member_id, played_at, song_id, ms_heard, skipped, source)
                 VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT DO NOTHING",
            )
            .bind(member_id)
            .bind(play.played_at.timestamp())
            .bind(song)
            .bind(ms_heard)
            .bind(skipped)
            .bind(source)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        }
        sqlx::query("UPDATE member SET play_count = play_count + ? WHERE id = ?")
            .bind(int(added))
            .bind(member_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE play_import SET processed = processed + ?, added = added + ?,
                 not_stored = not_stored + ? WHERE id = ?",
        )
        .bind(int(plays.len() as u64))
        .bind(int(added))
        .bind(int(not_stored))
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// The job is through with running import `id`, successfully or not. Its
    /// file is the caller's to delete. `None` if the import is gone.
    pub async fn finish_play_import(
        &self,
        id: i64,
        success: bool,
        now: DateTime<Utc>,
    ) -> Result<Option<PlayImport>, DbError> {
        let state = if success {
            ImportState::Done
        } else {
            ImportState::Failed
        };
        let row: Option<Row> = sqlx::query_as(
            "UPDATE play_import SET state = ?, finished_at = ?, file = NULL
             WHERE id = ? AND state = 'running' RETURNING *",
        )
        .bind(state.as_str())
        .bind(ts(now))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(Row::import).transpose()
    }

    /// Remove uploads from before `before` that were never confirmed.
    pub async fn delete_unconfirmed_play_imports(
        &self,
        before: DateTime<Utc>,
    ) -> Result<u64, DbError> {
        let deleted = sqlx::query("DELETE FROM play_import WHERE state = ? AND created_at < ?")
            .bind(ImportState::Checked.as_str())
            .bind(ts(before))
            .execute(&self.pool)
            .await?;
        Ok(deleted.rows_affected())
    }

    /// The files of all imports, whatever their source or state.
    pub async fn play_import_files(&self) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT file FROM play_import WHERE file IS NOT NULL")
                .fetch_all(&self.pool)
                .await?;
        Ok(rows.into_iter().map(|(file,)| file).collect())
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;

    use super::*;
    use crate::members::NewMember;
    use crate::plays::Song;
    use crate::test_support::t0;

    async fn member(db: &Database, username: &str) -> i64 {
        db.create_member(
            &NewMember {
                username,
                email: &format!("{username}@example.org"),
                display_name: username,
                password_hash: None,
            },
            &[],
            t0(),
        )
        .await
        .unwrap()
    }

    async fn world() -> (Database, i64, i64) {
        let db = Database::open_in_memory().await.unwrap();
        let mia = member(&db, "mia").await;
        let noah = member(&db, "noah").await;
        (db, mia, noah)
    }

    fn past(minute: i64, title: &str) -> PastPlay {
        PastPlay {
            play: Play {
                played_at: t0() + TimeDelta::minutes(minute),
                song: Song {
                    artist: "The Placeholders".into(),
                    title: title.into(),
                    album: Some("Lorem".into()),
                    track_number: None,
                    duration_ms: None,
                    recording_mbid: None,
                    release_mbid: None,
                    release_group_mbid: None,
                    artist_names: Vec::new(),
                    artist_mbids: Vec::new(),
                },
            },
            ms_heard: Some(61_000),
            skipped: None,
        }
    }

    fn summary(plays: u64) -> PlaySummary {
        PlaySummary {
            plays,
            short_plays: 1,
            first_played_at: Some(t0()),
            last_played_at: Some(t0() + TimeDelta::days(1)),
            left_out: LeftOut {
                private_session: 2,
                not_music: 3,
                incomplete: 4,
                not_heard: 5,
            },
        }
    }

    async fn offer(db: &Database, member: i64, file: &str) -> Offered {
        db.offer_play_import(member, file, &summary(3), t0())
            .await
            .unwrap()
    }

    /// A confirmed import the job started on.
    async fn running(db: &Database, member: i64) -> i64 {
        let Offered::Stored { import, .. } = offer(db, member, "one").await else {
            panic!("another import is under way");
        };
        db.confirm_play_import(member, import.id).await.unwrap();
        db.start_play_import().await.unwrap().unwrap().id
    }

    async fn state(db: &Database, member: i64) -> Option<ImportState> {
        db.play_import(member).await.unwrap().map(|i| i.state)
    }

    #[tokio::test]
    async fn an_upload_waits_for_its_member_and_the_next_one_replaces_it() {
        let (db, mia, noah) = world().await;
        let Offered::Stored { import, replaced } = offer(&db, mia, "one").await else {
            panic!();
        };
        assert_eq!(replaced, None);
        assert_eq!(import.state, ImportState::Checked);
        assert_eq!(import.summary, summary(3));
        assert_eq!(db.play_import(mia).await.unwrap(), Some(*import.clone()));
        assert_eq!(state(&db, noah).await, None);
        assert!(!db.has_play_imports_under_way().await.unwrap());
        assert_eq!(db.start_play_import().await.unwrap(), None);

        let Offered::Stored {
            import: second,
            replaced,
        } = offer(&db, mia, "two").await
        else {
            panic!();
        };
        assert_eq!(replaced.as_deref(), Some("one"));
        // Neither a replaced upload nor another member's can be confirmed.
        for (member, id) in [(mia, import.id), (noah, second.id)] {
            assert_eq!(db.confirm_play_import(member, id).await.unwrap(), None);
        }
        assert_eq!(state(&db, mia).await, Some(ImportState::Checked));
        assert_eq!(
            db.discard_play_import(mia).await.unwrap(),
            Discarded::Gone(Some("two".into()))
        );
        assert_eq!(
            db.discard_play_import(mia).await.unwrap(),
            Discarded::Gone(None)
        );
    }

    #[tokio::test]
    async fn an_import_under_way_is_neither_replaced_nor_discarded() {
        let (db, mia, _) = world().await;
        let id = running(&db, mia).await;
        assert_eq!(offer(&db, mia, "two").await, Offered::UnderWay);
        assert_eq!(
            db.discard_play_import(mia).await.unwrap(),
            Discarded::UnderWay
        );
        // Confirming again changes nothing.
        let (again, confirmed) = db.confirm_play_import(mia, id).await.unwrap().unwrap();
        assert!(!confirmed);
        assert_eq!(again.state, ImportState::Running);
        db.finish_play_import(id, true, t0()).await.unwrap();
        let (done, _) = db.confirm_play_import(mia, id).await.unwrap().unwrap();
        assert_eq!((done.state, done.file), (ImportState::Done, None));
        assert!(matches!(
            offer(&db, mia, "two").await,
            Offered::Stored { replaced: None, .. }
        ));
    }

    #[tokio::test]
    async fn importing_twice_adds_nothing_and_keeps_the_count() {
        let (db, mia, noah) = world().await;
        let plays = [past(0, "A"), past(1, "A"), past(1, "A"), past(2, "B")];
        for expected in [(3, 1), (0, 4)] {
            let id = running(&db, mia).await;
            assert!(db.import_plays(id, &plays, None).await.unwrap());
            let done = db.finish_play_import(id, true, t0()).await.unwrap();
            let done = done.unwrap();
            assert_eq!((done.added, done.already_there()), expected);
            assert_eq!((done.processed, done.not_stored), (4, 0));
        }
        assert_eq!(db.play_totals(mia).await.unwrap().plays, 3);
        assert_eq!(db.play_totals(noah).await.unwrap().plays, 0);
        assert_eq!(db.play_room(mia).await.unwrap(), 999_997);
        let (heard, source): (i64, i64) =
            sqlx::query_as("SELECT DISTINCT ms_heard, source FROM play")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!((heard, source), (61_000, 2));
        assert_eq!(
            db.spotify_until(mia).await.unwrap(),
            Some(t0() + TimeDelta::minutes(2))
        );
        assert_eq!(db.spotify_until(noah).await.unwrap(), None);
    }

    #[tokio::test]
    async fn an_interrupted_import_starts_over_and_still_counts_what_it_added() {
        let (db, mia, _) = world().await;
        let id = running(&db, mia).await;
        let plays = [past(0, "A"), past(1, "B"), past(2, "C")];
        assert!(db.import_plays(id, &plays[..2], None).await.unwrap());
        let again = db.start_play_import().await.unwrap().unwrap();
        assert_eq!((again.id, again.attempts, again.processed), (id, 2, 0));
        assert!(db.import_plays(id, &plays, None).await.unwrap());
        let done = db.finish_play_import(id, true, t0()).await.unwrap();
        let done = done.unwrap();
        assert_eq!(
            (done.processed, done.added, done.already_there()),
            (3, 3, 0)
        );
    }

    #[tokio::test]
    async fn the_import_that_failed_less_often_goes_first() {
        let (db, mia, noah) = world().await;
        let first = running(&db, mia).await;
        let Offered::Stored { import, .. } = offer(&db, noah, "two").await else {
            panic!();
        };
        db.confirm_play_import(noah, import.id).await.unwrap();
        let next = db.start_play_import().await.unwrap().unwrap();
        assert_eq!((next.id, next.member_id), (import.id, noah));
        assert_eq!(db.start_play_import().await.unwrap().unwrap().id, first);
    }

    #[tokio::test]
    async fn a_full_history_takes_what_fits_and_counts_the_rest() {
        let (db, mia, _) = world().await;
        let id = running(&db, mia).await;
        assert!(db.import_plays(id, &[past(0, "A")], None).await.unwrap());
        sqlx::query("UPDATE member SET play_count = ?")
            .bind(MAX_PLAYS_PER_MEMBER - 1)
            .execute(db.pool())
            .await
            .unwrap();
        let plays = [past(0, "A"), past(1, "B"), past(2, "C"), past(0, "A")];
        assert_eq!(
            db.missing_plays(mia, plays.to_vec()).await.unwrap(),
            [plays[1].play.clone(), plays[2].play.clone()]
        );
        let from = t0() + TimeDelta::minutes(2);
        assert!(db.import_plays(id, &plays, Some(from)).await.unwrap());
        assert!(db.import_plays(id, &[past(3, "D")], None).await.unwrap());
        let import = db.play_import(mia).await.unwrap().unwrap();
        assert_eq!((import.added, import.not_stored), (2, 2));
        assert_eq!(import.already_there(), 2);
        assert_eq!(db.play_room(mia).await.unwrap(), 0);
        let titles: Vec<(String,)> =
            sqlx::query_as("SELECT title FROM song JOIN play ON song_id = song.id ORDER BY title")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert_eq!(titles, [("A".to_owned(),), ("C".to_owned(),)]);
    }

    #[tokio::test]
    async fn an_ended_import_adds_nothing_any_more() {
        let (db, mia, _) = world().await;
        let id = running(&db, mia).await;
        assert!(db.import_plays(id, &[past(0, "A")], None).await.unwrap());
        assert_eq!(
            db.end_play_import(mia).await.unwrap().as_deref(),
            Some("one")
        );
        db.delete_plays(mia).await.unwrap();
        assert!(!db.import_plays(id, &[past(1, "B")], None).await.unwrap());
        assert_eq!(db.finish_play_import(id, true, t0()).await.unwrap(), None);
        assert_eq!(db.play_totals(mia).await.unwrap().plays, 0);
        assert_eq!(db.end_play_import(mia).await.unwrap(), None);
        let (songs,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM song")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(songs, 0);
    }

    #[tokio::test]
    async fn deleting_the_member_ends_their_import() {
        let (db, mia, noah) = world().await;
        let id = running(&db, mia).await;
        db.schedule_member_deletion(mia, "root", t0(), t0())
            .await
            .unwrap();
        assert!(!db.import_plays(id, &[past(0, "A")], None).await.unwrap());
        // An upload that was still being checked comes too late.
        assert_eq!(offer(&db, mia, "late").await, Offered::MemberInactive);
        // What an older release's tombstone leaves behind.
        sqlx::query("UPDATE member SET status = 'active'")
            .execute(db.pool())
            .await
            .unwrap();
        offer(&db, mia, "left").await;
        offer(&db, noah, "other").await;
        db.tombstone_due_members(t0()).await.unwrap();
        db.delete_tombstoned_plays().await.unwrap();
        assert_eq!(db.play_import_files().await.unwrap(), ["other"]);
        assert!(db.delete_unused_member(noah).await.unwrap());
        assert_eq!(db.play_import_files().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn only_uploads_nobody_confirmed_expire() {
        let (db, mia, noah) = world().await;
        running(&db, mia).await;
        offer(&db, noah, "two").await;
        assert_eq!(db.delete_unconfirmed_play_imports(t0()).await.unwrap(), 0);
        let later = t0() + TimeDelta::seconds(1);
        assert_eq!(db.delete_unconfirmed_play_imports(later).await.unwrap(), 1);
        assert_eq!(db.play_import_files().await.unwrap(), ["one"]);
    }

    #[tokio::test]
    async fn an_import_from_a_source_of_a_newer_release_is_left_alone() {
        let (db, mia, _) = world().await;
        running(&db, mia).await;
        sqlx::query("UPDATE play_import SET source = 99")
            .execute(db.pool())
            .await
            .unwrap();
        assert!(!db.has_play_imports_under_way().await.unwrap());
        assert_eq!(db.start_play_import().await.unwrap(), None);
    }
}
