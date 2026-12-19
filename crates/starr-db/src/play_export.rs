//! Reading a member's whole history, page by page, for their export.
//!
//! Each page is a short read of its own: no transaction stays open while a
//! slow client takes its file, so nothing holds back other writers or the
//! database's housekeeping. A page begins after the last play of the one
//! before it, so a play that stays is read exactly once whatever is added or
//! deleted meanwhile.

use chrono::{DateTime, Utc};

use crate::plays::{PlaySource, Song};
use crate::{Database, DbError};

/// Everything stored about one play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPlay {
    pub played_at: DateTime<Utc>,
    pub song: Song,
    pub source: PlaySource,
    /// How long it was heard, if the source says so.
    pub ms_heard: Option<i64>,
    /// Whether the listener skipped it, if the source says so.
    pub skipped: Option<bool>,
}

/// The last play of a page: its time and its song's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayPosition(i64, i64);

/// The plays of a member after a position, oldest first. `CROSS JOIN` keeps
/// SQLite from starting with the songs, which would sort the whole history
/// for every page.
const PAGE: &str = "SELECT p.played_at, p.song_id, p.source, p.ms_heard, p.skipped,
         s.artist, s.title, s.album, s.track_number, s.duration_ms,
         s.recording_mbid, s.release_mbid, s.release_group_mbid, s.artist_names, s.artist_mbids
     FROM play p CROSS JOIN song s ON s.id = p.song_id
     WHERE p.member_id = ? AND (p.played_at, p.song_id) > (?, ?)
     ORDER BY p.played_at, p.song_id LIMIT ?";

#[derive(sqlx::FromRow)]
struct Row {
    played_at: i64,
    song_id: i64,
    source: i64,
    ms_heard: Option<i64>,
    skipped: Option<bool>,
    artist: String,
    title: String,
    album: Option<String>,
    track_number: Option<u32>,
    duration_ms: Option<u32>,
    recording_mbid: Option<String>,
    release_mbid: Option<String>,
    release_group_mbid: Option<String>,
    artist_names: Option<String>,
    artist_mbids: Option<String>,
}

/// The parser's message may quote a name: not passed on.
fn artists(json: Option<String>) -> Result<Vec<Option<String>>, DbError> {
    json.map_or_else(
        || Ok(Vec::new()),
        |json| {
            serde_json::from_str(&json)
                .map_err(|_| DbError::InvalidData("a song's artists are unreadable".to_owned()))
        },
    )
}

impl TryFrom<Row> for StoredPlay {
    type Error = DbError;

    fn try_from(row: Row) -> Result<Self, DbError> {
        Ok(Self {
            played_at: DateTime::from_timestamp(row.played_at, 0)
                .ok_or_else(|| DbError::InvalidData("a play has an impossible time".to_owned()))?,
            source: PlaySource::from_stored(row.source),
            ms_heard: row.ms_heard,
            skipped: row.skipped,
            song: Song {
                artist: row.artist,
                title: row.title,
                album: row.album,
                track_number: row.track_number,
                duration_ms: row.duration_ms,
                recording_mbid: row.recording_mbid,
                release_mbid: row.release_mbid,
                release_group_mbid: row.release_group_mbid,
                artist_names: artists(row.artist_names)?,
                artist_mbids: artists(row.artist_mbids)?,
            },
        })
    }
}

impl Database {
    /// Whether the member's play at `position` is still there.
    pub async fn has_play_at(
        &self,
        member_id: i64,
        position: PlayPosition,
    ) -> Result<bool, DbError> {
        let (found,): (bool,) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM play
                 WHERE member_id = ? AND played_at = ? AND song_id = ?)",
        )
        .bind(member_id)
        .bind(position.0)
        .bind(position.1)
        .fetch_one(self.pool())
        .await?;
        Ok(found)
    }

    /// Up to `limit` of the member's plays after `after` (`None`: from the
    /// oldest on), and where the next page begins. No position means that
    /// there were no plays left to read.
    pub async fn plays_after(
        &self,
        member_id: i64,
        after: Option<PlayPosition>,
        limit: u32,
    ) -> Result<(Vec<StoredPlay>, Option<PlayPosition>), DbError> {
        let PlayPosition(played_at, song) = after.unwrap_or(PlayPosition(i64::MIN, i64::MIN));
        let rows: Vec<Row> = sqlx::query_as(PAGE)
            .bind(member_id)
            .bind(played_at)
            .bind(song)
            .bind(limit)
            .fetch_all(self.pool())
            .await?;
        let last = rows
            .last()
            .map(|row| PlayPosition(row.played_at, row.song_id));
        let plays = rows
            .into_iter()
            .map(TryInto::try_into)
            .collect::<Result<_, _>>()?;
        Ok((plays, last))
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;

    use super::*;
    use crate::plays::Play;
    use crate::plays::tests::{MIA_TOKEN, NOAH_TOKEN, plan, play, song, world};
    use crate::test_support::t0;

    async fn all(db: &Database, member: i64, limit: u32) -> Vec<StoredPlay> {
        let (mut all, mut after) = (Vec::new(), None);
        loop {
            let (plays, last) = db.plays_after(member, after, limit).await.unwrap();
            assert!(plays.len() <= limit as usize);
            if last.is_none() {
                return all;
            }
            all.extend(plays);
            after = last;
        }
    }

    #[tokio::test]
    async fn pages_of_any_size_hold_every_play_of_the_member_once() {
        let (db, mia, noah) = world().await;
        // Several in one second: the song decides where a page ends.
        let seven: Vec<Play> = (0..7)
            .map(|i| play(i / 4, song(&format!("Track {i}"))))
            .collect();
        db.record_plays(&MIA_TOKEN, &seven).await.unwrap();
        db.record_plays(&NOAH_TOKEN, &seven[..1]).await.unwrap();
        for limit in [1, 2, 3, 7, 50] {
            let read = all(&db, mia, limit).await;
            let read: Vec<_> = read.iter().map(|p| (p.played_at, &p.song)).collect();
            let stored: Vec<_> = seven.iter().map(|p| (p.played_at, &p.song)).collect();
            assert_eq!(read, stored, "pages of {limit}");
        }
        assert_eq!(all(&db, noah, 50).await.len(), 1);
    }

    #[tokio::test]
    async fn what_is_added_or_deleted_meanwhile_moves_no_other_play() {
        let (db, mia, _) = world().await;
        let plays: Vec<Play> = (0..4).map(|i| play(i * 2, song("Blank Page"))).collect();
        db.record_plays(&MIA_TOKEN, &plays).await.unwrap();
        let (first, after) = db.plays_after(mia, None, 2).await.unwrap();
        assert_eq!(first.len(), 2);
        db.record_plays(&MIA_TOKEN, &[play(1, song("Blank Page"))])
            .await
            .unwrap();
        sqlx::query("DELETE FROM play WHERE played_at = ?")
            .bind(t0().timestamp())
            .execute(db.pool())
            .await
            .unwrap();
        assert!(db.has_play_at(mia, after.unwrap()).await.unwrap());
        let (rest, _) = db.plays_after(mia, after, 50).await.unwrap();
        let times: Vec<_> = rest.iter().map(|p| p.played_at - t0()).collect();
        assert_eq!(times, [TimeDelta::minutes(4), TimeDelta::minutes(6)]);
        db.delete_plays(mia).await.unwrap();
        assert!(!db.has_play_at(mia, after.unwrap()).await.unwrap());
    }

    #[tokio::test]
    async fn a_page_is_one_range_of_the_members_plays() {
        let (db, ..) = world().await;
        let page = plan(&db, PAGE).await;
        assert!(
            page.contains("SEARCH p USING PRIMARY KEY (member_id=? AND (played_at,song_id)>(?,?))")
                && page.contains("SEARCH s USING INTEGER PRIMARY KEY")
                && !page.contains("TEMP B-TREE"),
            "{page}"
        );
    }
}
