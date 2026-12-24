//! What members say about artists in their mixes: "not this artist" and
//! "that was a phase". `mixes.build` acts on it (`starr_mix` knows what each
//! means).
//!
//! A statement is the member's own word, not made of their plays: it stays
//! when they turn mixes off or delete their history, until they take it back
//! or are deleted themselves. Errors, logs and `Debug` output never name an
//! artist.

use chrono::{DateTime, Utc};
use sqlx::SqliteConnection;

use crate::mixes::StoredEdition;
use crate::{Database, DbError, parse_ts, ts};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementKind {
    /// In none of the member's mixes.
    NotArtist,
    /// What the member played of them until then does not count.
    Phase,
}

impl StatementKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::NotArtist => "not_artist",
            Self::Phase => "phase",
        }
    }

    fn parse(kind: &str) -> Option<Self> {
        [Self::NotArtist, Self::Phase]
            .into_iter()
            .find(|known| known.as_str() == kind)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct MixStatement {
    pub id: i64,
    pub kind: StatementKind,
    /// JSON: what the artist is told apart by.
    pub artist: String,
    pub artist_name: String,
    pub stated_at: DateTime<Utc>,
}

/// Names no artist: what a member listens to stays out of logs.
impl std::fmt::Debug for MixStatement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MixStatement({:?})", self.kind)
    }
}

/// The member's mixes are to be looked at, if they are on.
async fn look_at_mixes(
    conn: &mut SqliteConnection,
    member_id: i64,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query("UPDATE mix_setting SET build_after = ? WHERE member_id = ?")
        .bind(ts(now))
        .bind(member_id)
        .execute(conn)
        .await?;
    Ok(())
}

impl Database {
    /// What the member says, the latest first. A kind only a newer release
    /// knows is left out.
    pub async fn mix_statements(&self, member_id: i64) -> Result<Vec<MixStatement>, DbError> {
        let rows: Vec<(i64, String, String, String, String)> = sqlx::query_as(
            "SELECT id, kind, artist, artist_name, stated_at FROM mix_statement
             WHERE member_id = ? ORDER BY stated_at DESC, id DESC",
        )
        .bind(member_id)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .filter_map(|(id, kind, artist, artist_name, stated_at)| {
                let kind = StatementKind::parse(&kind)?;
                Some(parse_ts(&stated_at).map(|stated_at| MixStatement {
                    id,
                    kind,
                    artist,
                    artist_name,
                    stated_at,
                }))
            })
            .collect()
    }

    /// Note a statement and, for [`StatementKind::NotArtist`], that the
    /// member's mixes are to be looked at. True if it is new. Said again, a
    /// phase lasted until now, and the other changes nothing.
    pub async fn state_about_artist(
        &self,
        member_id: i64,
        kind: StatementKind,
        artist: &str,
        artist_name: &str,
        now: DateTime<Utc>,
    ) -> Result<(MixStatement, bool), DbError> {
        let mut tx = self.begin_write().await?;
        let before: Option<(i64, String, String)> = sqlx::query_as(
            "SELECT id, artist_name, stated_at FROM mix_statement
             WHERE member_id = ? AND kind = ? AND artist = ?",
        )
        .bind(member_id)
        .bind(kind.as_str())
        .bind(artist)
        .fetch_optional(&mut *tx)
        .await?;
        if let (Some((id, name, stated_at)), StatementKind::NotArtist) = (&before, kind) {
            let known = MixStatement {
                id: *id,
                kind,
                artist: artist.to_owned(),
                artist_name: name.clone(),
                stated_at: parse_ts(stated_at)?,
            };
            return Ok((known, false));
        }
        let (id,): (i64,) = sqlx::query_as(
            "INSERT INTO mix_statement (member_id, kind, artist, artist_name, stated_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (member_id, kind, artist) DO UPDATE SET
                 artist_name = excluded.artist_name, stated_at = excluded.stated_at
             RETURNING id",
        )
        .bind(member_id)
        .bind(kind.as_str())
        .bind(artist)
        .bind(artist_name)
        .bind(ts(now))
        .fetch_one(&mut *tx)
        .await?;
        if kind == StatementKind::NotArtist {
            look_at_mixes(&mut tx, member_id, now).await?;
        }
        tx.commit().await?;
        let stated = MixStatement {
            id,
            kind,
            artist: artist.to_owned(),
            artist_name: artist_name.to_owned(),
            stated_at: now,
        };
        Ok((stated, before.is_none()))
    }

    /// Take a statement of the member back; which kind it was, or `None` if
    /// they have no such statement. After [`StatementKind::NotArtist`] their
    /// mixes are to be looked at.
    pub async fn take_back_statement(
        &self,
        member_id: i64,
        id: i64,
        now: DateTime<Utc>,
    ) -> Result<Option<StatementKind>, DbError> {
        let mut tx = self.begin_write().await?;
        let kind: Option<(String,)> = sqlx::query_as(
            "DELETE FROM mix_statement WHERE id = ? AND member_id = ?
                 AND kind IN ('not_artist', 'phase') RETURNING kind",
        )
        .bind(id)
        .bind(member_id)
        .fetch_optional(&mut *tx)
        .await?;
        let kind = kind.and_then(|(kind,)| StatementKind::parse(&kind));
        if kind == Some(StatementKind::NotArtist) {
            look_at_mixes(&mut tx, member_id, now).await?;
        }
        tx.commit().await?;
        Ok(kind)
    }

    /// The latest edition of any of the member's mixes that has this track,
    /// with its service. Also one no longer in their app: they may have had
    /// it open.
    pub async fn mix_edition_with(
        &self,
        member_id: i64,
        track: i64,
    ) -> Result<Option<(StoredEdition, i64)>, DbError> {
        let row: Option<(i64, i64)> = sqlx::query_as(
            "SELECT e.id, e.service_instance_id FROM mix_edition e JOIN mix m ON m.id = e.mix_id
             WHERE m.member_id = ? AND EXISTS (SELECT 1 FROM json_each(e.tracks) t
                 WHERE json_extract(t.value, '$.track') = ?)
             ORDER BY e.id DESC LIMIT 1",
        )
        .bind(member_id)
        .bind(track)
        .fetch_optional(&self.pool)
        .await?;
        let Some((id, service_id)) = row else {
            return Ok(None);
        };
        Ok(self
            .mix_edition(id)
            .await?
            .map(|edition| (edition, service_id)))
    }
}

#[cfg(test)]
#[path = "mix_statements_tests.rs"]
#[allow(clippy::unwrap_used)]
mod tests;
