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
use starr_core::sorting::kept_old;
use starr_core::turns::{Pass, ServiceRole, Turn, next_turn, rest_until};
use uuid::Uuid;

use crate::acquisition_services::Caller;
use crate::acquisition_sorting::{
    Decision, SorterWord, begin_delivery, best_returned, forget_album, forget_answers, is_current,
    keep_album, note, remember, revive,
};
use crate::library_scans::want_scans;
use crate::requests::mbid;
use crate::sorter_corrections::{
    came_unsorted, end_take, give_up, keep_holds, old_files, old_ones_settle, outcome, poor_is_open,
};
use crate::{Database, DbError, ts};

/// Albums in one answer.
pub const PAGE_SIZE: u32 = 100;

/// An album of the wishlist as the service that has it sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WantedAlbum {
    /// Starr's order: its acquisition.
    pub id: i64,
    pub release_group: Option<Uuid>,
    /// As the album is credited, `A & B`.
    pub artist: String,
    pub title: String,
    pub primary_type: Option<ReleaseType>,
    pub secondary_types: Vec<SecondaryType>,
    pub release_date: Option<NaiveDate>,
    pub date_precision: DatePrecision,
    /// How many tracks it should have, if anybody told: as many as the
    /// edition that is there already in part.
    pub tracks: Option<u32>,
    /// The most tracks a music server has of it already.
    pub tracks_on_server: u32,
    /// What was last reported on it while the service had it.
    pub status: Option<ReportStatus>,
    /// What the service delivered before was not it, and why. For a sorter:
    /// what any service delivered.
    pub again: Option<(Again, Option<String>)>,
    /// For the sorter: the number of the delivery, and the admin's last
    /// answer about it.
    pub sorting: Option<(i64, Option<Decision>)>,
    /// For the sorter: what it has to know of earlier deliveries.
    pub earlier: Earlier,
}

/// What earlier deliveries of an album say about the one the sorter has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Earlier {
    /// The edition an admin chose last.
    pub edition: Option<Uuid>,
    /// Lengths that files of other services had which were sent back for it,
    /// by recording. Never of files that may be cut off.
    pub lengths: Vec<(Uuid, u32)>,
    /// The delivery that was sent back whose files are in question again.
    pub revived: Option<i64>,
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

/// Which folders of the incoming folder the sorter may touch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SorterOrders {
    /// It may start on files for them, whoever put them there: those it has,
    /// and those nobody has files for or loads any.
    pub open: Vec<i64>,
    /// An adapter loaded them, and nobody has them now: what lies there
    /// is left over. Or an admin sent back what the sorter had, or kept the
    /// old files.
    pub abandoned: Vec<i64>,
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
    delivery: i64,
    decision: Option<String>,
    basis: Option<String>,
    edition: Option<String>,
    replace: Option<String>,
    revived: Option<i64>,
    earlier_edition: Option<String>,
    earlier_lengths: Option<String>,
}

/// SQL: the acquisitions that stand on the wishlist: from when they were put
/// there, not from the approval before that. And those that are there and
/// looked for again.
macro_rules! wanted_ids {
    () => {
        concat!(
            "(SELECT a.id FROM acquisition a
              JOIN service_instance s ON s.id = a.service_instance_id
              WHERE a.category = 'music' AND a.state <> 'pending' AND (",
            on_the_list!(),
            " OR ",
            looked_for_again!(),
            "))"
        )
    };
}
pub(crate) use wanted_ids;

/// SQL: what album `c` by artist `p` is.
macro_rules! album_columns {
    () => {
        "coalesce(nullif(json_extract(c.metadata, '$.artistCredit'), ''),
                  p.title, c.title) AS artist, c.title,
         json_extract(c.metadata, '$.primaryType') AS primary_type,
         json_extract(c.metadata, '$.secondaryTypes') AS secondary_types,
         json_extract(c.metadata, '$.releaseDate') AS release_date,
         json_extract(c.metadata, '$.datePrecision') AS date_precision"
    };
}

/// SQL: `$now`, or when acquisition `$id` was put on the wishlist, if the
/// clock was set back since: what is older than that belongs to a time when
/// the album was wanted before.
macro_rules! not_before_wanted {
    ($now:literal, $id:literal) => {
        concat!(
            "max(",
            $now,
            ", coalesce((SELECT submitted_at FROM acquisition WHERE id = ",
            $id,
            "), ''))"
        )
    };
}

/// SQL: files were brought for offer `o`, by whomever: they are in place, or
/// with the sorter.
macro_rules! has_files {
    () => {
        "(o.delivered_by IS NOT NULL OR coalesce(o.status, '') IN ('delivered', 'sorted')
          OR EXISTS (SELECT 1 FROM acquisition_service f
                     WHERE f.id = o.service_id AND f.role = 'sorter'))"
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
        self.settle_answers(now).await?;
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
            albums: rows
                .into_iter()
                .map(|row| wanted_album(row, caller.role))
                .collect(),
        })
    }

    /// Order `id`, as long as it is in the list of service `caller`.
    pub async fn wanted_album(
        &self,
        caller: Caller,
        id: i64,
        now: DateTime<Utc>,
    ) -> Result<Option<WantedAlbum>, DbError> {
        self.settle_answers(now).await?;
        let mut tx = self.begin_write().await?;
        give_out(&mut tx, now).await?;
        let found = orders(&mut tx, caller, 0, Some(id)).await?.pop();
        tx.commit().await?;
        Ok(found.map(|row| wanted_album(row, caller.role)))
    }

    /// The album that correction, or look, `id` of the sorter `caller` is
    /// about. It is as well one the sorter is long done with.
    pub async fn album_to_correct(
        &self,
        caller: Caller,
        id: Uuid,
    ) -> Result<Option<WantedAlbum>, DbError> {
        let row: Option<WantedRow> = sqlx::query_as(concat!(
            "SELECT 0 AS seq, a.id, ",
            mb_release_group_key!("c.id"),
            " AS release_group, ",
            album_columns!(),
            ", NULL AS tracks, 0 AS tracks_on_server, NULL AS status, NULL AS again,
                    NULL AS again_text, 0 AS delivery, NULL AS decision, NULL AS basis,
                    NULL AS edition, NULL AS replace, NULL AS revived, NULL AS earlier_edition,
                    NULL AS earlier_lengths
             FROM acquisition a
             JOIN catalog_item c ON c.id = a.catalog_item_id
             LEFT JOIN catalog_item p ON p.id = c.parent_id
             WHERE a.id IN (SELECT acquisition_id FROM sorter_correction
                            WHERE id = ?1 AND state = 'open'
                            UNION ALL
                            SELECT acquisition_id FROM acquisition_sorting WHERE look = ?1)"
        ))
        .bind(id.to_string())
        .fetch_optional(self.pool())
        .await?;
        Ok(row.map(|row| wanted_album(row, caller.role)))
    }

    /// Take a report of `service` on order `id`. Only a service that has the
    /// album is listened to, or the sorter when it starts on files for one
    /// of [`SorterOrders::open`]; and nothing it says changes a request
    /// or an acquisition. `None` for an album it never had.
    ///
    /// `word` is what a sorter says of the files it means: a report on an
    /// earlier delivery, or one that does not know the admin's last answer,
    /// is not taken either.
    pub async fn report_on_order(
        &self,
        caller: Caller,
        id: i64,
        report: &ServiceReport,
        word: &SorterWord,
    ) -> Result<Option<OrderState>, DbError> {
        self.settle_answers(report.at).await?;
        let mut tx = self.begin_write().await?;
        // Before the time is looked at: news that come after a day are news,
        // as long as nobody else has the album.
        tidy(&mut tx).await?;
        if rests_after_silence(&mut tx, id, caller.id).await? {
            take_away(&mut tx, id).await?;
            offer(&mut tx, id, caller.id, report.at).await?;
        }
        if holder(&mut tx, id).await? != Some(caller.id) {
            give_out(&mut tx, report.at).await?;
        }
        let mut has_it = holder(&mut tx, id).await? == Some(caller.id);
        // Files that nobody reported are a delivery too.
        let begins = report.status == ReportStatus::Sorting && word.delivery.is_none();
        if !has_it && begins && acceptable(&mut tx, caller, Some(id)).await?.contains(&id) {
            take_away(&mut tx, id).await?;
            offer(&mut tx, id, caller.id, report.at).await?;
            begin_delivery(&mut tx, id).await?;
            // No adapter is to blame if these are wrong.
            sqlx::query("UPDATE acquisition_had SET brought_at = NULL WHERE acquisition_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            has_it = true;
        } else if has_it && caller.role == ServiceRole::Sorter {
            has_it = is_current(&mut tx, id, report.status, word).await?;
            if kept_old(&word.decisions) {
                // Not once an admin had a word meanwhile.
                has_it = has_it && old_files(&mut tx, id).await?.is_some();
            }
            if has_it && begins && is_sorted(&mut tx, id).await? {
                begin_delivery(&mut tx, id).await?;
                // So that the sorter reads the number.
                to_the_end(&mut tx, id).await?;
            }
        }
        let row: Option<(bool, bool)> = sqlx::query_as(
            "SELECT a.state = 'available' AND s.adapter_type = 'wishlist',
                    EXISTS (SELECT 1 FROM acquisition_had h
                            WHERE h.acquisition_id = a.id AND h.service_id = ?2)
             FROM acquisition a LEFT JOIN service_instance s ON s.id = a.service_instance_id
             WHERE a.id = ?1",
        )
        .bind(id)
        .bind(caller.id)
        .fetch_optional(&mut *tx)
        .await?;
        // What is in the folder is so whoever has the order by now.
        let news = match &word.holds {
            Some(holds) if row.is_some_and(|(_, had)| had) => {
                keep_holds(&mut tx, id, holds, report.at).await?
            }
            _ => false,
        };
        if has_it {
            remember(&mut tx, id, report, word).await?;
            let mut settled = false;
            if caller.role == ServiceRole::Sorter {
                settled =
                    report.status == ReportStatus::Returned && old_ones_settle(&mut tx, id).await?;
                outcome(&mut tx, id, report, word, news).await?;
            }
            if settled {
                // Nothing changed in the folder, and nobody fetches it again.
                let sorted = ServiceReport {
                    status: ReportStatus::Sorted,
                    code: None,
                    ..report.clone()
                };
                take_report(&mut tx, caller.id, id, &sorted).await?;
            } else {
                take_report(&mut tx, caller.id, id, report).await?;
            }
            if caller.role == ServiceRole::Sorter {
                note(&mut tx, id, report, word.findings.as_ref()).await?;
                if report.status == ReportStatus::Sorted {
                    keep_album(&mut tx, id, word.album.as_ref()).await?;
                }
            }
        }
        // Of an album that is there, only the delivery and what the folder
        // holds say that files were moved, and a sorter need not tell either.
        let is_silent = caller.role == ServiceRole::Sorter
            && report.status == ReportStatus::Sorted
            && (word.holds.is_none() || word.delivered.is_none())
            && !kept_old(&word.decisions)
            && row.is_some_and(|(is_there, _)| is_there);
        if (news && !has_it) || (is_silent && has_it) {
            want_scans(&mut tx, report.at).await?;
        }
        if has_it || news {
            give_out(&mut tx, report.at).await?;
        }
        tx.commit().await?;
        Ok(match (row, has_it) {
            (Some((_, true)), true) => Some(OrderState::Open),
            (Some((true, true)), false) => Some(OrderState::Arrived),
            (Some((false, true)), false) => Some(OrderState::Withdrawn),
            _ => None,
        })
    }

    /// What the sorter `caller` may do in the incoming folder. A paused one
    /// gets nothing new, and clears nothing.
    pub async fn sorter_orders(
        &self,
        caller: Caller,
        now: DateTime<Utc>,
    ) -> Result<SorterOrders, DbError> {
        self.settle_answers(now).await?;
        let mut tx = self.begin_write().await?;
        give_out(&mut tx, now).await?;
        let orders = SorterOrders {
            open: acceptable(&mut tx, caller, None).await?,
            abandoned: abandoned(&mut tx, caller).await?,
        };
        tx.commit().await?;
        Ok(orders)
    }

    /// Give out what nobody has, and take back what a service left lying.
    pub async fn give_out_orders(&self, now: DateTime<Utc>) -> Result<(), DbError> {
        self.settle_answers(now).await?;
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
        // What is only left to sort is there: nobody is to look for it.
        if !is_wanted(&mut tx, id).await? || is_still_to_sort(&mut tx, id).await? {
            return Ok(false);
        }
        // One that only waits is no word on files.
        let (counted,): (bool,) = sqlx::query_as(
            "SELECT a.source_tracks IS NOT NULL OR q.album IS NOT NULL FROM acquisition a
             LEFT JOIN acquisition_sorting q ON q.acquisition_id = a.id WHERE a.id = ?",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        let had_files = counted || was_delivered(&mut tx, id).await?;
        forget_turns(&mut tx, id).await?;
        sqlx::query("UPDATE acquisition_had SET wrong_at = NULL WHERE acquisition_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        if had_files {
            refuse_files(&mut tx, id, now).await?;
        }
        give_out(&mut tx, now).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Whether an album was put in place after `since` that still stands on
    /// the wishlist, or files were for a word of an admin.
    pub async fn delivered_since(&self, since: DateTime<Utc>) -> Result<bool, DbError> {
        let (any,): (bool,) = sqlx::query_as(concat!(
            "SELECT EXISTS (SELECT 1 FROM acquisition a
                 JOIN service_instance s ON s.id = a.service_instance_id
                 WHERE ",
            on_the_list!(),
            " AND ",
            delivered_at!(),
            " > ?1) OR EXISTS (SELECT 1 FROM sorter_correction WHERE moved_at > ?1)"
        ))
        .bind(ts(since))
        .fetch_one(self.pool())
        .await?;
        Ok(any)
    }
}

/// Which service has order `id`.
async fn holder(conn: &mut SqliteConnection, id: i64) -> Result<Option<i64>, DbError> {
    let row: Option<(Option<i64>,)> =
        sqlx::query_as("SELECT service_id FROM acquisition_offer WHERE acquisition_id = ?")
            .bind(id)
            .fetch_optional(conn)
            .await?;
    Ok(row.and_then(|(holder,)| holder))
}

/// The sorter is done with order `id`.
async fn is_sorted(conn: &mut SqliteConnection, id: i64) -> Result<bool, DbError> {
    let status: Option<Option<String>> =
        sqlx::query_scalar("SELECT status FROM acquisition_offer WHERE acquisition_id = ?")
            .bind(id)
            .fetch_optional(conn)
            .await?;
    Ok(status.flatten().as_deref() == Some(ReportStatus::Sorted.as_str()))
}

/// Order `id` rests, and service `by` was passed over because it said
/// nothing.
async fn rests_after_silence(
    conn: &mut SqliteConnection,
    id: i64,
    by: i64,
) -> Result<bool, DbError> {
    let (rests,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM acquisition_offer o
                        JOIN acquisition_pass p ON p.acquisition_id = o.acquisition_id
                        WHERE o.acquisition_id = ? AND o.rest_until IS NOT NULL
                          AND p.service_id = ? AND p.how = 'silent')",
    )
    .bind(id)
    .bind(by)
    .fetch_one(conn)
    .await?;
    Ok(rests)
}

/// [`SorterOrders::abandoned`]. When in doubt an order is not among them,
/// as the admin may need what lies there:
///
/// - No adapter said that it loads. Then the files may be the admin's, or
///   from another installation.
/// - A sorter had it. Then this is what it left there on purpose, or files
///   the admin was asked about and may have changed. Unless the admin sent
///   them back, or kept the old files, and nobody wants the album, so that no
///   service gets the folder again. What went back before and was taken out
///   once more stays: the admin may take it again, and the sorter looks for
///   it there.
/// - It is older than the sorter. An adapter may have delivered it when there
///   was none, and the incoming folder may have been the library.
/// - It rests, but an adapter that only said nothing may still go on with it
///   ([`rests_after_silence`]).
async fn abandoned(conn: &mut SqliteConnection, caller: Caller) -> Result<Vec<i64>, DbError> {
    let ids = sqlx::query_scalar(concat!(
        "SELECT a.id FROM acquisition a
         JOIN acquisition_service me ON me.id = ?1
         WHERE NOT ?2 AND a.state <> 'pending'
           AND (a.created_at >= me.created_at
                AND EXISTS (SELECT 1 FROM acquisition_had h
                            WHERE h.acquisition_id = a.id AND h.loaded)
                AND NOT EXISTS (SELECT 1 FROM acquisition_had h
                                JOIN acquisition_service s ON s.id = h.service_id
                                     AND s.role = 'sorter'
                                WHERE h.acquisition_id = a.id)
                OR EXISTS (SELECT 1 FROM sorter_delivery v
                           JOIN acquisition_sorting q ON q.acquisition_id = v.acquisition_id
                                AND q.delivery = v.delivery
                           WHERE v.acquisition_id = a.id
                             AND (v.refused = 'wrong'
                                  OR EXISTS (SELECT 1 FROM sorter_decision d
                                             WHERE d.acquisition_id = a.id
                                               AND d.delivery = v.delivery
                                               AND d.kind = 'admin_kept_old'))
                             AND q.revived IS NULL AND v.place IS NULL
                             AND v.service IS NOT NULL
                             AND v.at >= me.created_at)
                   AND a.id NOT IN ",
        wanted_ids!(),
        ") AND NOT EXISTS (SELECT 1 FROM acquisition_offer o
                           WHERE o.acquisition_id = a.id AND o.rest_until IS NULL)
           AND (NOT EXISTS (SELECT 1 FROM acquisition_pass p
                            WHERE p.acquisition_id = a.id AND p.how = 'silent')
                OR a.id NOT IN ",
        wanted_ids!(),
        ") ORDER BY a.id"
    ))
    .bind(caller.id)
    .bind(caller.paused)
    .fetch_all(conn)
    .await?;
    Ok(ids)
}

/// [`SorterOrders::open`]; only order `id`, if given.
async fn acceptable(
    conn: &mut SqliteConnection,
    caller: Caller,
    id: Option<i64>,
) -> Result<Vec<i64>, DbError> {
    let ids = sqlx::query_scalar(concat!(
        "SELECT w.id FROM acquisition w
         LEFT JOIN acquisition_offer f ON f.acquisition_id = w.id
         LEFT JOIN acquisition_service h ON h.id = f.service_id
         WHERE w.id IN ",
        wanted_ids!(),
        " AND (?3 IS NULL OR w.id = ?3)
          AND (f.service_id = ?1
               OR NOT ?2 AND (f.acquisition_id IS NULL OR f.rest_until IS NOT NULL
                              OR h.role = 'adapter'
                                 AND coalesce(f.status, 'accepted') IN ('accepted', 'searching')))
          ORDER BY w.id"
    ))
    .bind(caller.id)
    .bind(caller.paused)
    .bind(id)
    .fetch_all(conn)
    .await?;
    Ok(ids)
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
        " AS release_group, ",
        album_columns!(),
        ", ",
        expected_tracks!("c", "c.id"),
        " AS tracks, ",
        tracks_there!("c.id"),
        " AS tracks_on_server, o.status, n.message AS again_text,
                    -- The sorter asks before it takes what is there for right,
                    -- until it has put other files in place.
                    coalesce(iif(?7 AND n.at <= q.replaced_at, NULL, n.reason),
                             iif(?7 AND q.wrong_since IS NOT NULL AND q.replaced_at IS NULL,
                                 'wrong_album', NULL)) AS again,
                    coalesce(q.delivery, 0) AS delivery, q.decision, q.basis, q.edition, q.replace,
                    iif(?7, q.revived, NULL) AS revived,
                    iif(?7, (SELECT d.detail ->> '$.edition.id' FROM sorter_decision d
                             WHERE d.acquisition_id = a.id AND d.kind = 'admin_chose'
                             ORDER BY d.id DESC LIMIT 1), NULL) AS earlier_edition,
                    -- One service that brings the same twice proves nothing.
                    iif(?7, (SELECT json_group_array(json_array(l.value ->> 'recording',
                                                                l.value ->> 'lengthMs'))
                             FROM sorter_decision d
                             JOIN sorter_delivery v ON v.acquisition_id = d.acquisition_id
                                  AND v.delivery = d.delivery AND v.service_id <> o.delivered_by
                             JOIN json_each(d.detail, '$.lengths') l
                             WHERE d.acquisition_id = a.id AND d.kind = 'other_length'
                               AND (l.value ->> 'whole'
                                    OR l.value ->> 'lengthMs' > l.value ->> 'trackMs')),
                        NULL) AS earlier_lengths
             FROM acquisition_offer o
             JOIN acquisition a ON a.id = o.acquisition_id
             JOIN catalog_item c ON c.id = a.catalog_item_id
             LEFT JOIN catalog_item p ON p.id = c.parent_id
             LEFT JOIN acquisition_again n ON n.acquisition_id = a.id
                  AND (n.service_id = o.service_id OR ?7)
             LEFT JOIN acquisition_sorting q ON q.acquisition_id = a.id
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
    .bind(caller.role == ServiceRole::Sorter)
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

pub(crate) async fn is_wanted(conn: &mut SqliteConnection, id: i64) -> Result<bool, DbError> {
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
            return send_back(conn, id, why, text, false, report.at).await;
        }
        _ => {}
    }
    // The sorter tries files of the admin again now and then: until it knows
    // better, its question stays, and also after that it was asked first when
    // it was.
    sqlx::query(
        "UPDATE acquisition_offer AS o SET status = ?1, progress = ?2,
             (code, message, reported_at) = (SELECT iif(tries, o.code, ?3),
                     iif(tries, o.message, ?4), iif(tries OR same, o.reported_at, ?5)
                 FROM (SELECT ?1 = 'sorting' AND o.status IN ('unclear', 'rejected', 'sorting')
                                  AND EXISTS (SELECT 1 FROM acquisition_sorting q
                                      JOIN sorter_delivery v ON v.acquisition_id = q.acquisition_id
                                           AND v.delivery = q.delivery AND v.service IS NULL
                                      WHERE q.acquisition_id = o.acquisition_id) AS tries,
                              ?1 IN ('unclear', 'rejected') AND o.code IS ?3
                                  AND o.status IN ('unclear', 'rejected', 'sorting') AS same)),
             part_since = iif(status = ?1, part_since, NULL),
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
    if report.status == ReportStatus::Delivered && !has_sorter(conn).await? {
        came_unsorted(conn, id, report.at).await?;
        // Files nobody sorted: which edition is there now, nobody knows.
        forget_album(conn, id).await?;
    }
    if matches!(
        report.status,
        ReportStatus::Downloading | ReportStatus::Importing
    ) {
        sqlx::query(
            "UPDATE acquisition_had SET loaded = 1 WHERE acquisition_id = ? AND service_id = ?",
        )
        .bind(id)
        .bind(service)
        .execute(&mut *conn)
        .await?;
    }
    if report.status == ReportStatus::Delivered {
        sqlx::query(concat!(
            "UPDATE acquisition_had SET brought_at = ",
            not_before_wanted!("?1", "?2"),
            " WHERE acquisition_id = ?2 AND service_id = ?3",
        ))
        .bind(ts(report.at))
        .bind(id)
        .bind(service)
        .execute(&mut *conn)
        .await?;
    }
    // With a sorter, files are in place once they are sorted; give_out
    // forgets a delivery that goes there.
    match report.status {
        ReportStatus::Delivered | ReportStatus::Sorted => in_place(conn, id, report.at).await,
        status if status.starts_over() => not_in_place(conn, id).await,
        _ => Ok(()),
    }
}

async fn has_sorter(conn: &mut SqliteConnection) -> Result<bool, DbError> {
    Ok(sorter(conn).await?.is_some())
}

pub(crate) async fn sorter(conn: &mut SqliteConnection) -> Result<Option<i64>, DbError> {
    Ok(
        sqlx::query_scalar("SELECT id FROM acquisition_service WHERE role = 'sorter'")
            .fetch_optional(conn)
            .await?,
    )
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
    sqlx::query(concat!(
        "INSERT INTO acquisition_pass (acquisition_id, service_id, how, message, at)
         VALUES (?1, ?2, ?3, ?4, ",
        not_before_wanted!("?5", "?1"),
        ") ON CONFLICT (acquisition_id, service_id) DO UPDATE SET
             how = excluded.how, message = excluded.message, at = excluded.at",
    ))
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
pub(crate) async fn take_away(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    sqlx::query("DELETE FROM acquisition_offer WHERE acquisition_id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// The files of order `id` were not what was wanted. The adapter that
/// brought them has another try and is told why; the second time it passes
/// the album on, so that this does not go on for ever. `arrived`: the turns
/// may have ended since.
pub(crate) async fn send_back(
    conn: &mut SqliteConnection,
    id: i64,
    why: Again,
    text: Option<&str>,
    arrived: bool,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    // The files are those of the last delivery, whose service may be gone;
    // without any since, those of the last part.
    let by: Option<(i64, bool)> = sqlx::query_as(concat!(
        "SELECT s.id, EXISTS (SELECT 1 FROM acquisition_again n
                              WHERE n.acquisition_id = ?1 AND n.service_id = s.id)
             OR ?2 AND EXISTS (SELECT 1 FROM acquisition_had w JOIN acquisition a ON a.id = ?1
                               WHERE w.acquisition_id = ?1 AND w.service_id = s.id
                                 AND w.wrong_at >= coalesce(a.submitted_at, ''))
         FROM acquisition_service s
         WHERE s.paused_at IS NULL AND s.id = coalesce(iif(
             EXISTS (SELECT 1 FROM acquisition_offer o WHERE o.acquisition_id = ?1 AND ",
        has_files!(),
        "),
             (SELECT delivered_by FROM acquisition_offer WHERE acquisition_id = ?1),
             (SELECT service_id FROM acquisition_pass
              WHERE acquisition_id = ?1 AND how = 'partial' ORDER BY at DESC LIMIT 1)),
             (SELECT h.service_id FROM acquisition_had h JOIN acquisition a ON a.id = ?1
              WHERE ?2 AND h.acquisition_id = ?1
                AND h.brought_at >= coalesce(a.submitted_at, '')
              ORDER BY h.brought_at DESC LIMIT 1))",
    ))
    .bind(id)
    .bind(arrived)
    .fetch_optional(&mut *conn)
    .await?;
    // Only a part of the album is meant, and the next adapter is at work
    // already.
    let (at_work,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM acquisition_offer o
                        JOIN acquisition_service s ON s.id = o.service_id AND s.role = 'adapter'
                        WHERE o.acquisition_id = ? AND o.status <> 'delivered')",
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
    sqlx::query(concat!(
        "INSERT INTO acquisition_again (acquisition_id, service_id, reason, message, at)
         VALUES (?1, ?2, ?3, ?4, ",
        not_before_wanted!("?5", "?1"),
        ") ON CONFLICT (acquisition_id) DO UPDATE SET service_id = excluded.service_id,
             reason = excluded.reason, message = excluded.message, at = excluded.at",
    ))
    .bind(id)
    .bind(by)
    .bind(why.as_str())
    .bind(text)
    .bind(ts(now))
    .execute(&mut *conn)
    .await?;
    sqlx::query(concat!(
        "UPDATE acquisition_had SET wrong_at = ",
        not_before_wanted!("?1", "?2"),
        " WHERE acquisition_id = ?2 AND service_id = ?3",
    ))
    .bind(ts(now))
    .bind(id)
    .bind(by)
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
pub(crate) async fn offer(
    conn: &mut SqliteConnection,
    id: i64,
    to: i64,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query(concat!(
        "INSERT INTO acquisition_offer (acquisition_id, service_id, offered_at)
         VALUES (?1, ?2, ",
        not_before_wanted!("?3", "?1"),
        ")",
    ))
    .bind(id)
    .bind(to)
    .bind(ts(now))
    .execute(&mut *conn)
    .await?;
    had(conn, id, to).await
}

/// Service `by` has, or had, order `id`.
async fn had(conn: &mut SqliteConnection, id: i64, by: i64) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO acquisition_had (acquisition_id, service_id) VALUES (?, ?)
         ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(by)
    .execute(conn)
    .await?;
    Ok(())
}

/// Keep since when the files of order `id` are in place: from the first
/// time somebody said so, until work on it begins anew.
async fn in_place(conn: &mut SqliteConnection, id: i64, now: DateTime<Utc>) -> Result<(), DbError> {
    sqlx::query(concat!(
        "INSERT INTO acquisition_delivery (acquisition_id, delivered_at) VALUES (?1, ",
        not_before_wanted!("?2", "?1"),
        ") ON CONFLICT (acquisition_id) DO UPDATE SET delivered_at = excluded.delivered_at
             WHERE delivered_at < (SELECT submitted_at FROM acquisition WHERE id = ?1)",
    ))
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

/// Whether files were brought for order `id`. A part of the album may have
/// been passed on already.
pub(crate) async fn was_delivered(conn: &mut SqliteConnection, id: i64) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT EXISTS (SELECT 1 FROM acquisition_offer o WHERE o.acquisition_id = ?1 AND ",
        has_files!(),
        ") OR EXISTS (SELECT 1 FROM acquisition_pass p WHERE p.acquisition_id = ?1
                            AND p.how = 'partial')",
    ))
    .bind(id)
    .fetch_one(conn)
    .await?)
}

/// An admin does not want the files order `id` has, whoever brought them: the
/// number of tracks its former source had, or the sorter counted, says nothing
/// any more, and [`are_refused`] from now on.
pub(crate) async fn refuse_files(
    conn: &mut SqliteConnection,
    id: i64,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query("UPDATE acquisition SET source_tracks = NULL WHERE id = ?")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    sqlx::query(concat!(
        "INSERT INTO acquisition_sorting (acquisition_id, delivery, refused_at) VALUES (?1, 0, ",
        not_before_wanted!("?2", "?1"),
        ") ON CONFLICT (acquisition_id) DO UPDATE SET refused_at = excluded.refused_at,
             album = NULL",
    ))
    .bind(id)
    .bind(ts(now))
    .execute(conn)
    .await?;
    Ok(())
}

/// Whether an admin did not want the files of order `id` since it was put on
/// the list. What another source has is no news then.
pub(crate) async fn are_refused(conn: &mut SqliteConnection, id: i64) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM acquisition_sorting q
                        JOIN acquisition a ON a.id = q.acquisition_id
                        WHERE a.id = ? AND q.refused_at >= coalesce(a.submitted_at, ''))",
    )
    .bind(id)
    .fetch_one(conn)
    .await?)
}

/// Whether the sorter goes on with the files that came for order `id`, which
/// is there, and nobody looks for others.
pub(crate) async fn is_still_to_sort(
    conn: &mut SqliteConnection,
    id: i64,
) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT EXISTS (SELECT 1 FROM acquisition a WHERE a.id = ? AND ",
        still_to_sort!(),
        " AND NOT EXISTS (SELECT 1 FROM sorter_correction k
                          WHERE k.acquisition_id = a.id AND k.state = 'open'
                            AND k.kind IN ('poor', 'take')))"
    ))
    .bind(id)
    .fetch_one(conn)
    .await?)
}

/// Order `id` has arrived by the word of an admin or a match: no service has
/// it any more. Taken back, it starts with the first like a new one.
pub(crate) async fn forget_turns(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    for forgotten in [
        "DELETE FROM acquisition_offer WHERE acquisition_id = ?",
        "DELETE FROM acquisition_pass WHERE acquisition_id = ?",
        "DELETE FROM acquisition_again WHERE acquisition_id = ?",
        "DELETE FROM acquisition_delivery WHERE acquisition_id = ?",
    ] {
        sqlx::query(forgotten).bind(id).execute(&mut *conn).await?;
    }
    end_take(conn, id).await
}

/// Service `id` is about to be removed: if it is the sorter, what it had
/// waits for the music server as if there had never been one.
pub(crate) async fn sorter_removed(
    conn: &mut SqliteConnection,
    id: i64,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    give_up(conn, id).await?;
    // What it sorted is with nobody: another sorter has no use for it.
    sqlx::query(
        "UPDATE acquisition_offer SET service_id = NULL
         WHERE status = 'sorted' AND service_id = ?",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?;
    // Files no adapter brought, or one that is gone: the adapters go on.
    sqlx::query(
        "DELETE FROM acquisition_offer WHERE delivered_by IS NULL AND service_id =
             (SELECT id FROM acquisition_service WHERE id = ? AND role = 'sorter')",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?;
    let orders: Vec<i64> = sqlx::query_scalar(
        "UPDATE acquisition_offer SET service_id = delivered_by, status = 'delivered',
             part_since = NULL, code = NULL, message = NULL
         WHERE service_id = (SELECT id FROM acquisition_service WHERE id = ? AND role = 'sorter')
         RETURNING acquisition_id",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    for order in orders {
        forget_album(conn, order).await?;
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
    tidy(conn).await?;
    take_back(conn, now).await?;
    to_the_sorter(conn).await?;
    // Only now: what goes to the sorter is not in place yet.
    sqlx::query(
        "UPDATE acquisition_sorting AS q SET replaced_at =
             (SELECT delivered_at FROM acquisition_delivery d
              WHERE d.acquisition_id = q.acquisition_id)
         WHERE q.wrong_since IS NOT NULL AND q.replaced_at IS NULL",
    )
    .execute(&mut *conn)
    .await?;
    wake_rested(conn, now).await?;
    hand_to_adapters(conn, now).await
}

/// Forget what is no longer true, whatever the time: albums nobody wants,
/// or wants again since, and what a service has that is gone or paused.
async fn tidy(conn: &mut SqliteConnection) -> Result<(), DbError> {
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
        // Nobody wants it any more: better files neither.
        "UPDATE sorter_correction SET state = 'ended' WHERE state = 'open'
             AND kind IN ('poor', 'take') AND acquisition_id NOT IN
                 (SELECT a.id FROM acquisition a JOIN request_item i ON i.acquisition_id = a.id
                  WHERE a.state <> 'cancelled' AND i.decision = 'approved')",
        // From before it was withdrawn and requested again.
        "DELETE FROM acquisition_offer WHERE offered_at <
             (SELECT submitted_at FROM acquisition a WHERE a.id = acquisition_id)",
        "DELETE FROM acquisition_pass WHERE at <
             (SELECT submitted_at FROM acquisition a WHERE a.id = acquisition_id)",
        "DELETE FROM acquisition_again WHERE at <
             (SELECT submitted_at FROM acquisition a WHERE a.id = acquisition_id)",
        // Its service was removed before it delivered.
        "DELETE FROM acquisition_offer WHERE service_id IS NULL AND rest_until IS NULL
             AND coalesce(status, '') NOT IN ('delivered', 'sorted')",
        // Not begun, and its service was paused since.
        "DELETE FROM acquisition_offer WHERE status IS NULL AND service_id IN
             (SELECT id FROM acquisition_service WHERE role = 'adapter' AND paused_at IS NOT NULL)",
    ] {
        sqlx::query(left).execute(&mut *conn).await?;
    }
    forget_answers(conn).await
}

/// Take albums from adapters that said nothing for a day, and those of
/// whose files Starr has seen for a day that they are only a part of the
/// album. What waits for the sorter is not in place yet, and of what it found
/// whole nothing is left to bring.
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
    sqlx::query(concat!(
        "UPDATE acquisition_offer AS o SET part_since = ?
         WHERE o.part_since IS NULL AND NOT ",
        sorted_whole!("o.acquisition_id"),
        " AND (o.status = 'sorted'
                OR o.status = 'delivered' AND (o.service_id IS NULL OR o.service_id = o.delivered_by))
           AND EXISTS (SELECT 1 FROM acquisition a WHERE a.id = o.acquisition_id
                       AND a.state = 'partially_available')",
    ))
    .bind(ts(now))
    .execute(&mut *conn)
    .await?;
    let partial: Vec<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT o.acquisition_id, o.delivered_by FROM acquisition_offer o
         JOIN acquisition a ON a.id = o.acquisition_id
         WHERE a.state = 'partially_available' AND o.part_since <= ?",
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
    let delivered: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT o.acquisition_id, s.id FROM acquisition_offer o
         JOIN acquisition a ON a.id = o.acquisition_id
         JOIN acquisition_service s ON s.role = 'sorter'
         WHERE o.status = 'delivered' AND o.service_id IS NOT s.id
           AND (a.state <> 'partially_available' OR o.reported_at >= s.created_at)
         ORDER BY o.seq",
    )
    .fetch_all(&mut *conn)
    .await?;
    for (id, sorter) in delivered {
        sqlx::query(
            "UPDATE acquisition_offer SET service_id = ?, part_since = NULL
             WHERE acquisition_id = ?",
        )
        .bind(sorter)
        .bind(id)
        .execute(&mut *conn)
        .await?;
        had(conn, id, sorter).await?;
        to_the_end(conn, id).await?;
        begin_delivery(conn, id).await?;
        not_in_place(conn, id).await?;
    }
    Ok(())
}

/// Give order `id` a later position than any other: a service that continues
/// from the last one it got finds it.
pub(crate) async fn to_the_end(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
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
         FROM acquisition a JOIN catalog_item c ON c.id = a.catalog_item_id
         WHERE a.id IN ",
        wanted_ids!(),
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
            // A silent one may still write there, and bring it.
            Turn::Rest { .. }
                if !ways.iter().any(|(_, how)| *how == Some(Pass::Silent))
                    && ask_about_the_best(conn, album.id, now).await? => {}
            Turn::Rest { unavailable } => {
                let status = if unavailable {
                    ReportStatus::Unavailable
                } else {
                    ReportStatus::NotFound
                };
                sqlx::query(concat!(
                    "INSERT INTO acquisition_offer
                         (acquisition_id, status, message, reported_at, rest_until, offered_at)
                     VALUES (?1, ?2, (SELECT message FROM acquisition_pass
                                      WHERE acquisition_id = ?1 AND message IS NOT NULL
                                      ORDER BY at DESC LIMIT 1), ?3, ?4, ",
                    not_before_wanted!("?3", "?1"),
                    ")",
                ))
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

/// All services had their turn with order `id`. If they brought something and
/// none of it could be used, the sorter gets the best of it again, to ask
/// the admin. Not if they want better files than those that are there: what
/// came was none, and an open question would end the search. Returns whether
/// it is asked.
async fn ask_about_the_best(
    conn: &mut SqliteConnection,
    id: i64,
    now: DateTime<Utc>,
) -> Result<bool, DbError> {
    let Some(sorter) = sorter(conn).await? else {
        return Ok(false);
    };
    if poor_is_open(conn, id).await? {
        return Ok(false);
    }
    let Some(best) = best_returned(conn, id, now).await? else {
        return Ok(false);
    };
    bring_again(conn, id, sorter, best, now).await?;
    Ok(true)
}

/// The sorter gets delivery `old` of order `id`, which nobody has, once more.
/// With nobody who brought it: nobody gets it back.
pub(crate) async fn bring_again(
    conn: &mut SqliteConnection,
    id: i64,
    sorter: i64,
    old: i64,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    offer(conn, id, sorter, now).await?;
    sqlx::query(
        "UPDATE acquisition_offer SET status = 'delivered', reported_at = ?
         WHERE acquisition_id = ?",
    )
    .bind(ts(now))
    .bind(id)
    .execute(&mut *conn)
    .await?;
    revive(conn, id, old).await
}

fn wanted_album(row: WantedRow, reader: ServiceRole) -> WantedAlbum {
    let basis = row.basis.unwrap_or_default();
    let decision = row.decision.map(|id| Decision {
        id,
        basis,
        edition: mbid(row.edition.as_deref()),
        replace: row.replace,
    });
    // Of a newer release, whatever cannot be read says nothing.
    let lengths: Vec<(Uuid, u32)> = row
        .earlier_lengths
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    WantedAlbum {
        earlier: Earlier {
            edition: mbid(row.earlier_edition.as_deref()),
            lengths,
            revived: row.revived,
        },
        sorting: (reader == ServiceRole::Sorter).then_some((row.delivery, decision)),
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
