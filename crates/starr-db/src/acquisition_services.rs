//! The services an admin runs for the wishlist: their names, keys, roles
//! and order, and what they say about themselves. What they get and report
//! is in [`crate::acquisition_interface`]; every change here gives out again
//! what nobody has any more.

use chrono::{DateTime, TimeDelta, Utc};
use starr_core::service_report::{Hello, SILENT_AFTER, SORTER_SILENT_AFTER};
use starr_core::turns::ServiceRole;

use crate::acquisition_interface::{give_out, resumed, sorter_removed};
use crate::services::name_conflict;
use crate::{Database, DbError, ts, unknown};

/// How old `last_used_at` may get before a use is written again.
const TOUCH_INTERVAL: TimeDelta = TimeDelta::minutes(1);

/// A service, without its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcquisitionService {
    pub id: i64,
    pub name: String,
    pub role: ServiceRole,
    pub created_at: DateTime<Utc>,
    pub key_created_at: DateTime<Utc>,
    /// To the minute; `None` until its first call.
    pub last_used_at: Option<DateTime<Utc>>,
    pub paused: bool,
    /// What it said about itself last; `None` until it does.
    pub hello: Option<Hello>,
    /// Albums it has, apart from those it is done with.
    pub orders: u32,
}

impl AcquisitionService {
    /// It has not called for [`SILENT_AFTER`], the sorter for
    /// [`SORTER_SILENT_AFTER`], or never since it got its key. The sorter has
    /// as long after `up_since`, when Starr started: before, it could not
    /// call.
    #[must_use]
    pub fn silent(&self, up_since: DateTime<Utc>, now: DateTime<Utc>) -> bool {
        let last = self.last_used_at.unwrap_or(self.key_created_at);
        match self.role {
            ServiceRole::Adapter => now - last >= SILENT_AFTER,
            ServiceRole::Sorter => now - last.max(up_since) >= SORTER_SILENT_AFTER,
        }
    }

    /// What it needs from the admin, if it said so.
    #[must_use]
    pub fn needs_attention(&self) -> Option<&Hello> {
        self.hello.as_ref().filter(|hello| hello.attention)
    }
}

#[derive(sqlx::FromRow)]
struct ServiceRow {
    id: i64,
    name: String,
    role: String,
    created_at: DateTime<Utc>,
    key_created_at: DateTime<Utc>,
    last_used_at: Option<DateTime<Utc>>,
    paused: bool,
    version: Option<String>,
    state: Option<String>,
    state_text: Option<String>,
    orders: u32,
}

/// Who calls with a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caller {
    pub id: i64,
    pub role: ServiceRole,
    pub paused: bool,
}

#[derive(sqlx::FromRow)]
struct CallerRow {
    id: i64,
    role: String,
    paused: bool,
    last_used_at: Option<DateTime<Utc>>,
}

fn role(raw: &str) -> Result<ServiceRole, DbError> {
    ServiceRole::parse(raw).ok_or_else(|| unknown("service role", raw))
}

const ATTENTION: &str = "attention";
const READY: &str = "ready";

/// What of a service to change; `None` leaves it.
#[derive(Debug, Clone, Copy, Default)]
pub struct ServiceChange<'a> {
    pub name: Option<&'a str>,
    pub paused: Option<bool>,
}

impl Database {
    /// The services in the admin's order, the sorter last.
    pub async fn acquisition_services(&self) -> Result<Vec<AcquisitionService>, DbError> {
        let rows: Vec<ServiceRow> = sqlx::query_as(
            "SELECT s.id, s.name, s.role, s.created_at, s.key_created_at, s.last_used_at,
                    s.paused_at IS NOT NULL AS paused, s.version, s.state, s.state_text,
                    (SELECT count(*) FROM acquisition_offer o
                     WHERE o.service_id = s.id
                       AND coalesce(o.status, '') <> iif(s.role = 'sorter', 'sorted', 'delivered'))
                        AS orders
             FROM acquisition_service s ORDER BY s.role = 'sorter', s.position, s.id",
        )
        .fetch_all(self.pool())
        .await?;
        crate::readable(rows.into_iter().map(|row| {
            Ok(AcquisitionService {
                role: role(&row.role)?,
                hello: row.state.map(|state| Hello {
                    version: row.version,
                    attention: state == ATTENTION,
                    text: row.state_text,
                }),
                id: row.id,
                name: row.name,
                created_at: row.created_at,
                key_created_at: row.key_created_at,
                last_used_at: row.last_used_at,
                paused: row.paused,
                orders: row.orders,
            })
        }))
    }

    /// Let a service in: an adapter at the end of the order, or the sorter.
    /// Its id. Refused when the name is taken
    /// ([`DbError::ServiceNameTaken`]) or there is a sorter
    /// ([`DbError::SorterTaken`]).
    pub async fn add_acquisition_service(
        &self,
        name: &str,
        role: ServiceRole,
        key_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<i64, DbError> {
        let mut tx = self.begin_write().await?;
        if role == ServiceRole::Sorter {
            let (taken,): (bool,) = sqlx::query_as(
                "SELECT EXISTS (SELECT 1 FROM acquisition_service WHERE role = 'sorter')",
            )
            .fetch_one(&mut *tx)
            .await?;
            if taken {
                return Err(DbError::SorterTaken);
            }
        }
        let (id,): (i64,) = sqlx::query_as(
            "INSERT INTO acquisition_service
                 (name, role, position, key_hash, created_at, key_created_at)
             VALUES (?1, ?2, (SELECT coalesce(max(position), 0) + 1 FROM acquisition_service),
                     ?3, ?4, ?4)
             RETURNING id",
        )
        .bind(name)
        .bind(role.as_str())
        .bind(key_hash)
        .bind(ts(now))
        .fetch_one(&mut *tx)
        .await
        .map_err(name_conflict)?;
        give_out(&mut tx, now).await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Give a service another key; the one before stops working. What it
    /// said about itself goes too: another program may use the new one.
    /// Its name, `None` if there is no such service.
    pub async fn replace_acquisition_key(
        &self,
        id: i64,
        key_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<Option<String>, DbError> {
        let row: Option<(String,)> = sqlx::query_as(
            "UPDATE acquisition_service SET key_hash = ?, key_created_at = ?,
                 last_used_at = NULL, version = NULL, state = NULL, state_text = NULL
             WHERE id = ? RETURNING name",
        )
        .bind(key_hash)
        .bind(ts(now))
        .bind(id)
        .fetch_optional(self.pool())
        .await?;
        Ok(row.map(|(name,)| name))
    }

    /// Rename, pause or resume a service. A paused one gets nothing new;
    /// what it did not begin goes to the next. Its name after that, `None`
    /// if there is no such service.
    pub async fn change_acquisition_service(
        &self,
        id: i64,
        change: ServiceChange<'_>,
        now: DateTime<Utc>,
    ) -> Result<Option<String>, DbError> {
        let mut tx = self.begin_write().await?;
        let row: Option<(String,)> = sqlx::query_as(
            "UPDATE acquisition_service SET name = coalesce(?1, name),
                 paused_at = CASE ?2 WHEN 1 THEN coalesce(paused_at, ?3)
                                     WHEN 0 THEN NULL ELSE paused_at END
             WHERE id = ?4 RETURNING name",
        )
        .bind(change.name)
        .bind(change.paused)
        .bind(ts(now))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(name_conflict)?;
        if change.paused == Some(false) {
            resumed(&mut tx, id).await?;
        }
        give_out(&mut tx, now).await?;
        tx.commit().await?;
        Ok(row.map(|(name,)| name))
    }

    /// Put the adapters in this order. False, and nothing changed, unless
    /// `ids` are exactly the adapters there are. What a service has it
    /// keeps.
    pub async fn order_acquisition_services(&self, ids: &[i64]) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let mut there: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM acquisition_service WHERE role = 'adapter'")
                .fetch_all(&mut *tx)
                .await?;
        let mut wanted = ids.to_vec();
        there.sort_unstable();
        wanted.sort_unstable();
        if there != wanted {
            return Ok(false);
        }
        for (position, id) in (1_i64..).zip(ids) {
            sqlx::query("UPDATE acquisition_service SET position = ? WHERE id = ?")
                .bind(position)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Remove a service: its key stops working, and what it had goes to the
    /// next. Its name, `None` if there is no such service.
    pub async fn remove_acquisition_service(
        &self,
        id: i64,
        now: DateTime<Utc>,
    ) -> Result<Option<String>, DbError> {
        let mut tx = self.begin_write().await?;
        sorter_removed(&mut tx, id, now).await?;
        let row: Option<(String,)> =
            sqlx::query_as("DELETE FROM acquisition_service WHERE id = ? RETURNING name")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        give_out(&mut tx, now).await?;
        tx.commit().await?;
        Ok(row.map(|(name,)| name))
    }

    /// Whose key this is, noting its use.
    pub async fn use_acquisition_key(
        &self,
        key_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<Option<Caller>, DbError> {
        let row: Option<CallerRow> = sqlx::query_as(
            "SELECT id, role, paused_at IS NOT NULL AS paused, last_used_at
             FROM acquisition_service WHERE key_hash = ?",
        )
        .bind(key_hash)
        .fetch_optional(self.pool())
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        // A role of a newer release: its key opens nothing here.
        let Some(role) = ServiceRole::parse(&row.role) else {
            return Ok(None);
        };
        if row.last_used_at.is_none_or(|at| at <= now - TOUCH_INTERVAL) {
            sqlx::query("UPDATE acquisition_service SET last_used_at = ? WHERE key_hash = ?")
                .bind(ts(now))
                .bind(key_hash)
                .execute(self.pool())
                .await?;
        }
        Ok(Some(Caller {
            id: row.id,
            role,
            paused: row.paused,
        }))
    }

    /// Keep what service `id` says about itself; its name.
    pub async fn acquisition_hello(
        &self,
        id: i64,
        hello: &Hello,
    ) -> Result<Option<String>, DbError> {
        let row: Option<(String,)> = sqlx::query_as(
            "UPDATE acquisition_service SET version = ?, state = ?, state_text = ?
             WHERE id = ? RETURNING name",
        )
        .bind(hello.version.as_deref())
        .bind(if hello.attention { ATTENTION } else { READY })
        .bind(hello.text.as_deref())
        .bind(id)
        .fetch_optional(self.pool())
        .await?;
        Ok(row.map(|(name,)| name))
    }
}
