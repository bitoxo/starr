//! Request quotas: the category default, the member's override on their
//! entitlement, and the member's usage in the rolling window. The rules
//! (what counts, which quota applies) come from `starr_core::quotas`.
//!
//! Stored as `category.quota_limit`/`quota_days` (both NULL = unlimited) and
//! `entitlement.quota_limit`/`quota_days`/`quota_unlimited` (limit and days
//! NULL with `quota_unlimited = 0` = inherit the default; `quota_unlimited =
//! 1` = unlimited; limit and days set = the member's own quota).

use chrono::{DateTime, Utc};
use sqlx::SqliteConnection;
use starr_core::members::Category;
use starr_core::quotas::{self as rules, Quota, QuotaOverride};
use starr_core::requests::Decision;

use crate::{Database, DbError, parse_ts, ts};

/// A member's usage of their quota in one category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotaUsage {
    /// The quota that applies; `None` = unlimited.
    pub quota: Option<Quota>,
    /// Counted units in the window ending now (0 without a quota).
    pub used: usize,
    /// When one more unit fits again; `None` while one fits now.
    pub next_free_at: Option<DateTime<Utc>>,
}

fn stored_quota(limit: Option<i64>, days: Option<i64>) -> Result<Option<Quota>, DbError> {
    match (limit, days) {
        (None, None) => Ok(None),
        (Some(limit), Some(days)) => Quota::new(limit, days)
            .map(Some)
            .ok_or_else(|| DbError::InvalidData(format!("invalid quota {limit}/{days}"))),
        _ => Err(DbError::InvalidData("half a quota".to_owned())),
    }
}

/// The category's default quota.
async fn category_quota_in(
    conn: &mut SqliteConnection,
    category: Category,
) -> Result<Option<Quota>, DbError> {
    let row: Option<(Option<i64>, Option<i64>)> =
        sqlx::query_as("SELECT quota_limit, quota_days FROM category WHERE name = ?")
            .bind(category.as_str())
            .fetch_optional(&mut *conn)
            .await?;
    row.map_or(Ok(None), |(limit, days)| stored_quota(limit, days))
}

/// The member's own setting for the category (inherit without an
/// entitlement row).
async fn member_quota_in(
    conn: &mut SqliteConnection,
    member_id: i64,
    category: Category,
) -> Result<QuotaOverride, DbError> {
    let row: Option<(Option<i64>, Option<i64>, bool)> = sqlx::query_as(
        "SELECT quota_limit, quota_days, quota_unlimited FROM entitlement
         WHERE member_id = ? AND category = ? AND service_instance_id IS NULL",
    )
    .bind(member_id)
    .bind(category.as_str())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((limit, days, unlimited)) = row else {
        return Ok(QuotaOverride::Inherit);
    };
    if unlimited {
        return Ok(QuotaOverride::Unlimited);
    }
    Ok(stored_quota(limit, days)?.map_or(QuotaOverride::Inherit, QuotaOverride::Limited))
}

/// The quota that applies to the member in the category.
pub(crate) async fn effective_quota(
    conn: &mut SqliteConnection,
    member_id: i64,
    category: Category,
) -> Result<Option<Quota>, DbError> {
    let member = member_quota_in(conn, member_id, category).await?;
    let default = category_quota_in(conn, category).await?;
    Ok(rules::effective_quota(member, default))
}

/// When each of the member's counted units in the category was requested,
/// oldest first, for requests created after `since`.
pub(crate) async fn counted_since(
    conn: &mut SqliteConnection,
    member_id: i64,
    category: Category,
    since: DateTime<Utc>,
) -> Result<Vec<DateTime<Utc>>, DbError> {
    let rows: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT r.created_at, i.decision, i.attached FROM request_item i
         JOIN request r ON r.id = i.request_id
         WHERE r.member_id = ?1 AND i.member_id = ?1 AND r.category = ?2 AND r.created_at > ?3
         ORDER BY r.created_at, i.id",
    )
    .bind(member_id)
    .bind(category.as_str())
    .bind(ts(since))
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter()
        // A decision a newer release added is not counted.
        .filter(|(_, decision, attached)| {
            Decision::parse(decision).is_some_and(|d| rules::counts(d, *attached))
        })
        .map(|(at, _, _)| parse_ts(&at))
        .collect()
}

/// How many counted units of the member are in the window of `quota`
/// ending at `now`; 0 without a quota.
pub(crate) async fn used(
    conn: &mut SqliteConnection,
    member_id: i64,
    category: Category,
    quota: Option<Quota>,
    now: DateTime<Utc>,
) -> Result<usize, DbError> {
    Ok(match quota {
        Some(q) => counted_since(conn, member_id, category, q.window_start(now))
            .await?
            .len(),
        None => 0,
    })
}

impl Database {
    /// The category's default quota; `None` = unlimited.
    pub async fn category_quota(&self, category: Category) -> Result<Option<Quota>, DbError> {
        let mut conn = self.pool().acquire().await?;
        category_quota_in(&mut conn, category).await
    }

    /// Set the category's default quota; `None` = unlimited. The
    /// category's `updated_at` is left alone: it tells when it was last
    /// switched on or off, which the operator statement is checked against.
    pub async fn set_category_quota(
        &self,
        category: Category,
        quota: Option<Quota>,
    ) -> Result<(), DbError> {
        sqlx::query("UPDATE category SET quota_limit = ?, quota_days = ? WHERE name = ?")
            .bind(quota.map(|q| i64::from(q.limit())))
            .bind(quota.map(|q| i64::from(q.days())))
            .bind(category.as_str())
            .execute(self.pool())
            .await?;
        Ok(())
    }

    /// The member's own quota setting for the category.
    pub async fn member_quota(
        &self,
        member_id: i64,
        category: Category,
    ) -> Result<QuotaOverride, DbError> {
        let mut conn = self.pool().acquire().await?;
        member_quota_in(&mut conn, member_id, category).await
    }

    /// Set the member's own quota setting for the category. A member
    /// without an entitlement row for it gets the default one (off,
    /// approval) carrying the setting. `updated_at` is left alone: it
    /// tells since when the entitlement is switched on. `false` (nothing
    /// written) for an unknown member and one who is retired or a
    /// tombstone.
    pub async fn set_member_quota(
        &self,
        member_id: i64,
        category: Category,
        setting: QuotaOverride,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let (limit, days, unlimited) = match setting {
            QuotaOverride::Inherit => (None, None, false),
            QuotaOverride::Unlimited => (None, None, true),
            QuotaOverride::Limited(q) => {
                (Some(i64::from(q.limit())), Some(i64::from(q.days())), false)
            }
        };
        let mut tx = self.begin_write().await?;
        let present: Option<(i64,)> = sqlx::query_as(
            "SELECT id FROM member WHERE id = ? AND status IN ('active', 'suspended')",
        )
        .bind(member_id)
        .fetch_optional(&mut *tx)
        .await?;
        if present.is_none() {
            tx.rollback().await?;
            return Ok(false);
        }
        let updated = sqlx::query(
            "UPDATE entitlement SET quota_limit = ?, quota_days = ?, quota_unlimited = ?
             WHERE member_id = ? AND category = ? AND service_instance_id IS NULL",
        )
        .bind(limit)
        .bind(days)
        .bind(unlimited)
        .bind(member_id)
        .bind(category.as_str())
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if updated == 0 {
            sqlx::query(
                "INSERT INTO entitlement (member_id, category, updated_at, quota_limit,
                     quota_days, quota_unlimited)
                 VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(member_id)
            .bind(category.as_str())
            .bind(ts(now))
            .bind(limit)
            .bind(days)
            .bind(unlimited)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// The member's usage of the quota that applies to them in the
    /// category, in the window ending at `now`.
    pub async fn quota_usage(
        &self,
        member_id: i64,
        category: Category,
        now: DateTime<Utc>,
    ) -> Result<QuotaUsage, DbError> {
        let mut conn = self.pool().acquire().await?;
        let quota = effective_quota(&mut conn, member_id, category).await?;
        let Some(q) = quota else {
            return Ok(QuotaUsage {
                quota,
                used: 0,
                next_free_at: None,
            });
        };
        let counted = counted_since(&mut conn, member_id, category, q.window_start(now)).await?;
        Ok(QuotaUsage {
            quota,
            used: counted.len(),
            next_free_at: rules::next_free_at(&counted, q),
        })
    }
}

#[cfg(test)]
#[path = "quotas_tests.rs"]
mod tests;
