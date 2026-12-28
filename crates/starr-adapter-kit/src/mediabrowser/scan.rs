//! Scans in Jellyfin and Emby, the same calls in both. Verified against
//! throwaway Jellyfin 12.4.0 and Emby 4.10.3.0 servers.
//!
//! - `POST /Items/{library}/Refresh` scans one library for what is new or
//!   changed and answers 204 before it begins, up to a second later. Called
//!   while it runs, both begin another one after it.
//! - `GET /Library/VirtualFolders` has `RefreshProgress` for a library that is
//!   being scanned; Jellyfin adds `RefreshStatus`, which also names one that
//!   waits. Emby shows nothing of one that waits, and neither keeps when a
//!   library was scanned.
//! - `GET /ScheduledTasks`: the scan of the whole server, with its last start.
//!   `POST /Library/Refresh` is never called: Jellyfin breaks off the scan
//!   that runs and begins again.

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::json;
use starr_core::adapters::AdapterError;
use starr_core::library::encode_component;
use starr_core::scan::ScanState;

use super::opt_id_string;
use crate::ServiceClient;

/// The task that scans every library.
const WHOLE_SERVER: &str = "RefreshLibrary";
const IDLE: &str = "Idle";
const COMPLETED: &str = "Completed";

/// How far a library's scan is.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Folder {
    #[serde(default, deserialize_with = "opt_id_string")]
    item_id: Option<String>,
    #[serde(default)]
    refresh_status: Option<String>,
    #[serde(default)]
    refresh_progress: Option<f64>,
}

impl Folder {
    fn running(&self) -> bool {
        self.refresh_progress.is_some() || self.refresh_status.as_deref().is_some_and(|s| s != IDLE)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Task {
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    last_execution_result: Option<LastRun>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct LastRun {
    #[serde(default)]
    start_time_utc: Option<DateTime<Utc>>,
    #[serde(default)]
    status: Option<String>,
}

/// How scans of `libraries` (item IDs) or of the whole server are going.
pub async fn state(
    client: &ServiceClient,
    libraries: &[String],
) -> Result<ScanState, AdapterError> {
    let folders: Vec<Folder> = client.get_json("Library/VirtualFolders").await?;
    let tasks: Vec<Task> = client.get_json("ScheduledTasks").await?;
    let whole = tasks
        .into_iter()
        .find(|task| task.key.as_deref() == Some(WHOLE_SERVER));
    let running = whole
        .as_ref()
        .is_some_and(|task| task.state.as_deref().is_some_and(|s| s != IDLE))
        || folders.iter().any(|folder| {
            folder.running()
                && folder
                    .item_id
                    .as_ref()
                    .is_some_and(|id| libraries.contains(id))
        });
    let last_began = whole
        .and_then(|task| task.last_execution_result)
        .filter(|last| !running && last.status.as_deref() == Some(COMPLETED))
        .and_then(|last| last.start_time_utc);
    Ok(ScanState {
        running,
        failed: false,
        last_began,
    })
}

/// Ask for a scan of each of `libraries` (item IDs, never Emby's `Guid`),
/// also if one of them is refused; the first refusal is returned.
pub async fn start(client: &ServiceClient, libraries: &[String]) -> Result<(), AdapterError> {
    let query = [
        ("Recursive", "true".to_owned()),
        ("MetadataRefreshMode", "Default".to_owned()),
        ("ImageRefreshMode", "Default".to_owned()),
    ];
    let mut result = Ok(());
    for id in libraries {
        let path = format!("Items/{}/Refresh", encode_component(id));
        let asked = client
            .post_json_no_reply(&path, &query, &json!({}), false)
            .await;
        result = result.and(asked);
    }
    result
}
