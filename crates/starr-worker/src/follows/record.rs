//! `follows.record`.
//!
//! A member's follow of an artist or a label is stored at once, without a
//! catalog read (a slow or unreachable catalog never fails it); until
//! read, the artist or label is a catalog item with the name the page
//! showed and no metadata. This job reads every followed artist and label
//! still without metadata from the music catalog `follows.check` reads
//! (the artist alone, one lookup; a label as its page reads it) and
//! records it, an artist with their picture (the newest album's cover,
//! from the discography the daily check reads as well; best effort, the
//! daily check adds a missing one) and their recent albums kept for
//! Discover's "New from your artists", so a new follow shows there before
//! its first daily check. An artist Starr knew already is not read
//! again, but its recent albums are kept the same way while they never
//! were (also after an upgrade, for the follows from before Starr kept
//! them; paced). Idempotent: a recorded one is
//! not read again, recording is an upsert by MBID and keeping recent
//! albums replaces the artist's kept ones; nothing is requested here. Nothing about the
//! follow changes: its cutoff was set when it was stored, so a follow
//! checked before it was recorded asks for the same albums.
//!
//! The API enqueues it after each such follow; the hourly schedule picks
//! up the artists and labels left unrecorded and the artists whose recent
//! albums were never kept. While music is not ready (switched off, no source or no
//! `MusicBrainz` service) nothing is read, and labels are left alone
//! where music runs on Deezer alone (labels are `MusicBrainz`'s). While
//! `MusicBrainz` asks everyone to pause, the run waits out the pause (a
//! few seconds) and tries the same title again; when the catalog stays
//! unreachable or keeps answering 503, the run stops there (the rest would
//! only ask it again) and fails, so the queue tries again with its
//! backoff. A title the catalog does not know stays under the name it was
//! followed with and is noted as read, so it is not asked for again; one
//! the catalog refuses is part of the report and tried again by the next
//! scheduled run.
//!
//! A run ends after [`super::RUN_FOR`] and the next goes on right away, as
//! `follows.check` does it. The report counts, and points to what is unknown
//! or refused by the ID of its catalog item: right after a member followed
//! many artists, names or MBIDs would tell admins what they like.

use std::time::Duration;

use starr_core::adapters::AdapterError;
use starr_core::catalog::{Catalog, CatalogDetails, CatalogRef, MediaKind};
use starr_core::jobs::{Expectation, ItemOutcome, Report, ReportItem};
use starr_core::members::Category;
use starr_db::catalog::ItemKind;
use starr_db::follows::Unrecorded;
use starr_db::{Database, DbError};
use tokio::time::Instant;

use super::{GOES_ON, Ready, SEE_LOG, go_on, provenance, ready, tried_before};
use crate::catalog::{AnyCatalog, CatalogOpenError, Discography, DiscographyRead};
use crate::handlers::SystemJobs;
use crate::{JobContext, JobError};

/// Longest pause the run waits out in place; a longer one fails the title
/// for this run (the queue comes back later).
const MAX_PAUSE: Duration = Duration::from_secs(10);

/// Reads of one title while the catalog asks to pause.
const MAX_TRIES: u32 = 3;

/// Pause between two artists whose recent albums are kept for the first
/// time ([`keep_recent`]). Their discographies mostly answer from the
/// cache the daily check filled, but a copy older than a day is refetched
/// in the background, and one not cached at all is read in full: one
/// artist every two seconds keeps the worker's share of the `MusicBrainz`
/// budget mostly free for what members open meanwhile.
const KEEP_RECENT_PACE: Duration = Duration::from_secs(2);

/// Whether `follows.record` has work: music is ready and some followed
/// artist (or label, unless music runs on Deezer alone) is not recorded,
/// or some followed artist's recent albums were never kept.
pub(crate) async fn has_work(db: &Database) -> Result<bool, DbError> {
    let Some(ready) = ready(db, Category::Music).await? else {
        return Ok(false);
    };
    Ok(db
        .unrecorded_follows()
        .await?
        .iter()
        .any(|u| readable(&ready, u))
        || !db.unread_followed_artists().await?.is_empty())
}

/// Whether this run reads `title`: labels only with `MusicBrainz` as a
/// catalog.
fn readable(ready: &Ready, title: &Unrecorded) -> bool {
    !(title.kind == ItemKind::Label && ready.lookups_only)
}

#[derive(Default)]
struct Tally {
    /// A discography could not be read this run: the rest are recorded
    /// without a picture and recent albums (the daily check adds them).
    no_discography: bool,
    /// Artists whose recent albums were kept by [`keep_recent`].
    kept: u64,
    /// [`keep_recent`] read an artist already: the next one waits
    /// [`KEEP_RECENT_PACE`].
    paced: bool,
    recorded: u64,
    /// Not known to the catalog: noted as read under the followed name.
    unknown: u64,
    /// Refused or answered unexpectedly; tried again by the next run.
    failed: u64,
    items: Vec<ReportItem>,
}

pub(crate) async fn record(ctx: &JobContext, jobs: &SystemJobs) -> Result<Report, JobError> {
    let Some(ready) = ready(&ctx.db, Category::Music).await? else {
        return Ok(Report::new(
            0,
            0,
            0,
            0,
            Expectation::Met(
                "music is switched off or lacks a source or MusicBrainz: nothing read".to_owned(),
            ),
        )?);
    };
    let catalog = match jobs.catalog(&ctx.db, ready.metadata.instance()).await {
        Ok(catalog) => catalog,
        Err(CatalogOpenError::Db(err)) => return Err(err.into()),
        Err(other) => return Err(JobError::Failed(other.to_string())),
    };
    let mut tally = Tally::default();
    let until = Instant::now() + jobs.follow_runs;
    let goes_on = work(ctx, &catalog, &ready, until, &mut tally).await?;
    let total = tally.recorded + tally.unknown + tally.failed;
    let summary = format!(
        "recorded {} followed artists and labels, {} unknown to the catalog, {} failed{}",
        tally.recorded,
        tally.unknown,
        tally.failed,
        if goes_on.is_some() { GOES_ON } else { "" }
    );
    let expectation = if tally.failed == 0 {
        Expectation::Met(summary)
    } else {
        Expectation::Unmet(summary)
    };
    let mut report = Report::new(
        total,
        tally.recorded,
        tally.failed,
        tally.unknown,
        expectation,
    )?
    .with_counter("recorded", tally.recorded)
    .with_counter("recent_albums_kept", tally.kept);
    for item in tally.items {
        report = report.with_item(item);
    }
    Ok(match goes_on {
        Some(tried) => go_on(report, &tried),
        None => report,
    })
}

/// Read what is listed until nothing is left or, after the first title at the
/// earliest, `until` is past. Then what was tried and is still listed, for
/// the run that goes on; `None` when none has to.
async fn work(
    ctx: &JobContext,
    catalog: &AnyCatalog,
    ready: &Ready,
    until: Instant,
    tally: &mut Tally,
) -> Result<Option<Vec<i64>>, JobError> {
    // Each title is read at most once, over all runs that go on from one
    // another.
    let mut tried = tried_before(ctx);
    let mut time_up = false;
    loop {
        // A follow stored while this run reads is picked up before it ends
        // (the API enqueues nothing while this run is queued or running),
        // also while it keeps recent albums: unrecorded titles go first. One
        // stored between the last empty list and the end of the run waits for
        // the schedule.
        let mut listed = ctx.db.unrecorded_follows().await?;
        listed.retain(|title| readable(ready, title));
        let next = listed.iter().find(|t| !tried.contains(&t.catalog_item_id));
        if let Some(&title) = next
            && !time_up
        {
            if ctx.cancel.is_cancelled() {
                return Err(JobError::Cancelled);
            }
            tried.insert(title.catalog_item_id);
            if let Some(err) = record_one(ctx, catalog, ready, title, tally).await? {
                // The catalog is down or overloaded: the rest wait for the
                // queue's retry instead of asking it again one by one.
                let waiting = ctx.db.unrecorded_follows().await?.len();
                return Err(JobError::Failed(format!(
                    "the catalog is unavailable ({}): {waiting} followed artists and labels \
                     are not recorded yet, {} were",
                    err.code(),
                    tally.recorded
                )));
            }
            time_up = Instant::now() >= until;
            continue;
        }
        // Then one artist whose recent albums were never kept (its
        // discography is read for nothing else), unless the discography
        // could not be read this run.
        let unread = ctx.db.unread_followed_artists().await?;
        let artist = unread
            .iter()
            .find(|a| !tried.contains(&a.catalog_item_id))
            .filter(|_| !tally.no_discography);
        if time_up {
            let goes_on = next.is_some() || artist.is_some();
            let ids = listed.iter().chain(&unread).map(|t| t.catalog_item_id);
            return Ok(goes_on.then(|| ids.filter(|id| tried.contains(id)).collect()));
        }
        let Some(&artist) = artist else {
            return Ok(None);
        };
        tried.insert(artist.catalog_item_id);
        keep_recent(ctx, catalog, ready, artist, tally).await?;
        time_up = Instant::now() >= until;
    }
}

/// Read and record `title`, or note why not; the catalog's error when it
/// is unreachable, slow or paused (the run stops and the queue retries).
async fn record_one(
    ctx: &JobContext,
    catalog: &AnyCatalog,
    ready: &Ready,
    title: Unrecorded,
    tally: &mut Tally,
) -> Result<Option<AdapterError>, JobError> {
    let (kind, unit) = match title.kind {
        ItemKind::Label => (MediaKind::Label, "label"),
        _ => (MediaKind::Artist, "artist"),
    };
    let item = |outcome, err: &AdapterError, detail: &str| ReportItem {
        target: format!("{unit} #{}", title.catalog_item_id),
        outcome,
        code: Some(err.code().to_owned()),
        detail: Some(detail.to_owned()),
    };
    let reference = CatalogRef {
        kind,
        id: title.mbid.hyphenated().to_string(),
    };
    match read(ctx, catalog, &reference).await? {
        Ok(mut details) => {
            let now = chrono::Utc::now();
            let mut discography = None;
            if kind == MediaKind::Artist && !tally.no_discography {
                match read_discography(ctx, catalog, ready, &reference).await? {
                    Ok(read) => {
                        if details.entry.poster.is_none() {
                            details.entry.poster.clone_from(&read.entry.poster);
                        }
                        discography = Some(read);
                    }
                    Err(err) => {
                        tracing::info!(
                            code = err.code(),
                            "no artist picture or recent albums this run: the discography cannot be read"
                        );
                        tally.no_discography = true;
                    }
                }
            }
            ctx.db
                .upsert_catalog_item(&details, &provenance(ready), now)
                .await?;
            // Discover's "New from your artists" has the new follow's
            // albums at once, not only after its first daily check.
            if let Some(discography) = &discography {
                super::remember_recent(
                    &ctx.db,
                    title.catalog_item_id,
                    discography,
                    &ready.relevance,
                    now,
                )
                .await;
            }
            tally.recorded += 1;
        }
        Err(err @ (AdapterError::Transient(_) | AdapterError::Throttled { .. })) => {
            return Ok(Some(err));
        }
        Err(err @ AdapterError::NotFound(_)) => {
            ctx.db
                .note_unknown_title(title.catalog_item_id, chrono::Utc::now())
                .await?;
            tally.unknown += 1;
            tally.items.push(item(
                ItemOutcome::Skipped,
                &err,
                "not known to the catalog: kept under the followed name",
            ));
        }
        Err(err) => {
            tracing::warn!(
                code = err.code(),
                item = title.catalog_item_id,
                "a followed artist or label could not be read"
            );
            tally.failed += 1;
            tally.items.push(item(ItemOutcome::Failed, &err, SEE_LOG));
        }
    }
    Ok(None)
}

/// Keep the recent albums of followed `artist`, whose albums were never
/// kept ([`Database::unread_followed_artists`]): an artist Starr knew
/// already when it was followed, and after an upgrade the follows from
/// before Starr kept them, so "New from your artists" fills without
/// waiting for their next daily check. Only `artist_release` and
/// `artist_release_read` change: nothing is requested. Paced
/// ([`KEEP_RECENT_PACE`]); best effort: an
/// unavailable catalog ends the pass (the next run or the daily check
/// keeps them), an artist whose discography is refused or unknown is
/// noted as read without albums (the daily check keeps them once it can
/// read them), so it holds up neither the others nor the lane.
async fn keep_recent(
    ctx: &JobContext,
    catalog: &AnyCatalog,
    ready: &Ready,
    artist: Unrecorded,
    tally: &mut Tally,
) -> Result<(), JobError> {
    if tally.paced {
        tokio::select! {
            () = tokio::time::sleep(KEEP_RECENT_PACE) => {}
            () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
        }
    }
    tally.paced = true;
    let reference = CatalogRef {
        kind: MediaKind::Artist,
        id: artist.mbid.hyphenated().to_string(),
    };
    let now = chrono::Utc::now();
    match read_discography(ctx, catalog, ready, &reference).await? {
        Ok(discography) => {
            let stored = super::remember_recent(
                &ctx.db,
                artist.catalog_item_id,
                &discography,
                &ready.relevance,
                now,
            )
            .await;
            tally.kept += u64::from(stored);
        }
        Err(err @ (AdapterError::Transient(_) | AdapterError::Throttled { .. })) => {
            tracing::info!(
                code = err.code(),
                "no recent albums of followed artists never read this run: the catalog is unavailable"
            );
            tally.no_discography = true;
        }
        Err(err) => {
            tracing::info!(
                code = err.code(),
                artist = artist.catalog_item_id,
                "an artist's recent albums cannot be read: noted as read without any"
            );
            let since = starr_core::follows::recent_since(now.date_naive());
            ctx.db
                .store_artist_releases(artist.catalog_item_id, &[], since, now)
                .await?;
        }
    }
    Ok(())
}

/// Artist `reference` with the discography the daily check reads too (the
/// default view, or the whole discography where music runs on Deezer
/// alone), a stored copy at once: its picture is the newest album's
/// cover, its recent albums fill "New from your artists". Deezer's
/// picture is never stored: the API adds it where Deezer is on.
async fn read_discography(
    ctx: &JobContext,
    catalog: &AnyCatalog,
    ready: &Ready,
    reference: &CatalogRef,
) -> Result<Result<CatalogDetails, AdapterError>, JobError> {
    let language = ctx.db.content_language_for(reference.kind).await?;
    let discography = if ready.lookups_only {
        Discography::All
    } else {
        Discography::Relevant(&ready.relevance)
    };
    let read = catalog.artist(
        reference,
        discography,
        DiscographyRead::ServeStale,
        language,
    );
    let result = tokio::select! {
        result = read => result,
        () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
    };
    Ok(result)
}

/// `reference` as its page reads it, the artist alone; a pause the
/// catalog asks for (up to [`MAX_PAUSE`]) is waited out and the read
/// tried again, at most [`MAX_TRIES`] times.
async fn read(
    ctx: &JobContext,
    catalog: &AnyCatalog,
    reference: &CatalogRef,
) -> Result<Result<CatalogDetails, AdapterError>, JobError> {
    let language = ctx.db.content_language_for(reference.kind).await?;
    let mut tries = 0;
    loop {
        tries += 1;
        let read = async {
            if reference.kind == MediaKind::Artist {
                catalog.artist_alone(reference, language).await
            } else {
                catalog.details(reference, language).await
            }
        };
        let result = tokio::select! {
            result = read => result,
            () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
        };
        match result {
            Err(AdapterError::Throttled {
                retry_after: Some(pause),
            }) if pause <= MAX_PAUSE && tries < MAX_TRIES => {
                tokio::select! {
                    () = tokio::time::sleep(pause) => {}
                    () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
                }
            }
            other => return Ok(other),
        }
    }
}
