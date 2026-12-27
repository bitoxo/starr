//! What the services an admin runs get to know of the wishlist, and what
//! they report back: who has which album, and the last report on each. The
//! services themselves are in [`crate::acquisition_services`].
//!
//! An album is with one service at a time (`acquisition_offer`). The rules
//! are in [`starr_core::turns`]; [`give_out`] carries them out in one write
//! transaction, whenever a service calls, an admin changes the services, or
//! `acquisitions.sync` runs. So two services that call at once never get the
//! same album, and one that is switched off holds nothing up for more than a
//! day. Positions in the lists are given out there too, so whoever continues
//! from the last one misses nothing.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use sqlx::SqliteConnection;
use starr_core::catalog::{DatePrecision, ReleaseType, SecondaryType};
use starr_core::service_report::{Again, REPORT_LIFETIME, ReportStatus, ServiceReport};
use starr_core::turns::{Pass, ServiceRole, Turn, next_turn, rest_until};
use uuid::Uuid;

use crate::acquisition_services::Caller;
use crate::requests::mbid;
use crate::{Database, DbError, ts};

/// Albums in one answer.
pub const PAGE_SIZE: u32 = 100;

/// An album of the wishlist as the service that has it sees it.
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
    /// How many tracks it should have, as far as the catalog told.
    pub tracks: Option<u32>,
    /// The most tracks a music server has of it already.
    pub tracks_on_server: u32,
    /// What was last reported on it while the service had it.
    pub status: Option<ReportStatus>,
    /// What the service delivered before was not it, and why.
    pub again: Option<(Again, Option<String>)>,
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
    /// Nobody wants it any more, it went to another source, or another
    /// service has it.
    Withdrawn,
}

/// Result of [`Database::wrong_album`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrongAlbum {
    SentBack,
    /// It does not stand on the wishlist.
    NotWanted,
    /// No service brought anything for it.
    NothingDelivered,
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
    tracks: Option<i64>,
    tracks_on_server: u32,
    status: Option<String>,
    again: Option<String>,
    again_text: Option<String>,
}

/// SQL: the acquisitions that stand on the wishlist.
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
    report_code: Option<String>,
    report_text: Option<String>,
    reported_at: Option<DateTime<Utc>>,
}

impl ReportRow {
    /// `None` without a report, or with a status of a newer release.
    pub(crate) fn read(self) -> Option<ServiceReport> {
        Some(ServiceReport {
            status: ReportStatus::parse(&self.report_status?)?,
            progress: self.report_progress,
            code: self.report_code,
            text: self.report_text,
            at: self.reported_at?,
        })
    }
}

impl Database {
    /// The albums service `caller` has, from position `since` on (0: all),
    /// in the order it got them. Without those it is done with, and nothing
    /// it has not begun while it is paused. A position that was never given
    /// out (from before a backup was restored) counts as 0.
    pub async fn wanted_albums(
        &self,
        caller: Caller,
        since: i64,
        now: DateTime<Utc>,
    ) -> Result<WantedPage, DbError> {
        let mut tx = self.begin_write().await?;
        give_out(&mut tx, now).await?;
        let (last,): (i64,) = sqlx::query_as(
            "SELECT coalesce(max(seq), 0) FROM sqlite_sequence WHERE name = 'acquisition_offer'",
        )
        .fetch_one(&mut *tx)
        .await?;
        let since = if since > last { 0 } else { since };
        let mut rows = orders(&mut tx, caller, since, None).await?;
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

    /// Order `id`, as long as it is in the list of service `caller`.
    pub async fn wanted_album(
        &self,
        caller: Caller,
        id: i64,
        now: DateTime<Utc>,
    ) -> Result<Option<WantedAlbum>, DbError> {
        let mut tx = self.begin_write().await?;
        give_out(&mut tx, now).await?;
        let found = orders(&mut tx, caller, 0, Some(id)).await?.pop();
        tx.commit().await?;
        Ok(found.map(wanted_album))
    }

    /// Take a report of `service` on order `id`. Only a service that has the
    /// album is listened to, and nothing it says changes a request or an
    /// acquisition. `None` for anything that never stood on the wishlist.
    pub async fn report_on_order(
        &self,
        service: i64,
        id: i64,
        report: &ServiceReport,
    ) -> Result<Option<OrderState>, DbError> {
        let mut tx = self.begin_write().await?;
        give_out(&mut tx, report.at).await?;
        let row: Option<(bool, Option<i64>)> = sqlx::query_as(
            "SELECT a.state = 'available', o.service_id
             FROM acquisition a JOIN service_instance s ON s.id = a.service_instance_id
             LEFT JOIN acquisition_offer o ON o.acquisition_id = a.id
             WHERE a.id = ? AND s.adapter_type = 'wishlist' AND a.category = 'music'",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((arrived, holder)) = row else {
            return Ok(None);
        };
        let has_it = holder == Some(service);
        if has_it {
            take_report(&mut tx, service, id, report).await?;
            give_out(&mut tx, report.at).await?;
        }
        tx.commit().await?;
        Ok(Some(match (arrived, has_it) {
            (true, _) => OrderState::Arrived,
            (false, true) => OrderState::Open,
            (false, false) => OrderState::Withdrawn,
        }))
    }

    /// Give out what nobody has, and take back what a service left lying.
    pub async fn give_out_orders(&self, now: DateTime<Utc>) -> Result<(), DbError> {
        let mut tx = self.begin_write().await?;
        give_out(&mut tx, now).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Start order `id` over: the first adapter gets it at once, whoever had
    /// it and whatever was delivered. False when it does not stand on the
    /// wishlist.
    pub async fn start_order_over(&self, id: i64, now: DateTime<Utc>) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        if !is_wanted(&mut tx, id).await? {
            return Ok(false);
        }
        for forgotten in [
            "DELETE FROM acquisition_pass WHERE acquisition_id = ?",
            "DELETE FROM acquisition_again WHERE acquisition_id = ?",
        ] {
            sqlx::query(forgotten).bind(id).execute(&mut *tx).await?;
        }
        not_in_place(&mut tx, id).await?;
        take_away(&mut tx, id).await?;
        give_out(&mut tx, now).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// What was delivered for order `id` is another album: back to the
    /// adapter that brought it, as if the sorter had said so.
    pub async fn wrong_album(&self, id: i64, now: DateTime<Utc>) -> Result<WrongAlbum, DbError> {
        let mut tx = self.begin_write().await?;
        if !is_wanted(&mut tx, id).await? {
            return Ok(WrongAlbum::NotWanted);
        }
        // A part of an album may have been passed on already.
        let (delivered,): (bool,) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM acquisition_offer o WHERE o.acquisition_id = ?1
                                AND (o.delivered_by IS NOT NULL OR o.status = 'delivered'))
                 OR EXISTS (SELECT 1 FROM acquisition_pass p WHERE p.acquisition_id = ?1
                                AND p.how = 'partial')",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if !delivered {
            return Ok(WrongAlbum::NothingDelivered);
        }
        send_back(&mut tx, id, Again::WrongAlbum, None, now).await?;
        give_out(&mut tx, now).await?;
        tx.commit().await?;
        Ok(WrongAlbum::SentBack)
    }

    /// Whether an album was put in place after `since` that still stands on
    /// the wishlist.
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

/// What of the wishlist `caller` has to work on after position `since`, one
/// row more than a page holds; only order `id`, if given.
async fn orders(
    conn: &mut SqliteConnection,
    caller: Caller,
    since: i64,
    id: Option<i64>,
) -> Result<Vec<WantedRow>, DbError> {
    let rows = sqlx::query_as(concat!(
        "SELECT o.seq, a.id, ",
        mb_release_group_key!("c.id"),
        " AS release_group, coalesce(p.title, c.title) AS artist, c.title,
                    json_extract(c.metadata, '$.primaryType') AS primary_type,
                    json_extract(c.metadata, '$.secondaryTypes') AS secondary_types,
                    json_extract(c.metadata, '$.releaseDate') AS release_date,
                    json_extract(c.metadata, '$.datePrecision') AS date_precision,
                    json_extract(c.metadata, '$.trackCount') AS tracks, ",
        tracks_there!("c.id"),
        " AS tracks_on_server, o.status, n.reason AS again, n.message AS again_text
             FROM acquisition_offer o
             JOIN acquisition a ON a.id = o.acquisition_id
             JOIN catalog_item c ON c.id = a.catalog_item_id
             LEFT JOIN catalog_item p ON p.id = c.parent_id
             LEFT JOIN acquisition_again n ON n.acquisition_id = a.id
                  AND n.service_id = o.service_id
             WHERE o.service_id = ?1 AND o.seq > ?2
               AND coalesce(o.status, '') <> ?3
               AND (?6 IS NULL OR a.id = ?6)
               AND NOT (?4 AND coalesce(o.status, 'delivered') = 'delivered')
             ORDER BY o.seq LIMIT ?5"
    ))
    .bind(caller.id)
    .bind(since)
    .bind(done(caller.role).as_str())
    .bind(caller.paused)
    .bind(PAGE_SIZE + 1)
    .bind(id)
    .fetch_all(conn)
    .await?;
    Ok(rows)
}

/// The report after which a service of this role is done with an album.
const fn done(role: ServiceRole) -> ReportStatus {
    match role {
        ServiceRole::Adapter => ReportStatus::Delivered,
        ServiceRole::Sorter => ReportStatus::Sorted,
    }
}

async fn is_wanted(conn: &mut SqliteConnection, id: i64) -> Result<bool, DbError> {
    let (wanted,): (bool,) = sqlx::query_as(concat!("SELECT ? IN ", wanted_ids!()))
        .bind(id)
        .fetch_one(conn)
        .await?;
    Ok(wanted)
}

/// Carry out what `service`, which has order `id`, reports.
async fn take_report(
    conn: &mut SqliteConnection,
    service: i64,
    id: i64,
    report: &ServiceReport,
) -> Result<(), DbError> {
    let text = report.text.as_deref();
    match report.status {
        ReportStatus::NotFound => {
            return pass_on(conn, id, service, Pass::NotFound, text, report.at).await;
        }
        ReportStatus::Unavailable => {
            return pass_on(conn, id, service, Pass::Unavailable, text, report.at).await;
        }
        ReportStatus::Returned => {
            let why = report.code.as_deref().and_then(Again::parse);
            let why = why.unwrap_or(Again::WrongAlbum);
            return send_back(conn, id, why, text, report.at).await;
        }
        _ => {}
    }
    sqlx::query(
        "UPDATE acquisition_offer SET status = ?1, progress = ?2, code = ?3, message = ?4,
             reported_at = ?5,
             delivered_by = CASE WHEN ?1 = 'delivered' THEN service_id
                                 WHEN ?6 THEN NULL ELSE delivered_by END
         WHERE acquisition_id = ?7",
    )
    .bind(report.status.as_str())
    .bind(report.progress)
    .bind(report.code.as_deref())
    .bind(text)
    .bind(ts(report.at))
    .bind(report.status.role() == ServiceRole::Adapter)
    .bind(id)
    .execute(&mut *conn)
    .await?;
    // With a sorter, files are in place once they are sorted; give_out
    // forgets a delivery that goes there.
    match report.status {
        ReportStatus::Delivered | ReportStatus::Sorted => in_place(conn, id, report.at).await,
        status if status.starts_over() => not_in_place(conn, id).await,
        _ => Ok(()),
    }
}

/// Adapter `service` no longer has order `id`.
async fn pass_on(
    conn: &mut SqliteConnection,
    id: i64,
    service: i64,
    how: Pass,
    text: Option<&str>,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO acquisition_pass (acquisition_id, service_id, how, message, at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (acquisition_id, service_id) DO UPDATE SET
             how = excluded.how, message = excluded.message, at = excluded.at",
    )
    .bind(id)
    .bind(service)
    .bind(how.as_str())
    .bind(text)
    .bind(ts(now))
    .execute(&mut *conn)
    .await?;
    take_away(conn, id).await
}

/// Nobody has order `id` any more.
async fn take_away(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    sqlx::query("DELETE FROM acquisition_offer WHERE acquisition_id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// The files of order `id` were not what was wanted. The adapter that
/// brought them has another try and is told why; the second time it passes
/// the album on, so that this does not go on for ever.
async fn send_back(
    conn: &mut SqliteConnection,
    id: i64,
    why: Again,
    text: Option<&str>,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    let by: Option<(i64, bool)> = sqlx::query_as(
        "SELECT s.id, EXISTS (SELECT 1 FROM acquisition_again n
                              WHERE n.acquisition_id = ?1 AND n.service_id = s.id)
         FROM acquisition_service s
         WHERE s.paused_at IS NULL AND s.id = coalesce(
             (SELECT delivered_by FROM acquisition_offer WHERE acquisition_id = ?1),
             (SELECT service_id FROM acquisition_pass
              WHERE acquisition_id = ?1 AND how = 'partial' ORDER BY at DESC LIMIT 1))",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    // Only a part of the album is meant, and the next adapter is at work
    // already.
    let (at_work,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM acquisition_offer WHERE acquisition_id = ?
                        AND status IS NOT NULL AND rest_until IS NULL AND delivered_by IS NULL)",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await?;
    not_in_place(conn, id).await?;
    let Some((by, before)) = by else {
        return if at_work {
            Ok(())
        } else {
            take_away(conn, id).await
        };
    };
    sqlx::query(
        "INSERT INTO acquisition_again (acquisition_id, service_id, reason, message, at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (acquisition_id) DO UPDATE SET service_id = excluded.service_id,
             reason = excluded.reason, message = excluded.message, at = excluded.at",
    )
    .bind(id)
    .bind(by)
    .bind(why.as_str())
    .bind(text)
    .bind(ts(now))
    .execute(&mut *conn)
    .await?;
    if at_work {
        return Ok(());
    }
    if before {
        return pass_on(conn, id, by, Pass::Returned, text, now).await;
    }
    take_away(conn, id).await?;
    sqlx::query("DELETE FROM acquisition_pass WHERE acquisition_id = ? AND service_id = ?")
        .bind(id)
        .bind(by)
        .execute(&mut *conn)
        .await?;
    offer(conn, id, by, now).await
}

/// Service `to` gets order `id`, which nobody has.
async fn offer(
    conn: &mut SqliteConnection,
    id: i64,
    to: i64,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO acquisition_offer (acquisition_id, service_id, offered_at) VALUES (?, ?, ?)",
    )
    .bind(id)
    .bind(to)
    .bind(ts(now))
    .execute(conn)
    .await?;
    Ok(())
}

/// Keep since when the files of order `id` are in place: from the first
/// time somebody said so, until work on it begins anew.
async fn in_place(conn: &mut SqliteConnection, id: i64, now: DateTime<Utc>) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO acquisition_delivery (acquisition_id, delivered_at) VALUES (?1, ?2)
         ON CONFLICT (acquisition_id) DO UPDATE SET delivered_at = excluded.delivered_at
             WHERE delivered_at < (SELECT submitted_at FROM acquisition WHERE id = ?1)",
    )
    .bind(id)
    .bind(ts(now))
    .execute(conn)
    .await?;
    Ok(())
}

async fn not_in_place(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    sqlx::query("DELETE FROM acquisition_delivery WHERE acquisition_id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Service `id` is about to be removed: if it is the sorter, what it had
/// waits for the music server as if there had never been one.
pub(crate) async fn sorter_removed(
    conn: &mut SqliteConnection,
    id: i64,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    // What it sorted is with nobody: another sorter has no use for it.
    sqlx::query(
        "UPDATE acquisition_offer SET service_id = NULL
         WHERE status = 'sorted' AND service_id = ?",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?;
    let orders: Vec<i64> = sqlx::query_scalar(
        "UPDATE acquisition_offer SET service_id = delivered_by, status = 'delivered',
             code = NULL, message = NULL
         WHERE service_id = (SELECT id FROM acquisition_service WHERE id = ? AND role = 'sorter')
         RETURNING acquisition_id",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    for order in orders {
        in_place(conn, order, now).await?;
    }
    Ok(())
}

/// Bring who has what in line with the wishlist, the services and the time:
/// take back what is no longer wanted, was left lying for a day or is with
/// nobody, then give out every album that is out and that nobody has.
pub(crate) async fn give_out(
    conn: &mut SqliteConnection,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    for left in [
        concat!(
            "DELETE FROM acquisition_offer WHERE acquisition_id NOT IN ",
            wanted_ids!()
        ),
        concat!(
            "DELETE FROM acquisition_delivery WHERE acquisition_id NOT IN ",
            wanted_ids!()
        ),
        concat!(
            "DELETE FROM acquisition_pass WHERE acquisition_id NOT IN ",
            wanted_ids!()
        ),
        concat!(
            "DELETE FROM acquisition_again WHERE acquisition_id NOT IN ",
            wanted_ids!()
        ),
        // Its service was removed before it delivered.
        "DELETE FROM acquisition_offer WHERE service_id IS NULL AND rest_until IS NULL
             AND coalesce(status, '') NOT IN ('delivered', 'sorted')",
        // Not begun, and its service was paused since.
        "DELETE FROM acquisition_offer WHERE status IS NULL AND service_id IN
             (SELECT id FROM acquisition_service WHERE role = 'adapter' AND paused_at IS NOT NULL)",
    ] {
        sqlx::query(left).execute(&mut *conn).await?;
    }
    take_back(conn, now).await?;
    to_the_sorter(conn).await?;
    wake_rested(conn, now).await?;
    hand_to_adapters(conn, now).await
}

/// Take albums from adapters that said nothing for a day, and those whose
/// files, in place for a day, are only a part of the album. What waits for
/// the sorter is not in place yet.
async fn take_back(conn: &mut SqliteConnection, now: DateTime<Utc>) -> Result<(), DbError> {
    let day_ago = ts(now - REPORT_LIFETIME);
    let silent: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT o.acquisition_id, o.service_id FROM acquisition_offer o
         JOIN acquisition_service s ON s.id = o.service_id AND s.role = 'adapter'
         WHERE coalesce(o.status, '') <> 'delivered'
           AND coalesce(o.reported_at, o.offered_at) <= ?",
    )
    .bind(&day_ago)
    .fetch_all(&mut *conn)
    .await?;
    for (id, service) in silent {
        pass_on(conn, id, service, Pass::Silent, None, now).await?;
    }
    let partial: Vec<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT o.acquisition_id, o.delivered_by FROM acquisition_offer o
         JOIN acquisition a ON a.id = o.acquisition_id
         WHERE (o.status = 'sorted'
                OR o.status = 'delivered' AND (o.service_id IS NULL OR o.service_id = o.delivered_by))
           AND a.state = 'partially_available' AND o.reported_at <= ?",
    )
    .bind(&day_ago)
    .fetch_all(&mut *conn)
    .await?;
    for (id, by) in partial {
        match by {
            Some(by) => pass_on(conn, id, by, Pass::Partial, None, now).await?,
            None => take_away(conn, id).await?,
        }
    }
    Ok(())
}

/// Give the sorter, if there is one, what was delivered; of what was there
/// before the sorter only what no music server shows any of.
async fn to_the_sorter(conn: &mut SqliteConnection) -> Result<(), DbError> {
    let delivered: Vec<i64> = sqlx::query_scalar(
        "SELECT o.acquisition_id FROM acquisition_offer o
         JOIN acquisition a ON a.id = o.acquisition_id
         JOIN acquisition_service s ON s.role = 'sorter'
         WHERE o.status = 'delivered' AND o.service_id IS NOT s.id
           AND (a.state <> 'partially_available' OR o.reported_at >= s.created_at)
         ORDER BY o.seq",
    )
    .fetch_all(&mut *conn)
    .await?;
    for id in delivered {
        sqlx::query(
            "UPDATE acquisition_offer SET
                 service_id = (SELECT id FROM acquisition_service WHERE role = 'sorter')
             WHERE acquisition_id = ?",
        )
        .bind(id)
        .execute(&mut *conn)
        .await?;
        to_the_end(conn, id).await?;
        not_in_place(conn, id).await?;
    }
    Ok(())
}

/// Give order `id` a later position than any other: a service that continues
/// from the last one it got finds it.
async fn to_the_end(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE acquisition_offer SET
             seq = (SELECT seq + 1 FROM sqlite_sequence WHERE name = 'acquisition_offer')
         WHERE acquisition_id = ?",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?;
    sqlx::query("UPDATE sqlite_sequence SET seq = seq + 1 WHERE name = 'acquisition_offer'")
        .execute(conn)
        .await?;
    Ok(())
}

/// Service `id` goes on after a pause: what waited for the sorter was not in
/// its list meanwhile, though later albums may have been.
pub(crate) async fn resumed(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    let waiting: Vec<i64> = sqlx::query_scalar(
        "SELECT acquisition_id FROM acquisition_offer
         WHERE status = 'delivered' AND service_id = ? AND service_id IS NOT delivered_by
         ORDER BY seq",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    for order in waiting {
        to_the_end(conn, order).await?;
    }
    Ok(())
}

/// End the rest of albums whose day has come, which start with the first
/// adapter again, and of those an adapter has not had yet: it was added or
/// resumed since. Without any adapter nobody looks for anything: then there
/// is no rest either.
async fn wake_rested(conn: &mut SqliteConnection, now: DateTime<Utc>) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM acquisition_pass WHERE acquisition_id IN
             (SELECT acquisition_id FROM acquisition_offer WHERE rest_until <= ?)",
    )
    .bind(ts(now))
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "DELETE FROM acquisition_offer WHERE rest_until IS NOT NULL
           AND (rest_until <= ?
                OR NOT EXISTS (SELECT 1 FROM acquisition_service s
                               WHERE s.role = 'adapter' AND s.paused_at IS NULL)
                OR EXISTS (SELECT 1 FROM acquisition_service s
                           WHERE s.role = 'adapter' AND s.paused_at IS NULL
                             AND NOT EXISTS (SELECT 1 FROM acquisition_pass p
                                 WHERE p.service_id = s.id
                                   AND p.acquisition_id = acquisition_offer.acquisition_id)))",
    )
    .bind(ts(now))
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Homeless {
    id: i64,
    submitted_at: DateTime<Utc>,
    release_date: Option<String>,
}

/// Give every album that is out and that nobody has to the adapter whose
/// turn it is, or let it rest.
async fn hand_to_adapters(conn: &mut SqliteConnection, now: DateTime<Utc>) -> Result<(), DbError> {
    let adapters: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM acquisition_service WHERE role = 'adapter' AND paused_at IS NULL
         ORDER BY position, id",
    )
    .fetch_all(&mut *conn)
    .await?;
    if adapters.is_empty() {
        return Ok(());
    }
    let homeless: Vec<Homeless> = sqlx::query_as(concat!(
        "SELECT a.id, coalesce(a.submitted_at, a.created_at) AS submitted_at,
                json_extract(c.metadata, '$.releaseDate') AS release_date
         FROM acquisition a JOIN service_instance s ON s.id = a.service_instance_id
         JOIN catalog_item c ON c.id = a.catalog_item_id
         WHERE a.category = 'music' AND ",
        on_the_list!(),
        " AND a.id NOT IN (SELECT acquisition_id FROM acquisition_offer)
          AND coalesce(json_extract(c.metadata, '$.releaseDate'), '') <= ?
          ORDER BY a.id"
    ))
    .bind(now.date_naive().to_string())
    .fetch_all(&mut *conn)
    .await?;
    if homeless.is_empty() {
        return Ok(());
    }
    let passed: Vec<(i64, i64, String, DateTime<Utc>)> =
        sqlx::query_as("SELECT acquisition_id, service_id, how, at FROM acquisition_pass")
            .fetch_all(&mut *conn)
            .await?;
    // A way of a newer release still means that the adapter had it.
    let passed: HashMap<(i64, i64), (Pass, DateTime<Utc>)> = passed
        .into_iter()
        .map(|(id, service, how, at)| {
            let how = Pass::parse(&how).unwrap_or(Pass::NotFound);
            ((id, service), (how, at))
        })
        .collect();
    for album in homeless {
        let had: Vec<_> = adapters
            .iter()
            .map(|service| (*service, passed.get(&(album.id, *service)).copied()))
            .collect();
        let ways: Vec<_> = had
            .iter()
            .map(|(s, how)| (*s, how.map(|(p, _)| p)))
            .collect();
        // It rests from the last turn on, also when all were paused since.
        let released = album.release_date.and_then(|d| d.parse().ok());
        let last = had
            .iter()
            .filter_map(|(_, how)| how.map(|(_, at)| at))
            .max();
        let until = rest_until(album.submitted_at, released, last.unwrap_or(now));
        let turn = match next_turn(&ways) {
            Turn::Rest { .. } if until <= now => Turn::StartOver(adapters[0]),
            turn => turn,
        };
        match turn {
            Turn::Offer(service) => offer(conn, album.id, service, now).await?,
            Turn::StartOver(service) => {
                sqlx::query("DELETE FROM acquisition_pass WHERE acquisition_id = ?")
                    .bind(album.id)
                    .execute(&mut *conn)
                    .await?;
                offer(conn, album.id, service, now).await?;
            }
            Turn::Rest { unavailable } => {
                let status = if unavailable {
                    ReportStatus::Unavailable
                } else {
                    ReportStatus::NotFound
                };
                sqlx::query(
                    "INSERT INTO acquisition_offer
                         (acquisition_id, status, message, reported_at, rest_until)
                     VALUES (?1, ?2, (SELECT message FROM acquisition_pass
                                      WHERE acquisition_id = ?1 AND message IS NOT NULL
                                      ORDER BY at DESC LIMIT 1), ?3, ?4)",
                )
                .bind(album.id)
                .bind(status.as_str())
                .bind(ts(now))
                .bind(ts(until))
                .execute(&mut *conn)
                .await?;
            }
            Turn::Nobody => {}
        }
    }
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
        tracks: row.tracks.and_then(|n| u32::try_from(n).ok()),
        tracks_on_server: row.tracks_on_server,
        status: row.status.as_deref().and_then(ReportStatus::parse),
        again: row
            .again
            .as_deref()
            .and_then(Again::parse)
            .map(|reason| (reason, row.again_text)),
    }
}
