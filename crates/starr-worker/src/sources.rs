//! `sources.lists`: read the quality profiles, root folders, (Lidarr)
//! metadata profiles and (Audiobookshelf) podcast libraries with their folders
//! of one source instance for the category settings and store them, or the
//! error, in `source_lists`. Or, when an admin asked for them
//! ([`enqueue_watched_artists`]), only the artists the source looks for new
//! albums of. Service credentials are opened here, in the worker.

use chrono::Utc;
use serde_json::{Value, json};
use starr_core::adapters::Listing;
use starr_core::jobs::{Expectation, ItemOutcome, JobKind, Report, ReportItem, Trigger};
use starr_core::source::{MetadataProfile, QualityProfile, RootFolder, SourceLibrary};
use starr_db::jobs::NewJob;
use starr_db::services::ServiceConnection;
use starr_db::source_lists::ListsRead;
use starr_db::{Database, DbError};

use crate::services::{CODE_ADAPTER_UNKNOWN, Failure, Openers, instance_client};
use crate::{JobContext, JobError, adapters};

/// Queue `sources.lists` for instance `id` (deduplicated per instance) and
/// return the job's id.
pub async fn enqueue_lists(db: &Database, id: i64) -> Result<i64, DbError> {
    let key = format!("{}:{id}", JobKind::SourcesLists.name());
    enqueue(db, &key, &json!({ "instanceId": id })).await
}

/// Payload key of a run that reads the watched artists instead of the lists.
const WATCHED_ARTISTS: &str = "watchedArtists";

/// Queue `sources.lists` to read the artists instance `id` looks for new
/// albums of (deduplicated per instance) and return the job's id.
pub async fn enqueue_watched_artists(db: &Database, id: i64) -> Result<i64, DbError> {
    let key = format!("{}:{id}:watched-artists", JobKind::SourcesLists.name());
    enqueue(
        db,
        &key,
        &json!({ "instanceId": id, WATCHED_ARTISTS: true }),
    )
    .await
}

async fn enqueue(db: &Database, key: &str, payload: &Value) -> Result<i64, DbError> {
    let now = Utc::now();
    let kind = JobKind::SourcesLists;
    db.enqueue_job(
        &NewJob {
            kind: kind.name(),
            payload: &payload.to_string(),
            unique_key: Some(key),
            trigger: Trigger::Manual,
            run_after: now,
            max_attempts: kind.spec().max_attempts,
        },
        now,
    )
    .await
}

/// What a successful read found, for the run report. Counted, not named:
/// a run report never names the private category.
fn read_detail(
    profiles: &Listing<QualityProfile>,
    folders: &Listing<RootFolder>,
    metadata: &Listing<MetadataProfile>,
    libraries: &Listing<SourceLibrary>,
    cleared: usize,
) -> String {
    let cleared_detail = match cleared {
        0 => String::new(),
        n => format!("; settings of {n} categories cleared (not offered here)"),
    };
    if !libraries.items.is_empty() {
        let folders: usize = libraries.items.iter().map(|l| l.folders.len()).sum();
        return format!(
            "{} podcast libraries, {folders} folders{cleared_detail}",
            libraries.items.len()
        );
    }
    let metadata_detail = if metadata.items.is_empty() {
        String::new()
    } else {
        format!(", {} metadata profiles", metadata.items.len())
    };
    format!(
        "{} quality profiles, {} root folders{metadata_detail}{cleared_detail}",
        profiles.items.len(),
        folders.items.len()
    )
}

pub(crate) async fn lists(ctx: &JobContext, openers: Openers<'_>) -> Result<Report, JobError> {
    let id = ctx
        .payload
        .get("instanceId")
        .and_then(serde_json::Value::as_i64)
        .ok_or_else(|| JobError::Failed("instanceId must be an integer".to_owned()))?;
    let Some(conn) = ctx.db.service_connection(id).await? else {
        return Ok(
            Report::new(0, 0, 0, 1, Expectation::NotApplicable)?.with_item(ReportItem {
                target: format!("service {id}"),
                outcome: ItemOutcome::Skipped,
                code: None,
                detail: Some("removed before the job ran".to_owned()),
            }),
        );
    };
    let target = format!("{} ({})", conn.name, conn.adapter_type);
    if ctx.payload.get(WATCHED_ARTISTS) == Some(&Value::Bool(true)) {
        return watched_artists(ctx, openers, &conn, target).await;
    }
    let read = async {
        let (_, client) = instance_client(openers, &conn)?;
        adapters::source_lists(&conn.adapter_type, client)
            .await
            .ok_or_else(|| {
                Failure::starr(
                    CODE_ADAPTER_UNKNOWN,
                    format!("{} is not a source", conn.adapter_type),
                )
            })?
            .map_err(Failure::from)
    };
    let result = tokio::select! {
        result = read => result,
        () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
    };
    let now = chrono::Utc::now();
    match result {
        Ok(adapters::SourceLists {
            quality_profiles: profiles,
            root_folders: folders,
            metadata_profiles: metadata,
            libraries,
        }) => {
            // Settings the lists no longer offer are cleared: the
            // address now leads to another server.
            let cleared = ctx
                .db
                .store_source_read(
                    id,
                    &ListsRead {
                        quality_profiles: &profiles.items,
                        root_folders: &folders.items,
                        metadata_profiles: &metadata.items,
                        libraries: &libraries.items,
                    },
                    profiles.complete
                        && folders.complete
                        && metadata.complete
                        && libraries.complete,
                    now,
                )
                .await?;
            let detail = read_detail(&profiles, &folders, &metadata, &libraries, cleared.len());
            Ok(
                Report::new(1, 1, 0, 0, Expectation::Met("lists read".to_owned()))?
                    .with_counter("quality_profiles", profiles.items.len() as u64)
                    .with_counter("root_folders", folders.items.len() as u64)
                    .with_counter("metadata_profiles", metadata.items.len() as u64)
                    .with_counter("libraries", libraries.items.len() as u64)
                    .with_counter("settings_cleared", cleared.len() as u64)
                    .with_item(ReportItem {
                        target,
                        outcome: ItemOutcome::Succeeded,
                        code: None,
                        detail: Some(detail),
                    }),
            )
        }
        Err(failure) => {
            ctx.db
                .store_source_lists_error(id, failure.code, now)
                .await?;
            tracing::warn!(service = id, code = failure.code, detail = %failure.detail, "reading source lists failed");
            failed(target, "the lists", failure)
        }
    }
}

/// The report of a run that could not read `what`.
fn failed(target: String, what: &str, failure: Failure) -> Result<Report, JobError> {
    let unmet = Expectation::Unmet(format!("reading {what} failed: {}", failure.code));
    Ok(Report::new(1, 0, 1, 0, unmet)?.with_item(ReportItem {
        target,
        outcome: ItemOutcome::Failed,
        code: Some(failure.code.to_owned()),
        detail: Some(failure.detail),
    }))
}

/// Read and store the artists source `conn` looks for new albums of. The
/// report counts them and names none.
async fn watched_artists(
    ctx: &JobContext,
    openers: Openers<'_>,
    conn: &ServiceConnection,
    target: String,
) -> Result<Report, JobError> {
    let read = async {
        let (_, client) = instance_client(openers, conn)?;
        adapters::watched_artists(&conn.adapter_type, client)
            .await
            .ok_or_else(|| {
                Failure::starr(
                    CODE_ADAPTER_UNKNOWN,
                    format!("{} watches no artists", conn.adapter_type),
                )
            })?
            .map_err(Failure::from)
    };
    let result = tokio::select! {
        result = read => result,
        () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
    };
    let now = Utc::now();
    match result {
        Ok(artists) => {
            let count = artists.len();
            ctx.db.store_watched_artists(conn.id, artists, now).await?;
            let met = Expectation::Met("watched artists read".to_owned());
            Ok(Report::new(1, 1, 0, 0, met)?
                .with_counter("watched_artists", count as u64)
                .with_item(ReportItem {
                    target,
                    outcome: ItemOutcome::Succeeded,
                    code: None,
                    detail: Some(format!("{count} watched artists")),
                }))
        }
        Err(failure) => {
            ctx.db
                .store_watched_artists_error(conn.id, failure.code, now)
                .await?;
            tracing::warn!(service = conn.id, code = failure.code, detail = %failure.detail, "reading watched artists failed");
            failed(target, "the watched artists", failure)
        }
    }
}
