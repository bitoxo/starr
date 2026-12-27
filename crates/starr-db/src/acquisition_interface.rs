//! What a service the admin runs gets to know of the wishlist, and what it
//! reports back: the key it signs in with, the albums it is told about, and
//! its last report on each.
//!
//! The list is compared with what the service was told whenever it asks
//! ([`Database::wanted_albums`]), not wherever an album gets on or off the
//! wishlist. Positions are given out in that one write transaction, so
//! whoever continues from the last one misses nothing.

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use sqlx::SqliteConnection;
use starr_core::catalog::{DatePrecision, ReleaseType, SecondaryType};
use starr_core::service_report::{REPORT_LIFETIME, ReportStatus, ServiceReport};
use uuid::Uuid;

use crate::requests::mbid;
use crate::{Database, DbError, ts};

/// Albums in one answer.
pub const PAGE_SIZE: u32 = 100;

/// How old `last_used_at` may get before a use is written again.
const TOUCH_INTERVAL: TimeDelta = TimeDelta::minutes(1);

/// The key of the interface, without the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct KeyInfo {
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
}

/// An album of the wishlist as the service sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WantedAlbum {
    /// Starr's order: its acquisition.
    pub id: i64,
    pub release_group: Option<Uuid>,
    pub artist: String,
    pub title: String,
    pub primary_type: Option<ReleaseType>,
    pub secondary_types: Vec<SecondaryType>,
    pub release_date: Option<NaiveDate>,
    pub date_precision: DatePrecision,
    /// The most tracks a music server has of it already.
    pub tracks_on_server: u32,
}

/// Up to [`PAGE_SIZE`] albums.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WantedPage {
    pub albums: Vec<WantedAlbum>,
    /// Where to continue.
    pub next: i64,
    /// There are more right now.
    pub more: bool,
}

/// Where an order stands, whatever was reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderState {
    /// Wanted: the report was taken.
    Open,
    /// The music server has the album, or an admin said so.
    Arrived,
    /// Nobody wants it any more, or it went to another source.
    Withdrawn,
}

#[derive(sqlx::FromRow)]
struct WantedRow {
    seq: i64,
    id: i64,
    release_group: Option<String>,
    artist: String,
    title: String,
    primary_type: Option<String>,
    secondary_types: Option<String>,
    release_date: Option<String>,
    date_precision: Option<String>,
    tracks_on_server: u32,
}

/// SQL: the acquisitions the service is told about.
macro_rules! wanted_ids {
    () => {
        concat!(
            "(SELECT a.id FROM acquisition a
              JOIN service_instance s ON s.id = a.service_instance_id
              WHERE a.category = 'music' AND ",
            on_the_list!(),
            ")"
        )
    };
}

/// The last report on an acquisition, read along with it
/// (`report_columns!`).
#[derive(sqlx::FromRow)]
pub(crate) struct ReportRow {
    report_status: Option<String>,
    report_progress: Option<f64>,
    report_text: Option<String>,
    reported_at: Option<DateTime<Utc>>,
}

impl ReportRow {
    /// `None` without a report, or with a status of a newer release.
    pub(crate) fn read(self) -> Option<ServiceReport> {
        Some(ServiceReport {
            status: ReportStatus::parse(&self.report_status?)?,
            progress: self.report_progress,
            text: self.report_text,
            at: self.reported_at?,
        })
    }
}

impl Database {
    /// Let a service in with a new key; an earlier one stops working.
    /// Whether there was one.
    pub async fn set_acquisition_key(
        &self,
        key_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let replaced = sqlx::query("DELETE FROM acquisition_key")
            .execute(&mut *tx)
            .await?
            .rows_affected()
            > 0;
        sqlx::query("INSERT INTO acquisition_key (id, key_hash, created_at) VALUES (1, ?, ?)")
            .bind(key_hash)
            .bind(ts(now))
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(replaced)
    }

    /// Revoke the key. False if there was none.
    pub async fn delete_acquisition_key(&self) -> Result<bool, DbError> {
        let result = sqlx::query("DELETE FROM acquisition_key")
            .execute(self.pool())
            .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn acquisition_key(&self) -> Result<Option<KeyInfo>, DbError> {
        Ok(
            sqlx::query_as("SELECT created_at, last_used_at FROM acquisition_key")
                .fetch_optional(self.pool())
                .await?,
        )
    }

    /// Whether this is the key, noting its use.
    pub async fn use_acquisition_key(
        &self,
        key_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let key: Option<KeyInfo> = sqlx::query_as(
            "SELECT created_at, last_used_at FROM acquisition_key WHERE key_hash = ?",
        )
        .bind(key_hash)
        .fetch_optional(self.pool())
        .await?;
        let Some(key) = key else {
            return Ok(false);
        };
        if key.last_used_at.is_none_or(|at| at <= now - TOUCH_INTERVAL) {
            sqlx::query("UPDATE acquisition_key SET last_used_at = ? WHERE key_hash = ?")
                .bind(ts(now))
                .bind(key_hash)
                .execute(self.pool())
                .await?;
        }
        Ok(true)
    }

    /// The albums on the wishlist that came on it after position `since`
    /// (0: all), and those whose last report is [`REPORT_LIFETIME`] old, in
    /// the order they were told. A position that was never given out (from
    /// before a backup was restored) counts as 0.
    pub async fn wanted_albums(
        &self,
        since: i64,
        now: DateTime<Utc>,
    ) -> Result<WantedPage, DbError> {
        let mut tx = self.begin_write().await?;
        update_offers(&mut tx, now).await?;
        let (last,): (i64,) = sqlx::query_as(
            "SELECT coalesce(max(seq), 0) FROM sqlite_sequence WHERE name = 'acquisition_offer'",
        )
        .fetch_one(&mut *tx)
        .await?;
        let since = if since > last { 0 } else { since };
        let mut rows: Vec<WantedRow> = sqlx::query_as(concat!(
            "SELECT o.seq, a.id, ",
            mb_release_group_key!("c.id"),
            " AS release_group, coalesce(p.title, c.title) AS artist, c.title,
                    json_extract(c.metadata, '$.primaryType') AS primary_type,
                    json_extract(c.metadata, '$.secondaryTypes') AS secondary_types,
                    json_extract(c.metadata, '$.releaseDate') AS release_date,
                    json_extract(c.metadata, '$.datePrecision') AS date_precision, ",
            tracks_there!("c.id"),
            " AS tracks_on_server
             FROM acquisition_offer o
             JOIN acquisition a ON a.id = o.acquisition_id
             JOIN catalog_item c ON c.id = a.catalog_item_id
             LEFT JOIN catalog_item p ON p.id = c.parent_id
             WHERE o.seq > ? ORDER BY o.seq LIMIT ?"
        ))
        .bind(since)
        .bind(PAGE_SIZE + 1)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        let page = PAGE_SIZE as usize;
        let more = rows.len() > page;
        rows.truncate(page);
        Ok(WantedPage {
            next: rows.last().map_or(since, |r| r.seq),
            more,
            albums: rows.into_iter().map(wanted_album).collect(),
        })
    }

    /// Take a report on order `id`. Nothing but the report, and since when
    /// the files are in place, is stored, and only while the album is wanted.
    /// `None` for anything that never stood on the wishlist.
    pub async fn report_on_order(
        &self,
        id: i64,
        report: &ServiceReport,
    ) -> Result<Option<OrderState>, DbError> {
        let mut tx = self.begin_write().await?;
        let row: Option<(bool, bool)> = sqlx::query_as(concat!(
            "SELECT a.state = 'available', ",
            on_the_list!(),
            " FROM acquisition a JOIN service_instance s ON s.id = a.service_instance_id
              WHERE a.id = ? AND s.adapter_type = 'wishlist' AND a.category = 'music'"
        ))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((arrived, listed)) = row else {
            return Ok(None);
        };
        if listed {
            sqlx::query(
                "INSERT INTO acquisition_offer
                     (acquisition_id, status, progress, message, reported_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (acquisition_id) DO UPDATE SET
                     status = excluded.status, progress = excluded.progress,
                     message = excluded.message, reported_at = excluded.reported_at",
            )
            .bind(id)
            .bind(report.status.as_str())
            .bind(report.progress)
            .bind(report.text.as_deref())
            .bind(ts(report.at))
            .execute(&mut *tx)
            .await?;
            record_delivery(&mut tx, id, report).await?;
        } else {
            // Told so now: wanted again, it is offered anew.
            sqlx::query("DELETE FROM acquisition_offer WHERE acquisition_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(Some(match (arrived, listed) {
            (true, _) => OrderState::Arrived,
            (false, true) => OrderState::Open,
            (false, false) => OrderState::Withdrawn,
        }))
    }
}

impl Database {
    /// Whether the service delivered an album after `since` that still
    /// stands on the wishlist.
    pub async fn delivered_since(&self, since: DateTime<Utc>) -> Result<bool, DbError> {
        let (any,): (bool,) = sqlx::query_as(concat!(
            "SELECT EXISTS (SELECT 1 FROM acquisition a
                 JOIN service_instance s ON s.id = a.service_instance_id
                 WHERE ",
            on_the_list!(),
            " AND ",
            delivered_at!(),
            " > ?)"
        ))
        .bind(ts(since))
        .fetch_one(self.pool())
        .await?;
        Ok(any)
    }
}

/// Keep since when the files of order `id` are in place: from the first
/// time the service said so, until it begins anew.
async fn record_delivery(
    conn: &mut SqliteConnection,
    id: i64,
    report: &ServiceReport,
) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM acquisition_delivery WHERE acquisition_id = ?1
             AND (?2 OR delivered_at < (SELECT submitted_at FROM acquisition WHERE id = ?1))",
    )
    .bind(id)
    .bind(report.status.starts_over())
    .execute(&mut *conn)
    .await?;
    if report.status == ReportStatus::Delivered {
        sqlx::query(
            "INSERT INTO acquisition_delivery (acquisition_id, delivered_at) VALUES (?, ?)
             ON CONFLICT (acquisition_id) DO NOTHING",
        )
        .bind(id)
        .bind(ts(report.at))
        .execute(conn)
        .await?;
    }
    Ok(())
}

/// Bring what the service is told in line with the wishlist: albums that
/// left it and reports without news go, and whatever stands on it without
/// a position gets the next one.
async fn update_offers(conn: &mut SqliteConnection, now: DateTime<Utc>) -> Result<(), DbError> {
    sqlx::query(concat!(
        "DELETE FROM acquisition_offer WHERE reported_at <= ? OR acquisition_id NOT IN ",
        wanted_ids!()
    ))
    .bind(ts(now - REPORT_LIFETIME))
    .execute(&mut *conn)
    .await?;
    sqlx::query(concat!(
        "DELETE FROM acquisition_delivery WHERE acquisition_id NOT IN ",
        wanted_ids!()
    ))
    .execute(&mut *conn)
    .await?;
    sqlx::query(concat!(
        "INSERT INTO acquisition_offer (acquisition_id)
         SELECT a.id FROM acquisition a
         JOIN service_instance s ON s.id = a.service_instance_id
         WHERE a.category = 'music' AND ",
        on_the_list!(),
        " AND a.id NOT IN (SELECT acquisition_id FROM acquisition_offer)
         ORDER BY a.id"
    ))
    .execute(conn)
    .await?;
    Ok(())
}

fn wanted_album(row: WantedRow) -> WantedAlbum {
    WantedAlbum {
        id: row.id,
        release_group: mbid(row.release_group.as_deref()),
        artist: row.artist,
        title: row.title,
        // A type a newer release stored is left out, not an error.
        primary_type: row
            .primary_type
            .and_then(|t| serde_json::from_value(t.into()).ok()),
        secondary_types: row
            .secondary_types
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default(),
        release_date: row.release_date.and_then(|d| d.parse().ok()),
        date_precision: row
            .date_precision
            .and_then(|p| serde_json::from_value(p.into()).ok())
            .unwrap_or_default(),
        tracks_on_server: row.tracks_on_server,
    }
}
