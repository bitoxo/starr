//! Editions of mixes a member wants to keep: each becomes a playlist of its
//! own, written once by `playlists.write` and never touched again.
//!
//! They are no mixes: nothing here is renewed, let go of or removed, and what
//! happens to the mix ([`crate::mixes`]) does not reach them. No deletion of a
//! row deletes a playlist. Errors, logs and `Debug` output never carry a
//! title, a track or a member.

use chrono::{DateTime, Utc};
use sqlx::SqliteConnection;

use crate::mixes::{ACCOUNT_UNLISTED, HELD_FOR, MixAccount, StoredEdition, TargetOwner};
use crate::{Database, DbError, parse_ts, ts};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeptState {
    /// The playlist is to be made.
    Waiting,
    /// It is there, and Starr is done with it.
    Kept,
    /// It could not be made. The member may ask again.
    Failed,
}

impl KeptState {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Kept => "kept",
            Self::Failed => "failed",
        }
    }

    /// One a newer release added is nothing to write.
    fn parse(state: &str) -> Self {
        match state {
            "waiting" => Self::Waiting,
            "failed" => Self::Failed,
            _ => Self::Kept,
        }
    }
}

/// An edition to keep, as the member sees it.
#[derive(Clone, Copy)]
pub struct NewKept<'a> {
    pub family: &'a str,
    pub account: &'a MixAccount,
    pub built_at: DateTime<Utc>,
    /// Of the playlist.
    pub name: &'a str,
    /// Code of the language `name` is in; the cover speaks it too.
    pub language: &'a str,
    pub seed: u64,
    /// JSON, as in the edition.
    pub about: &'a str,
    /// `track.id`s, in order.
    pub tracks: &'a [i64],
}

/// How a kept edition stands, for the member.
#[derive(Clone, PartialEq, Eq)]
pub struct KeptView {
    pub family: String,
    pub service_id: i64,
    pub owner_id: String,
    pub built_at: DateTime<Utc>,
    pub name: String,
    pub state: KeptState,
    /// Error code of the last attempt; `None` if it went well.
    pub trouble: Option<String>,
}

/// One that `playlists.write` is at.
#[derive(Clone, PartialEq, Eq)]
pub struct KeptMix {
    pub id: i64,
    pub member_id: i64,
    pub service_id: i64,
    pub owner_id: String,
    pub name: String,
    pub language: String,
    pub seed: u64,
    /// JSON.
    pub about: String,
    /// `track.id`s, in order.
    pub tracks: Vec<i64>,

    pub state: KeptState,
    /// `None`: Starr did not begin to make it.
    pub namesakes: Option<Vec<String>>,
    pub playlist_id: Option<String>,
    pub failures: u32,
    pub trouble: Option<String>,

    /// Proves that this run holds it.
    busy_until: String,
}

macro_rules! nameless_debug {
    ($($type:ty),+) => {$(
        impl std::fmt::Debug for $type {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($type), "(..)"))
            }
        }
    )+};
}
nameless_debug!(NewKept<'_>, KeptView, KeptMix);

/// Whether one is to be gone on with now (`?1`), as for the playlists of
/// mixes: its time has come, or it waited for a pause that is over.
macro_rules! due {
    () => {
        "(busy_until IS NULL OR busy_until <= ?1)
         AND (check_after <= ?1 OR (trouble = 'paused' AND check_after IS NOT NULL AND EXISTS (
             SELECT 1 FROM service_instance s
             WHERE s.id = kept_mix.service_instance_id AND s.writes_paused_at IS NULL)))"
    };
}

const CLAIM: &str = concat!(
    "UPDATE kept_mix SET busy_until = ?2, trouble = nullif(trouble, 'paused'),
         check_after = min(check_after, ?1) WHERE id = (
         SELECT id FROM kept_mix WHERE ",
    due!(),
    " AND service_instance_id NOT IN (SELECT value FROM json_each(?3))
         ORDER BY check_after, id LIMIT 1)
     RETURNING id, member_id, service_instance_id, owner_id, name, language, seed, about, tracks,
         state, namesakes, playlist_id, failures, trouble, busy_until"
);

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    member_id: i64,
    service_instance_id: i64,
    owner_id: String,
    name: String,
    language: String,
    seed: i64,
    about: String,
    tracks: String,
    state: String,
    namesakes: Option<String>,
    playlist_id: Option<String>,
    failures: u32,
    trouble: Option<String>,
    busy_until: String,
}

impl TryFrom<Row> for KeptMix {
    type Error = DbError;

    fn try_from(row: Row) -> Result<Self, DbError> {
        let ids = |json: Option<String>| json.map(|json| serde_json::from_str(&json)).transpose();
        Ok(Self {
            id: row.id,
            member_id: row.member_id,
            service_id: row.service_instance_id,
            owner_id: row.owner_id,
            name: row.name,
            language: row.language,
            seed: row.seed.cast_unsigned(),
            about: row.about,
            tracks: serde_json::from_str(&row.tracks)?,
            state: KeptState::parse(&row.state),
            namesakes: ids(row.namesakes)?,
            playlist_id: row.playlist_id,
            failures: row.failures,
            trouble: row.trouble,
            busy_until: row.busy_until,
        })
    }
}

/// An admin gave the member another account on a service, or none
/// ([`crate::mixes`] has the same for mixes). What waits to be written into
/// the one that `left` is dropped, unless that is the account that `came`,
/// under a new ID after an update of the server: then all goes along.
pub(crate) async fn account_changed(
    conn: &mut SqliteConnection,
    member_id: i64,
    service_id: i64,
    left: Option<&str>,
    came: Option<&str>,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    let Some(left) = left.filter(|left| came != Some(*left)) else {
        return Ok(());
    };
    if let Some(came) = came
        && !crate::remote_accounts::is_listed(conn, service_id, left).await?
    {
        sqlx::query(
            "UPDATE OR IGNORE kept_mix SET owner_id = ?4, trouble = NULL, busy_until = NULL,
                 check_after = iif(state = 'waiting', ?5, check_after)
             WHERE member_id = ?1 AND service_instance_id = ?2 AND owner_id = ?3",
        )
        .bind(member_id)
        .bind(service_id)
        .bind(left)
        .bind(came)
        .bind(ts(now))
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query(
        "DELETE FROM kept_mix WHERE member_id = ? AND service_instance_id = ? AND owner_id = ?
             AND state IN ('waiting', 'failed')",
    )
    .bind(member_id)
    .bind(service_id)
    .bind(left)
    .execute(conn)
    .await?;
    Ok(())
}

/// The member's plays are deleted, and so is what Starr knows of the editions
/// they kept, those still to be written included. The playlists that are
/// there stay: what is left to do for the member's mixes, their removal, knows
/// them as playlists that were there before. A run that is at one of the mixes
/// starts over: it would write down what it knew.
pub(crate) async fn forget(conn: &mut SqliteConnection, member_id: i64) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE mix_target SET busy_until = NULL, namesakes = (
             SELECT json_group_array(id) FROM (
                 SELECT value AS id FROM json_each(coalesce(mix_target.namesakes, '[]'))
                 UNION
                 SELECT playlist_id FROM kept_mix k
                 WHERE k.member_id = ?1 AND k.playlist_id IS NOT NULL
                   AND k.service_instance_id = mix_target.service_instance_id))
         WHERE member_id = ?1
           AND service_instance_id IN (SELECT service_instance_id FROM kept_mix
                                       WHERE member_id = ?1 AND playlist_id IS NOT NULL)",
    )
    .bind(member_id)
    .execute(&mut *conn)
    .await?;
    sqlx::query("DELETE FROM kept_mix WHERE member_id = ?")
        .bind(member_id)
        .execute(conn)
        .await?;
    Ok(())
}

impl Database {
    /// Keep an edition; false if that was asked before. One that failed is
    /// tried again, with the tracks as they are chosen now.
    pub async fn keep_mix(
        &self,
        member_id: i64,
        new: NewKept<'_>,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let kept = sqlx::query(
            "INSERT INTO kept_mix (member_id, family, service_instance_id, owner_id, built_at,
                 name, language, seed, about, tracks, check_after)
             SELECT ?1, ?2, id, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11 FROM service_instance WHERE id = ?3
             ON CONFLICT (member_id, family, service_instance_id, owner_id, built_at)
             DO UPDATE SET state = 'waiting', failures = 0, trouble = NULL,
                 tracks = excluded.tracks,
                 check_after = excluded.check_after
             WHERE state = 'failed'",
        )
        .bind(member_id)
        .bind(new.family)
        .bind(new.account.service_id)
        .bind(&new.account.owner_id)
        .bind(ts(new.built_at))
        .bind(new.name)
        .bind(new.language)
        // The same 64 bits: SQLite knows no unsigned ones.
        .bind(new.seed.cast_signed())
        .bind(new.about)
        .bind(serde_json::to_string(new.tracks)?)
        .bind(ts(now))
        .execute(&self.pool)
        .await?;
        Ok(kept.rows_affected() == 1)
    }

    /// The editions the member kept, or wants to.
    pub async fn kept_mixes(&self, member_id: i64) -> Result<Vec<KeptView>, DbError> {
        type Row = (String, i64, String, String, String, String, Option<String>);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT family, service_instance_id, owner_id, built_at, name, state, trouble
             FROM kept_mix WHERE member_id = ? ORDER BY id",
        )
        .bind(member_id)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(
                |(family, service_id, owner_id, built_at, name, state, trouble)| {
                    Ok(KeptView {
                        family,
                        service_id,
                        owner_id,
                        built_at: parse_ts(&built_at)?,
                        name,
                        state: KeptState::parse(&state),
                        trouble,
                    })
                },
            )
            .collect()
    }

    /// The member's edition of a mix that was built then, with its service: as
    /// it is by now, if it lost tracks since. Also one another has taken the
    /// place of: they may have it open.
    pub async fn mix_edition_built_at(
        &self,
        member_id: i64,
        family: &str,
        built_at: DateTime<Utc>,
    ) -> Result<Option<(StoredEdition, i64)>, DbError> {
        let row: Option<(i64, i64)> = sqlx::query_as(
            "SELECT e.id, e.service_instance_id FROM mix_edition e JOIN mix m ON m.id = e.mix_id
             WHERE m.member_id = ? AND m.family = ? AND e.built_at = ?
             ORDER BY e.id DESC LIMIT 1",
        )
        .bind(member_id)
        .bind(family)
        .bind(ts(built_at))
        .fetch_optional(&self.pool)
        .await?;
        let Some((id, service_id)) = row else {
            return Ok(None);
        };
        let edition = self.mix_edition(id).await?;
        Ok(edition.map(|edition| (edition, service_id)))
    }

    // What `playlists.write` needs.

    pub(crate) async fn has_due_kept_mixes(&self, now: DateTime<Utc>) -> Result<bool, DbError> {
        let (found,): (bool,) = sqlx::query_as(concat!(
            "SELECT EXISTS (SELECT 1 FROM kept_mix WHERE ",
            due!(),
            ")"
        ))
        .bind(ts(now))
        .fetch_one(&self.pool)
        .await?;
        Ok(found)
    }

    /// How many are still to be made on a service.
    pub(crate) async fn kept_mixes_to_write(&self, service_id: i64) -> Result<i64, DbError> {
        let (open,): (i64,) = sqlx::query_as(
            "SELECT count(*) FROM kept_mix k JOIN member m ON m.id = k.member_id
             WHERE k.service_instance_id = ? AND k.state = 'waiting' AND m.status = 'active'",
        )
        .bind(service_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(open)
    }

    /// Take the next one that is due, on none of the services `except`. Until
    /// it is saved for good, or for ten minutes, nobody else gets it.
    pub async fn claim_kept_mix(
        &self,
        except: &[i64],
        now: DateTime<Utc>,
    ) -> Result<Option<KeptMix>, DbError> {
        let row: Option<Row> = sqlx::query_as(CLAIM)
            .bind(ts(now))
            .bind(ts(now + HELD_FOR))
            .bind(serde_json::to_string(except)?)
            .fetch_optional(&self.pool)
            .await?;
        row.map(TryInto::try_into).transpose()
    }

    async fn store_kept(
        &self,
        kept: &KeptMix,
        finished: bool,
        next: Option<DateTime<Utc>>,
    ) -> Result<bool, DbError> {
        let namesakes = kept.namesakes.as_ref().map(serde_json::to_string);
        // The server has it: Starr does not need the tracks any more.
        let saved = sqlx::query(
            "UPDATE kept_mix SET state = ?3, namesakes = ?4, playlist_id = ?5,
                 failures = ?6, trouble = ?7, tracks = iif(?3 = 'kept', '[]', tracks),
                 check_after = iif(?8, ?9, check_after), busy_until = iif(?8, NULL, busy_until)
             WHERE id = ?1 AND busy_until = ?2",
        )
        .bind(kept.id)
        .bind(&kept.busy_until)
        .bind(kept.state.as_str())
        .bind(namesakes.transpose()?)
        .bind(&kept.playlist_id)
        .bind(kept.failures)
        .bind(&kept.trouble)
        .bind(finished)
        .bind(next.map(ts))
        .execute(&self.pool)
        .await?;
        Ok(saved.rows_affected() == 1)
    }

    /// Record how it stands, and go on. False if this run does not hold it
    /// any more; it must not write to the server then.
    pub async fn save_kept_mix(&self, kept: &KeptMix) -> Result<bool, DbError> {
        self.store_kept(kept, false, None).await
    }

    /// Record how it stands and go on at `next`; `None`: nothing is left to
    /// do.
    pub async fn finish_kept_mix(
        &self,
        kept: &KeptMix,
        next: Option<DateTime<Utc>>,
    ) -> Result<bool, DbError> {
        self.store_kept(kept, true, next).await
    }

    /// It is not to be written any more.
    pub async fn drop_kept_mix(&self, kept: &KeptMix) -> Result<(), DbError> {
        sqlx::query("DELETE FROM kept_mix WHERE id = ? AND busy_until = ?")
            .bind(kept.id)
            .bind(&kept.busy_until)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The playlists of kept editions on a service, but for that of the row
    /// `except`.
    pub async fn kept_playlists(
        &self,
        service_id: i64,
        except: Option<i64>,
    ) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT playlist_id FROM kept_mix
             WHERE service_instance_id = ? AND id IS NOT ? AND playlist_id IS NOT NULL",
        )
        .bind(service_id)
        .bind(except)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    /// Whether another edition of the same name is still to be made in the
    /// account, and Starr began with it.
    pub async fn has_kept_twin(&self, kept: &KeptMix) -> Result<bool, DbError> {
        let (found,): (bool,) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM kept_mix
             WHERE id <> ? AND service_instance_id = ? AND owner_id = ? AND name = ?
               AND state IN ('waiting', 'failed') AND namesakes IS NOT NULL)",
        )
        .bind(kept.id)
        .bind(kept.service_id)
        .bind(&kept.owner_id)
        .bind(&kept.name)
        .fetch_one(&self.pool)
        .await?;
        Ok(found)
    }

    /// Whose its account is.
    pub async fn kept_mix_owner(&self, kept: &KeptMix) -> Result<TargetOwner, DbError> {
        self.playlist_owner(Some(kept.member_id), kept.service_id, &kept.owner_id)
            .await
    }
}

/// A service does not take anything at the moment: what is due there waits
/// until `next`. How many.
pub(crate) async fn postpone(
    db: &Database,
    service_id: i64,
    code: &str,
    now: DateTime<Utc>,
    next: DateTime<Utc>,
) -> Result<u64, DbError> {
    let postponed = sqlx::query(concat!(
        "UPDATE kept_mix SET trouble = ?3, check_after = ?4 WHERE service_instance_id = ?2 AND ",
        due!()
    ))
    .bind(ts(now))
    .bind(service_id)
    .bind(code)
    .bind(ts(next))
    .execute(&db.pool)
    .await?;
    Ok(postponed.rows_affected())
}

/// The accounts of a service were listed: what waited for one is due.
pub(crate) async fn accounts_listed(
    db: &Database,
    service_id: i64,
    at: DateTime<Utc>,
) -> Result<u64, DbError> {
    let due = sqlx::query(
        "UPDATE kept_mix SET check_after = ?2
         WHERE service_instance_id = ?1 AND trouble = ?3 AND check_after > ?2",
    )
    .bind(service_id)
    .bind(ts(at))
    .bind(ACCOUNT_UNLISTED)
    .execute(&db.pool)
    .await?;
    Ok(due.rows_affected())
}

#[cfg(test)]
#[path = "kept_mixes_tests.rs"]
#[allow(clippy::unwrap_used)]
mod tests;
