//! What a service the admin runs reports about an album of the wishlist.
//!
//! A report is a hint for the display. It never changes a request or an
//! acquisition: an album has arrived when the music server has it or an
//! admin says so, whatever was reported.

use chrono::{DateTime, TimeDelta, Utc};

use crate::album_notes::line;

/// Without news for this long an album counts as open again: the report is
/// no longer shown, and the album is offered anew.
pub const REPORT_LIFETIME: TimeDelta = TimeDelta::hours(24);

/// How long after a delivery Starr goes on looking for the album before the
/// admins are told that it is not recognised.
pub const RECOGNISED_WITHIN: TimeDelta = TimeDelta::hours(1);

/// A service that used its key before and has not called for this long,
/// while albums wait for it, has gone silent.
pub const SILENT_AFTER: TimeDelta = TimeDelta::hours(24);

/// Longest text of a report, in characters.
pub const REPORT_TEXT_MAX_CHARS: usize = 200;

/// How far the service says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReportStatus {
    /// It has taken the album on.
    Accepted,
    Searching,
    Downloading,
    Importing,
    /// It put the files where the music server finds them.
    Delivered,
    NotFound,
    Failed,
}

impl ReportStatus {
    pub const ALL: [Self; 7] = [
        Self::Accepted,
        Self::Searching,
        Self::Downloading,
        Self::Importing,
        Self::Delivered,
        Self::NotFound,
        Self::Failed,
    ];

    /// Stable name used in the database and the API.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Searching => "searching",
            Self::Downloading => "downloading",
            Self::Importing => "importing",
            Self::Delivered => "delivered",
            Self::NotFound => "not_found",
            Self::Failed => "failed",
        }
    }

    /// Whether the service begins anew with the album: what it delivered
    /// before no longer counts. Taking it on again does not say so, nor
    /// does finding nothing.
    #[must_use]
    pub const fn starts_over(self) -> bool {
        matches!(
            self,
            Self::Searching | Self::Downloading | Self::Importing | Self::Failed
        )
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == raw)
    }
}

/// Why a report is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidReport {
    #[error("the progress is not between 0 and 1")]
    Progress,
    #[error("the text is longer than {REPORT_TEXT_MAX_CHARS} characters")]
    TextTooLong,
}

/// The last report about an album.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceReport {
    pub status: ReportStatus,
    /// Downloading only: fraction 0–1, if the service said.
    pub progress: Option<f64>,
    /// One line in the service's own words, for admins.
    pub text: Option<String>,
    pub at: DateTime<Utc>,
}

impl ServiceReport {
    /// The report as received at `at`: its text as one line of plain text,
    /// and a progress only while downloading.
    pub fn new(
        status: ReportStatus,
        progress: Option<f64>,
        text: Option<&str>,
        at: DateTime<Utc>,
    ) -> Result<Self, InvalidReport> {
        if progress.is_some_and(|p| !(0.0..=1.0).contains(&p)) {
            return Err(InvalidReport::Progress);
        }
        let text = text.map(line).filter(|t| !t.is_empty());
        if text
            .as_ref()
            .is_some_and(|t| t.chars().count() > REPORT_TEXT_MAX_CHARS)
        {
            return Err(InvalidReport::TextTooLong);
        }
        Ok(Self {
            status,
            progress: progress.filter(|_| status == ReportStatus::Downloading),
            text,
            at,
        })
    }

    /// Whether the report still says something at `now`.
    #[must_use]
    pub fn counts(&self, now: DateTime<Utc>) -> bool {
        now - self.at < REPORT_LIFETIME
    }
}

/// Whether an album delivered at `delivered_at`, of which no music server
/// shows anything, counts as not recognised: it had its time
/// ([`RECOGNISED_WITHIN`]), and the libraries were read since (last at
/// `library_read_at`).
#[must_use]
pub fn not_recognised(
    delivered_at: DateTime<Utc>,
    library_read_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> bool {
    now - delivered_at >= RECOGNISED_WITHIN && library_read_at.is_some_and(|at| at > delivered_at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(progress: Option<f64>, text: Option<&str>) -> Result<ServiceReport, InvalidReport> {
        let at = DateTime::UNIX_EPOCH;
        ServiceReport::new(ReportStatus::Downloading, progress, text, at)
    }

    #[test]
    fn every_status_has_a_name() {
        for status in ReportStatus::ALL {
            assert_eq!(ReportStatus::parse(status.as_str()), Some(status));
        }
        assert_eq!(ReportStatus::parse("finished"), None);
    }

    #[test]
    fn a_text_is_one_line_of_limited_length() {
        let text = |t| report(None, Some(t)).unwrap().text;
        assert_eq!(
            text(" two\n\tlines \u{202e}<b>bold</b>\0 ").as_deref(),
            Some("two lines <b>bold</b>")
        );
        assert_eq!(text(" \n "), None);
        let longest = "ü".repeat(REPORT_TEXT_MAX_CHARS);
        assert_eq!(text(&longest).as_ref(), Some(&longest));
        assert_eq!(
            report(None, Some(&format!("{longest}x"))),
            Err(InvalidReport::TextTooLong)
        );
    }

    #[test]
    fn progress_is_a_fraction_of_a_download() {
        for ok in [0.0, 0.4, 1.0] {
            assert_eq!(report(Some(ok), None).unwrap().progress, Some(ok));
        }
        for bad in [-0.1, 1.01, 40.0, f64::NAN, f64::INFINITY] {
            assert_eq!(report(Some(bad), None), Err(InvalidReport::Progress));
        }
        let at = DateTime::UNIX_EPOCH;
        let importing = ServiceReport::new(ReportStatus::Importing, Some(0.4), None, at).unwrap();
        assert_eq!(importing.progress, None);
    }

    #[test]
    fn a_delivery_has_an_hour_and_a_look_to_be_recognised() {
        let delivered = DateTime::UNIX_EPOCH;
        let after = |minutes| delivered + TimeDelta::minutes(minutes);
        assert!(!not_recognised(delivered, Some(after(30)), after(59)));
        assert!(not_recognised(delivered, Some(after(30)), after(60)));
        assert!(!not_recognised(delivered, Some(delivered), after(600)));
        assert!(!not_recognised(delivered, None, after(600)));
    }

    #[test]
    fn a_report_says_nothing_after_a_day() {
        let report = report(None, None).unwrap();
        assert!(report.counts(report.at));
        assert!(report.counts(report.at + REPORT_LIFETIME - TimeDelta::seconds(1)));
        assert!(!report.counts(report.at + REPORT_LIFETIME));
    }
}
