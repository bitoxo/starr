//! `tracks.sync`: lists the tracks of the music servers members listen on
//! and finds the track of every song they heard (`starr_core::matching`).
//!
//! Known tracks are brought up to date page by page, new ones at the end,
//! once it is clear which of them are known ones under another ID (the first
//! time, page by page as well). So a run that stops half way leaves a usable
//! inventory; only a complete listing says anything about what is missing. Songs are matched in batches of their own
//! transactions, so receiving and importing plays never waits for more than
//! one of them. Nothing here names a track, a song or a member: not the
//! logs, not the report.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, TimeDelta, Utc};
use starr_core::adapters::AdapterError;
use starr_core::inventory::AbsencePolicy;
use starr_core::jobs::{Expectation, ItemOutcome, JobKind, Report, ReportItem, Trigger};
use starr_core::matching::{Method, TrackIndex};
use starr_core::members::Category;
use starr_core::tracks::{Track, TrackInventory, find_again};
use starr_db::jobs::NewJob;
use starr_db::plays::WRITE_PAUSE;
use starr_db::tracks::{Absence, MatchTotals, Songs, StoredTrack, TrackWrite};
use starr_db::{Database, DbError};
use starr_mix::Family;
use tokio_util::sync::CancellationToken;

use crate::services::{Failure, Openers, instance_client};
use crate::{JobContext, JobError, adapters};

/// How often the tracks of a server are listed. In between, the hourly runs
/// match songs heard for the first time.
const LIST_EVERY: TimeDelta = TimeDelta::hours(12);

/// Tracks written to the database at once.
const TRACK_BATCH: usize = 1_000;

/// Tracks read from it at once for matching.
const TRACK_PAGE: u32 = 1_000;

/// Songs matched in one transaction.
const SONG_BATCH: u32 = 500;

/// Whether a music server with a track list is watched and somebody
/// listened to something or its tracks are to be measured, or a playlist
/// waits for a list of the tracks.
pub(crate) async fn has_work(db: &Database) -> Result<bool, DbError> {
    let needed = db.has_songs().await? || db.analysis_setting().await?.on;
    Ok(!db.playlists_wait_for_tracks().await?.is_empty()
        || (needed && !services(db).await?.is_empty()))
}

/// Queue `tracks.sync` now.
pub async fn enqueue(db: &Database) -> Result<(), DbError> {
    let now = Utc::now();
    let kind = JobKind::TracksSync;
    let job = NewJob {
        kind: kind.name(),
        payload: "{}",
        unique_key: Some(&kind.unique_key()),
        trigger: Trigger::Manual,
        run_after: now,
        max_attempts: kind.spec().max_attempts,
    };
    db.enqueue_job(&job, now).await?;
    Ok(())
}

/// The music servers the music category watches in, as far as they list
/// tracks.
pub async fn services(db: &Database) -> Result<Vec<i64>, DbError> {
    let mut ids = Vec::new();
    for id in db.consume_instance_ids().await? {
        if db.watches_in(Category::Music, id).await?
            && let Some(service) = db.get_service(id).await?
            && adapters::has_tracks(&service.adapter_type)
        {
            ids.push(id);
        }
    }
    Ok(ids)
}

/// One service's run.
struct Synced {
    target: String,
    /// `None` when it was not due.
    listing: Option<Result<Counts, Failure>>,
    totals: MatchTotals,
}

/// What a listing found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    complete: bool,
    /// With their file.
    listed: u64,
    new: u64,
    changed: u64,
    /// Known ones under a new ID.
    found_again: u64,
    /// Not listed, but not long enough to be gone.
    missing: u64,
    gone: u64,
}

pub(crate) async fn sync(
    ctx: &JobContext,
    openers: Openers<'_>,
    now: DateTime<Utc>,
) -> Result<Report, JobError> {
    let (mut ok, mut failed, mut skipped, mut incomplete) = (0, 0, 0, 0);
    let mut counters: BTreeMap<String, u64> = BTreeMap::new();
    let (mut plays, mut plays_found) = (0, 0);
    let mut items = Vec::new();
    let waiting = ctx.db.playlists_wait_for_tracks().await?;
    let measured = ctx.db.analysis_setting().await?.on;
    let mut ids = services(&ctx.db).await?;
    // Also where music is no longer watched: a playlist may still be there.
    ids.extend(&waiting);
    ids.sort_unstable();
    ids.dedup();
    for id in ids {
        // An earlier release did not store what tells that a file changed.
        let needed = waiting.contains(&id) || (measured && ctx.db.tracks_lack_files(id).await?);
        let Some(synced) = sync_one(ctx, openers, id, needed, now).await? else {
            skipped += 1;
            continue;
        };
        let mut add = |name: String, value| *counters.entry(name).or_default() += value;
        let mut detail = Vec::new();
        if let Some(Ok(counts)) = synced.listing {
            for (name, value) in [
                ("tracks", counts.listed),
                ("tracks_new", counts.new),
                ("tracks_changed", counts.changed),
                ("tracks_found_again", counts.found_again),
                ("tracks_missing", counts.missing),
                ("tracks_gone", counts.gone),
            ] {
                add(name.to_owned(), value);
                detail.push(format!("{name} {value}"));
            }
            if !counts.complete {
                incomplete += 1;
                detail.push("listing incomplete".to_owned());
            }
        }
        let unmatched = synced.totals.unmatched;
        let found = Method::ALL
            .iter()
            .map(|m| name(*m))
            .zip(synced.totals.matched);
        for (name, count) in found.chain([("not_found", unmatched)]) {
            add(format!("songs_{name}"), count.songs);
            add(format!("plays_{name}"), count.plays);
            detail.push(format!(
                "{name} {} songs/{} plays",
                count.songs, count.plays
            ));
        }
        plays_found += synced.totals.matched.iter().map(|m| m.plays).sum::<u64>();
        plays += unmatched.plays;
        let (outcome, code) = if let Some(Err(failure)) = synced.listing {
            failed += 1;
            detail.insert(0, failure.detail);
            (ItemOutcome::Failed, Some(failure.code.to_owned()))
        } else {
            ok += 1;
            (ItemOutcome::Succeeded, None)
        };
        items.push(ReportItem {
            target: synced.target,
            outcome,
            code,
            detail: Some(detail.join(", ")),
        });
    }
    plays += plays_found;
    let expectation = if failed > 0 {
        Expectation::Unmet(format!("{failed} music server(s) could not be listed"))
    } else if incomplete > 0 {
        Expectation::Unmet(format!(
            "{incomplete} listing(s) incomplete; nothing counts as missing for them"
        ))
    } else if ok == 0 {
        Expectation::NotApplicable
    } else {
        Expectation::Met(format!("{plays_found} of {plays} plays are of tracks here"))
    };
    let mut report = Report::new(ok + failed + skipped, ok, failed, skipped, expectation)?;
    for (name, value) in counters {
        report = report.with_counter(&name, value);
    }
    for item in items {
        report = report.with_item(item);
    }
    Ok(report)
}

/// A method's name in the report.
const fn name(method: Method) -> &'static str {
    match method {
        Method::Recording => "by_recording_id",
        Method::ReleaseTrack => "by_release_id",
        Method::ReleaseGroupTitle => "by_release_group_id",
        Method::Names => "by_names",
    }
}

/// `None` if the service was deleted.
/// `needed`: list the tracks even if that was done lately.
async fn sync_one(
    ctx: &JobContext,
    openers: Openers<'_>,
    id: i64,
    needed: bool,
    now: DateTime<Utc>,
) -> Result<Option<Synced>, JobError> {
    let db = &ctx.db;
    let Some(conn) = db.service_connection(id).await? else {
        return Ok(None);
    };
    let last = db.track_listing(id).await?.listed_at;
    let recent = last.is_some_and(|at| now - at < LIST_EVERY);
    let listing = if recent && !needed {
        None
    } else {
        let opened = instance_client(openers, &conn).and_then(|(_, client)| {
            adapters::track_inventory(&conn.adapter_type, client).ok_or_else(|| {
                let detail = "this service lists no tracks".to_owned();
                Failure::starr(crate::services::CODE_ADAPTER_UNKNOWN, detail)
            })
        });
        Some(match opened {
            Ok(inventory) => list(db, &inventory, id, now, &ctx.cancel)
                .await?
                .map_err(|err| {
                    tracing::warn!(service = id, code = err.code(), "listing tracks failed");
                    err.into()
                }),
            Err(failure) => Err(failure),
        })
    };
    if match_songs(db, id, &ctx.cancel).await? {
        db.rebuild_short_mixes(id, &Family::ALL.map(Family::as_str), now)
            .await?;
    }
    Ok(Some(Synced {
        target: format!("{} ({})", conn.name, conn.adapter_type),
        listing,
        totals: db.match_totals(id).await?,
    }))
}

/// Read all tracks of a service and bring the stored ones up to date. The
/// inner error is the service's; what it listed until then is stored.
pub(crate) async fn list(
    db: &Database,
    inventory: &impl TrackInventory,
    service: i64,
    now: DateTime<Utc>,
    cancel: &CancellationToken,
) -> Result<Result<Counts, AdapterError>, JobError> {
    let known = db.track_ids(service).await?;
    let first = db.track_listing(service).await?.listed_at.is_none();
    let mut counts = Counts::default();
    // By the server's ID, whether its file is there.
    let mut listed: HashMap<String, bool> = HashMap::new();
    let mut new: Vec<Track> = Vec::new();
    let mut total = None;
    let mut consistent = true;
    let mut from = 0;
    let ended = loop {
        let page = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(JobError::Cancelled),
            page = inventory.tracks(from) => page,
        };
        let page = match page {
            Ok(page) => page,
            Err(err) => break Err(err),
        };
        consistent &= page.total.is_some() && (from == 0 || page.total == total);
        total = page.total;
        // Not what an earlier page listed: the list moved while it was read.
        let again: HashSet<String> = page
            .listed
            .iter()
            .filter(|id| listed.contains_key(*id))
            .cloned()
            .collect();
        consistent &= again.is_empty();
        let mut tracks = page.tracks;
        for id in page.listed {
            listed.entry(id).or_insert(false);
        }
        tracks.retain(|track| {
            !again.contains(&track.remote_id)
                && listed.insert(track.remote_id.clone(), true) != Some(true)
        });
        counts.listed += tracks.len() as u64;
        let ids: Vec<String> = tracks.iter().map(|t| t.remote_id.clone()).collect();
        let stored = db.tracks_by_remote_id(service, &ids).await?;
        let mut writes = Vec::new();
        for track in &tracks {
            match stored.get(&track.remote_id) {
                Some(stored) if stored.track == *track && stored.absence == Absence::default() => {}
                Some(stored) => {
                    counts.changed += 1;
                    writes.push(TrackWrite {
                        id: Some(stored.id),
                        track,
                    });
                }
                // Nothing is matched yet that would have to be found again.
                None if first => {
                    counts.new += 1;
                    writes.push(TrackWrite { id: None, track });
                }
                None => {}
            }
        }
        write(db, service, &writes).await?;
        if !first {
            tracks.retain(|track| !stored.contains_key(&track.remote_id));
            new.append(&mut tracks);
        }
        match page.next {
            Some(next) => from = next,
            None => break Ok(()),
        }
    };
    counts.complete = ended.is_ok() && consistent && total == Some(listed.len() as u64);

    let lost: Vec<i64> = known
        .into_iter()
        .filter(|(_, remote_id)| listed.get(remote_id) != Some(&true))
        .map(|(id, _)| id)
        .collect();
    drop(listed);
    settle(db, service, &lost, &new, now, &mut counts).await?;
    if let Err(err) = ended {
        return Ok(Err(err));
    }
    // A first listing is repeated until it is whole: matched against a part
    // of the tracks, most songs would only seem to be missing.
    if counts.complete || !first {
        db.finish_track_listing(service, now, counts.complete)
            .await?;
    }
    tracing::info!(
        service,
        complete = counts.complete,
        tracks = counts.listed,
        "tracks listed"
    );
    Ok(Ok(counts))
}

/// Store the tracks with unknown IDs, under the row they had if they are
/// among the `lost` ones, and after a complete listing note what is missing.
async fn settle(
    db: &Database,
    service: i64,
    lost: &[i64],
    new: &[Track],
    now: DateTime<Utc>,
    counts: &mut Counts,
) -> Result<(), JobError> {
    let mut rows: Vec<StoredTrack> = Vec::with_capacity(lost.len());
    for ids in lost.chunks(TRACK_BATCH) {
        rows.extend(db.tracks_by_id(ids).await?);
    }
    // Of two rows for one file, the one not gone is found again.
    rows.sort_by_key(|row| row.absence.gone_since.is_some());
    let (ids, (tracks, absences)): (Vec<i64>, (Vec<Track>, Vec<Absence>)) = rows
        .into_iter()
        .map(|row| (row.id, (row.track, row.absence)))
        .unzip();
    let found = find_again(&tracks, new, counts.complete);
    let mut is_found = vec![false; ids.len()];
    for row in found.iter().flatten() {
        is_found[*row] = true;
        counts.found_again += 1;
    }
    counts.new += found.iter().filter(|row| row.is_none()).count() as u64;
    let writes: Vec<TrackWrite<'_>> = new
        .iter()
        .zip(&found)
        .map(|(track, row)| TrackWrite {
            id: row.map(|row| ids[row]),
            track,
        })
        .collect();
    write(db, service, &writes).await?;
    if !counts.complete {
        return Ok(());
    }
    let mut missing = Vec::new();
    for ((id, before), _) in ids
        .iter()
        .zip(&absences)
        .zip(&is_found)
        .filter(|(_, found)| !**found)
    {
        if before.gone_since.is_some() {
            continue;
        }
        let since = before.missing_since.unwrap_or(now);
        let missing_runs = before.missing_runs.saturating_add(1);
        let gone = AbsencePolicy::DEFAULT.proves_gone(missing_runs, now - since);
        if gone {
            counts.gone += 1;
        } else {
            counts.missing += 1;
        }
        let absence = Absence {
            missing_runs,
            missing_since: Some(since),
            gone_since: gone.then_some(now),
        };
        missing.push((*id, absence));
    }
    for batch in missing.chunks(TRACK_BATCH) {
        db.store_track_absences(service, batch).await?;
        tokio::time::sleep(WRITE_PAUSE).await;
    }
    Ok(())
}

/// Write in batches, with pauses in which other writers get their turn.
async fn write(db: &Database, service: i64, tracks: &[TrackWrite<'_>]) -> Result<(), DbError> {
    for batch in tracks.chunks(TRACK_BATCH) {
        if !db.store_tracks(service, batch).await? {
            return Ok(());
        }
        tokio::time::sleep(WRITE_PAUSE).await;
    }
    Ok(())
}

/// Match the songs never looked at on this service, or all of them once its
/// tracks or the rules changed. A run that stops half way leaves the earlier
/// matches of the rest, and the next one starts over. False if there was
/// nothing to match.
pub(crate) async fn match_songs(
    db: &Database,
    service: i64,
    cancel: &CancellationToken,
) -> Result<bool, JobError> {
    let state = db.track_listing(service).await?;
    let which = if state.matched {
        Songs::New
    } else {
        Songs::All
    };
    // Before the first whole listing, most songs would only seem to be
    // missing.
    if state.listed_at.is_none() {
        return Ok(false);
    }
    match_which(db, service, which, cancel).await
}

/// Match only the songs never looked at; for a service whose songs were
/// matched before. Safe while `tracks.sync` runs.
pub(crate) async fn match_new_songs(
    db: &Database,
    service: i64,
    cancel: &CancellationToken,
) -> Result<bool, JobError> {
    match_which(db, service, Songs::New, cancel).await
}

async fn match_which(
    db: &Database,
    service: i64,
    which: Songs,
    cancel: &CancellationToken,
) -> Result<bool, JobError> {
    if which == Songs::New && !db.has_unmatched_songs(service).await? {
        return Ok(false);
    }
    let mut index = TrackIndex::default();
    let mut after = 0;
    loop {
        let tracks = db.present_tracks(service, after, TRACK_PAGE).await?;
        let Some(last) = tracks.last() else { break };
        after = last.id;
        for StoredTrack { id, track, .. } in &tracks {
            index.add(*id, track);
        }
    }
    let mut after = 0;
    loop {
        if cancel.is_cancelled() {
            return Err(JobError::Cancelled);
        }
        let find = |song: &_| index.find(song);
        let Some(last) = db
            .match_songs(service, which, after, SONG_BATCH, find)
            .await?
        else {
            break;
        };
        after = last;
        tokio::time::sleep(WRITE_PAUSE).await;
    }
    if which == Songs::All {
        db.finish_matching(service).await?;
    }
    Ok(true)
}
