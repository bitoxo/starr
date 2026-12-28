//! What the sorter and the admin settle about the files of an album
//! (`acquisition_sorting`): the number of the delivery, the sorter's
//! question and the admin's answer.
//!
//! The rules, all kept in the transaction that reads or writes an answer:
//! an answer is for the question it names, a question is answered once, and
//! both end with the delivery. What the sorter put into the music folder
//! (`album`) counts until the next files are in place there, or an admin does
//! not want them.

use chrono::{DateTime, Utc};
use sqlx::SqliteConnection;
use starr_core::service_report::{ReportStatus, ServiceReport};
use starr_core::sorting::{Findings, Replacement, SortedAlbum};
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
}

/// The admin's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Edition(Uuid),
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

    /// Give the sorter the admin's answer to `question` about order `id`.
    pub async fn answer_sorter(
        &self,
        id: i64,
        question: &str,
        answer: Answer,
        now: DateTime<Utc>,
    ) -> Result<Answered, DbError> {
        let mut tx = self.begin_write().await?;
        let found = match read(&mut tx, id).await? {
            Some(row) if is_wanted(&mut tx, id).await? => row.read(),
            _ => return Ok(Answered::NotFound),
        };
        let Some((_, findings)) = found.question.filter(|(open, _)| open == question) else {
            return Ok(Answered::Outdated);
        };
        let (edition, replacement) = match answer {
            Answer::Edition(edition) => {
                let offered = findings.candidates.iter().any(|c| c.edition == edition);
                if !offered {
                    return Ok(Answered::NotOffered);
                }
                (Some(edition), None)
            }
            Answer::Replace => match findings.replacement {
                // The question came up with the edition chosen before.
                Some(replacement) => (found.edition, Some(replacement)),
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
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE acquisition_offer SET status = 'sorting', code = NULL, message = NULL,
                 reported_at = ? WHERE acquisition_id = ?",
        )
        .bind(ts(now))
        .bind(id)
        .execute(&mut *tx)
        .await?;
        to_the_end(&mut tx, id).await?;
        tx.commit().await?;
        Ok(Answered::Taken(replacement))
    }
}

async fn read(conn: &mut SqliteConnection, id: i64) -> Result<Option<Row>, DbError> {
    let row = sqlx::query_as(concat!(
        "SELECT c.title, ",
        mb_release_group_key!("c.id"),
        " AS release_group, coalesce(q.delivery, 0) AS delivery, o.status, o.code, o.message,
                o.reported_at, q.question, q.findings, q.decision, q.edition, q.replace,
                q.decided_at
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
             decided_at = NULL",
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
        // comes late undoes it.
        && (status == ReportStatus::Sorted || !sorted && word.decision == decision))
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
