//! Albums an admin moves from a music source to the wishlist, as part of
//! `requests.submit`.
//!
//! Per artist: read what the source has of the albums; what is there or on
//! its way stays, and so does what the source monitors without Starr having
//! switched it on: it would go on searching. Of the others, stop monitoring
//! what Starr switched on, and only once the source confirms that, put the
//! requests on the wishlist.
//! Whatever is in the way is written down for the admin, who asks again;
//! nothing here repeats itself. A run that dies halfway leaves the wish in
//! the database, and the next run starts the artist over.

use std::collections::HashMap;

use chrono::Utc;
use starr_core::adapters::AdapterError;
use starr_core::jobs::ItemOutcome;
use starr_core::members::Category;
use starr_core::source::{FileState, NaturalKey, Progress};
use starr_db::requests::moves::{CODE_IN_PROGRESS, MoveUnit, Moved};
use starr_db::requests::{SourceTarget, StopUnit};

use super::{
    CODE_NO_NATURAL_KEY, CODE_STILL_MONITORED, SourceUnit, Tally, groups, open_source, per_title,
    scope_of, still_on, still_on_reason, unit_files, writes_stopped,
};
use crate::adapters::AnySource;
use crate::services::Openers;
use crate::{JobContext, JobError};

/// Error code of an album that stays because Starr writes nothing to its
/// source now.
const CODE_WRITES_PAUSED: &str = "writes_paused";

/// Error code of an album its source monitors without Starr knowing that it
/// switched that on: it is not Starr's to stop.
const CODE_NOT_OURS: &str = "not_ours";

/// Error code of an album whose source did not confirm the stop: it may have
/// stopped all the same.
const CODE_UNCONFIRMED: &str = "stop_unconfirmed";

/// Sources that did not answer in this run, by instance, with the code and
/// reason: their other artists are not tried one after the other.
type Silent = HashMap<i64, (&'static str, String)>;

/// Move what is waiting to move. Returns whether there was anything.
pub(super) async fn run(
    ctx: &JobContext,
    openers: Openers<'_>,
    tally: &mut Tally,
) -> Result<bool, JobError> {
    let units = ctx.db.due_moves(Utc::now()).await?;
    if units.is_empty() {
        return Ok(false);
    }
    // Choosing another source calls all moves off, so this is the wishlist;
    // it is closed while no music server is there to tell of arrivals.
    let target = ctx.db.source_target(Category::Music).await?;
    let mut silent = Silent::new();
    for group in groups(units, |u| {
        (u.unit.service_instance_id, u.unit.title_item_id)
    }) {
        if ctx.cancel.is_cancelled() {
            return Err(JobError::Cancelled);
        }
        let targets = group.iter().map(|u| u.unit.target()).collect();
        per_title(tally, targets, async |tally: &mut Tally| {
            let Some(target) = &target else {
                let units: Vec<&StopUnit> = group.iter().map(|u| &u.unit).collect();
                let reason = "the wishlist has no music server";
                return stay(ctx, &units, "no_music_server", reason, tally).await;
            };
            move_title(ctx, openers, &group, target, &mut silent, tally).await
        })
        .await?;
    }
    Ok(true)
}

/// The albums `units` stay with their source for this reason.
async fn stay(
    ctx: &JobContext,
    units: &[&StopUnit],
    code: &str,
    reason: &str,
    tally: &mut Tally,
) -> Result<(), JobError> {
    for unit in units {
        ctx.db
            .record_not_moved(unit.acquisition_id, code, Some(reason), Utc::now())
            .await?;
        tally.push(
            unit.target(),
            ItemOutcome::Failed,
            Some(code),
            format!("not moved to the wishlist: {reason}"),
        );
    }
    Ok(())
}

/// Whether the source has files of `unit`, or it is in its queue.
fn under_way(progress: &Progress, unit: &StopUnit) -> bool {
    let (files, _, queue) = unit_files(&progress.files, &progress.queue.items, unit.keys().unit());
    files != FileState::None || !queue.is_empty()
}

/// Whether the source monitors `unit`.
fn monitored(progress: &Progress, unit: &StopUnit) -> bool {
    unit.keys()
        .unit()
        .is_some_and(|u| progress.item.unit_monitored(u))
}

async fn move_title(
    ctx: &JobContext,
    openers: Openers<'_>,
    group: &[MoveUnit],
    target: &SourceTarget,
    silent: &mut Silent,
    tally: &mut Tally,
) -> Result<(), JobError> {
    let all: Vec<&StopUnit> = group.iter().map(|u| &u.unit).collect();
    let Some(&first) = all.first() else {
        return Ok(());
    };
    // Its service was removed from Starr: nobody left to ask or to stop.
    let Some(conn) = ctx.db.service_connection(first.service_instance_id).await? else {
        return record(ctx, &all, target, tally).await;
    };
    if let Some((code, reason)) = silent.get(&conn.id) {
        return stay(ctx, &all, code, reason, tally).await;
    }
    let source = match open_source(ctx, openers, &conn, first).await? {
        Ok(source) => source,
        Err((code, reason)) => return stay(ctx, &all, code, &reason, tally).await,
    };
    let key = match first.keys().natural_key() {
        Ok(key) => key,
        Err(reason) => return stay(ctx, &all, CODE_NO_NATURAL_KEY, &reason, tally).await,
    };
    let progress = tokio::select! {
        result = source.progress(key) => result,
        () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
    };
    let progress = match progress {
        Ok(progress) => Some(progress),
        // The artist is not there: nothing to stop.
        Err(AdapterError::NotFound(_)) => None,
        Err(err) => {
            let reason = err.to_string();
            stay(ctx, &all, err.code(), &reason, tally).await?;
            silent.insert(conn.id, (err.code(), reason));
            return Ok(());
        }
    };
    let (busy, free): (Vec<&MoveUnit>, Vec<&MoveUnit>) = group
        .iter()
        .partition(|u| progress.as_ref().is_some_and(|p| under_way(p, &u.unit)));
    for unit in busy {
        let reason = format!("{} is loading it or has files of it", conn.name);
        stay(ctx, &[&unit.unit], CODE_IN_PROGRESS, &reason, tally).await?;
    }
    // Only what Starr switched on is switched off.
    let (ours, others): (Vec<&MoveUnit>, Vec<&MoveUnit>) = free
        .into_iter()
        .partition(|u| u.starr_monitored && progress.is_some());
    let mut free: Vec<&StopUnit> = Vec::with_capacity(group.len());
    for unit in others.into_iter().map(|u| &u.unit) {
        if progress.as_ref().is_some_and(|p| monitored(p, unit)) {
            let reason = format!("{} monitors it, not switched on by Starr", conn.name);
            stay(ctx, &[unit], CODE_NOT_OURS, &reason, tally).await?;
        } else {
            free.push(unit);
        }
    }
    let ours: Vec<&StopUnit> = ours.into_iter().map(|u| &u.unit).collect();
    if !ours.is_empty() {
        if writes_stopped(ctx, conn.id, first.category).await? {
            let reason = format!("writes to {} are paused", conn.name);
            stay(ctx, &ours, CODE_WRITES_PAUSED, &reason, tally).await?;
        } else {
            free.extend(stop(ctx, &source, &conn.name, key, ours, tally).await?);
        }
    }
    // Together, so that a request reads of it once.
    record(ctx, &free, target, tally).await
}

/// Stop the monitoring of `units`. Returns those the source no longer
/// monitors; the others stay.
async fn stop<'a>(
    ctx: &JobContext,
    source: &AnySource,
    source_name: &str,
    key: NaturalKey,
    units: Vec<&'a StopUnit>,
    tally: &mut Tally,
) -> Result<Vec<&'a StopUnit>, JobError> {
    let mut begun = Vec::with_capacity(units.len());
    for unit in units {
        if ctx.db.begin_move(unit.acquisition_id, Utc::now()).await? {
            begun.push(unit);
        } else {
            tally.push(
                unit.target(),
                ItemOutcome::Skipped,
                None,
                "not moved: called off, or nobody wants it any more".to_owned(),
            );
        }
    }
    if begun.is_empty() {
        return Ok(begun);
    }
    let scope = scope_of(begun.iter().copied());
    let result = tokio::select! {
        result = source.stop_monitoring(key, &scope) => result,
        () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
    };
    let report = match result {
        Ok(report) => report,
        Err(AdapterError::NotFound(_)) => return Ok(begun),
        Err(err) => {
            stay(ctx, &begun, CODE_UNCONFIRMED, &err.to_string(), tally).await?;
            return Ok(Vec::new());
        }
    };
    let (on, off): (Vec<&StopUnit>, Vec<&StopUnit>) =
        begun.into_iter().partition(|u| still_on(&report, u));
    for unit in on {
        let reason = still_on_reason(source_name, unit);
        stay(ctx, &[unit], CODE_STILL_MONITORED, &reason, tally).await?;
    }
    Ok(off)
}

/// Put the requests of `units` on the wishlist and report what came of it.
async fn record(
    ctx: &JobContext,
    units: &[&StopUnit],
    target: &SourceTarget,
    tally: &mut Tally,
) -> Result<(), JobError> {
    if units.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = units.iter().map(|u| u.acquisition_id).collect();
    let outcomes = ctx.db.record_moved(&ids, target, Utc::now()).await?;
    for (unit, outcome) in units.iter().zip(outcomes) {
        let (reported, detail) = match outcome {
            Moved::Moved => {
                tally.moved += 1;
                (ItemOutcome::Succeeded, "moved to the wishlist")
            }
            Moved::Unwanted => (ItemOutcome::Skipped, "not moved: nobody wants it any more"),
            Moved::Stays => (
                ItemOutcome::Skipped,
                "not moved: called off, or it began to arrive",
            ),
        };
        tally.push(unit.target(), reported, None, detail.to_owned());
    }
    Ok(())
}
