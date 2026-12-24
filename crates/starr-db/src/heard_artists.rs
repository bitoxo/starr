//! The artists a member plays often, and which `MusicBrainz` artist each of
//! them is ([`starr_core::heard_artists`]).
//!
//! The list is computed from the plays on every call. Stored is only what
//! became of a name, and that somebody waits for the job that searches for
//! them (`artists.match`). Neither outlives the plays: writes ask whether
//! there still are any, so none can slip in behind a deletion.

use std::collections::HashMap;

use chrono::{DateTime, Months, Utc};
use sqlx::SqliteConnection;
use starr_core::heard_artists::{HeardArtist, Known, RECENT_MONTHS, StoredMatch, often_heard};
use uuid::Uuid;

use crate::play_insights::{described, off_thread, songs_between};
use crate::{Database, DbError, parse_ts, ts};

/// That a member waits for their artists to be matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchRequest {
    /// Stays when the member asks again, unless their plays were deleted.
    pub id: i64,
    pub member_id: i64,
    pub requested_at: DateTime<Utc>,
    /// Later than now while matching pauses.
    pub run_after: DateTime<Utc>,
}

type RequestRow = (i64, i64, String, String);

fn request((id, member_id, requested_at, run_after): RequestRow) -> Result<MatchRequest, DbError> {
    Ok(MatchRequest {
        id,
        member_id,
        requested_at: parse_ts(&requested_at)?,
        run_after: parse_ts(&run_after)?,
    })
}

/// Forget what is known about the artists of a member's plays.
pub(crate) async fn forget(conn: &mut SqliteConnection, member_id: i64) -> Result<(), DbError> {
    for sql in [
        "DELETE FROM artist_match_request WHERE member_id = ?",
        "DELETE FROM artist_match WHERE member_id = ?",
    ] {
        sqlx::query(sql).bind(member_id).execute(&mut *conn).await?;
    }
    Ok(())
}

impl Database {
    /// The artists a member plays often as of `now`, the longest heard first.
    pub async fn often_heard_artists(
        &self,
        member_id: i64,
        now: DateTime<Utc>,
    ) -> Result<Vec<HeardArtist>, DbError> {
        let since = now
            .checked_sub_months(Months::new(RECENT_MONTHS))
            .map_or(i64::MIN, |then| then.timestamp());
        let mut tx = self.pool.begin().await?;
        let all = songs_between(&mut tx, member_id, i64::MIN, i64::MAX).await?;
        let recent = songs_between(&mut tx, member_id, since, i64::MAX).await?;
        tx.commit().await?;
        off_thread(move || often_heard(all.iter().map(described), recent.iter().map(described)))
            .await
    }

    /// What is stored about the names in a member's plays, by
    /// [`HeardArtist::key`].
    pub async fn known_artists(&self, member_id: i64) -> Result<HashMap<String, Known>, DbError> {
        let rows: Vec<(String, Option<String>, bool, Option<String>)> = sqlx::query_as(
            "SELECT artist, mbid, by_member, searched_at FROM artist_match WHERE member_id = ?",
        )
        .bind(member_id)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|(artist, mbid, by_member, searched_at)| {
                let mbid = mbid
                    .map(|mbid| Uuid::parse_str(&mbid))
                    .transpose()
                    .map_err(|_| DbError::InvalidData("a match without an MBID".to_owned()))?;
                let matched = match (mbid, by_member) {
                    (Some(mbid), true) => Some(StoredMatch::Picked(mbid)),
                    (None, true) => Some(StoredMatch::Dismissed),
                    (Some(mbid), false) => Some(StoredMatch::Found(mbid)),
                    (None, false) => None,
                };
                let searched_at = searched_at.as_deref().map(parse_ts).transpose()?;
                Ok((
                    artist,
                    Known {
                        matched,
                        searched_at,
                    },
                ))
            })
            .collect()
    }

    /// Whether the member still waits for `request`: not once they deleted
    /// their plays, whatever they asked for since.
    pub async fn waits_for_artists(&self, request: &MatchRequest) -> Result<bool, DbError> {
        let (waits,): (bool,) =
            sqlx::query_as("SELECT EXISTS (SELECT 1 FROM artist_match_request WHERE id = ?)")
                .bind(request.id)
                .fetch_one(&self.pool)
                .await?;
        Ok(waits)
    }

    /// Store that a name was searched for, and the only artist found under
    /// it, if so, while the member waits for `request`. What they said about
    /// it themselves stays.
    pub async fn store_artist_search(
        &self,
        request: &MatchRequest,
        artist: &str,
        found: Option<Uuid>,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO artist_match (member_id, artist, mbid, by_member, searched_at)
             SELECT member_id, ?2, ?3, 0, ?4 FROM artist_match_request WHERE id = ?1
             ON CONFLICT (member_id, artist) DO UPDATE
                 SET mbid = iif(by_member, mbid, excluded.mbid),
                     searched_at = excluded.searched_at",
        )
        .bind(request.id)
        .bind(artist)
        .bind(found.map(|id| id.hyphenated().to_string()))
        .bind(ts(now))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Store which artist a name stands for as the member says, `None` for
    /// none of those on offer. False if their plays are gone.
    pub async fn pick_artist(
        &self,
        member_id: i64,
        artist: &str,
        mbid: Option<Uuid>,
    ) -> Result<bool, DbError> {
        let result = sqlx::query(
            "INSERT INTO artist_match (member_id, artist, mbid, by_member)
             SELECT ?1, ?2, ?3, 1 WHERE EXISTS (SELECT 1 FROM play WHERE member_id = ?1)
             ON CONFLICT (member_id, artist) DO UPDATE
                 SET mbid = excluded.mbid, by_member = 1",
        )
        .bind(member_id)
        .bind(artist)
        .bind(mbid.map(|id| id.hyphenated().to_string()))
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Note that a member wants their artists matched, from now on. A pause
    /// goes on: asking again does not make `MusicBrainz` answer. Nothing is
    /// noted without plays.
    pub async fn request_artist_matching(
        &self,
        member_id: i64,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO artist_match_request (member_id, requested_at, run_after)
             SELECT ?1, ?2, ?2 WHERE EXISTS (SELECT 1 FROM play WHERE member_id = ?1)
             ON CONFLICT (member_id) DO UPDATE SET requested_at = excluded.requested_at",
        )
        .bind(member_id)
        .bind(ts(now))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn artist_match_request(
        &self,
        member_id: i64,
    ) -> Result<Option<MatchRequest>, DbError> {
        let row: Option<RequestRow> = sqlx::query_as(
            "SELECT id, member_id, requested_at, run_after FROM artist_match_request
             WHERE member_id = ?",
        )
        .bind(member_id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(request).transpose()
    }

    /// Whom to match artists for now, those who asked first ahead.
    pub async fn due_artist_match_requests(
        &self,
        now: DateTime<Utc>,
    ) -> Result<Vec<MatchRequest>, DbError> {
        let rows: Vec<RequestRow> = sqlx::query_as(
            "SELECT id, member_id, requested_at, run_after FROM artist_match_request
             WHERE run_after <= ? ORDER BY requested_at, member_id",
        )
        .bind(ts(now))
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(request).collect()
    }

    /// Match nobody's artists before `until`.
    pub async fn pause_artist_matching(&self, until: DateTime<Utc>) -> Result<(), DbError> {
        sqlx::query("UPDATE artist_match_request SET run_after = max(run_after, ?)")
            .bind(ts(until))
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The request is done with, unless the member asked again meanwhile.
    pub async fn end_artist_matching(&self, request: &MatchRequest) -> Result<(), DbError> {
        sqlx::query("DELETE FROM artist_match_request WHERE id = ? AND requested_at = ?")
            .bind(request.id)
            .bind(ts(request.requested_at))
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "heard_artists_tests.rs"]
mod tests;
