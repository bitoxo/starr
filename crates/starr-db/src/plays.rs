//! Music plays received from a member's music server, and the token it
//! sends them with.
//!
//! Plays are personal: every query names the member. Songs are shared
//! between members and never change once written (what identifies one is
//! explained in the migration `received_plays`). Errors and logs never
//! carry a song, an artist or a token.

use chrono::{DateTime, TimeDelta, Utc};
use sqlx::{Sqlite, Transaction};

use crate::{Database, DbError, parse_ts, ts};

/// `play.source`: sent live by the music server.
const SOURCE_RECEIVED: i64 = 1;

/// How old `play_token.last_used_at` may get before a use is written again.
const TOKEN_TOUCH_INTERVAL: TimeDelta = TimeDelta::minutes(1);

/// A song as a player described it. No field is an empty string or zero:
/// what is missing is `None`.
#[derive(Clone, PartialEq, Eq)]
pub struct Song {
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
    pub track_number: Option<u32>,
    pub duration_ms: Option<u32>,
    /// `MusicBrainz` IDs, lower case with hyphens.
    pub recording_mbid: Option<String>,
    pub release_mbid: Option<String>,
    pub release_group_mbid: Option<String>,
    pub artist_mbids: Vec<String>,
}

/// Names no song: what a member listens to stays out of logs.
impl std::fmt::Debug for Song {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Song(..)")
    }
}

/// One play of a song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Play {
    pub played_at: DateTime<Utc>,
    pub song: Song,
}

/// Who a play token belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayTokenOwner {
    pub member_id: i64,
    pub username: String,
}

/// When a member turned receiving on, and the token's last use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayTokenInfo {
    pub created_at: DateTime<Utc>,
    /// Any use, "now playing" and connection tests included; to the minute.
    pub last_used_at: Option<DateTime<Utc>>,
}

/// How much listening history a member has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayTotals {
    pub plays: u64,
    pub last_played_at: Option<DateTime<Utc>>,
}

const PLAY_TOTALS: &str = "SELECT COUNT(*), MAX(played_at) FROM play WHERE member_id = ?";

/// Compares exactly the expressions of the index `song_identity`: anything
/// else would walk all songs with this artist and title, inside the write
/// transaction.
const FIND_SONG: &str = "SELECT id FROM song
     WHERE artist = ? AND title = ? AND coalesce(album, '') = coalesce(?, '')
       AND coalesce(track_number, 0) = coalesce(?, 0)
       AND coalesce(duration_ms, 0) = coalesce(?, 0)
       AND coalesce(recording_mbid, '') = coalesce(?, '')
       AND coalesce(release_mbid, '') = coalesce(?, '')
       AND coalesce(release_group_mbid, '') = coalesce(?, '')
       AND coalesce(artist_mbids, '') = coalesce(?, '')";

const INSERT_SONG: &str = "INSERT INTO song
         (artist, title, album, track_number, duration_ms,
          recording_mbid, release_mbid, release_group_mbid, artist_mbids)
     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id";

/// The id of `song`, written first if it is new.
async fn song_id(tx: &mut Transaction<'_, Sqlite>, song: &Song) -> Result<i64, DbError> {
    let artist_mbids = if song.artist_mbids.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&song.artist_mbids)?)
    };
    for sql in [FIND_SONG, INSERT_SONG] {
        let row: Option<(i64,)> = sqlx::query_as(sql)
            .bind(&song.artist)
            .bind(&song.title)
            .bind(&song.album)
            .bind(song.track_number)
            .bind(song.duration_ms)
            .bind(&song.recording_mbid)
            .bind(&song.release_mbid)
            .bind(&song.release_group_mbid)
            .bind(&artist_mbids)
            .fetch_optional(&mut **tx)
            .await?;
        if let Some((id,)) = row {
            return Ok(id);
        }
    }
    Err(DbError::InvalidData("a song was not stored".to_owned()))
}

/// Delete the songs no play uses any more: a title only this member heard
/// is part of their history too.
pub(crate) async fn delete_unplayed_songs_in(
    tx: &mut Transaction<'_, Sqlite>,
) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM song WHERE NOT EXISTS (SELECT 1 FROM play WHERE play.song_id = song.id)",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Delete plays and tokens of every tombstoned member. Covers members an
/// older release tombstoned after a rollback, too.
pub(crate) async fn delete_tombstoned_history_in(
    tx: &mut Transaction<'_, Sqlite>,
) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM play_token WHERE member_id IN
             (SELECT member_id FROM member_deletion WHERE tombstoned_at IS NOT NULL)",
    )
    .execute(&mut **tx)
    .await?;
    let plays = sqlx::query(
        "DELETE FROM play WHERE member_id IN
             (SELECT member_id FROM member_deletion WHERE tombstoned_at IS NOT NULL)",
    )
    .execute(&mut **tx)
    .await?
    .rows_affected();
    if plays > 0 {
        delete_unplayed_songs_in(tx).await?;
    }
    Ok(())
}

impl Database {
    /// Turn on receiving plays for a member with a new token; an earlier
    /// token stops working.
    pub async fn set_play_token(
        &self,
        member_id: i64,
        token_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO play_token (member_id, token_hash, created_at) VALUES (?, ?, ?)
             ON CONFLICT (member_id) DO UPDATE SET
                 token_hash = excluded.token_hash, created_at = excluded.created_at,
                 last_used_at = NULL",
        )
        .bind(member_id)
        .bind(token_hash)
        .bind(ts(now))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Turn off receiving plays; what was received stays. False if it was
    /// off already.
    pub async fn delete_play_token(&self, member_id: i64) -> Result<bool, DbError> {
        let result = sqlx::query("DELETE FROM play_token WHERE member_id = ?")
            .bind(member_id)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() == 1)
    }

    /// The member's play token, `None` while receiving is off.
    pub async fn play_token(&self, member_id: i64) -> Result<Option<PlayTokenInfo>, DbError> {
        let row: Option<(String, Option<String>)> =
            sqlx::query_as("SELECT created_at, last_used_at FROM play_token WHERE member_id = ?")
                .bind(member_id)
                .fetch_optional(&self.pool)
                .await?;
        row.map(|(created_at, last_used_at)| {
            Ok(PlayTokenInfo {
                created_at: parse_ts(&created_at)?,
                last_used_at: last_used_at.as_deref().map(parse_ts).transpose()?,
            })
        })
        .transpose()
    }

    /// The active member a play token belongs to, noting its use. `None`
    /// for an unknown or revoked token and for a member who is suspended or
    /// being deleted.
    pub async fn use_play_token(
        &self,
        token_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<Option<PlayTokenOwner>, DbError> {
        let row: Option<(i64, String, Option<String>)> = sqlx::query_as(
            "SELECT m.id, m.username, t.last_used_at
             FROM play_token t JOIN member m ON m.id = t.member_id
             WHERE t.token_hash = ? AND m.status = 'active'",
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await?;
        let Some((member_id, username, last_used_at)) = row else {
            return Ok(None);
        };
        let last_used_at = last_used_at.as_deref().map(parse_ts).transpose()?;
        if last_used_at.is_none_or(|at| at <= now - TOKEN_TOUCH_INTERVAL) {
            sqlx::query("UPDATE play_token SET last_used_at = ? WHERE token_hash = ?")
                .bind(ts(now))
                .bind(token_hash)
                .execute(&self.pool)
                .await?;
        }
        Ok(Some(PlayTokenOwner {
            member_id,
            username,
        }))
    }

    /// Store plays sent with a token, all or none; a play that is stored
    /// already changes nothing. False (and nothing stored) when the token
    /// stopped working in the meantime, so no play lands after its member
    /// turned receiving off.
    pub async fn record_plays(&self, token_hash: &[u8], plays: &[Play]) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let owner: Option<(i64,)> = sqlx::query_as(
            "SELECT m.id FROM play_token t JOIN member m ON m.id = t.member_id
             WHERE t.token_hash = ? AND m.status = 'active'",
        )
        .bind(token_hash)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((member_id,)) = owner else {
            tx.rollback().await?;
            return Ok(false);
        };
        for play in plays {
            let song = song_id(&mut tx, &play.song).await?;
            sqlx::query(
                "INSERT INTO play (member_id, played_at, song_id, source) VALUES (?, ?, ?, ?)
                 ON CONFLICT DO NOTHING",
            )
            .bind(member_id)
            .bind(play.played_at.timestamp())
            .bind(song)
            .bind(SOURCE_RECEIVED)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// How many plays a member has, and the time of the newest.
    pub async fn play_totals(&self, member_id: i64) -> Result<PlayTotals, DbError> {
        let (plays, last): (i64, Option<i64>) = sqlx::query_as(PLAY_TOTALS)
            .bind(member_id)
            .fetch_one(&self.pool)
            .await?;
        Ok(PlayTotals {
            plays: u64::try_from(plays).unwrap_or_default(),
            last_played_at: last.and_then(|at| DateTime::from_timestamp(at, 0)),
        })
    }

    /// Delete all of a member's plays, and the songs nobody else played.
    /// Receiving stays as it is. Returns how many plays were deleted.
    pub async fn delete_plays(&self, member_id: i64) -> Result<u64, DbError> {
        let mut tx = self.begin_write().await?;
        let deleted = sqlx::query("DELETE FROM play WHERE member_id = ?")
            .bind(member_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if deleted > 0 {
            delete_unplayed_songs_in(&mut tx).await?;
        }
        tx.commit().await?;
        Ok(deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::members::NewMember;
    use crate::test_support::t0;

    const MIA_TOKEN: [u8; 32] = [1; 32];
    const NOAH_TOKEN: [u8; 32] = [2; 32];

    fn song(title: &str) -> Song {
        Song {
            artist: "The Placeholders".into(),
            title: title.into(),
            album: None,
            track_number: None,
            duration_ms: None,
            recording_mbid: None,
            release_mbid: None,
            release_group_mbid: None,
            artist_mbids: Vec::new(),
        }
    }

    fn play(minute: i64, song: Song) -> Play {
        Play {
            played_at: t0() + TimeDelta::minutes(minute),
            song,
        }
    }

    async fn member(db: &Database, username: &str, token: &[u8]) -> i64 {
        let id = db
            .create_member(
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
            .unwrap();
        db.set_play_token(id, token, t0()).await.unwrap();
        id
    }

    async fn world() -> (Database, i64, i64) {
        let db = Database::open_in_memory().await.unwrap();
        let mia = member(&db, "mia", &MIA_TOKEN).await;
        let noah = member(&db, "noah", &NOAH_TOKEN).await;
        (db, mia, noah)
    }

    async fn rows(db: &Database, table: &str) -> i64 {
        let sql = format!("SELECT COUNT(*) FROM {table}");
        let (n,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .fetch_one(db.pool())
            .await
            .unwrap();
        n
    }

    async fn plays(db: &Database, member: i64) -> u64 {
        db.play_totals(member).await.unwrap().plays
    }

    #[tokio::test]
    async fn the_same_song_is_one_row_for_all_members_and_a_repeated_play_is_one_play() {
        let (db, mia, noah) = world().await;
        let first = [play(0, song("Blank Page")), play(5, song("Blank Page"))];
        assert!(db.record_plays(&MIA_TOKEN, &first).await.unwrap());
        assert!(db.record_plays(&MIA_TOKEN, &first).await.unwrap());
        assert!(db.record_plays(&NOAH_TOKEN, &first[..1]).await.unwrap());
        assert_eq!(rows(&db, "song").await, 1);
        assert_eq!(
            db.play_totals(mia).await.unwrap(),
            PlayTotals {
                plays: 2,
                last_played_at: Some(t0() + TimeDelta::minutes(5)),
            }
        );
        assert_eq!(plays(&db, noah).await, 1);
    }

    #[tokio::test]
    async fn every_part_of_the_description_tells_songs_apart() {
        let (db, _, _) = world().await;
        let base = song("Blank Page");
        let id = |n: u8| Some(format!("00000000-0000-4000-8000-{n:012}"));
        let variants = [
            base.clone(),
            Song {
                artist: "Sample Trio".into(),
                ..base.clone()
            },
            Song {
                album: Some("Lorem".into()),
                ..base.clone()
            },
            Song {
                track_number: Some(7),
                ..base.clone()
            },
            Song {
                duration_ms: Some(7),
                ..base.clone()
            },
            Song {
                recording_mbid: id(1),
                ..base.clone()
            },
            Song {
                release_mbid: id(1),
                ..base.clone()
            },
            Song {
                release_group_mbid: id(1),
                ..base.clone()
            },
            Song {
                artist_mbids: id(1).into_iter().collect(),
                ..base.clone()
            },
        ];
        for _ in 0..2 {
            let plays: Vec<Play> = variants.iter().map(|s| play(0, s.clone())).collect();
            db.record_plays(&MIA_TOKEN, &plays).await.unwrap();
        }
        assert_eq!(
            rows(&db, "song").await,
            i64::try_from(variants.len()).unwrap()
        );
        assert_eq!(
            rows(&db, "play").await,
            i64::try_from(variants.len()).unwrap()
        );
    }

    #[tokio::test]
    async fn a_new_token_replaces_the_old_one_and_a_deleted_one_stores_nothing() {
        let (db, mia, _) = world().await;
        db.set_play_token(mia, &[9; 32], t0()).await.unwrap();
        assert_eq!(rows(&db, "play_token").await, 2);
        let one = [play(0, song("Blank Page"))];
        assert_eq!(db.use_play_token(&MIA_TOKEN, t0()).await.unwrap(), None);
        assert!(!db.record_plays(&MIA_TOKEN, &one).await.unwrap());
        assert!(db.record_plays(&[9; 32], &one).await.unwrap());
        assert!(db.delete_play_token(mia).await.unwrap());
        assert!(!db.delete_play_token(mia).await.unwrap());
        assert!(!db.record_plays(&[9; 32], &one).await.unwrap());
        assert_eq!(db.play_token(mia).await.unwrap(), None);
        assert_eq!(plays(&db, mia).await, 1, "turning it off keeps the plays");
    }

    #[tokio::test]
    async fn token_use_is_noted_at_most_once_a_minute() {
        let (db, mia, _) = world().await;
        let last_used = || async { db.play_token(mia).await.unwrap().unwrap().last_used_at };
        assert_eq!(last_used().await, None);
        for (second, noted) in [(0, 0), (59, 0), (60, 60)] {
            let owner = db
                .use_play_token(&MIA_TOKEN, t0() + TimeDelta::seconds(second))
                .await
                .unwrap();
            assert_eq!(owner.unwrap().username, "mia");
            assert_eq!(last_used().await, Some(t0() + TimeDelta::seconds(noted)));
        }
    }

    #[tokio::test]
    async fn a_suspended_member_s_token_rests_until_reactivation() {
        let (db, mia, _) = world().await;
        db.suspend_member(mia).await.unwrap();
        assert_eq!(db.use_play_token(&MIA_TOKEN, t0()).await.unwrap(), None);
        let one = [play(0, song("Blank Page"))];
        assert!(!db.record_plays(&MIA_TOKEN, &one).await.unwrap());
        db.reactivate_member(mia).await.unwrap();
        assert!(db.record_plays(&MIA_TOKEN, &one).await.unwrap());
    }

    #[tokio::test]
    async fn deleting_plays_leaves_other_members_and_shared_songs() {
        let (db, mia, noah) = world().await;
        let both = [play(0, song("Blank Page")), play(5, song("Only Mia"))];
        db.record_plays(&MIA_TOKEN, &both).await.unwrap();
        db.record_plays(&NOAH_TOKEN, &both[..1]).await.unwrap();
        assert_eq!(db.delete_plays(mia).await.unwrap(), 2);
        assert_eq!(db.delete_plays(mia).await.unwrap(), 0);
        assert_eq!(plays(&db, mia).await, 0);
        assert_eq!(plays(&db, noah).await, 1);
        assert_eq!(rows(&db, "song").await, 1, "only the shared song stays");
        assert!(db.play_token(mia).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn deleting_a_member_outright_deletes_their_history() {
        let (db, mia, noah) = world().await;
        for token in [&MIA_TOKEN, &NOAH_TOKEN] {
            let one = [play(0, song(if token == &MIA_TOKEN { "A" } else { "B" }))];
            db.record_plays(token, &one).await.unwrap();
        }
        assert!(db.delete_unused_member(mia).await.unwrap());
        assert_eq!(rows(&db, "play_token").await, 1);
        assert_eq!(rows(&db, "play").await, 1);
        assert_eq!(rows(&db, "song").await, 1);
        assert_eq!(plays(&db, noah).await, 1);
    }

    #[tokio::test]
    async fn a_deletion_order_stops_receiving_and_the_tombstone_deletes_the_history() {
        let (db, mia, noah) = world().await;
        let one = [play(0, song("Blank Page"))];
        db.record_plays(&MIA_TOKEN, &one).await.unwrap();
        db.record_plays(&NOAH_TOKEN, &one).await.unwrap();
        let until = t0() + TimeDelta::days(30);
        db.schedule_member_deletion(mia, "root", until, t0())
            .await
            .unwrap();
        assert_eq!(db.use_play_token(&MIA_TOKEN, t0()).await.unwrap(), None);
        assert_eq!(plays(&db, mia).await, 1, "restorable until the grace ends");
        db.tombstone_due_members(until).await.unwrap();
        assert_eq!(plays(&db, mia).await, 0);
        assert_eq!(db.play_token(mia).await.unwrap(), None);
        assert_eq!(plays(&db, noah).await, 1);
        assert!(db.play_token(noah).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn history_left_behind_by_an_older_release_s_tombstone_is_deleted_later() {
        let (db, mia, noah) = world().await;
        let one = [play(0, song("Blank Page"))];
        db.record_plays(&MIA_TOKEN, &one).await.unwrap();
        db.schedule_member_deletion(mia, "root", t0(), t0())
            .await
            .unwrap();
        // What an older release does: it does not know the new tables.
        sqlx::query("UPDATE member_deletion SET tombstoned_at = requested_at")
            .execute(db.pool())
            .await
            .unwrap();
        assert_eq!(db.tombstone_due_members(t0()).await.unwrap().len(), 0);
        for table in ["play", "song"] {
            assert_eq!(rows(&db, table).await, 0, "{table}");
        }
        assert!(db.play_token(mia).await.unwrap().is_none());
        assert!(db.play_token(noah).await.unwrap().is_some());
    }

    async fn plan(db: &Database, sql: &str) -> String {
        let steps: Vec<(i64, i64, i64, String)> =
            sqlx::query_as(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")))
                .fetch_all(db.pool())
                .await
                .unwrap();
        steps
            .into_iter()
            .map(|(.., step)| step)
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[tokio::test]
    async fn counting_plays_and_finding_a_song_use_an_index() {
        let db = Database::open_in_memory().await.unwrap();
        let totals = plan(&db, PLAY_TOTALS).await;
        assert!(
            totals.contains("SEARCH play USING PRIMARY KEY (member_id=?)"),
            "{totals}"
        );
        let find = plan(&db, FIND_SONG).await;
        let identity = format!(
            "song_identity (artist=? AND title=?{})",
            " AND <expr>=?".repeat(7)
        );
        assert!(find.contains(&identity), "{find}");
    }

    #[test]
    fn debug_output_names_no_song() {
        let shown = format!("{:?}", play(0, song("Blank Page")));
        assert!(
            !shown.contains("Blank") && !shown.contains("Placeholders"),
            "{shown}"
        );
    }
}
