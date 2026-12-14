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
//! again, but its recent albums are kept the same way while none of its
//! follows was checked yet. Idempotent: a recorded one is not read again,
//! recording is an upsert by MBID and keeping recent albums replaces the
//! artist's kept ones; nothing is requested here. Nothing about the
//! follow changes: its cutoff is the follow date, set when it was stored,
//! so a follow checked before it was recorded asks for nothing older.
//!
//! The API enqueues it after each such follow; the schedule picks up the
//! artists and labels left unrecorded (a known artist's recent albums
//! are the daily check's then). While music is not ready (switched off, no source or no
//! `MusicBrainz` service) nothing is read, and labels are left alone
//! where music runs on Deezer alone (labels are `MusicBrainz`'s). While
//! `MusicBrainz` asks everyone to pause, the run waits out the pause (a
//! few seconds) and tries the same title again; when the catalog stays
//! unreachable or keeps answering 503, the run stops there (the rest would
//! only ask it again) and fails, so the queue tries again with its
//! backoff. A title the catalog does not know stays under the name it was
//! followed with and is noted as read, so it is not asked for again; one
//! the catalog refuses is part of the report and tried again by the next
//! run.

use std::collections::BTreeSet;
use std::time::Duration;

use starr_core::adapters::AdapterError;
use starr_core::catalog::{Catalog, CatalogDetails, CatalogRef, MediaKind};
use starr_core::jobs::{Expectation, ItemOutcome, Report, ReportItem};
use starr_core::members::Category;
use starr_db::catalog::ItemKind;
use starr_db::follows::Unrecorded;
use starr_db::{Database, DbError};

use super::{Ready, provenance, ready};
use crate::catalog::{AnyCatalog, CatalogOpenError, Discography, DiscographyRead};
use crate::handlers::SystemJobs;
use crate::{JobContext, JobError};

/// Longest pause the run waits out in place; a longer one fails the title
/// for this run (the queue comes back later).
const MAX_PAUSE: Duration = Duration::from_secs(10);

/// Reads of one title while the catalog asks to pause.
const MAX_TRIES: u32 = 3;

/// Whether `follows.record` has work: music is ready and some followed
/// artist (or label, unless music runs on Deezer alone) is not recorded.
pub(crate) async fn has_work(db: &Database) -> Result<bool, DbError> {
    let Some(ready) = ready(db, Category::Music).await? else {
        return Ok(false);
    };
    Ok(db
        .unrecorded_follows()
        .await?
        .iter()
        .any(|u| readable(&ready, u)))
}

/// Whether this run reads `title`: labels only with `MusicBrainz` as a
/// catalog.
fn readable(ready: &Ready, title: &Unrecorded) -> bool {
    !(title.kind == ItemKind::Label && ready.lookups_only)
}

#[derive(Default)]
struct Tally {
    /// The discography could not be read for a picture this run: the
    /// rest are recorded without one and without recent albums (the daily
    /// check adds them).
    no_pictures: bool,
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
    // A follow stored while this run reads is picked up before it ends
    // (the API enqueues nothing while this run is queued); one stored
    // between the last empty list and the end of the run waits for the
    // schedule. Each title is read at most once per run.
    let mut tried = BTreeSet::new();
    loop {
        let due: Vec<Unrecorded> = ctx
            .db
            .unrecorded_follows()
            .await?
            .into_iter()
            .filter(|u| readable(&ready, u) && !tried.contains(&u.catalog_item_id))
            .collect();
        if due.is_empty() {
            break;
        }
        for title in due {
            if ctx.cancel.is_cancelled() {
                return Err(JobError::Cancelled);
            }
            tried.insert(title.catalog_item_id);
            if let Some(err) = record_one(ctx, &catalog, &ready, title, &mut tally).await? {
                // The catalog is down or overloaded: the rest wait for the
                // queue's retry instead of asking it again one by one.
                let waiting = ctx.db.unrecorded_follows().await?.len();
                return Err(JobError::Failed(format!(
                    "the catalog is unavailable ({err}): {waiting} followed artists and labels \
                     are not recorded yet, {} were",
                    tally.recorded
                )));
            }
        }
    }
    let total = tried.len() as u64;
    let kept = if tally.no_pictures {
        0
    } else {
        keep_recent(ctx, &catalog, &ready, tried).await?
    };
    let summary = format!(
        "recorded {} followed artists and labels, {} unknown to the catalog, {} failed",
        tally.recorded, tally.unknown, tally.failed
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
    .with_counter("recent_albums_kept", kept);
    for item in tally.items {
        report = report.with_item(item);
    }
    Ok(report)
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
    let target = format!("{unit} {}", title.mbid.hyphenated());
    let item = |outcome, code: Option<&str>, detail: String| ReportItem {
        target: target.clone(),
        outcome,
        code: code.map(str::to_owned),
        detail: Some(detail),
    };
    let reference = CatalogRef {
        kind,
        id: title.mbid.hyphenated().to_string(),
    };
    match read(ctx, catalog, &reference).await? {
        Ok(mut details) => {
            let now = chrono::Utc::now();
            let mut discography = None;
            if kind == MediaKind::Artist && !tally.no_pictures {
                match read_discography(ctx, catalog, ready, &reference).await? {
                    Ok(read) => {
                        if details.entry.poster.is_none() {
                            details.entry.poster.clone_from(&read.entry.poster);
                        }
                        discography = Some(read);
                    }
                    Err(err) => {
                        tracing::info!(error = %err, "no artist picture or recent albums this run: the discography cannot be read");
                        tally.no_pictures = true;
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
            tally.items.push(item(
                ItemOutcome::Succeeded,
                None,
                format!("recorded as {}", details.entry.title),
            ));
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
                Some(err.code()),
                "not known to the catalog: kept under the followed name".to_owned(),
            ));
        }
        Err(err) => {
            tally.failed += 1;
            tally
                .items
                .push(item(ItemOutcome::Failed, Some(err.code()), err.to_string()));
        }
    }
    Ok(None)
}

/// Keep the recent albums of every artist Starr knew already when it was
/// followed, before the follow's first check (which keeps them from then
/// on), except those `recorded` this run (recording kept theirs). Only
/// `artist_release` changes: nothing is requested. Best effort: a
/// discography that cannot be read ends the pass (the check keeps them
/// within the hour). Until then an artist is read again by each run
/// (mostly from the cache). How many artists' albums were kept.
async fn keep_recent(
    ctx: &JobContext,
    catalog: &AnyCatalog,
    ready: &Ready,
    recorded: BTreeSet<i64>,
) -> Result<u64, JobError> {
    let mut kept = 0;
    // A follow stored while this pass reads is picked up before it ends
    // (the API enqueues nothing while this run is queued or running); each
    // artist is read at most once per run.
    let mut tried = recorded;
    loop {
        let due: Vec<_> = ctx
            .db
            .followed_artists_without_releases()
            .await?
            .into_iter()
            .filter(|a| !tried.contains(&a.catalog_item_id))
            .collect();
        if due.is_empty() {
            return Ok(kept);
        }
        for artist in due {
            if ctx.cancel.is_cancelled() {
                return Err(JobError::Cancelled);
            }
            tried.insert(artist.catalog_item_id);
            let reference = CatalogRef {
                kind: MediaKind::Artist,
                id: artist.mbid.hyphenated().to_string(),
            };
            match read_discography(ctx, catalog, ready, &reference).await? {
                Ok(discography) => {
                    let stored = super::remember_recent(
                        &ctx.db,
                        artist.catalog_item_id,
                        &discography,
                        &ready.relevance,
                        chrono::Utc::now(),
                    )
                    .await;
                    kept += u64::from(stored);
                }
                Err(err) => {
                    tracing::info!(error = %err, "no recent albums of newly followed known artists this run: the discography cannot be read");
                    return Ok(kept);
                }
            }
        }
    }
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
