//! Navidrome's [`Scan`]. Verified against a throwaway 0.65.0 server
//! (`fixtures/0.65.0/scan/`) and its source (`scanner/controller.go`, 0.58.0
//! and 0.65.0).
//!
//! Requests sent (and nothing else, but the admin login): `POST
//! /rest/startScan`, a quick scan of every library, and `POST
//! /rest/getScanStatus`. Only an administrator may start one. A second call
//! while one runs changes nothing and is not kept for later.
//!
//! `lastScan` is when the last scan ended, `elapsedTime` counts to there from
//! when the last one that was started began, in whole seconds: it is negative
//! if that one never ended. While one runs both can still be about the one
//! before.

use chrono::{DateTime, TimeDelta, Utc};
use serde::Deserialize;
use starr_core::adapters::AdapterError;
use starr_core::scan::{Scan, ScanState};

use crate::Navidrome;

const START: &str = "rest/startScan";
const STATUS: &str = "rest/getScanStatus";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScanStatus {
    scanning: bool,
    /// The year 1 before the first one.
    #[serde(default)]
    last_scan: Option<DateTime<Utc>>,
    /// Nanoseconds.
    #[serde(default)]
    elapsed_time: Option<i64>,
    /// `quick`, `full`, or one of them with `-selective`: only some folders.
    #[serde(default)]
    scan_type: Option<String>,
    /// Never quoted: it can hold paths.
    #[serde(default)]
    error: Option<String>,
}

impl ScanStatus {
    fn state(self) -> ScanState {
        if self.scanning {
            return ScanState {
                running: true,
                ..ScanState::default()
            };
        }
        let elapsed = self.elapsed_time.unwrap_or(0);
        let failed = elapsed < 0 || self.error.is_some_and(|error| !error.is_empty());
        let of_everything = matches!(self.scan_type.as_deref(), Some("quick" | "full"));
        ScanState {
            running: false,
            failed,
            last_began: self
                .last_scan
                .filter(|at| !failed && of_everything && *at > DateTime::UNIX_EPOCH)
                .map(|at| at - TimeDelta::nanoseconds(elapsed)),
        }
    }
}

impl Navidrome {
    async fn ask_about_scan(&self, path: &str) -> Result<ScanStatus, AdapterError> {
        session!(self, self.subsonic_json(path, "scanStatus"))
    }
}

impl Scan for Navidrome {
    async fn scan_state(&self, _: &[String]) -> Result<ScanState, AdapterError> {
        Ok(self.ask_about_scan(STATUS).await?.state())
    }

    async fn start_scan(&self, _: &[String]) -> Result<(), AdapterError> {
        self.ask_about_scan(START).await.map(drop)
    }
}
