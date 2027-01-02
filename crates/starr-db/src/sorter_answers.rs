//! Answers of an admin to what the sorter asks that can still be undone
//! (`sorter_answer`), and what an admin lets it try once more.
//!
//! An answer waits for [`UNDO_WITHIN`] and is carried out by whoever calls
//! next after that: the sorter, an adapter, an admin or the worker
//! ([`Database::settle_answers`]). Until then nobody is asked
//! (`answer_waits!`) and the sorter hears nothing of it. It is for the
//! question it was given to: nothing comes of it once that is another one.

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::json;
use sqlx::{Connection, SqliteConnection};
use starr_core::sorting::{DecisionKind, SorterDecision};
use uuid::Uuid;

use crate::acquisition_interface::{forget_turns, give_out, to_the_end, wanted_ids};
use crate::acquisition_sorting::{
    Answer, Answered, keep_decision, old_names, open_sorting, take_answer,
};
use crate::audit::{self, ActorKind, AuditEntry};
use crate::requests::{Actor, EventTrigger, by_hand, mbid};
use crate::sorter_corrections::{Fault, Said, are_to_stay, is_to_move, refuse_there};
use crate::{Database, DbError, ts};

/// So long an answer can be undone.
pub const UNDO_WITHIN: TimeDelta = TimeDelta::seconds(10);

/// What an admin says of the files the sorter asks about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Word {
    /// They are this edition.
    Take { question: String, edition: Uuid },
    /// They are another album: back to the service that brought them as
    /// this delivery.
    Again { delivery: i64 },
    /// The old files stay, and are right.
    KeepOld { question: String },
}

impl Word {
    const fn kind(&self) -> &'static str {
        match self {
            Self::Take { .. } => "take",
            Self::Again { .. } => "again",
            Self::KeepOld { .. } => "keep_old",
        }
    }

    /// As in the audit log for an answer that counts at once.
    const fn action(&self) -> &'static str {
        match self {
            Self::Take { .. } => "sorting.choose_edition",
            Self::Again { .. } => "acquisition.wrong_album",
            Self::KeepOld { .. } => "sorting.keep_old",
        }
    }
}

/// Which answer was given, as [`Word::kind`] says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Given {
    Take,
    Again,
    KeepOld,
}

/// What became of an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    Taken,
    /// It was answered, is another question by now, or none.
    Outdated,
    /// The question offers no such edition.
    NotOffered,
    /// It names no old files.
    NoOldFiles,
    /// Something said before is still to be done.
    Open,
    /// A delivery is on its way, or the sorter is at work on one.
    InUse,
}

#[derive(sqlx::FromRow)]
struct Row {
    kind: String,
    question: Option<String>,
    delivery: i64,
    edition: Option<String>,
    by_name: String,
}

impl Row {
    fn word(&self) -> Option<Word> {
        let question = self.question.clone();
        Some(match self.kind.as_str() {
            "take" => Word::Take {
                question: question?,
                edition: mbid(self.edition.as_deref())?,
            },
            "again" => Word::Again {
                delivery: self.delivery,
            },
            "keep_old" => Word::KeepOld {
                question: question?,
            },
            _ => return None,
        })
    }
}

impl Database {
    /// Keep answers of the admin `by` for a while, each about one
    /// acquisition; `batch` undoes them. Says of each what would come of it
    /// now. Only those that are taken are kept, whatever the others are, and
    /// the time to undo them begins once all were looked at.
    pub async fn keep_answers(
        &self,
        answers: &[(i64, Word)],
        by: &str,
        batch: Uuid,
        clock: impl Fn() -> DateTime<Utc> + Send,
    ) -> Result<Vec<Heard>, DbError> {
        let mut tx = self.begin_write().await?;
        let now = clock();
        let mut all = Vec::with_capacity(answers.len());
        for (id, word) in answers {
            // Tried, so that nobody is promised what will not be.
            let mut trial = tx.begin().await?;
            let heard = carry_out(&mut trial, *id, word, by, now).await?;
            trial.rollback().await?;
            if heard == Heard::Taken {
                let edition = match word {
                    Word::Take { edition, .. } => Some(edition.to_string()),
                    _ => None,
                };
                // One that was there was for another question.
                sqlx::query(
                    "INSERT OR REPLACE INTO sorter_answer
                         (acquisition_id, batch, kind, question, delivery, edition, by_name, due_at)
                     SELECT acquisition_id, ?2, ?3, question, delivery, ?4, ?5, ?6
                     FROM acquisition_sorting WHERE acquisition_id = ?1",
                )
                .bind(id)
                .bind(batch.to_string())
                .bind(word.kind())
                .bind(edition)
                .bind(by)
                .bind(ts(now))
                .execute(&mut *tx)
                .await?;
            }
            all.push(heard);
        }
        sqlx::query("UPDATE sorter_answer SET due_at = ? WHERE batch = ?")
            .bind(ts(clock() + UNDO_WITHIN))
            .bind(batch.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(all)
    }

    /// The acquisitions whose answer does not count yet, each with what it
    /// was.
    pub async fn waiting_answers(&self) -> Result<Vec<(i64, Given)>, DbError> {
        Ok(sqlx::query_as(concat!(
            "SELECT a.acquisition_id, a.kind FROM sorter_answer a WHERE ",
            answer_waits!("a.acquisition_id")
        ))
        .fetch_all(self.pool())
        .await?)
    }

    /// Drop the answers of `batch`. False if it is too late for that.
    pub async fn undo_answers(&self, batch: Uuid, now: DateTime<Utc>) -> Result<bool, DbError> {
        let dropped = sqlx::query("DELETE FROM sorter_answer WHERE batch = ? AND due_at > ?")
            .bind(batch.to_string())
            .bind(ts(now))
            .execute(self.pool())
            .await?;
        Ok(dropped.rows_affected() > 0)
    }

    /// Carry out the answers that can no longer be undone. One that cannot be
    /// carried out holds up neither the others nor the caller; it is tried
    /// again with the next call.
    pub async fn settle_answers(&self, now: DateTime<Utc>) -> Result<(), DbError> {
        let due: Vec<i64> = sqlx::query_scalar(
            "SELECT acquisition_id FROM sorter_answer WHERE due_at <= ?
             ORDER BY due_at, acquisition_id",
        )
        .bind(ts(now))
        .fetch_all(self.pool())
        .await?;
        for id in due {
            if let Err(err) = self.settle(id, now).await {
                tracing::error!(%err, acquisition = id, "cannot carry out an admin's answer");
            }
        }
        Ok(())
    }

    async fn settle(&self, id: i64, now: DateTime<Utc>) -> Result<(), DbError> {
        let mut tx = self.begin_write().await?;
        let counts: bool = sqlx::query_scalar(concat!("SELECT ", answer_waits!("?")))
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
        let given: Option<Row> = sqlx::query_as(
            "DELETE FROM sorter_answer WHERE acquisition_id = ? AND due_at <= ?
             RETURNING kind, question, delivery, edition, by_name",
        )
        .bind(id)
        .bind(ts(now))
        .fetch_optional(&mut *tx)
        .await?;
        let Some(given) = given else {
            return Ok(());
        };
        let mut taken = false;
        if let Some(word) = given.word().filter(|_| counts) {
            let mut trial = tx.begin().await?;
            if carry_out(&mut trial, id, &word, &given.by_name, now).await? == Heard::Taken {
                log(&mut trial, id, &word, &given.by_name, now).await?;
                give_out(&mut trial, now).await?;
                trial.commit().await?;
                taken = true;
            } else {
                trial.rollback().await?;
            }
        }
        if !taken {
            let kind = given.kind;
            tracing::info!(acquisition = id, kind, "nothing came of an admin's answer");
        }
        tx.commit().await?;
        Ok(())
    }

    /// The sorter shall try again what it gave up: album `id`, or all whose
    /// files it did not find and, if it asks for the admin itself, those it
    /// waits with. Returns how many.
    pub async fn sort_again(&self, id: Option<i64>, now: DateTime<Utc>) -> Result<u64, DbError> {
        let mut tx = self.begin_write().await?;
        let stuck: Vec<(i64, Option<String>)> = sqlx::query_as(concat!(
            "SELECT o.acquisition_id, iif(o.status = 'rejected', o.code, NULL)
             FROM acquisition_offer o
             JOIN acquisition_service h ON h.id = o.service_id AND h.role = 'sorter'
             WHERE iif(?1 IS NULL,
                       o.status = 'rejected' AND o.code = 'no_files'
                       OR h.state = 'attention'
                          AND coalesce(o.status, 'delivered') IN ('delivered', 'sorting'),
                       o.acquisition_id = ?1 AND o.status = 'rejected')
               AND NOT ",
            answer_waits!("o.acquisition_id"),
            " AND o.acquisition_id IN ",
            wanted_ids!(),
            " ORDER BY o.seq"
        ))
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        for (id, code) in &stuck {
            if let Some(code) = code {
                // Files that were looked at already may be the admin's by
                // now, and are no new delivery.
                let status = if code == "no_files" {
                    "delivered"
                } else {
                    "sorting"
                };
                sqlx::query(
                    "UPDATE acquisition_offer SET status = ?, code = NULL, message = NULL,
                         reported_at = ? WHERE acquisition_id = ?",
                )
                .bind(status)
                .bind(ts(now))
                .bind(id)
                .execute(&mut *tx)
                .await?;
            }
            to_the_end(&mut tx, *id).await?;
        }
        tx.commit().await?;
        Ok(stuck.len() as u64)
    }
}

/// Changes something only for [`Heard::Taken`], or is to be rolled back. What
/// is free after that is still to be given out.
async fn carry_out(
    conn: &mut SqliteConnection,
    id: i64,
    word: &Word,
    by: &str,
    now: DateTime<Utc>,
) -> Result<Heard, DbError> {
    Ok(match word {
        Word::Take { question, edition } => {
            let answer = Answer::Edition {
                id: *edition,
                date: None,
            };
            match take_answer(conn, id, question, answer, by, now).await? {
                Answered::Taken(_) => Heard::Taken,
                Answered::NotFound | Answered::Outdated => Heard::Outdated,
                Answered::NotOffered => Heard::NotOffered,
            }
        }
        Word::Again { delivery } => {
            let actor = Actor {
                trigger: EventTrigger::Admin,
                name: by,
            };
            let delivery = Some(*delivery);
            match refuse_there(conn, id, Fault::Wrong, None, delivery, actor, now).await? {
                Said::Taken { .. } => Heard::Taken,
                Said::Open => Heard::Open,
                Said::InUse => Heard::InUse,
                _ => Heard::Outdated,
            }
        }
        Word::KeepOld { question } => keep_old(conn, id, question, by, now).await?,
    })
}

/// The admin `by` keeps the old files that `question` names, and not those
/// that came: with them the album is there, be it whole or not. No word on
/// the new ones: they are only not needed (`abandoned`).
async fn keep_old(
    conn: &mut SqliteConnection,
    id: i64,
    question: &str,
    by: &str,
    now: DateTime<Utc>,
) -> Result<Heard, DbError> {
    let asked = open_sorting(conn, id).await?.and_then(|at| at.question);
    let Some((_, found)) = asked.filter(|(open, _)| open == question) else {
        return Ok(Heard::Outdated);
    };
    let Some(old) = found.replacement else {
        return Ok(Heard::NoOldFiles);
    };
    if is_to_move(conn, id).await? {
        return Ok(Heard::Open);
    }
    let decision = SorterDecision {
        old: old_names(&old),
        by: Some(by.to_owned()),
        // The question does not say how many came.
        ..SorterDecision::new(DecisionKind::AdminKeptOld, 0)
    };
    keep_decision(conn, id, &decision, now).await?;
    are_to_stay(conn, id, now).await?;
    forget_turns(conn, id).await?;
    let how = "is there with the old files an admin kept";
    by_hand::arrive_with(conn, id, by, how, now).await?;
    Ok(Heard::Taken)
}

async fn log(
    conn: &mut SqliteConnection,
    id: i64,
    word: &Word,
    by: &str,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    let title: String = sqlx::query_scalar(
        "SELECT c.title FROM acquisition a JOIN catalog_item c ON c.id = a.catalog_item_id
         WHERE a.id = ?",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await?;
    let mut details = json!({ "acquisitionId": id });
    if let Word::Take { edition, .. } = word {
        details["edition"] = json!(edition);
    }
    let entry = AuditEntry {
        actor_kind: ActorKind::Admin,
        actor_name: Some(by),
        action: word.action(),
        target: Some(&title),
        details: Some(&details.to_string()),
    };
    audit::write(conn, &entry, now).await
}
