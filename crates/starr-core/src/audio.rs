//! Reading the original file of a music track from the server that holds it
//! ([`AudioSource`]), so that Starr can measure how it sounds, and when it
//! may do so ([`AnalysisSetting`]).

use std::future::Future;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

use crate::adapters::AdapterError;
use crate::listening::TimeZone;

/// Hands out the file of a track as it lies on the server: never transcoded,
/// and not counted as a play. Reads only.
///
/// Nothing a source returns as an error names the track, its artist or its
/// path.
pub trait AudioSource: Send + Sync {
    /// A file on its way. Dropping it ends the transfer.
    type Transfer: Send;

    /// Asks for the file of the track with the server's ID `remote_id`.
    fn audio(
        &self,
        remote_id: &str,
    ) -> impl Future<Output = Result<Self::Transfer, AdapterError>> + Send;

    /// The next piece, a few kilobytes; `None` once the whole file arrived.
    /// A transfer that breaks off is an error, never an early end.
    fn next(
        transfer: &mut Self::Transfer,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, AdapterError>> + Send;
}

/// Whether and at what time of the day Starr measures its tracks. As it is
/// stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisSetting {
    pub on: bool,
    /// Minutes after midnight.
    pub start: u16,
    /// Minutes after midnight; on the next day unless later than `start`.
    pub end: u16,
    /// Whose clocks `start` and `end` are read from, by its IANA name;
    /// `None` until an admin turned it on or set its hours.
    pub time_zone: Option<String>,
}

impl Default for AnalysisSetting {
    fn default() -> Self {
        Self {
            on: false,
            start: 60,
            end: 6 * 60,
            time_zone: None,
        }
    }
}

/// A stretch of time in which tracks may be measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnalysisWindow {
    pub from: DateTime<Utc>,
    /// Not included.
    pub until: DateTime<Utc>,
}

impl AnalysisWindow {
    #[must_use]
    pub fn is_open(&self, now: DateTime<Utc>) -> bool {
        self.from <= now && now < self.until
    }
}

impl AnalysisSetting {
    /// The window that is open at `now`, else the next one; `None` while the
    /// analysis is off.
    #[must_use]
    pub fn window(&self, now: DateTime<Utc>) -> Option<AnalysisWindow> {
        let zone = TimeZone::parse(self.time_zone.as_deref().filter(|_| self.on)?)?;
        let (from, until) = zone.next_between(self.start, self.end, now.timestamp())?;
        Some(AnalysisWindow {
            from: DateTime::from_timestamp(from, 0)?,
            until: DateTime::from_timestamp(until, 0)?,
        })
    }

    /// The window, if it is open at `now`.
    #[must_use]
    pub fn open_window(&self, now: DateTime<Utc>) -> Option<AnalysisWindow> {
        self.window(now).filter(|window| window.is_open(now))
    }

    /// How long the window is on a day without a change of the clocks.
    #[must_use]
    pub fn length(&self) -> TimeDelta {
        let (start, end) = (i64::from(self.start), i64::from(self.end));
        let minutes = if start < end {
            end - start
        } else {
            end - start + 24 * 60
        };
        TimeDelta::minutes(minutes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    fn setting(start: u16, end: u16) -> AnalysisSetting {
        AnalysisSetting {
            on: true,
            start,
            end,
            time_zone: Some("Europe/Vienna".into()),
        }
    }

    fn window(setting: &AnalysisSetting, now: &str) -> (DateTime<Utc>, DateTime<Utc>) {
        let window = setting.window(at(now)).unwrap();
        (window.from, window.until)
    }

    #[test]
    fn off_by_default_and_then_there_is_no_window() {
        let mut setting = AnalysisSetting::default();
        assert_eq!((setting.start, setting.end), (60, 360));
        assert_eq!(setting.window(at("2026-12-25T00:30:00Z")), None);
        setting.on = true;
        assert_eq!(setting.window(at("2026-12-25T00:30:00Z")), None, "no zone");
        setting.time_zone = Some("Nowhere/At_All".into());
        assert_eq!(setting.window(at("2026-12-25T00:30:00Z")), None);
    }

    #[test]
    fn the_window_is_read_from_the_clocks_of_its_time_zone() {
        let night = setting(60, 360);
        let tonight = (at("2026-12-25T00:00:00Z"), at("2026-12-25T05:00:00Z"));
        for now in [
            "2026-12-24T05:00:00Z",
            "2026-12-24T23:59:59Z",
            "2026-12-25T00:00:00Z",
            "2026-12-25T04:59:59Z",
        ] {
            assert_eq!(window(&night, now), tonight, "{now}");
        }
        assert_eq!(night.open_window(at("2026-12-24T23:59:59Z")), None);
        assert!(night.open_window(at("2026-12-25T00:00:00Z")).is_some());
        // The end is not part of it.
        let next = window(&night, "2026-12-25T05:00:00Z");
        assert_eq!(next.0, at("2026-12-26T00:00:00Z"));
        assert_eq!(night.length(), TimeDelta::hours(5));
    }

    #[test]
    fn a_window_may_pass_midnight() {
        let late = setting(22 * 60 + 30, 4 * 60);
        let tonight = (at("2026-12-24T21:30:00Z"), at("2026-12-25T03:00:00Z"));
        for now in ["2026-12-24T22:00:00Z", "2026-12-25T02:00:00Z"] {
            assert_eq!(window(&late, now), tonight, "{now}");
        }
        assert_eq!(late.length(), TimeDelta::minutes(330));
    }

    #[test]
    fn a_window_on_the_night_the_clocks_change_is_shorter_longer_or_skipped() {
        let hours = |(from, until): (DateTime<Utc>, DateTime<Utc>)| (until - from).num_hours();
        let night = setting(60, 360);
        assert_eq!(hours(window(&night, "2027-03-28T00:30:00Z")), 4);
        assert_eq!(hours(window(&night, "2026-10-25T00:30:00Z")), 6);
        // 2 to 3 o'clock does not exist on March 28.
        let skipped = setting(2 * 60, 3 * 60);
        let next = window(&skipped, "2027-03-27T12:00:00Z");
        assert_eq!(next.0, at("2027-03-29T00:00:00Z"));
    }
}
