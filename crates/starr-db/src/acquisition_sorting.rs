//! What the sorter and the admin settle about the files of an album
//! (`acquisition_sorting`): the number of the delivery, the sorter's
//! question and the admin's answer. And what is remembered of it: each
//! delivery as it came (`sorter_delivery`) and what was decided about it
//! (`sorter_decision`), also after the album is there.
//!
//! The rules, all kept in the transaction that reads or writes an answer:
//! an answer is for the question it names, a question is answered once, and
//! both end with the delivery. What the sorter put into the music folder
//! (`album`) counts until the next files are in place there, or an admin does
//! not want them.

use std::collections::BTreeMap;

use chrono::{DateTime, TimeDelta, Utc};
use sqlx::SqliteConnection;
use starr_core::service_report::{ReportStatus, ServiceReport};
use starr_core::sorting::{
    DecidedEdition, DecisionKind, Delivered, Findings, Holds, MAX_FIRST_NAMES, Names, Replacement,
    SortedAlbum, SorterDecision, kept_old,
};
use uuid::Uuid;

use crate::acquisition_interface::{is_wanted, to_the_end};
use crate::requests::mbid;
use crate::{Database, DbError, ts};

/// What the sorter says along with a report, so that one on another delivery
/// or without the admin's last answer is told from a current one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SorterWord {
    /// The delivery it is about. `None` only when it begins with files that
    /// nobody reported.
    pub delivery: Option<i64>,
    /// The last answer it knows of.
    pub decision: Option<String>,
    /// With `unclear`.
    pub findings: Option<Findings>,
    /// With `sorted`; `None` from an older sorter.
    pub album: Option<SortedAlbum>,
    /// With `sorted` and `returned`; empty from an older sorter.
    pub decisions: Vec<SorterDecision>,
    /// With every outcome; `None` from an older sorter.
    pub delivered: Option<Delivered>,
    /// With `sorted`; `None` from an older sorter.
    pub holds: Option<Holds>,
}

/// The admin's last answer, as the sorter gets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub id: String,
    /// The state of the files it is for.
    pub basis: String,
    pub edition: Option<Uuid>,
    /// The sorter's permit.
    pub replace: Option<String>,
}

/// Deliveries of one album that are remembered file by file.
const MAX_REMEMBERED: i64 = 20;
/// So long the sorter keeps what was sent back, less a day or two: a
/// question about files that are about to go helps nobody.
pub(crate) const KEPT_FOR: TimeDelta = TimeDelta::days(28);

/// A delivery as it came, and what was decided about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastDelivery {
    pub acquisition_id: i64,
    pub delivery: i64,
    /// Who brought it; `None` for the admin.
    pub service: Option<String>,
    pub brought_at: Option<DateTime<Utc>>,
    /// When the sorter said last what became of it.
    pub settled_at: Option<DateTime<Utc>>,
    /// `None` when only decisions are left of it.
    pub delivered: Option<Delivered>,
    /// Files like these are not taken for this album again: by whose word
    /// ([`crate::sorter_corrections::RefusedFiles`]).
    pub refused: Option<String>,
    /// Where the files are now: `music`, `bin`, or not known.
    pub place: Option<String>,
    pub decisions: Vec<(SorterDecision, DateTime<Utc>)>,
}

#[derive(sqlx::FromRow)]
struct DeliveryRow {
    acquisition_id: i64,
    delivery: i64,
    service: Option<String>,
    brought_at: DateTime<Utc>,
    at: DateTime<Utc>,
    delivered: String,
    refused: Option<String>,
    place: Option<String>,
}

/// Where the sorter is with an album, for the admin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sorting {
    pub title: String,
    pub release_group: Option<Uuid>,
    pub delivery: i64,
    /// `delivered` until the sorter says something.
    pub status: ReportStatus,
    pub code: Option<String>,
    pub text: Option<String>,
    pub at: Option<DateTime<Utc>>,
    /// Open, with its ID.
    pub question: Option<(String, Findings)>,
    /// What the admin chose for these files, if it still counts.
    pub edition: Option<Uuid>,
    pub replace: bool,
    pub decided_at: Option<DateTime<Utc>>,
    /// The files are those of this delivery, which was sent back.
    pub revived: Option<i64>,
}

/// The admin's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Edition {
        id: Uuid,
        /// When it came out, for the history, if the question does not say it.
        date: Option<String>,
    },
    /// The old files named in the question go to the bin.
    Replace,
}

/// Result of [`Database::answer_sorter`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answered {
    /// The sorter tries again. With what is to be replaced.
    Taken(Option<Replacement>),
    /// The sorter does not have the album.
    NotFound,
    /// It is another question by now, or was answered.
    Outdated,
    /// The question offers no such answer.
    NotOffered,
}

/// SQL: offer `o` is with the sorter, which is not done with it.
macro_rules! with_sorter {
    () => {
        "coalesce(o.status, 'delivered') <> 'sorted' AND EXISTS
             (SELECT 1 FROM acquisition_service h WHERE h.id = o.service_id AND h.role = 'sorter')"
    };
}

#[derive(sqlx::FromRow)]
struct Row {
    title: String,
    release_group: Option<String>,
    delivery: i64,
    status: Option<String>,
    code: Option<String>,
    message: Option<String>,
    reported_at: Option<DateTime<Utc>>,
    question: Option<String>,
    findings: Option<String>,
    decision: Option<String>,
    edition: Option<String>,
    replace: Option<String>,
    decided_at: Option<DateTime<Utc>>,
    revived: Option<i64>,
}

impl Row {
    fn read(self) -> Sorting {
        let status = self.status.as_deref().and_then(ReportStatus::parse);
        let status = status.unwrap_or(ReportStatus::Delivered);
        // A `sorting` can come late, so it does not end a question.
        let open = matches!(status, ReportStatus::Unclear | ReportStatus::Sorting)
            && self.question != self.decision;
        let question = match (self.question, self.findings) {
            // One that a newer release wrote is asked anew before long.
            (Some(id), Some(findings)) if open => serde_json::from_str(&findings)
                .ok()
                .map(|found| (id, found)),
            _ => None,
        };
        Sorting {
            title: self.title,
            release_group: mbid(self.release_group.as_deref()),
            delivery: self.delivery,
            status,
            code: self.code,
            text: self.message,
            at: self.reported_at,
            question,
            edition: mbid(self.edition.as_deref()),
            replace: self.replace.is_some(),
            decided_at: self.decided_at,
            revived: self.revived,
        }
    }
}

impl Database {
    /// Where the sorter is with order `id`; `None` if it does not have it,
    /// or is done.
    pub async fn sorting(&self, id: i64) -> Result<Option<Sorting>, DbError> {
        let mut conn = self.pool().acquire().await?;
        Ok(read(&mut conn, id).await?.map(Row::read))
    }

    /// Give the sorter the answer of the admin `by` to `question` about order
    /// `id`, and keep it for the history.
    pub async fn answer_sorter(
        &self,
        id: i64,
        question: &str,
        answer: Answer,
        by: &str,
        now: DateTime<Utc>,
    ) -> Result<Answered, DbError> {
        let mut tx = self.begin_write().await?;
        let answered = take_answer(&mut tx, id, question, answer, by, now).await?;
        if matches!(answered, Answered::Taken(_)) {
            tx.commit().await?;
        }
        Ok(answered)
    }

    /// What was delivered for these acquisitions and what was decided about
    /// it, each from the first on. What a newer release stored is left out.
    pub async fn past_deliveries(&self, ids: &[i64]) -> Result<Vec<PastDelivery>, DbError> {
        let ids = serde_json::to_string(ids)?;
        let mut tx = self.pool().begin().await?;
        let came: Vec<DeliveryRow> = sqlx::query_as(
            "SELECT acquisition_id, delivery, service, brought_at, at, delivered, refused, place
             FROM sorter_delivery WHERE acquisition_id IN (SELECT value FROM json_each(?)) ORDER BY id",
        )
        .bind(&ids)
        .fetch_all(&mut *tx)
        .await?;
        let decided: Vec<(i64, i64, String, DateTime<Utc>)> = sqlx::query_as(
            "SELECT acquisition_id, delivery, detail, at FROM sorter_decision
             WHERE acquisition_id IN (SELECT value FROM json_each(?)) ORDER BY id",
        )
        .bind(&ids)
        .fetch_all(&mut *tx)
        .await?;
        // By order and delivery. There can be two of one: the admin's own
        // files come under the number the order has.
        let mut past: BTreeMap<(i64, i64), Vec<PastDelivery>> = BTreeMap::new();
        let empty = |acquisition_id, delivery| PastDelivery {
            acquisition_id,
            delivery,
            service: None,
            brought_at: None,
            settled_at: None,
            delivered: None,
            refused: None,
            place: None,
            decisions: Vec::new(),
        };
        for row in came {
            let found = PastDelivery {
                service: row.service,
                brought_at: Some(row.brought_at),
                settled_at: Some(row.at),
                delivered: serde_json::from_str(&row.delivered).ok(),
                refused: row.refused,
                place: row.place,
                ..empty(row.acquisition_id, row.delivery)
            };
            let of = past.entry((row.acquisition_id, row.delivery));
            of.or_default().push(found);
        }
        for (id, delivery, detail, at) in decided {
            if let Ok(decision) = serde_json::from_str(&detail) {
                let of = past.entry((id, delivery)).or_default();
                if of.is_empty() {
                    of.push(empty(id, delivery));
                }
                if let Some(last) = of.last_mut() {
                    last.decisions.push((decision, at));
                }
            }
        }
        Ok(past.into_values().flatten().collect())
    }
}

/// Where the sorter is with order `id`, if somebody still wants it.
pub(crate) async fn open_sorting(
    conn: &mut SqliteConnection,
    id: i64,
) -> Result<Option<Sorting>, DbError> {
    Ok(match read(conn, id).await? {
        Some(row) if is_wanted(conn, id).await? => Some(row.read()),
        _ => None,
    })
}

/// The old files a question is about, for the history.
pub(crate) fn old_names(old: &Replacement) -> Names {
    Names {
        count: u32::try_from(old.files.len()).unwrap_or(u32::MAX),
        first: old.files.iter().take(MAX_FIRST_NAMES).cloned().collect(),
    }
}

/// See [`Database::answer_sorter`]. Changes nothing but for [`Answered::Taken`].
pub(crate) async fn take_answer(
    conn: &mut SqliteConnection,
    id: i64,
    question: &str,
    answer: Answer,
    by: &str,
    now: DateTime<Utc>,
) -> Result<Answered, DbError> {
    let Some(found) = open_sorting(conn, id).await? else {
        return Ok(Answered::NotFound);
    };
    let Some((_, findings)) = found.question.filter(|(open, _)| open == question) else {
        return Ok(Answered::Outdated);
    };
    let (edition, replacement, decision) = match answer {
        Answer::Edition { id, date } => {
            let Some(chosen) = findings.candidates.iter().find(|c| c.edition == id) else {
                return Ok(Answered::NotOffered);
            };
            let (tracks, fit) = (chosen.tracks, chosen.fit);
            let decision = SorterDecision {
                edition: Some(DecidedEdition {
                    id,
                    date: chosen.date.clone().or(date),
                    tracks,
                    fit,
                }),
                left: chosen.left.clone(),
                ..SorterDecision::new(DecisionKind::AdminChose, fit + chosen.left.count)
            };
            (Some(id), None, decision)
        }
        Answer::Replace => match findings.replacement {
            // The question came up with the edition chosen before.
            Some(replacement) => {
                let decision = SorterDecision {
                    old: old_names(&replacement),
                    // The question does not say how many came.
                    ..SorterDecision::new(DecisionKind::AdminReplaced, 0)
                };
                (found.edition, Some(replacement), decision)
            }
            None => return Ok(Answered::NotOffered),
        },
    };
    sqlx::query(
        "UPDATE acquisition_sorting SET decision = question, basis = ?, edition = ?,
             replace = ?, decided_at = ? WHERE acquisition_id = ?",
    )
    .bind(&findings.basis)
    .bind(edition.map(|edition| edition.to_string()))
    .bind(replacement.as_ref().map(|r| &r.token))
    .bind(ts(now))
    .bind(id)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE acquisition_offer SET status = 'sorting', code = NULL, message = NULL,
             reported_at = ? WHERE acquisition_id = ?",
    )
    .bind(ts(now))
    .bind(id)
    .execute(&mut *conn)
    .await?;
    let decision = SorterDecision {
        by: Some(by.to_owned()),
        ..decision
    };
    keep_decision(conn, id, &decision, now).await?;
    if decision.kind == DecisionKind::AdminChose {
        // The rules may see other files of it in another light now.
        forget_own_refusals(conn, id).await?;
    }
    to_the_end(conn, id).await?;
    Ok(Answered::Taken(replacement))
}

/// Keep a decision about the files order `id` has now.
pub(crate) async fn keep_decision(
    conn: &mut SqliteConnection,
    id: i64,
    decision: &SorterDecision,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    let kind = serde_json::to_value(decision.kind)?;
    sqlx::query(
        "INSERT INTO sorter_decision (acquisition_id, delivery, kind, detail, at)
         SELECT acquisition_id, delivery, ?2, ?3, ?4 FROM acquisition_sorting
         WHERE acquisition_id = ?1",
    )
    .bind(id)
    .bind(kind.as_str())
    .bind(serde_json::to_string(decision)?)
    .bind(ts(now))
    .execute(conn)
    .await?;
    Ok(())
}

/// Keep what the sorter says of the files order `id` has, before the report
/// changes who has it. A report that comes again changes nothing.
pub(crate) async fn remember(
    conn: &mut SqliteConnection,
    id: i64,
    report: &ServiceReport,
    word: &SorterWord,
) -> Result<(), DbError> {
    let now = report.at;
    if let Some(delivered) = &word.delivered {
        let before: Option<(Option<String>, Option<String>, String)> = sqlx::query_as(
            "DELETE FROM sorter_delivery WHERE acquisition_id = ?1 AND delivery =
                 (SELECT delivery FROM acquisition_sorting WHERE acquisition_id = ?1)
                 AND (service IS NULL) = ?2 RETURNING refused, place, delivered",
        )
        .bind(id)
        .bind(delivered.own)
        .fetch_optional(&mut *conn)
        .await?;
        let (refused, place, known) = before.unwrap_or_default();
        // An `unclear` or `rejected` can come before any file is read: what
        // they were is known better from the last time.
        let unread = delivered.count == 0 && report.status.needs_admin() && !known.is_empty();
        let came = if unread {
            known
        } else {
            serde_json::to_string(delivered)?
        };
        // Files that were sent back before are still those of whoever
        // brought them, and the admin's are never a service's.
        sqlx::query(
            "INSERT INTO sorter_delivery
                 (acquisition_id, delivery, service_id, service, brought_at, delivered, at,
                  refused, place)
             SELECT q.acquisition_id, q.delivery, iif(?4, NULL, coalesce(old.service_id, s.id)),
                    iif(?4, NULL, coalesce(old.service, s.name)),
                    iif(?4, ?3, coalesce(old.brought_at, h.brought_at, ?3)),
                    ?2, ?3, coalesce(?5, ?6), ?7
             FROM acquisition_sorting q
             LEFT JOIN acquisition_offer o ON o.acquisition_id = q.acquisition_id
             LEFT JOIN acquisition_service s ON s.id = o.delivered_by
             LEFT JOIN acquisition_had h ON h.acquisition_id = q.acquisition_id
                  AND h.service_id = s.id
             LEFT JOIN sorter_delivery old ON old.acquisition_id = q.acquisition_id
                  AND old.delivery = q.revived AND old.service IS NOT NULL
             WHERE q.acquisition_id = ?1",
        )
        .bind(id)
        .bind(came)
        .bind(ts(now))
        .bind(delivered.own)
        .bind(refused_by_rule(report, word))
        .bind(refused)
        .bind(place)
        .execute(&mut *conn)
        .await?;
        sqlx::query(
            "DELETE FROM sorter_delivery WHERE acquisition_id = ?1 AND place IS NULL
                 AND coalesce(refused, '') NOT IN ('wrong', 'poor', 'put_back') AND id NOT IN
                 (SELECT id FROM sorter_delivery WHERE acquisition_id = ?1
                  ORDER BY id DESC LIMIT ?2)",
        )
        .bind(id)
        .bind(MAX_REMEMBERED)
        .execute(&mut *conn)
        .await?;
    }
    if !word.decisions.is_empty() {
        sqlx::query(
            "DELETE FROM sorter_decision WHERE acquisition_id = ?1 AND kind NOT IN
                 ('admin_chose', 'admin_replaced', 'admin_kept_old')
                 AND delivery = (SELECT delivery FROM acquisition_sorting
                                 WHERE acquisition_id = ?1)",
        )
        .bind(id)
        .execute(&mut *conn)
        .await?;
        for decision in &word.decisions {
            keep_decision(conn, id, decision, now).await?;
        }
    }
    Ok(())
}

/// Why files like those the report is about are not taken again, by the
/// sorter's own rules. Only what the files themselves are to blame for, with
/// all editions known: and not another length, as a second service that
/// brings the same one makes it good.
fn refused_by_rule<'a>(report: &'a ServiceReport, word: &SorterWord) -> Option<&'a str> {
    use DecisionKind::{Damaged, NotAllFit, OtherNames, TooLittle, WrongAlbum};
    let decision = word.decisions.first()?;
    let kinds = [Damaged, NotAllFit, OtherNames, TooLittle, WrongAlbum];
    let by_rule = report.status == ReportStatus::Returned
        && decision.all_known
        && kinds.contains(&decision.kind);
    report.code.as_deref().filter(|_| by_rule)
}

pub(crate) async fn forget_own_refusals(
    conn: &mut SqliteConnection,
    id: i64,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE sorter_delivery SET refused = NULL WHERE acquisition_id = ?
             AND refused IN ('wrong_album', 'incomplete')",
    )
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// The best delivery for order `id` that was sent back in this round and that
/// the admin could take as it is: the number of it, unless it was asked
/// about already. One without a single track, or with files that cannot be
/// read, is none; and with a part of the album in place there is no question.
pub(crate) async fn best_returned(
    conn: &mut SqliteConnection,
    id: i64,
    now: DateTime<Utc>,
) -> Result<Option<i64>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT d.delivery FROM sorter_decision d
         JOIN acquisition a ON a.id = d.acquisition_id
         JOIN acquisition_sorting q ON q.acquisition_id = d.acquisition_id
         JOIN sorter_delivery v ON v.acquisition_id = d.acquisition_id
              AND v.delivery = d.delivery AND v.service IS NOT NULL
         WHERE d.acquisition_id = ?1 AND q.album IS NULL
           AND d.kind IN ('other_length', 'other_names', 'too_little', 'not_all_fit',
                          'wrong_album')
           AND d.detail ->> '$.edition.fit' > 0
           AND d.delivery > coalesce(q.revived_until, 0)
           AND d.at >= coalesce(a.submitted_at, '') AND d.at > coalesce(q.refused_at, '')
           AND d.at > ?2
         ORDER BY 1.0 * (d.detail ->> '$.edition.fit') / (d.detail ->> '$.edition.tracks') DESC,
                  d.detail ->> '$.edition.fit' DESC, d.detail ->> '$.left.count', d.delivery DESC
         LIMIT 1",
    )
    .bind(id)
    .bind(ts(now - KEPT_FOR))
    .fetch_optional(conn)
    .await?)
}

/// The sorter has delivery `old` of order `id` once more, as a new one.
pub(crate) async fn revive(conn: &mut SqliteConnection, id: i64, old: i64) -> Result<(), DbError> {
    sqlx::query("UPDATE acquisition_sorting SET revived_until = delivery WHERE acquisition_id = ?")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    begin_delivery(conn, id).await?;
    sqlx::query("UPDATE acquisition_sorting SET revived = ? WHERE acquisition_id = ?")
        .bind(old)
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Acquisition `from` is about to go, as `to` is the same album. What the
/// sorter still had to do for it is no longer asked for.
pub(crate) async fn move_past(
    conn: &mut SqliteConnection,
    from: i64,
    to: i64,
) -> Result<(), DbError> {
    // The numbers count for each apart: below all that are there.
    let below: i64 = sqlx::query_scalar(
        "SELECT min(0, coalesce(min(delivery), 0)) -
                (SELECT max(0, coalesce(max(delivery), 0)) FROM
                     (SELECT delivery, acquisition_id FROM sorter_delivery
                      UNION ALL SELECT delivery, acquisition_id FROM sorter_decision)
                 WHERE acquisition_id = ?1) - 1
         FROM (SELECT delivery, acquisition_id FROM sorter_delivery
               UNION ALL SELECT delivery, acquisition_id FROM sorter_decision)
         WHERE acquisition_id = ?2",
    )
    .bind(from)
    .bind(to)
    .fetch_one(&mut *conn)
    .await?;
    for moved in [
        "UPDATE sorter_delivery SET acquisition_id = ?2, delivery = delivery + ?3
         WHERE acquisition_id = ?1",
        "UPDATE sorter_decision SET acquisition_id = ?2, delivery = delivery + ?3
         WHERE acquisition_id = ?1",
        // What was sent back stays told apart from what was there.
        "UPDATE sorter_correction SET acquisition_id = ?2,
             delivery = iif(kind = 'wrong', delivery + ?3, NULL),
             state = iif(state = 'open', 'ended', state) WHERE acquisition_id = ?1",
    ] {
        sqlx::query(moved)
            .bind(from)
            .bind(to)
            .bind(below)
            .execute(&mut *conn)
            .await?;
    }
    for moved in [
        // The sorter has one note for the album, whichever order it was.
        "INSERT INTO acquisition_sorting (acquisition_id, delivery, run, bin, kept_since, same_since)
         SELECT ?2, 0, run, bin, kept_since, same_since FROM acquisition_sorting
         WHERE acquisition_id = ?1 AND run IS NOT NULL
         ON CONFLICT (acquisition_id) DO UPDATE SET run = excluded.run, bin = excluded.bin,
             kept_since = coalesce(kept_since, excluded.kept_since),
             same_since = excluded.same_since WHERE run IS NULL",
    ] {
        sqlx::query(moved)
            .bind(from)
            .bind(to)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

async fn read(conn: &mut SqliteConnection, id: i64) -> Result<Option<Row>, DbError> {
    let row = sqlx::query_as(concat!(
        "SELECT c.title, ",
        mb_release_group_key!("c.id"),
        " AS release_group, coalesce(q.delivery, 0) AS delivery, o.status, o.code, o.message,
                o.reported_at, iif(",
        answer_waits!("o.acquisition_id"),
        ", NULL, q.question) AS question, q.findings, q.decision, q.edition, q.replace,
                q.decided_at, q.revived
         FROM acquisition_offer o
         JOIN acquisition a ON a.id = o.acquisition_id
         JOIN catalog_item c ON c.id = a.catalog_item_id
         LEFT JOIN acquisition_sorting q ON q.acquisition_id = o.acquisition_id
         WHERE o.acquisition_id = ? AND ",
        with_sorter!()
    ))
    .bind(id)
    .fetch_optional(conn)
    .await?;
    Ok(row)
}

/// The sorter gets new files for order `id`: nothing said about the ones
/// before counts for them.
pub(crate) async fn begin_delivery(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO acquisition_sorting (acquisition_id, delivery) VALUES (?, 1)
         ON CONFLICT (acquisition_id) DO UPDATE SET delivery = delivery + 1, question = NULL,
             findings = NULL, decision = NULL, basis = NULL, edition = NULL, replace = NULL,
             decided_at = NULL, revived = NULL",
    )
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Order `id` has the files of `album` now, whatever it had before. The
/// newest word counts: that of a former source no longer does.
pub(crate) async fn keep_album(
    conn: &mut SqliteConnection,
    id: i64,
    album: Option<&SortedAlbum>,
) -> Result<(), DbError> {
    let Some(album) = album else {
        return forget_album(conn, id).await;
    };
    sqlx::query("UPDATE acquisition_sorting SET album = ? WHERE acquisition_id = ?")
        .bind(serde_json::to_string(album)?)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE acquisition SET source_tracks = NULL WHERE id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Order `id` has other files now, or none: the usual edition counts again.
pub(crate) async fn forget_album(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    sqlx::query("UPDATE acquisition_sorting SET album = NULL WHERE acquisition_id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Album `album` is wanted from the source `instance`. If that is not the
/// wishlist, it brings its own edition: what the sorter had says nothing
/// about it, unless the album is there.
pub(crate) async fn forget_album_elsewhere(
    conn: &mut SqliteConnection,
    album: i64,
    instance: i64,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE acquisition_sorting SET album = NULL
         WHERE album IS NOT NULL
           AND acquisition_id IN (SELECT id FROM acquisition
                                  WHERE catalog_item_id = ?1 AND state <> 'available')
           AND EXISTS (SELECT 1 FROM service_instance
                       WHERE id = ?2 AND adapter_type <> 'wishlist')",
    )
    .bind(album)
    .bind(instance)
    .execute(conn)
    .await?;
    Ok(())
}

/// Order `id` is wanted again. Files no music server shows any of may be gone
/// since: then they say nothing about the next ones.
pub(crate) async fn forget_gone_album(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    sqlx::query(concat!(
        "UPDATE acquisition_sorting SET album = NULL WHERE acquisition_id = ?1 AND album IS NOT NULL
           AND (SELECT ",
        tracks_there!("a.catalog_item_id"),
        " FROM acquisition a WHERE a.id = ?1) = 0"
    ))
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Forget questions and answers about files the sorter no longer has; their
/// number stays.
pub(crate) async fn forget_answers(conn: &mut SqliteConnection) -> Result<(), DbError> {
    sqlx::query(concat!(
        "UPDATE acquisition_sorting SET question = NULL, findings = NULL, decision = NULL,
             basis = NULL, edition = NULL, replace = NULL, decided_at = NULL
         WHERE (question IS NOT NULL OR decision IS NOT NULL) AND acquisition_id NOT IN
             (SELECT o.acquisition_id FROM acquisition_offer o WHERE ",
        with_sorter!(),
        ")"
    ))
    .execute(conn)
    .await?;
    Ok(())
}

/// Whether a report of the sorter, which has order `id`, is about the files
/// it has now, and knows the admin's last answer.
pub(crate) async fn is_current(
    conn: &mut SqliteConnection,
    id: i64,
    status: ReportStatus,
    word: &SorterWord,
) -> Result<bool, DbError> {
    let (sorted, told, delivery, decision): (bool, bool, i64, Option<String>) = sqlx::query_as(
        "SELECT coalesce(o.status, '') = 'sorted',
                coalesce(o.status, '') IN ('unclear', 'rejected'), coalesce(q.delivery, 0),
                q.decision
         FROM acquisition_offer o
         LEFT JOIN acquisition_sorting q ON q.acquisition_id = o.acquisition_id
         WHERE o.acquisition_id = ?",
    )
    .bind(id)
    .fetch_one(conn)
    .await?;
    let Some(about) = word.delivery else {
        // Files of the admin that nobody reported. After an outcome, it is a
        // late one: the sorter knows the number by then.
        return Ok(status == ReportStatus::Sorting && !told);
    };
    Ok(about == delivery
        // Done is done, whatever the admin said meanwhile; and nothing that
        // comes late undoes it. Where nothing was done, their word counts.
        && (status == ReportStatus::Sorted && !kept_old(&word.decisions)
            || !sorted && word.decision == decision))
}

/// Keep what a report on order `id` asks. One that asks nothing ends the
/// question, but for `sorting`: that only says that the work begins.
pub(crate) async fn note(
    conn: &mut SqliteConnection,
    id: i64,
    report: &ServiceReport,
    findings: Option<&Findings>,
) -> Result<(), DbError> {
    if report.status == ReportStatus::Sorting {
        return Ok(());
    }
    let Some(findings) = findings else {
        sqlx::query(
            "UPDATE acquisition_sorting SET question = NULL, findings = NULL, basis = NULL,
                 edition = NULL, replace = NULL, decided_at = NULL WHERE acquisition_id = ?",
        )
        .bind(id)
        .execute(conn)
        .await?;
        return Ok(());
    };
    let text = serde_json::to_string(findings)?;
    // The same question keeps its ID: the admin may be reading it. A permit
    // is used up with the first try; an edition holds as long as the files
    // are the same. That they had changed is said once, with the answer that
    // was not carried out, and stays with the question.
    sqlx::query(
        "INSERT INTO acquisition_sorting (acquisition_id, delivery, question, findings)
         VALUES (?1, 0, ?2, ?3)
         ON CONFLICT (acquisition_id) DO UPDATE SET
             (question, findings) = (SELECT iif(same, question, ?2), iif(same, findings, ?3)
                 FROM (SELECT question IS NOT decision AND json_remove(findings, '$.changed')
                                  IS json_remove(?3, '$.changed') AS same)),
             replace = NULL, edition = iif(basis IS ?4, edition, NULL),
             decided_at = iif(basis IS ?4, decided_at, NULL)",
    )
    .bind(id)
    .bind(Uuid::new_v4().to_string())
    .bind(text)
    .bind(&findings.basis)
    .execute(conn)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Another length can turn out to be right, and with editions unknown
    /// the rule may have seen too little.
    #[test]
    fn a_rule_refuses_only_what_the_files_are_to_blame_for() {
        use DecisionKind::{NotAllFit, OtherLength, WrongAlbum};
        let of = |status, kind, all_known| {
            let code = (status == ReportStatus::Returned).then_some("incomplete");
            let report = ServiceReport::new(status, None, code, None, Utc::now()).unwrap();
            let word = SorterWord {
                decisions: vec![SorterDecision {
                    all_known,
                    ..SorterDecision::new(kind, 1)
                }],
                ..SorterWord::default()
            };
            refused_by_rule(&report, &word).is_some()
        };
        let returned = ReportStatus::Returned;
        assert!(of(returned, WrongAlbum, true) && of(returned, NotAllFit, true));
        assert!(!of(returned, NotAllFit, false));
        assert!(!of(returned, OtherLength, true));
        assert!(!of(ReportStatus::Sorted, NotAllFit, true));
    }
}
