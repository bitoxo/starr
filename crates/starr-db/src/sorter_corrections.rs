//! What an admin takes back of the decisions about an album
//! (`sorter_correction`), and what follows from it: files like the refused
//! ones are not taken again, an album is wanted again or looked for once
//! more, and one an admin put back is right from then on.
//!
//! Only the sorter moves files. A word that needs that stays open until it
//! says what came of it, and is for one state of the album's folder (`run`):
//! nothing is done for a page that was read before the last change.

use std::collections::HashSet;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use sqlx::SqliteConnection;
use starr_core::service_report::{Again, ReportStatus, ServiceReport};
use starr_core::sorting::{
    Corrected, CorrectionOutcome, Delivered, HeldBin, Holds, Names, SorterDecision,
};
use uuid::Uuid;

use crate::acquisition_interface::{
    bring_again, give_out, is_wanted, refuse_files, send_back, sorter, take_away, was_delivered,
};
use crate::acquisition_services::Caller;
use crate::acquisition_sorting::{KEPT_FOR, SorterWord, forget_album, keep_album};
use crate::requests::{Actor, by_hand, mbid};
use crate::{Database, DbError, ts};

/// So long a rule of the sorter stands against the same files: the catalog,
/// or the rule, may be another one later.
const RULES_HOLD: TimeDelta = TimeDelta::days(30);
/// The bin keeps files for 30 days; the last one is not promised.
const BIN_KEEPS: TimeDelta = TimeDelta::days(29);

/// What is wrong with the files of an album.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// They are another album.
    Wrong,
    /// They are the album, and better ones are wanted.
    Poor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrectionKind {
    Wrong,
    Poor,
    PutBack,
    Take,
}

impl CorrectionKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wrong => "wrong",
            Self::Poor => "poor",
            Self::PutBack => "put_back",
            Self::Take => "take",
        }
    }
}

/// What became of an admin's word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    /// `moves`: the sorter moves files for it as soon as it can.
    Taken { id: Uuid, moves: bool },
    /// It is no album of the wishlist, or nobody wants it.
    NotFound,
    /// No service brought anything for it.
    NothingDelivered,
    /// Nothing is in the bin for it, or not for much longer.
    NothingToPutBack,
    /// The files are others than those the admin saw.
    Outdated,
    /// A delivery is on its way, or the sorter is at work on one.
    InUse,
    /// Something said before is still to be done.
    Open,
    /// Of this delivery nothing is known that could be taken.
    CannotTake,
}

/// A word the sorter has to carry out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenCorrection {
    pub id: Uuid,
    pub acquisition_id: i64,
    pub release_group: Uuid,
    /// Else what is in the bin returns, whatever it is.
    pub wrong: bool,
    pub run: Uuid,
}

/// Files that were refused for an album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedFiles {
    /// By whose word: `wrong`, `poor` or `put_back` of an admin,
    /// `wrong_album` or `incomplete` of the sorter's rules.
    pub reason: String,
    pub audio: Vec<String>,
}

/// What the sorter has to know of an order besides the files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Brief {
    pub refused: Vec<RefusedFiles>,
    /// The admin takes these files, for this edition.
    pub take: Option<(Uuid, Vec<String>)>,
    /// The files of this state of the folder may go for the new ones; `true`:
    /// also for files that are no better.
    pub may_replace: Option<(Uuid, bool)>,
}

/// A word of an admin, for the history.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct PastCorrection {
    pub acquisition_id: i64,
    pub id: String,
    pub kind: String,
    pub delivery: Option<i64>,
    pub by_name: String,
    pub at: DateTime<Utc>,
    pub state: String,
    pub code: Option<String>,
    pub returned: Option<i64>,
    kept: Option<String>,
    pub moved_at: Option<DateTime<Utc>>,
}

impl PastCorrection {
    /// Files that could not be moved.
    #[must_use]
    pub fn kept(&self) -> Names {
        let kept = self.kept.as_deref();
        kept.and_then(|json| serde_json::from_str(json).ok())
            .unwrap_or_default()
    }
}

/// What can be taken back of an album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InPlace {
    pub acquisition_id: i64,
    pub run: Uuid,
    pub bin: Option<HeldBin>,
    /// An admin said that these files are right.
    pub kept_since: Option<DateTime<Utc>>,
}

/// The last day the bin is sure to keep what went there on `day`.
#[must_use]
pub fn kept_until(day: &str) -> Option<NaiveDate> {
    day.parse::<NaiveDate>().ok()?.checked_add_signed(BIN_KEEPS)
}

impl Database {
    /// The admin `actor` does not want the files of album `id`. Wrong ones:
    /// back to the adapter that brought them, as if the sorter had said so;
    /// an album that counts as there is wanted again, and what the music
    /// server has of it says nothing any more (`is_wrong_there!`). For poor
    /// ones a service looks once more, and nothing else changes until better
    /// ones are there.
    ///
    /// `run`: the state of the folder the admin saw. Without it no file is
    /// moved.
    pub async fn refuse_files_there(
        &self,
        id: i64,
        fault: Fault,
        run: Option<Uuid>,
        actor: Actor<'_>,
        now: DateTime<Utc>,
    ) -> Result<Said, DbError> {
        let mut tx = self.begin_write().await?;
        // Said of the files in the folder (`run`), it is no answer to a
        // question about others; and the other way round, those that are
        // there stay what they are.
        let asks = is_asked(&mut tx, id).await?;
        let of_question = asks && run.is_none();
        let there = by_hand::is_there(&mut tx, id).await?;
        let others_only = fault == Fault::Wrong && of_question && there;
        let arrived = match fault {
            Fault::Wrong if !others_only => by_hand::reopen(&mut tx, id, actor, now).await?,
            _ => there,
        };
        if !arrived && !is_wanted(&mut tx, id).await? {
            return Ok(Said::NotFound);
        }
        if fault == Fault::Poor && poor_is_open(&mut tx, id).await? {
            return Ok(Said::Open);
        }
        if !arrived && run.is_none() && !was_delivered(&mut tx, id).await? {
            return Ok(Said::NothingDelivered);
        }
        if let Some(said) = stands_in_the_way(&mut tx, id, run).await? {
            return Ok(said);
        }
        // Better files take the place of those the admin saw.
        if fault == Fault::Poor && run != stored_run(&mut tx, id).await? {
            return Ok(Said::Outdated);
        }
        let moves = fault == Fault::Wrong && run.is_some() && sorter(&mut tx).await?.is_some();
        let (kind, why) = match fault {
            Fault::Wrong => (CorrectionKind::Wrong, Again::WrongAlbum),
            Fault::Poor => (CorrectionKind::Poor, Again::Incomplete),
        };
        let new = New {
            kind,
            delivery: None,
            run,
            // That better ones are wanted is open until they are there.
            open: moves || fault == Fault::Poor,
        };
        if !others_only {
            end_poor(&mut tx, id, "ended").await?;
        }
        let correction = say(&mut tx, id, new, actor.name, now).await?;
        // Those the sorter asks about, or those in the folder.
        sqlx::query(
            "UPDATE sorter_delivery SET refused = ?2 WHERE acquisition_id = ?1
               AND iif(?3, ?2 = 'wrong' AND place IS NULL AND delivery =
                       (SELECT delivery FROM acquisition_sorting WHERE acquisition_id = ?1),
                       place IS 'music')",
        )
        .bind(id)
        .bind(kind.as_str())
        .bind(of_question)
        .execute(&mut *tx)
        .await?;
        if of_question || !asks {
            send_back(&mut tx, id, why, None, arrived && !others_only, now).await?;
        }
        if fault == Fault::Wrong && !others_only {
            refuse_files(&mut tx, id, now).await?;
            sqlx::query(
                "UPDATE acquisition_sorting SET wrong_since = refused_at, replaced_at = NULL
                 WHERE acquisition_id = ?",
            )
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
        if !others_only {
            sqlx::query(
                "UPDATE acquisition_sorting SET kept_since = NULL WHERE acquisition_id = ?",
            )
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
        give_out(&mut tx, now).await?;
        tx.commit().await?;
        Ok(Said::Taken {
            id: correction,
            moves,
        })
    }

    /// What went to the bin last for album `id` returns, and what is there
    /// now goes. `run` as in [`Database::refuse_files_there`].
    pub async fn put_album_back(
        &self,
        id: i64,
        run: Uuid,
        actor: Actor<'_>,
        now: DateTime<Utc>,
    ) -> Result<Said, DbError> {
        let mut tx = self.begin_write().await?;
        if !by_hand::is_there(&mut tx, id).await? && !is_wanted(&mut tx, id).await? {
            return Ok(Said::NotFound);
        }
        let bin: Option<Option<String>> =
            sqlx::query_scalar("SELECT bin FROM acquisition_sorting WHERE acquisition_id = ?")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        let bin = bin.flatten();
        let bin = bin.and_then(|json| serde_json::from_str::<HeldBin>(&json).ok());
        let until = bin.and_then(|bin| kept_until(&bin.day));
        if sorter(&mut tx).await?.is_none() || until.is_none_or(|day| day < now.date_naive()) {
            return Ok(Said::NothingToPutBack);
        }
        if let Some(said) = stands_in_the_way(&mut tx, id, Some(run)).await? {
            return Ok(said);
        }
        let new = New {
            kind: CorrectionKind::PutBack,
            delivery: None,
            run: Some(run),
            open: true,
        };
        let id = say(&mut tx, id, new, actor.name, now).await?;
        tx.commit().await?;
        Ok(Said::Taken { id, moves: true })
    }

    /// Delivery `delivery` of album `id`, which was sent back, is taken after
    /// all, for the edition it fits best. It may take the place of files
    /// Starr put there, in the state `run` if the admin saw one.
    pub async fn take_delivery(
        &self,
        id: i64,
        delivery: i64,
        run: Option<Uuid>,
        actor: Actor<'_>,
        now: DateTime<Utc>,
    ) -> Result<Said, DbError> {
        let mut tx = self.begin_write().await?;
        if !by_hand::is_there(&mut tx, id).await? && !is_wanted(&mut tx, id).await? {
            return Ok(Said::NotFound);
        }
        let Some(sorter) = sorter(&mut tx).await? else {
            return Ok(Said::CannotTake);
        };
        if to_take(&mut tx, id, delivery, now).await?.is_none() {
            return Ok(Said::CannotTake);
        }
        if let Some(said) = stands_in_the_way(&mut tx, id, run).await? {
            return Ok(said);
        }
        // Files that are there may go for it: only those the admin saw.
        let there = stored_run(&mut tx, id).await?;
        if run != there {
            return Ok(Said::Outdated);
        }
        // It returns to the folder of the order: nobody else may have files
        // there, and an adapter that loads would write into it.
        let loads: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM acquisition_offer o
                            JOIN acquisition_service s ON s.id = o.service_id
                            WHERE o.acquisition_id = ? AND (o.status IN ('downloading', 'importing')
                                  OR s.role = 'sorter' AND o.status IS NOT 'sorted'))",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if loads {
            return Ok(Said::InUse);
        }
        let new = New {
            kind: CorrectionKind::Take,
            delivery: Some(delivery),
            run: there,
            open: true,
        };
        let correction = say(&mut tx, id, new, actor.name, now).await?;
        take_away(&mut tx, id).await?;
        bring_again(&mut tx, id, sorter, delivery, now).await?;
        give_out(&mut tx, now).await?;
        tx.commit().await?;
        Ok(Said::Taken {
            id: correction,
            moves: true,
        })
    }

    /// What the sorter `caller` has to move, the oldest word first.
    pub async fn open_corrections(&self, caller: Caller) -> Result<Vec<OpenCorrection>, DbError> {
        if caller.paused {
            return Ok(Vec::new());
        }
        let rows: Vec<(String, i64, Option<String>, String, String)> = sqlx::query_as(concat!(
            "SELECT k.id, k.acquisition_id, ",
            mb_release_group_key!("a.catalog_item_id"),
            ", k.kind, k.run FROM sorter_correction k
             JOIN acquisition a ON a.id = k.acquisition_id
             WHERE k.state = 'open' AND k.kind IN ('wrong', 'put_back') AND k.run IS NOT NULL
             ORDER BY k.at, k.id"
        ))
        .fetch_all(self.pool())
        .await?;
        let read = rows.iter().filter_map(|(id, order, album, kind, run)| {
            Some(OpenCorrection {
                id: parse(id)?,
                acquisition_id: *order,
                release_group: mbid(album.as_deref())?,
                wrong: kind == CorrectionKind::Wrong.as_str(),
                run: parse(run)?,
            })
        });
        Ok(read.collect())
    }

    /// What the sorter has to know of order `id` besides the files.
    pub async fn sorter_brief(&self, id: i64, now: DateTime<Utc>) -> Result<Brief, DbError> {
        let mut tx = self.pool().begin().await?;
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT refused, delivered FROM sorter_delivery
             WHERE acquisition_id = ?1 AND refused IS NOT NULL
               AND (refused NOT IN ('wrong_album', 'incomplete') OR at > ?2) ORDER BY id DESC",
        )
        .bind(id)
        .bind(ts(now - RULES_HOLD))
        .fetch_all(&mut *tx)
        .await?;
        let refused = rows.into_iter().filter_map(|(reason, delivered)| {
            let audio = content(&delivered)?.into_iter().collect();
            Some(RefusedFiles { reason, audio })
        });
        let mut brief = Brief {
            refused: refused.collect(),
            ..Brief::default()
        };
        let open: Vec<(String, Option<i64>, Option<String>)> = sqlx::query_as(
            "SELECT kind, delivery, run FROM sorter_correction
             WHERE acquisition_id = ? AND state = 'open' AND kind IN ('poor', 'take')
             ORDER BY kind = 'take'",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        for (kind, delivery, run) in open {
            let take = kind == CorrectionKind::Take.as_str();
            // For better files than those Starr has no record of: it asks.
            let run = run.as_deref().and_then(parse);
            let run = run.or((!take).then(Uuid::nil));
            brief.may_replace = run.map(|run| (run, take));
            if let Some(delivery) = delivery.filter(|_| take) {
                brief.take = to_take(&mut tx, id, delivery, now).await?;
            }
        }
        Ok(brief)
    }

    /// What came of correction `id`, says the sorter `caller`. `None` for one
    /// that never was; `false` if it was closed before, and nothing changes.
    pub async fn finish_correction(
        &self,
        id: Uuid,
        corrected: &Corrected,
        now: DateTime<Utc>,
    ) -> Result<Option<bool>, DbError> {
        let mut tx = self.begin_write().await?;
        let found: Option<(i64, String, String, String)> = sqlx::query_as(
            "SELECT acquisition_id, kind, state, by_name FROM sorter_correction WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(&mut *tx)
        .await?;
        let Some((order, kind, state, by)) = found else {
            return Ok(None);
        };
        if state != "open" {
            return Ok(Some(false));
        }
        if let Some(holds) = &corrected.holds {
            store(&mut tx, order, holds).await?;
        }
        match &corrected.outcome {
            CorrectionOutcome::Refused(code) => close(&mut tx, id, "refused", code).await?,
            CorrectionOutcome::Done {
                returned,
                kept,
                album,
            } => {
                sqlx::query(
                    "UPDATE sorter_correction SET state = 'done', returned = ?, kept = ?,
                         moved_at = ? WHERE id = ?",
                )
                .bind(returned)
                .bind(
                    (kept.count > 0)
                        .then(|| serde_json::to_string(kept))
                        .transpose()?,
                )
                .bind(ts(now))
                .bind(id.to_string())
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "UPDATE sorter_delivery SET place = CASE
                         WHEN place = 'music' THEN 'bin'
                         WHEN ?2 THEN 'music' END
                     WHERE acquisition_id = ?1 AND place IS NOT NULL",
                )
                .bind(order)
                .bind(*returned > 0)
                .execute(&mut *tx)
                .await?;
                if kind == CorrectionKind::PutBack.as_str() {
                    are_right(&mut tx, order, &by, now).await?;
                    keep_album(&mut tx, order, album.as_ref()).await?;
                } else {
                    // The order goes on: the next files are any edition's.
                    forget_album(&mut tx, order).await?;
                }
            }
        }
        give_out(&mut tx, now).await?;
        tx.commit().await?;
        Ok(Some(true))
    }

    /// What admins said about these acquisitions, from the first on.
    pub async fn past_corrections(&self, ids: &[i64]) -> Result<Vec<PastCorrection>, DbError> {
        Ok(sqlx::query_as(
            "SELECT acquisition_id, id, kind, delivery, by_name, at, state, code, returned, kept,
                    moved_at
             FROM sorter_correction
             WHERE acquisition_id IN (SELECT value FROM json_each(?)) ORDER BY at, rowid",
        )
        .bind(serde_json::to_string(ids)?)
        .fetch_all(self.pool())
        .await?)
    }

    /// What can be taken back of these acquisitions.
    pub async fn files_in_place(&self, ids: &[i64]) -> Result<Vec<InPlace>, DbError> {
        type Row = (i64, String, Option<String>, Option<DateTime<Utc>>);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT acquisition_id, run, bin, kept_since FROM acquisition_sorting
             WHERE run IS NOT NULL AND acquisition_id IN (SELECT value FROM json_each(?))
             ORDER BY acquisition_id",
        )
        .bind(serde_json::to_string(ids)?)
        .fetch_all(self.pool())
        .await?;
        let read = rows.iter().filter_map(|(id, run, bin, kept_since)| {
            let bin = bin.as_deref();
            Some(InPlace {
                acquisition_id: *id,
                run: parse(run)?,
                bin: bin.and_then(|json| serde_json::from_str(json).ok()),
                kept_since: *kept_since,
            })
        });
        Ok(read.collect())
    }
}

fn parse(id: &str) -> Option<Uuid> {
    id.parse().ok()
}

struct New {
    kind: CorrectionKind,
    delivery: Option<i64>,
    run: Option<Uuid>,
    open: bool,
}

async fn say(
    conn: &mut SqliteConnection,
    id: i64,
    new: New,
    by: &str,
    now: DateTime<Utc>,
) -> Result<Uuid, DbError> {
    let correction = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sorter_correction (id, acquisition_id, kind, delivery, run, by_name, at, state)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(correction.to_string())
    .bind(id)
    .bind(new.kind.as_str())
    .bind(new.delivery)
    .bind(new.run.map(|run| run.to_string()))
    .bind(by)
    .bind(ts(now))
    .bind(if new.open { "open" } else { "done" })
    .execute(conn)
    .await?;
    Ok(correction)
}

/// Why nothing may be said about the files of order `id` now. `run`: the
/// state of the folder that is meant, if files are to move.
async fn stands_in_the_way(
    conn: &mut SqliteConnection,
    id: i64,
    run: Option<Uuid>,
) -> Result<Option<Said>, DbError> {
    let (open, at_work): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM sorter_correction
                        WHERE acquisition_id = ?1 AND state = 'open' AND kind <> 'poor'),
                EXISTS (SELECT 1 FROM acquisition_offer o
                        JOIN acquisition_service s ON s.id = o.service_id AND s.role = 'sorter'
                        WHERE o.acquisition_id = ?1
                          AND coalesce(o.status, 'delivered') IN ('delivered', 'sorting'))",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await?;
    if open {
        return Ok(Some(Said::Open));
    }
    let Some(run) = run else {
        return Ok(None);
    };
    if stored_run(conn, id).await? != Some(run) {
        return Ok(Some(Said::Outdated));
    }
    Ok(at_work.then_some(Said::InUse))
}

async fn stored_run(conn: &mut SqliteConnection, id: i64) -> Result<Option<Uuid>, DbError> {
    let run: Option<Option<String>> =
        sqlx::query_scalar("SELECT run FROM acquisition_sorting WHERE acquisition_id = ?")
            .bind(id)
            .fetch_optional(conn)
            .await?;
    Ok(run.flatten().as_deref().and_then(parse))
}

pub(crate) async fn poor_is_open(conn: &mut SqliteConnection, id: i64) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sorter_correction
                        WHERE acquisition_id = ? AND state = 'open' AND kind = 'poor')",
    )
    .bind(id)
    .fetch_one(conn)
    .await?)
}

async fn end_poor(conn: &mut SqliteConnection, id: i64, state: &str) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE sorter_correction SET state = ? WHERE acquisition_id = ? AND state = 'open'
             AND kind = 'poor'",
    )
    .bind(state)
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

async fn close(
    conn: &mut SqliteConnection,
    id: Uuid,
    state: &str,
    code: &str,
) -> Result<(), DbError> {
    sqlx::query("UPDATE sorter_correction SET state = ?, code = ? WHERE id = ?")
        .bind(state)
        .bind(code)
        .bind(id.to_string())
        .execute(conn)
        .await?;
    Ok(())
}

/// Whether the sorter waits for a word on files it has for order `id`.
async fn is_asked(conn: &mut SqliteConnection, id: i64) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM acquisition_offer WHERE acquisition_id = ?
                        AND status IN ('unclear', 'rejected'))",
    )
    .bind(id)
    .fetch_one(conn)
    .await?)
}

/// Whether the sorter still has to move files of order `id` for an admin.
pub(crate) async fn is_to_move(conn: &mut SqliteConnection, id: i64) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sorter_correction WHERE acquisition_id = ?
                        AND state = 'open' AND kind IN ('wrong', 'put_back'))",
    )
    .bind(id)
    .fetch_one(conn)
    .await?)
}

/// An admin says that the files order `id` has are right: no others are
/// wanted. Returns whether any were.
pub(crate) async fn end_search(conn: &mut SqliteConnection, id: i64) -> Result<bool, DbError> {
    let ended = sqlx::query(
        "UPDATE sorter_correction SET state = 'ended'
         WHERE acquisition_id = ? AND state = 'open' AND kind IN ('poor', 'take')",
    )
    .bind(id)
    .execute(conn)
    .await?;
    Ok(ended.rows_affected() > 0)
}

/// Order `id` starts over: a delivery that was to be taken is not any more.
pub(crate) async fn end_take(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE sorter_correction SET state = 'ended'
         WHERE acquisition_id = ? AND state = 'open' AND kind = 'take'",
    )
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Files a service brought for order `id` are in place, and nobody compares
/// them with those from before.
pub(crate) async fn came_unsorted(
    conn: &mut SqliteConnection,
    id: i64,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE sorter_correction SET state = 'done', moved_at = ?
         WHERE acquisition_id = ? AND state = 'open' AND kind = 'poor'",
    )
    .bind(ts(now))
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Service `id` is about to be removed. If it is the sorter, nobody carries
/// out what is open, and files that wait for it count as in place.
pub(crate) async fn give_up(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE sorter_correction SET state = 'ended' WHERE state = 'open'
             AND (kind <> 'poor' OR acquisition_id IN
                  (SELECT acquisition_id FROM acquisition_offer WHERE service_id = ?1))
             AND EXISTS (SELECT 1 FROM acquisition_service WHERE id = ? AND role = 'sorter')",
    )
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// The edition delivery `delivery` of order `id` fits best and the checksums
/// of its files; `None` if it was not sent back, is not whole on record, or
/// the sorter may have deleted it.
async fn to_take(
    conn: &mut SqliteConnection,
    id: i64,
    delivery: i64,
    now: DateTime<Utc>,
) -> Result<Option<(Uuid, Vec<String>)>, DbError> {
    let found: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT v.delivered, d.detail ->> '$.edition.id' FROM sorter_decision d
         JOIN sorter_delivery v ON v.acquisition_id = d.acquisition_id
              AND v.delivery = d.delivery AND v.service IS NOT NULL AND v.place IS NULL
         WHERE d.acquisition_id = ?1 AND d.delivery = ?2 AND d.delivery > 0
           AND d.kind IN ('other_length', 'other_names', 'too_little', 'not_all_fit',
                          'wrong_album', 'not_better')
           AND d.detail ->> '$.edition.fit' > 0 AND d.at > ?3
         ORDER BY d.id DESC LIMIT 1",
    )
    .bind(id)
    .bind(delivery)
    .bind(ts(now - KEPT_FOR))
    .fetch_optional(conn)
    .await?;
    Ok(found.and_then(|(delivered, edition)| {
        let audio = content(&delivered)?.into_iter().collect();
        Some((mbid(edition.as_deref())?, audio))
    }))
}

/// The checksums of all files of a delivery (JSON), if all are on record.
fn content(delivered: &str) -> Option<HashSet<String>> {
    let delivered: Delivered = serde_json::from_str(delivered).ok()?;
    let is_whole = usize::try_from(delivered.count).ok()? == delivered.files.len();
    let audio: Option<HashSet<_>> = delivered.files.into_iter().map(|file| file.audio).collect();
    audio.filter(|audio| is_whole && !audio.is_empty())
}

/// Keep what the sorter can take back of order `id`. Returns whether the
/// folder changed since it said so last.
pub(crate) async fn keep_holds(
    conn: &mut SqliteConnection,
    id: i64,
    holds: &Holds,
) -> Result<bool, DbError> {
    if stored_run(conn, id).await? == Some(holds.run) {
        return Ok(false);
    }
    store(conn, id, holds).await?;
    if holds.replaced {
        sqlx::query(
            "UPDATE sorter_delivery SET place = iif(place = 'music', 'bin', NULL)
             WHERE acquisition_id = ? AND place IS NOT NULL",
        )
        .bind(id)
        .execute(conn)
        .await?;
    }
    Ok(true)
}

async fn store(conn: &mut SqliteConnection, id: i64, holds: &Holds) -> Result<(), DbError> {
    let bin = holds.bin.as_ref().map(serde_json::to_string).transpose()?;
    sqlx::query(
        "INSERT INTO acquisition_sorting (acquisition_id, delivery, run, bin) VALUES (?1, 0, ?2, ?3)
         ON CONFLICT (acquisition_id) DO UPDATE SET run = excluded.run, bin = excluded.bin",
    )
    .bind(id)
    .bind(holds.run.to_string())
    .bind(bin)
    .execute(conn)
    .await?;
    Ok(())
}

/// The sorter is done with the files order `id` has, one way or the other.
/// `moved`: they are in the music folder since this report. Called before the
/// report changes who has the order.
pub(crate) async fn outcome(
    conn: &mut SqliteConnection,
    id: i64,
    report: &ServiceReport,
    word: &SorterWord,
    moved: bool,
) -> Result<(), DbError> {
    match report.status {
        ReportStatus::Returned => {
            // Without a word on the files, they were not there.
            let code = match (&word.decisions[..], &word.delivered) {
                ([SorterDecision { kind, .. }, ..], _) => serde_json::to_value(kind)?,
                (_, None) => "gone".into(),
                _ => report.code.as_deref().unwrap_or("incomplete").into(),
            };
            sqlx::query(
                "UPDATE sorter_correction SET state = 'refused', code = ?
                 WHERE acquisition_id = ? AND state = 'open' AND kind = 'take'",
            )
            .bind(code.as_str())
            .bind(id)
            .execute(conn)
            .await?;
        }
        ReportStatus::Sorted => {
            // Files the admin put there themselves are not the delivery that
            // was to be taken.
            let own = word.delivered.as_ref().is_some_and(|came| came.own);
            sqlx::query(
                "UPDATE sorter_correction SET moved_at = ?,
                     state = iif(? AND kind = 'take', 'ended', 'done')
                 WHERE acquisition_id = ? AND state = 'open' AND kind IN ('poor', 'take')",
            )
            .bind(ts(report.at))
            .bind(own)
            .bind(id)
            .execute(&mut *conn)
            .await?;
            // Asked about files that had gone back, an admin took them.
            sqlx::query(
                "UPDATE acquisition_sorting SET kept_since = ? WHERE acquisition_id = ?
                     AND revived IS NOT NULL",
            )
            .bind(ts(report.at))
            .bind(id)
            .execute(&mut *conn)
            .await?;
            if moved {
                sqlx::query(
                    "UPDATE sorter_delivery SET place = 'music' WHERE id =
                         (SELECT max(v.id) FROM sorter_delivery v
                          JOIN acquisition_sorting q ON q.acquisition_id = v.acquisition_id
                               AND q.delivery = v.delivery
                          WHERE v.acquisition_id = ?)",
                )
                .bind(id)
                .execute(&mut *conn)
                .await?;
                allow_those_there(conn, id).await?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The files that are in the folder of order `id` now are not refused any
/// more, under whatever number they came.
async fn allow_those_there(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    let rows: Vec<(i64, String, bool, bool)> = sqlx::query_as(
        "SELECT id, delivered, place IS 'music', refused IS NOT NULL FROM sorter_delivery
         WHERE acquisition_id = ?",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    let read = rows.into_iter().map(|(id, delivered, is_there, refused)| {
        let content = content(&delivered);
        (id, content, is_there, refused)
    });
    let rows: Vec<_> = read.collect();
    let there: Vec<_> = rows.iter().filter(|row| row.2).collect();
    for (row, content, is_there, _) in rows.iter().filter(|row| row.3) {
        if *is_there || content.is_some() && there.iter().any(|there| there.1 == *content) {
            sqlx::query("UPDATE sorter_delivery SET refused = NULL WHERE id = ?")
                .bind(row)
                .execute(&mut *conn)
                .await?;
        }
    }
    Ok(())
}

/// What `by` put back is what order `id` shall have: nobody looks for
/// anything else, and what it replaces is not taken again.
async fn are_right(
    conn: &mut SqliteConnection,
    id: i64,
    by: &str,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    end_poor(conn, id, "ended").await?;
    sqlx::query(
        "UPDATE acquisition_sorting SET wrong_since = NULL, replaced_at = NULL, refused_at = NULL,
             kept_since = ? WHERE acquisition_id = ?",
    )
    .bind(ts(now))
    .bind(id)
    .execute(&mut *conn)
    .await?;
    allow_those_there(conn, id).await?;
    sqlx::query(
        "UPDATE sorter_delivery SET refused = 'put_back' WHERE acquisition_id = ? AND place = 'bin'
             AND coalesce(refused, 'incomplete') IN ('wrong_album', 'incomplete')",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?;
    by_hand::arrive_put_back(conn, id, by, now).await
}
