//! Music plays received from a member's music server, and the token it
//! sends them with.
//!
//! Plays are personal: every query names the member. Songs are shared
//! between members and never change once written (what identifies one is
//! explained in the migration `received_plays`). Errors and logs never
//! carry a song, an artist or a token.

use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use sqlx::SqliteConnection;
use starr_core::notifications::NotificationKind;
pub use starr_core::plays::Song;

use crate::{Database, DbError, heard_artists, parse_ts, ts};

/// `play.source`: sent live by the music server.
pub(crate) const SOURCE_RECEIVED: i64 = 1;

/// `play.source`: from Spotify's extended streaming history.
pub(crate) const SOURCE_SPOTIFY: i64 = 2;

/// `play.source`: from the history of a member's account on a music server.
pub(crate) const SOURCE_SERVER: i64 = 3;

/// The most plays one member can have: decades of listening. It also ends
/// what a leaked token can write, though late: with the longest names
/// accepted each time that is tens of gigabytes.
pub const MAX_PLAYS_PER_MEMBER: u32 = 1_000_000;

/// How old `play_token.last_used_at` may get before a use is written again.
const TOKEN_TOUCH_INTERVAL: TimeDelta = TimeDelta::minutes(1);

/// Rows deleted in one transaction. Deleting a million plays at once would
/// hold the write lock for longer than other writers wait for it (5 s).
const DELETE_BATCH: u32 = 25_000;

/// Between two such transactions, so that waiting writers get their turn
/// (SQLite looks for the lock every 100 ms at the latest).
pub const WRITE_PAUSE: Duration = Duration::from_millis(110);

/// One play of a song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Play {
    pub played_at: DateTime<Utc>,
    pub song: Song,
}

/// What became of a submission ([`Database::record_plays`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorded {
    /// Every play is stored, now or before.
    Stored,
    /// The token does not work (any more); nothing was stored.
    InvalidToken,
    /// It would exceed [`MAX_PLAYS_PER_MEMBER`]; nothing was stored.
    Full,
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

/// Where plays came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaySource {
    /// Sent live by the music server.
    Received,
    /// From Spotify's extended streaming history.
    Spotify,
    /// From the history of an account on a music server.
    MusicServer,
    /// One a newer release added.
    Unknown,
}

impl PlaySource {
    /// From `play.source`.
    pub(crate) const fn from_stored(source: i64) -> Self {
        match source {
            SOURCE_RECEIVED => Self::Received,
            SOURCE_SPOTIFY => Self::Spotify,
            SOURCE_SERVER => Self::MusicServer,
            _ => Self::Unknown,
        }
    }
}

/// The plays a member has from one source, at least one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceTotals {
    pub source: PlaySource,
    pub plays: u64,
    pub first_played_at: DateTime<Utc>,
    pub last_played_at: DateTime<Utc>,
}

/// How much listening history a member has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayTotals {
    pub plays: u64,
    pub first_played_at: Option<DateTime<Utc>>,
    pub last_played_at: Option<DateTime<Utc>>,
    /// Only sources with plays.
    pub sources: Vec<SourceTotals>,
}

impl PlayTotals {
    /// How far the history from Spotify reaches, `None` without one.
    #[must_use]
    pub fn spotify_until(&self) -> Option<DateTime<Utc>> {
        self.last_from(PlaySource::Spotify)
    }

    /// The newest play from `source`, `None` without one.
    #[must_use]
    pub fn last_from(&self, source: PlaySource) -> Option<DateTime<Utc>> {
        let from = self.sources.iter().find(|s| s.source == source);
        from.map(|s| s.last_played_at)
    }
}

/// Reads all of the member's plays once: 0.4 s for a full history.
const PLAY_TOTALS: &str = "SELECT source, COUNT(*), MIN(played_at), MAX(played_at)
     FROM play WHERE member_id = ? GROUP BY source ORDER BY source";

/// The first play after a batch of the oldest ones; none when fewer are left.
const BATCH_END: &str = "SELECT played_at, song_id FROM play WHERE member_id = ?
     ORDER BY played_at, song_id LIMIT 1 OFFSET ?";

/// A range of the primary key: naming the rows in a subquery instead scans
/// the whole table.
const DELETE_PLAYS_BEFORE: &str =
    "DELETE FROM play WHERE member_id = ? AND (played_at, song_id) < (?, ?)";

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
       AND coalesce(artist_names, '') = coalesce(?, '')
       AND coalesce(artist_mbids, '') = coalesce(?, '')";

const INSERT_SONG: &str = "INSERT INTO song
         (artist, title, album, track_number, duration_ms,
          recording_mbid, release_mbid, release_group_mbid, artist_names, artist_mbids)
     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id";

/// Whether the member has this play from a music server, sent live or read
/// from its history: in the same second, the same title by the same artist.
/// The rest of the description may differ when the file was tagged anew in
/// between.
const HAS_SERVER_PLAY: &str = "SELECT EXISTS (SELECT 1 FROM play JOIN song ON song.id = song_id
     WHERE member_id = ? AND played_at = ? AND source IN (?, ?) AND title = ? AND artist = ?)";

/// Runs [`HAS_SERVER_PLAY`].
pub(crate) async fn has_server_play(
    conn: &mut SqliteConnection,
    member_id: i64,
    play: &Play,
) -> Result<bool, DbError> {
    let (found,): (bool,) = sqlx::query_as(HAS_SERVER_PLAY)
        .bind(member_id)
        .bind(play.played_at.timestamp())
        .bind(SOURCE_RECEIVED)
        .bind(SOURCE_SERVER)
        .bind(&play.song.title)
        .bind(&play.song.artist)
        .fetch_one(conn)
        .await?;
    Ok(found)
}

/// `None` when no entry is usable.
pub(crate) fn json_list(list: &[Option<String>]) -> Result<Option<String>, DbError> {
    if list.iter().all(Option::is_none) {
        return Ok(None);
    }
    Ok(Some(serde_json::to_string(list)?))
}

/// Runs [`FIND_SONG`] or [`INSERT_SONG`].
async fn query_song(
    conn: &mut SqliteConnection,
    sql: &'static str,
    song: &Song,
) -> Result<Option<i64>, DbError> {
    let row: Option<(i64,)> = sqlx::query_as(sql)
        .bind(&song.artist)
        .bind(&song.title)
        .bind(&song.album)
        .bind(song.track_number)
        .bind(song.duration_ms)
        .bind(&song.recording_mbid)
        .bind(&song.release_mbid)
        .bind(&song.release_group_mbid)
        .bind(json_list(&song.artist_names)?)
        .bind(json_list(&song.artist_mbids)?)
        .fetch_optional(conn)
        .await?;
    Ok(row.map(|(id,)| id))
}

/// The id of `song` if it is stored.
pub(crate) async fn find_song(
    conn: &mut SqliteConnection,
    song: &Song,
) -> Result<Option<i64>, DbError> {
    query_song(conn, FIND_SONG, song).await
}

/// The id of `song`, written first if it is new.
pub(crate) async fn song_id(conn: &mut SqliteConnection, song: &Song) -> Result<i64, DbError> {
    if let Some(id) = find_song(conn, song).await? {
        return Ok(id);
    }
    query_song(conn, INSERT_SONG, song)
        .await?
        .ok_or_else(|| DbError::InvalidData("a song was not stored".to_owned()))
}

/// The member no longer waits for Spotify: an email asking about the file
/// that was not sent yet stays unsent. Run in a write transaction.
pub(crate) async fn clear_spotify_request(
    conn: &mut SqliteConnection,
    member_id: i64,
) -> Result<(), DbError> {
    sqlx::query("DELETE FROM spotify_request WHERE member_id = ?")
        .bind(member_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "DELETE FROM notification_delivery WHERE state = 'pending' AND notification_id IN
             (SELECT id FROM notification WHERE member_id = ? AND kind = ?)",
    )
    .bind(member_id)
    .bind(NotificationKind::SpotifyReminder.as_str())
    .execute(conn)
    .await?;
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
    /// already changes nothing, however its file was tagged then. The token
    /// is checked again here, so no play lands after its member turned receiving off.
    pub async fn record_plays(
        &self,
        token_hash: &[u8],
        plays: &[Play],
    ) -> Result<Recorded, DbError> {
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
            return Ok(Recorded::InvalidToken);
        };
        let mut added = 0;
        for play in plays {
            if has_server_play(&mut tx, member_id, play).await? {
                continue;
            }
            let song = song_id(&mut tx, &play.song).await?;
            added += sqlx::query(
                "INSERT INTO play (member_id, played_at, song_id, source) VALUES (?, ?, ?, ?)
                 ON CONFLICT DO NOTHING",
            )
            .bind(member_id)
            .bind(play.played_at.timestamp())
            .bind(song)
            .bind(SOURCE_RECEIVED)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        }
        if added > 0 {
            let (total,): (i64,) = sqlx::query_as(
                "UPDATE member SET play_count = play_count + ? WHERE id = ? RETURNING play_count",
            )
            .bind(i64::try_from(added).unwrap_or(i64::MAX))
            .bind(member_id)
            .fetch_one(&mut *tx)
            .await?;
            if total > i64::from(MAX_PLAYS_PER_MEMBER) {
                tx.rollback().await?;
                return Ok(Recorded::Full);
            }
        }
        tx.commit().await?;
        Ok(Recorded::Stored)
    }

    /// How many plays a member has, from when to when, and from where.
    pub async fn play_totals(&self, member_id: i64) -> Result<PlayTotals, DbError> {
        let rows: Vec<(i64, i64, i64, i64)> = sqlx::query_as(PLAY_TOTALS)
            .bind(member_id)
            .fetch_all(&self.pool)
            .await?;
        let time = |at| {
            DateTime::from_timestamp(at, 0)
                .ok_or_else(|| DbError::InvalidData("a play has an impossible time".to_owned()))
        };
        let mut totals = PlayTotals::default();
        for (source, plays, first, last) in rows {
            let source = SourceTotals {
                source: PlaySource::from_stored(source),
                plays: u64::try_from(plays).unwrap_or_default(),
                first_played_at: time(first)?,
                last_played_at: time(last)?,
            };
            totals.plays += source.plays;
            totals.first_played_at = Some(
                totals
                    .first_played_at
                    .map_or(source.first_played_at, |at| at.min(source.first_played_at)),
            );
            totals.last_played_at = totals.last_played_at.max(Some(source.last_played_at));
            totals.sources.push(source);
        }
        Ok(totals)
    }

    /// The member asked Spotify for their history at `now`; an earlier
    /// request is replaced.
    pub async fn set_spotify_request(
        &self,
        member_id: i64,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO spotify_request (member_id, requested_at) VALUES (?, ?)
             ON CONFLICT (member_id) DO UPDATE SET requested_at = excluded.requested_at",
        )
        .bind(member_id)
        .bind(ts(now))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// When the member asked Spotify for the history they still wait for.
    pub async fn spotify_request(&self, member_id: i64) -> Result<Option<DateTime<Utc>>, DbError> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT requested_at FROM spotify_request WHERE member_id = ?")
                .bind(member_id)
                .fetch_optional(&self.pool)
                .await?;
        row.map(|(at,)| parse_ts(&at)).transpose()
    }

    /// The member no longer waits for Spotify.
    pub async fn clear_spotify_request(&self, member_id: i64) -> Result<(), DbError> {
        let mut tx = self.begin_write().await?;
        clear_spotify_request(&mut tx, member_id).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Delete all of a member's plays, and the songs nobody else played.
    /// Receiving stays as it is; an import must be ended first
    /// ([`Database::end_play_import`]), or it goes on adding. Returns how
    /// many plays were deleted.
    pub async fn delete_plays(&self, member_id: i64) -> Result<u64, DbError> {
        let deleted = self.delete_plays_by(member_id, DELETE_BATCH).await?;
        if deleted > 0 {
            self.delete_unplayed_songs(DELETE_BATCH).await?;
        }
        Ok(deleted)
    }

    /// Delete plays, tokens, imports, requests to Spotify and mixes of every
    /// tombstoned member (an older release leaves them behind), and all songs
    /// and matched artists without a play.
    pub async fn delete_tombstoned_plays(&self) -> Result<(), DbError> {
        self.delete_tombstoned_mixes(Utc::now()).await?;
        for sql in [
            "DELETE FROM play_token WHERE member_id IN
                 (SELECT member_id FROM member_deletion WHERE tombstoned_at IS NOT NULL)",
            "DELETE FROM play_import WHERE member_id IN
                 (SELECT member_id FROM member_deletion WHERE tombstoned_at IS NOT NULL)",
            "DELETE FROM spotify_request WHERE member_id IN
                 (SELECT member_id FROM member_deletion WHERE tombstoned_at IS NOT NULL)",
            // Also where an older release deleted the plays.
            "DELETE FROM artist_match_request
             WHERE NOT EXISTS (SELECT 1 FROM play p WHERE p.member_id = artist_match_request.member_id)",
            "DELETE FROM artist_match
             WHERE NOT EXISTS (SELECT 1 FROM play p WHERE p.member_id = artist_match.member_id)",
        ] {
            sqlx::query(sql).execute(&self.pool).await?;
        }
        let members: Vec<(i64,)> = sqlx::query_as(
            "SELECT member_id FROM member_deletion d WHERE tombstoned_at IS NOT NULL
                 AND EXISTS (SELECT 1 FROM play WHERE play.member_id = d.member_id)",
        )
        .fetch_all(&self.pool)
        .await?;
        for (member_id,) in members {
            self.delete_plays_by(member_id, DELETE_BATCH).await?;
        }
        self.delete_unplayed_songs(DELETE_BATCH).await
    }

    /// Delete a member's plays, `batch` per transaction, with the count kept
    /// in step, and what is known about their artists.
    async fn delete_plays_by(&self, member_id: i64, batch: u32) -> Result<u64, DbError> {
        let mut total = 0;
        loop {
            let mut tx = self.begin_write().await?;
            let end: Option<(i64, i64)> = sqlx::query_as(BATCH_END)
                .bind(member_id)
                .bind(batch)
                .fetch_optional(&mut *tx)
                .await?;
            let last = end.is_none();
            let (played_at, song) = end.unwrap_or((i64::MAX, i64::MAX));
            let deleted = sqlx::query(DELETE_PLAYS_BEFORE)
                .bind(member_id)
                .bind(played_at)
                .bind(song)
                .execute(&mut *tx)
                .await?
                .rows_affected();
            total += deleted;
            // From the first batch on no more names go out.
            heard_artists::forget(&mut tx, member_id).await?;
            sqlx::query("UPDATE member SET play_count = iif(?, 0, play_count - ?) WHERE id = ?")
                .bind(last)
                .bind(i64::try_from(deleted).unwrap_or(i64::MAX))
                .bind(member_id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            if last {
                return Ok(total);
            }
            tokio::time::sleep(WRITE_PAUSE).await;
        }
    }

    /// Delete the songs no play uses any more, looking at `batch` ids per
    /// transaction: a title only one member heard is part of their history
    /// too.
    async fn delete_unplayed_songs(&self, batch: u32) -> Result<(), DbError> {
        let (max,): (i64,) = sqlx::query_as("SELECT coalesce(MAX(id), 0) FROM song")
            .fetch_one(&self.pool)
            .await?;
        let mut from = 0;
        while from < max {
            let to = from + i64::from(batch);
            sqlx::query(
                "DELETE FROM song WHERE id > ? AND id <= ?
                     AND NOT EXISTS (SELECT 1 FROM play WHERE play.song_id = song.id)",
            )
            .bind(from)
            .bind(to)
            .execute(&self.pool)
            .await?;
            from = to;
            if from < max {
                tokio::time::sleep(WRITE_PAUSE).await;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::members::NewMember;
    use crate::test_support::t0;

    pub(crate) const MIA_TOKEN: [u8; 32] = [1; 32];
    pub(crate) const NOAH_TOKEN: [u8; 32] = [2; 32];

    pub(crate) fn song(title: &str) -> Song {
        Song {
            artist: "The Placeholders".into(),
            title: title.into(),
            album: None,
            track_number: None,
            duration_ms: None,
            recording_mbid: None,
            release_mbid: None,
            release_group_mbid: None,
            artist_names: Vec::new(),
            artist_mbids: Vec::new(),
        }
    }

    pub(crate) fn play(minute: i64, song: Song) -> Play {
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

    pub(crate) async fn world() -> (Database, i64, i64) {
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
        assert_eq!(
            db.record_plays(&MIA_TOKEN, &first).await.unwrap(),
            Recorded::Stored
        );
        assert_eq!(
            db.record_plays(&MIA_TOKEN, &first).await.unwrap(),
            Recorded::Stored
        );
        assert_eq!(
            db.record_plays(&NOAH_TOKEN, &first[..1]).await.unwrap(),
            Recorded::Stored
        );
        assert_eq!(rows(&db, "song").await, 1);
        assert_eq!(
            db.play_totals(mia).await.unwrap(),
            PlayTotals {
                plays: 2,
                first_played_at: Some(t0()),
                last_played_at: Some(t0() + TimeDelta::minutes(5)),
                sources: vec![SourceTotals {
                    source: PlaySource::Received,
                    plays: 2,
                    first_played_at: t0(),
                    last_played_at: t0() + TimeDelta::minutes(5),
                }],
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
                artist_names: vec![Some("Sample Trio".into())],
                ..base.clone()
            },
            Song {
                artist_mbids: vec![id(1)],
                ..base.clone()
            },
        ];
        for _ in 0..2 {
            // A minute each: in one second they would be one play.
            let plays: Vec<Play> = (0..)
                .zip(&variants)
                .map(|(minute, song)| play(minute, song.clone()))
                .collect();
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
        assert_eq!(
            db.record_plays(&MIA_TOKEN, &one).await.unwrap(),
            Recorded::InvalidToken
        );
        assert_eq!(
            db.record_plays(&[9; 32], &one).await.unwrap(),
            Recorded::Stored
        );
        assert!(db.delete_play_token(mia).await.unwrap());
        assert!(!db.delete_play_token(mia).await.unwrap());
        assert_eq!(
            db.record_plays(&[9; 32], &one).await.unwrap(),
            Recorded::InvalidToken
        );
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
        assert_eq!(
            db.record_plays(&MIA_TOKEN, &one).await.unwrap(),
            Recorded::InvalidToken
        );
        db.reactivate_member(mia).await.unwrap();
        assert_eq!(
            db.record_plays(&MIA_TOKEN, &one).await.unwrap(),
            Recorded::Stored
        );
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
        db.set_spotify_request(mia, t0()).await.unwrap();
        assert!(db.delete_unused_member(mia).await.unwrap());
        assert_eq!(rows(&db, "spotify_request").await, 0);
        // Also what an older release does. Housekeeping deletes the songs.
        db.delete_tombstoned_plays().await.unwrap();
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
        db.delete_tombstoned_plays().await.unwrap();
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
        for member in [mia, noah] {
            db.set_spotify_request(member, t0()).await.unwrap();
        }
        db.schedule_member_deletion(mia, "root", t0(), t0())
            .await
            .unwrap();
        // What an older release does: it does not know the new tables.
        sqlx::query("UPDATE member_deletion SET tombstoned_at = requested_at")
            .execute(db.pool())
            .await
            .unwrap();
        db.delete_tombstoned_plays().await.unwrap();
        assert_eq!(counter(&db, mia).await, 0);
        for table in ["play", "song"] {
            assert_eq!(rows(&db, table).await, 0, "{table}");
        }
        assert!(db.play_token(mia).await.unwrap().is_none());
        assert!(db.play_token(noah).await.unwrap().is_some());
        assert_eq!(db.spotify_request(mia).await.unwrap(), None);
        assert_eq!(db.spotify_request(noah).await.unwrap(), Some(t0()));
    }

    async fn counter(db: &Database, member: i64) -> u64 {
        let (n,): (i64,) = sqlx::query_as("SELECT play_count FROM member WHERE id = ?")
            .bind(member)
            .fetch_one(db.pool())
            .await
            .unwrap();
        u64::try_from(n).unwrap()
    }

    #[tokio::test]
    async fn the_kept_count_follows_the_plays() {
        let (db, mia, noah) = world().await;
        let two = [play(0, song("Blank Page")), play(5, song("Blank Page"))];
        db.record_plays(&MIA_TOKEN, &two[..1]).await.unwrap();
        db.record_plays(&MIA_TOKEN, &two).await.unwrap();
        db.record_plays(&MIA_TOKEN, &two).await.unwrap();
        db.record_plays(&NOAH_TOKEN, &two).await.unwrap();
        for member in [mia, noah] {
            assert_eq!(counter(&db, member).await, 2);
            assert_eq!(plays(&db, member).await, 2);
        }
        db.delete_plays(mia).await.unwrap();
        assert_eq!((counter(&db, mia).await, counter(&db, noah).await), (0, 2));
        db.schedule_member_deletion(noah, "root", t0(), t0())
            .await
            .unwrap();
        db.tombstone_due_members(t0()).await.unwrap();
        db.delete_tombstoned_plays().await.unwrap();
        assert_eq!(counter(&db, noah).await, 0);
    }

    #[tokio::test]
    async fn a_history_is_deleted_in_batches() {
        let (db, mia, noah) = world().await;
        let five: Vec<Play> = (0..5)
            .map(|i| play(i / 4, song(&format!("Track {i}"))))
            .collect();
        db.record_plays(&MIA_TOKEN, &five).await.unwrap();
        db.record_plays(&NOAH_TOKEN, &five[4..]).await.unwrap();
        assert_eq!(db.delete_plays_by(mia, 2).await.unwrap(), 5);
        assert_eq!((plays(&db, mia).await, counter(&db, mia).await), (0, 0));
        assert_eq!(counter(&db, noah).await, 1);
        db.delete_unplayed_songs(2).await.unwrap();
        assert_eq!(rows(&db, "song").await, 1);
    }

    #[tokio::test]
    async fn a_restored_member_keeps_history_and_token() {
        let (db, mia, _) = world().await;
        let one = [play(0, song("Blank Page"))];
        db.record_plays(&MIA_TOKEN, &one).await.unwrap();
        let until = t0() + TimeDelta::days(30);
        db.schedule_member_deletion(mia, "root", until, t0())
            .await
            .unwrap();
        db.delete_tombstoned_plays().await.unwrap();
        assert!(db.restore_member(mia, t0()).await.unwrap());
        db.reactivate_member(mia).await.unwrap();
        assert!(db.use_play_token(&MIA_TOKEN, t0()).await.unwrap().is_some());
        assert_eq!((plays(&db, mia).await, counter(&db, mia).await), (1, 1));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn concurrent_submissions_cannot_pass_the_cap_together() {
        let dir = crate::test_support::TempDir::new();
        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        let mia = member(&db, "mia", &MIA_TOKEN).await;
        sqlx::query("UPDATE member SET play_count = ?")
            .bind(MAX_PLAYS_PER_MEMBER - 3)
            .execute(db.pool())
            .await
            .unwrap();
        let tasks: Vec<_> = (0..8)
            .map(|i| {
                let db = db.clone();
                tokio::spawn(async move {
                    db.record_plays(&MIA_TOKEN, &[play(i, song("Blank Page"))])
                        .await
                        .unwrap()
                })
            })
            .collect();
        let mut stored = 0;
        for task in tasks {
            match task.await.unwrap() {
                Recorded::Stored => stored += 1,
                other => assert_eq!(other, Recorded::Full),
            }
        }
        assert_eq!((stored, plays(&db, mia).await), (3, 3));
    }

    pub(crate) async fn plan(db: &Database, sql: &str) -> String {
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
        for sql in [BATCH_END, DELETE_PLAYS_BEFORE] {
            let batch = plan(&db, sql).await;
            assert!(
                batch.contains("SEARCH play USING PRIMARY KEY (member_id=?")
                    && !batch.contains("TEMP B-TREE"),
                "{batch}"
            );
        }
        let known = plan(&db, HAS_SERVER_PLAY).await;
        assert!(
            known.contains("SEARCH play USING PRIMARY KEY (member_id=? AND played_at=?)")
                && known.contains("SEARCH song USING INTEGER PRIMARY KEY"),
            "{known}"
        );
        let find = plan(&db, FIND_SONG).await;
        let identity = format!(
            "song_identity (artist=? AND title=?{})",
            " AND <expr>=?".repeat(8)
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
