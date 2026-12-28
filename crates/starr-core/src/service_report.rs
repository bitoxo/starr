//! What the services an admin runs report about the albums of the wishlist,
//! and about themselves.
//!
//! A report is a hint for the display. It never changes a request or an
//! acquisition: an album has arrived when the music server has it or an
//! admin says so, whatever was reported.

use chrono::{DateTime, TimeDelta, Utc};

use crate::album_notes::line;
use crate::turns::ServiceRole;

/// Without news for this long a service no longer works on an album: its
/// report is no longer shown, and the album goes to the next one.
pub const REPORT_LIFETIME: TimeDelta = TimeDelta::hours(24);

/// How long after a delivery Starr goes on looking for the album before the
/// admins are told that it is not recognised.
pub const RECOGNISED_WITHIN: TimeDelta = TimeDelta::hours(1);

/// An adapter that has not called for this long, or never in this time after
/// it got its key, is silent. Starr does not know how often it means to call.
pub const SILENT_AFTER: TimeDelta = TimeDelta::hours(24);

/// The same for the sorter, which is Starr's own and calls every 30 seconds,
/// and every minute while it works. Longer than its longest pause after Starr
/// was away (five minutes) and than an update or restart of its container.
pub const SORTER_SILENT_AFTER: TimeDelta = TimeDelta::minutes(10);

/// Longest text of a report, in characters.
pub const REPORT_TEXT_MAX_CHARS: usize = 200;

/// Longest code of a report.
pub const REPORT_CODE_MAX_CHARS: usize = 40;

/// Longest version a service gives itself, in characters.
pub const VERSION_MAX_CHARS: usize = 40;

/// How far the service says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReportStatus {
    /// It has taken the album on.
    Accepted,
    Searching,
    Downloading,
    Importing,
    /// The files are complete and in place: for the sorter, or without one
    /// where the music server finds them.
    Delivered,
    /// Nothing found now; later there may be something.
    NotFound,
    /// The service cannot get this album at all.
    Unavailable,
    Failed,
    /// The sorter works on the files.
    Sorting,
    /// The files are tagged, named and in the music folder.
    Sorted,
    /// An admin has to say which album or edition the files are.
    Unclear,
    /// The files cannot be sorted.
    Rejected,
    /// The files are not the album, or not all of it: back to the adapter.
    /// Never stored as the state of an album.
    Returned,
}

impl ReportStatus {
    pub const ALL: [Self; 13] = [
        Self::Accepted,
        Self::Searching,
        Self::Downloading,
        Self::Importing,
        Self::Delivered,
        Self::NotFound,
        Self::Unavailable,
        Self::Failed,
        Self::Sorting,
        Self::Sorted,
        Self::Unclear,
        Self::Rejected,
        Self::Returned,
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
            Self::Unavailable => "unavailable",
            Self::Failed => "failed",
            Self::Sorting => "sorting",
            Self::Sorted => "sorted",
            Self::Unclear => "unclear",
            Self::Rejected => "rejected",
            Self::Returned => "returned",
        }
    }

    /// Who may report it.
    #[must_use]
    pub const fn role(self) -> ServiceRole {
        match self {
            Self::Accepted
            | Self::Searching
            | Self::Downloading
            | Self::Importing
            | Self::Delivered
            | Self::NotFound
            | Self::Unavailable
            | Self::Failed => ServiceRole::Adapter,
            Self::Sorting | Self::Sorted | Self::Unclear | Self::Rejected | Self::Returned => {
                ServiceRole::Sorter
            }
        }
    }

    /// Whether nothing goes on before an admin did something.
    #[must_use]
    pub const fn needs_admin(self) -> bool {
        matches!(self, Self::Failed | Self::Unclear | Self::Rejected)
    }

    /// Whether it needs a code that says why.
    #[must_use]
    pub const fn has_code(self) -> bool {
        matches!(self, Self::Unclear | Self::Rejected | Self::Returned)
    }

    /// Whether it says how something ended or where the files are, so that
    /// it stays true without further news.
    #[must_use]
    pub const fn stands(self) -> bool {
        !matches!(
            self,
            Self::Accepted | Self::Searching | Self::Downloading | Self::Importing | Self::Failed
        )
    }

    /// Whether files that were in place before no longer count: work on the
    /// album began anew. Taking it on again does not say so, nor does
    /// finding nothing.
    #[must_use]
    pub const fn starts_over(self) -> bool {
        matches!(
            self,
            Self::Searching
                | Self::Downloading
                | Self::Importing
                | Self::Failed
                | Self::Sorting
                | Self::Unclear
                | Self::Rejected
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
    #[error("the text is too long")]
    TextTooLong,
    #[error("the code is missing or not a short word")]
    Code,
    #[error("the findings are too long or cannot be shown")]
    Findings,
}

/// Why the sorter sends files back to the adapter that delivered them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Again {
    WrongAlbum,
    Incomplete,
}

impl Again {
    /// Stable name used in the database and the API.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WrongAlbum => "wrong_album",
            Self::Incomplete => "incomplete",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        [Self::WrongAlbum, Self::Incomplete]
            .into_iter()
            .find(|a| a.as_str() == raw)
    }
}

/// A service about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    /// Its own version, one line in its own words.
    pub version: Option<String>,
    /// It needs the admin, for example because a login expired.
    pub attention: bool,
    /// What it needs, one line.
    pub text: Option<String>,
}

impl Hello {
    pub fn new(
        version: Option<&str>,
        attention: bool,
        text: Option<&str>,
    ) -> Result<Self, InvalidReport> {
        Ok(Self {
            version: one_line(version, VERSION_MAX_CHARS)?,
            attention,
            text: one_line(text, REPORT_TEXT_MAX_CHARS)?.filter(|_| attention),
        })
    }
}

/// `text` as one line of plain text; `None` when nothing is left of it.
fn one_line(text: Option<&str>, longest: usize) -> Result<Option<String>, InvalidReport> {
    let text = text.map(line).filter(|t| !t.is_empty());
    if text.as_ref().is_some_and(|t| t.chars().count() > longest) {
        return Err(InvalidReport::TextTooLong);
    }
    Ok(text)
}

/// The last report about an album.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceReport {
    pub status: ReportStatus,
    /// Downloading only: fraction 0–1, if the service said.
    pub progress: Option<f64>,
    /// Why, as a short word ([`ReportStatus::has_code`]).
    pub code: Option<String>,
    /// One line in the service's own words, for admins.
    pub text: Option<String>,
    pub at: DateTime<Utc>,
}

impl ServiceReport {
    /// The report as received at `at`: its text as one line of plain text,
    /// a progress only while downloading, and a code only where one is
    /// needed.
    pub fn new(
        status: ReportStatus,
        progress: Option<f64>,
        code: Option<&str>,
        text: Option<&str>,
        at: DateTime<Utc>,
    ) -> Result<Self, InvalidReport> {
        if progress.is_some_and(|p| !(0.0..=1.0).contains(&p)) {
            return Err(InvalidReport::Progress);
        }
        let word = |code: &&str| {
            (1..=REPORT_CODE_MAX_CHARS).contains(&code.len())
                && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        };
        let code = match code.filter(|_| status.has_code()) {
            Some(code) if status == ReportStatus::Returned => Again::parse(code).map(Again::as_str),
            code => code.filter(word),
        };
        if status.has_code() && code.is_none() {
            return Err(InvalidReport::Code);
        }
        Ok(Self {
            status,
            progress: progress.filter(|_| status == ReportStatus::Downloading),
            code: code.map(str::to_owned),
            text: one_line(text, REPORT_TEXT_MAX_CHARS)?,
            at,
        })
    }

    /// Whether the report still says something at `now`.
    #[must_use]
    pub fn counts(&self, now: DateTime<Utc>) -> bool {
        self.status.stands() || now - self.at < REPORT_LIFETIME
    }
}

/// How far what Starr knows of the music servers goes back.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LibraryLook {
    /// When one of them was last read.
    pub read_at: Option<DateTime<Utc>>,
    /// Files in place before this have been looked at by every one of them,
    /// and Starr read them after that; `None` where it does not know.
    pub scanned_at: Option<DateTime<Utc>>,
}

impl LibraryLook {
    /// Whether every music server has scanned since `delivered_at`.
    #[must_use]
    pub fn scanned_since(self, delivered_at: DateTime<Utc>) -> bool {
        self.scanned_at.is_some_and(|at| at > delivered_at)
    }
}

/// Whether an album delivered at `delivered_at`, of which no music server
/// shows anything, counts as not recognised: they have scanned since. Where
/// Starr does not know that, it had its time ([`RECOGNISED_WITHIN`]), and the
/// libraries were read since.
#[must_use]
pub fn not_recognised(delivered_at: DateTime<Utc>, look: LibraryLook, now: DateTime<Utc>) -> bool {
    look.scanned_since(delivered_at)
        || now - delivered_at >= RECOGNISED_WITHIN
            && look.read_at.is_some_and(|at| at > delivered_at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(progress: Option<f64>, text: Option<&str>) -> Result<ServiceReport, InvalidReport> {
        let at = DateTime::UNIX_EPOCH;
        ServiceReport::new(ReportStatus::Downloading, progress, None, text, at)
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
        let importing =
            ServiceReport::new(ReportStatus::Importing, Some(0.4), None, None, at).unwrap();
        assert_eq!(importing.progress, None);
    }

    #[test]
    fn a_delivery_has_an_hour_and_a_look_to_be_recognised() {
        let delivered = DateTime::UNIX_EPOCH;
        let after = |minutes| delivered + TimeDelta::minutes(minutes);
        let read = |read_at| LibraryLook {
            read_at,
            scanned_at: None,
        };
        assert!(!not_recognised(delivered, read(Some(after(30))), after(59)));
        assert!(not_recognised(delivered, read(Some(after(30))), after(60)));
        assert!(!not_recognised(
            delivered,
            read(Some(delivered)),
            after(600)
        ));
        assert!(!not_recognised(delivered, read(None), after(600)));
        let scanned = |at| LibraryLook {
            read_at: Some(after(5)),
            scanned_at: Some(at),
        };
        assert!(not_recognised(delivered, scanned(after(2)), after(5)));
        assert!(!not_recognised(delivered, scanned(delivered), after(5)));
    }

    #[test]
    fn only_the_sorter_gives_reasons_and_always_does() {
        let at = DateTime::UNIX_EPOCH;
        let code = |status, code| {
            ServiceReport::new(status, None, code, None, at).map(|report| report.code)
        };
        let some = |code: &str| Ok(Some(code.to_owned()));
        assert_eq!(
            code(ReportStatus::Unclear, Some("too_little")),
            some("too_little")
        );
        assert_eq!(
            code(ReportStatus::Returned, Some("incomplete")),
            some("incomplete")
        );
        assert_eq!(code(ReportStatus::Failed, Some("too_little")), Ok(None));
        let long = "x".repeat(REPORT_CODE_MAX_CHARS + 1);
        for bad in [None, Some(""), Some("Two words"), Some(long.as_str())] {
            assert_eq!(code(ReportStatus::Rejected, bad), Err(InvalidReport::Code));
        }
        // An adapter has to know what to do with it.
        assert_eq!(
            code(ReportStatus::Returned, Some("ugly")),
            Err(InvalidReport::Code)
        );
        for status in ReportStatus::ALL {
            assert!(!status.has_code() || status.role() == ServiceRole::Sorter);
        }
    }

    #[test]
    fn a_service_says_what_it_needs_in_one_line() {
        let hello = Hello::new(Some(" 1.2\n"), true, Some("login\nexpired")).unwrap();
        assert_eq!(hello.version.as_deref(), Some("1.2"));
        assert_eq!(hello.text.as_deref(), Some("login expired"));
        // Marks nobody sees are no text, and hide nothing in one.
        let unseen = "\u{200b}\u{200e}\u{200f}\u{61c}\u{2060}\u{feff}";
        assert_eq!(Hello::new(Some(unseen), true, None).unwrap().version, None);
        let hello = Hello::new(None, true, Some("lo\u{200b}gin\u{200f}")).unwrap();
        assert_eq!(hello.text.as_deref(), Some("login"));
        // Ready is ready.
        assert_eq!(Hello::new(None, false, Some("fine")).unwrap().text, None);
        let long = "x".repeat(VERSION_MAX_CHARS + 1);
        assert_eq!(
            Hello::new(Some(&long), false, None),
            Err(InvalidReport::TextTooLong)
        );
    }

    #[test]
    fn where_files_are_stays_true_after_a_day_and_work_does_not() {
        let at = DateTime::UNIX_EPOCH;
        let later = |status| {
            ServiceReport {
                status,
                progress: None,
                code: None,
                text: None,
                at,
            }
            .counts(at + TimeDelta::days(9))
        };
        for status in [
            ReportStatus::Delivered,
            ReportStatus::NotFound,
            ReportStatus::Unclear,
        ] {
            assert!(later(status), "{status:?}");
        }
        assert!(!later(ReportStatus::Failed));
    }

    #[test]
    fn work_on_an_album_says_nothing_after_a_day() {
        let report = report(None, None).unwrap();
        assert!(report.counts(report.at));
        assert!(report.counts(report.at + REPORT_LIFETIME - TimeDelta::seconds(1)));
        assert!(!report.counts(report.at + REPORT_LIFETIME));
    }
}
