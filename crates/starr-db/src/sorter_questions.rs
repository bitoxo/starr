//! What the sorter leaves to the admin, album by album, and what it decided
//! by itself: for the Inbox, the request and the list of requests.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use starr_core::service_report::ServiceReport;
use starr_core::sorting::{DecisionKind, Findings};

use crate::acquisition_interface::{ReportRow, wanted_ids};
use crate::{Database, DbError, ts};

/// SQL: the decisions that count, of those Starr makes about files: which of
/// several editions they are, what it did not take, and what became of old
/// files. Not that an album fits, what an admin said, or that files came again
/// that were refused before.
macro_rules! decided_kinds {
    () => {
        "('several_editions', 'files_left', 'replaced_old', 'kept_old', 'other_length',
          'other_names', 'too_little', 'not_all_fit', 'wrong_album', 'damaged', 'no_audio',
          'not_better')"
    };
}
pub(crate) use decided_kinds;

/// The largest is the decision to tell of `d`.
macro_rules! newest_first {
    () => {
        "d.at || CASE d.kind WHEN 'replaced_old' THEN 4 WHEN 'several_editions' THEN 3
                     WHEN 'files_left' THEN 2 WHEN 'kept_old' THEN 1 ELSE 0 END"
    };
}

/// How the files in question got to the sorter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Came {
    /// An admin put them there, whatever was asked before.
    Own,
    Brought,
    /// They were sent back before, and nobody brought better ones.
    Revived,
    /// They were set aside before, and an admin wants them after all.
    Taken,
}

/// An album with the sorter, which waits for an admin.
#[derive(Debug, Clone, PartialEq)]
pub struct AskedAlbum {
    /// Its acquisition.
    pub id: i64,
    pub artist: String,
    pub title: String,
    pub poster_path: Option<String>,
    /// The oldest request that wants it.
    pub request: Option<i64>,
    /// It is there; these are other files for it.
    pub available: bool,
    pub report: ServiceReport,
    pub delivery: i64,
    /// Who brought the files, by its name then. `None` for the admin, and if
    /// it is not known.
    pub service: Option<String>,
    pub came: Came,
    /// Better files are looked for. Sorting these ends that.
    pub searching: bool,
    /// What the admin can answer, with the ID that goes with it.
    pub question: Option<(String, Findings)>,
}

#[derive(sqlx::FromRow)]
struct AskedRow {
    id: i64,
    artist: String,
    title: String,
    poster_path: Option<String>,
    request: Option<i64>,
    available: bool,
    #[sqlx(flatten)]
    report: ReportRow,
    delivery: i64,
    service: Option<String>,
    came: Came,
    searching: bool,
    question: Option<String>,
    findings: Option<String>,
}

/// The newest of these decisions about the albums of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewestDecision {
    pub kind: DecisionKind,
    pub at: DateTime<Utc>,
}

/// How many albums Starr decided something about since a day, among those
/// somebody requested.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct DecidedAlbums {
    pub albums: u32,
    /// Old files went for new ones.
    pub replaced: u32,
}

impl Database {
    /// The albums at which the sorter waits for an admin: all, or those of the
    /// acquisitions `ids`. Also while it tries the files of the admin once
    /// more, whose question then keeps its code. Not while the answer can still
    /// be undone.
    pub async fn albums_asked_about(
        &self,
        ids: Option<&[i64]>,
    ) -> Result<Vec<AskedAlbum>, DbError> {
        let ids = ids.map(serde_json::to_string).transpose()?;
        let rows: Vec<AskedRow> = sqlx::query_as(concat!(
            "SELECT a.id, coalesce(p.title, c.title) AS artist, c.title, c.poster_path,
                    (SELECT min(i.request_id) FROM request_item i
                     WHERE i.acquisition_id = a.id AND i.decision = 'approved') AS request,
                    a.state = 'available' AS available, ",
            report_columns!(),
            ", coalesce(q.delivery, 0) AS delivery,
                    coalesce(v.service, b.name) AS service,
                    CASE WHEN v.id IS NOT NULL AND v.service IS NULL THEN 'own'
                         WHEN q.revived IS NULL THEN 'brought'
                         WHEN EXISTS (SELECT 1 FROM sorter_correction k
                                      WHERE k.acquisition_id = a.id AND k.state = 'open'
                                        AND k.kind = 'take') THEN 'taken'
                         ELSE 'revived' END AS came,
                    EXISTS (SELECT 1 FROM sorter_correction p WHERE p.acquisition_id = a.id
                            AND p.state = 'open' AND p.kind = 'poor') AS searching,
                    iif(q.question IS NOT q.decision, q.question, NULL) AS question, q.findings
             FROM acquisition_offer offer
             JOIN acquisition_service h ON h.id = offer.service_id AND h.role = 'sorter'
             JOIN acquisition a ON a.id = offer.acquisition_id
             JOIN catalog_item c ON c.id = a.catalog_item_id
             LEFT JOIN catalog_item p ON p.id = c.parent_id
             LEFT JOIN acquisition_sorting q ON q.acquisition_id = a.id
             LEFT JOIN sorter_delivery v ON v.id =
                  (SELECT max(id) FROM sorter_delivery
                   WHERE acquisition_id = a.id AND delivery = q.delivery)
             LEFT JOIN acquisition_service b ON b.id = offer.delivered_by AND v.id IS NULL
             WHERE (offer.status IN ('unclear', 'rejected')
                    OR offer.status = 'sorting' AND offer.code IS NOT NULL)
               AND NOT ",
            answer_waits!("a.id"),
            "
               AND (?1 IS NULL OR a.id IN (SELECT value FROM json_each(?1)))
               AND a.id IN ",
            wanted_ids!(),
            " ORDER BY offer.reported_at, a.id"
        ))
        .bind(ids)
        .fetch_all(self.pool())
        .await?;
        Ok(rows.into_iter().filter_map(asked).collect())
    }

    /// The last report on each of the acquisitions `ids`, whoever made it.
    pub async fn album_reports(&self, ids: &[i64]) -> Result<Vec<(i64, ServiceReport)>, DbError> {
        #[derive(sqlx::FromRow)]
        struct Row {
            id: i64,
            #[sqlx(flatten)]
            report: ReportRow,
        }
        let rows: Vec<Row> = sqlx::query_as(concat!(
            "SELECT offer.acquisition_id AS id, ",
            report_columns!(),
            " FROM acquisition_offer offer
             WHERE offer.acquisition_id IN (SELECT value FROM json_each(?))"
        ))
        .bind(serde_json::to_string(ids)?)
        .fetch_all(self.pool())
        .await?;
        let reports = rows.into_iter();
        Ok(reports
            .filter_map(|row| Some((row.id, row.report.read()?)))
            .collect())
    }

    /// For which of the requests `ids` Starr decided something about files by
    /// itself, and what it was last. Of what it decided at the same time, that
    /// old files went says most, then which edition they are.
    pub async fn decided_by_starr(
        &self,
        ids: &[i64],
    ) -> Result<BTreeMap<i64, NewestDecision>, DbError> {
        // With max(), the other columns are those of its row.
        let rows: Vec<(i64, String, DateTime<Utc>, String)> = sqlx::query_as(concat!(
            "SELECT i.request_id, d.kind, d.at, max(",
            newest_first!(),
            ") FROM request_item i
             JOIN sorter_decision d ON d.acquisition_id = i.acquisition_id
             WHERE i.request_id IN (SELECT value FROM json_each(?)) AND d.kind IN ",
            decided_kinds!(),
            " GROUP BY i.request_id"
        ))
        .bind(serde_json::to_string(ids)?)
        .fetch_all(self.pool())
        .await?;
        Ok(rows.into_iter().filter_map(newest).collect())
    }

    /// The same for each album there is such a decision about, by acquisition.
    pub async fn decided_by_album(&self) -> Result<BTreeMap<i64, NewestDecision>, DbError> {
        let rows: Vec<(i64, String, DateTime<Utc>, String)> = sqlx::query_as(concat!(
            "SELECT d.acquisition_id, d.kind, d.at, max(",
            newest_first!(),
            ") FROM sorter_decision d WHERE d.kind IN ",
            decided_kinds!(),
            " GROUP BY d.acquisition_id"
        ))
        .fetch_all(self.pool())
        .await?;
        Ok(rows.into_iter().filter_map(newest).collect())
    }

    /// The same as a number of albums, since `since`.
    pub async fn decided_since(&self, since: DateTime<Utc>) -> Result<DecidedAlbums, DbError> {
        Ok(sqlx::query_as(concat!(
            "SELECT count(DISTINCT d.acquisition_id) AS albums,
                    count(DISTINCT iif(d.kind = 'replaced_old', d.acquisition_id, NULL)) AS replaced
             FROM sorter_decision d WHERE d.at >= ? AND d.kind IN ",
            decided_kinds!(),
            " AND EXISTS (SELECT 1 FROM request_item i WHERE i.acquisition_id = d.acquisition_id)"
        ))
        .bind(ts(since))
        .fetch_one(self.pool())
        .await?)
    }
}

fn newest(
    (id, kind, at, _): (i64, String, DateTime<Utc>, String),
) -> Option<(i64, NewestDecision)> {
    let kind = serde_json::from_value(kind.into()).ok()?;
    Some((id, NewestDecision { kind, at }))
}

fn asked(row: AskedRow) -> Option<AskedAlbum> {
    let findings = row
        .findings
        .and_then(|json| serde_json::from_str(&json).ok());
    Some(AskedAlbum {
        id: row.id,
        artist: row.artist,
        title: row.title,
        poster_path: row.poster_path,
        request: row.request,
        available: row.available,
        report: row.report.read()?,
        delivery: row.delivery,
        service: row.service,
        came: row.came,
        searching: row.searching,
        question: row.question.zip(findings),
    })
}
