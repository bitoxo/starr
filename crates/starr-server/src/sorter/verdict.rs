//! What an outcome of `starr-sort` means for the order. The codes are
//! explained in `docs/site/src/content/docs/sorter.md`.

use std::fmt::Write;

use starr_sort::Problem;
use starr_sort::choose::Unclear;
use starr_sort::report::{BadReason, MissingTrack, Sorted};
use uuid::Uuid;

use super::client::Report;

/// What to do next.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The album is in the music folder.
    Done(Report),
    /// The order stays, and so do its files, until somebody does something.
    Stays(Report),
    /// Back to the adapter: the folder is set aside first.
    Back(Report),
    /// The files changed meanwhile: look again later.
    Wait,
    /// The order is not at fault. `all`: nor would any other fare better.
    Trouble { line: String, all: bool },
}

/// What was asked of `starr-sort`.
#[derive(Debug, Clone, Copy)]
pub struct Asked {
    /// The album ordered.
    pub album: Uuid,
    /// All of its editions were known.
    pub complete: bool,
    /// Another album was delivered for it before.
    pub was_wrong: bool,
}

pub fn verdict(result: &Result<Sorted, Problem>, asked: Asked) -> Verdict {
    let problem = match result {
        Ok(sorted) => return Verdict::Done(done(sorted)),
        Err(problem) => problem,
    };
    let stays =
        |status, code, text: &str| Verdict::Stays(Report::new(status, Some(code), Some(text)));
    let unclear = |code, text: &str| stays("unclear", code, text);
    let rejected = |code, text: &str| stays("rejected", code, text);
    let back = |code, text: &str| Verdict::Back(Report::new("returned", Some(code), Some(text)));
    let trouble = |line: String, all| Verdict::Trouble { line, all };
    match problem {
        // The wrong ones may carry the IDs of this album by now.
        Problem::AlreadyThere { .. } if asked.was_wrong => rejected(
            "already_there",
            "The music folder has all of these tracks already. If they are the wrong ones, remove the album there, then make .done again",
        ),
        Problem::AlreadyThere { album } => {
            let text = format!(
                "The music folder had it already ({} of {} tracks). The delivered files stay in incoming",
                album.there, album.expected
            );
            Verdict::Done(Report::new("sorted", None, Some(&text)))
        }
        Problem::NoAudio { .. } => back("incomplete", "There is no audio file Starr can sort"),
        Problem::Incomplete { missing } => {
            back("incomplete", &format!("Missing: {}", titles(missing)))
        }
        Problem::Unreadable { files } => {
            let text = format!("Cannot be read: {}", names(files.iter().map(|f| &f.path)));
            if files.iter().all(|file| file.reason == BadReason::Damaged) {
                back("incomplete", &text)
            } else {
                rejected("unreadable", &text)
            }
        }
        Problem::WrongAlbum {
            album,
            artist,
            release_group,
        } => {
            // The files say that they are this album, or may be an edition
            // that was not named.
            if *release_group == Some(asked.album) || !asked.complete && release_group.is_none() {
                return unclear(
                    "not_all_fit",
                    "The files fit none of the editions Starr knows",
                );
            }
            let known = |name: &Option<String>| name.clone().unwrap_or_else(|| "?".to_owned());
            let text = if artist.is_none() && album.is_none() {
                "The titles of the files are none of this album's".to_owned()
            } else {
                format!("The files say: {} – {}", known(artist), known(album))
            };
            back("wrong_album", &text)
        }
        Problem::Unclear { reason, .. } => which(*reason),
        Problem::OtherEdition { folder, .. } => {
            unclear("other_edition", &format!("Another edition is in {folder}"))
        }
        Problem::UnknownFiles { folder } => unclear(
            "unknown_files",
            &format!("Files without IDs are in {folder}"),
        ),
        Problem::TooMuch => rejected("too_much", "Too many files, or too many folders"),
        Problem::UnreadableThere { folder, files } => {
            let names = names(files.iter().map(|f| &f.path));
            rejected(
                "library_unreadable",
                &format!("Cannot be read in {folder}: {names}"),
            )
        }
        Problem::NameTaken { path } => rejected("name_taken", &format!("Already there: {path}")),
        Problem::Tagging { path, detail } => {
            rejected("tagging_failed", &format!("Cannot tag {path}: {detail}"))
        }
        Problem::StillWriting { .. } => Verdict::Wait,
        Problem::DiskFull { free, .. } => trouble(
            format!(
                "Not enough disk space for the music, {} GB free",
                free >> 30
            ),
            false,
        ),
        Problem::NotSetUp => trouble(
            "The music folder or the bin is not mounted, or was never set up".to_owned(),
            true,
        ),
        Problem::FoldersOverlap => trouble(
            "The sorter's folders lie inside each other".to_owned(),
            true,
        ),
        Problem::Busy => trouble("Another sorter works in this music folder".to_owned(), true),
        Problem::Unfinished { folder, detail } => {
            trouble(format!("Cannot finish {folder}: {detail}"), false)
        }
        Problem::Tagger { detail } => trouble(
            format!("The program that reads and writes tags failed: {detail}"),
            false,
        ),
        Problem::Disk { detail } => trouble(format!("The disk reports: {detail}"), false),
    }
}

fn which(reason: Unclear) -> Verdict {
    let (code, text) = match reason {
        Unclear::NoEdition => return no_editions(),
        Unclear::TooLittle => ("too_little", "The files say too little about what they are"),
        Unclear::NotAllFit => ("not_all_fit", "No edition has all of the files"),
        Unclear::OtherLength => (
            "other_length",
            "A file is much shorter or longer than its track",
        ),
        Unclear::OtherNames => ("other_names", "The files name another artist or album"),
        Unclear::SeveralFilesPerTrack => (
            "several_files_per_track",
            "Several files are the same track",
        ),
        Unclear::EditionsMissing => (
            "editions_missing",
            "Starr does not know all editions, and the files have no IDs that tell which one they are",
        ),
        Unclear::SeveralEditions => ("several_editions", "Several editions fit equally well"),
    };
    Verdict::Stays(Report::new("unclear", Some(code), Some(text)))
}

pub fn no_editions() -> Verdict {
    let text = "MusicBrainz has no edition of this album with its tracks";
    Verdict::Stays(Report::new("rejected", Some("no_editions"), Some(text)))
}

fn done(sorted: &Sorted) -> Report {
    let mut text = String::new();
    if !sorted.missing.is_empty() {
        text = format!(
            "{} of {} tracks. Missing: {}",
            sorted.there,
            sorted.expected,
            titles(&sorted.missing)
        );
    }
    match &sorted.left {
        Some(left) if left.is_empty() => {}
        Some(left) => {
            let _ = write!(
                text,
                "{} Left in incoming: {}",
                dot(&text),
                names(left.iter())
            );
        }
        None => {
            let _ = write!(text, "{} Something may be left in incoming", dot(&text));
        }
    }
    let text = text.trim_start();
    Report::new("sorted", None, (!text.is_empty()).then_some(text))
}

fn dot(before: &str) -> &'static str {
    if before.is_empty() { "" } else { "." }
}

fn titles(tracks: &[MissingTrack]) -> String {
    let track = |t: &MissingTrack| format!("{}-{} {}", t.disc, t.position, t.title);
    names(tracks.iter().map(track))
}

/// The first few: a report has room for no more.
fn names(names: impl Iterator<Item = impl AsRef<str>>) -> String {
    let mut text = String::new();
    for (at, name) in names.enumerate() {
        if at == 5 {
            return text + ", …";
        }
        if at > 0 {
            text.push_str(", ");
        }
        text.push_str(name.as_ref());
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const WANTED: Uuid = Uuid::from_u128(1);

    fn code(problem: Problem, complete: bool) -> (&'static str, Option<&'static str>) {
        let asked = Asked {
            album: WANTED,
            complete,
            was_wrong: false,
        };
        match verdict(&Err(problem), asked) {
            Verdict::Done(report) | Verdict::Stays(report) | Verdict::Back(report) => {
                (report.status, report.code)
            }
            Verdict::Wait => ("wait", None),
            Verdict::Trouble { .. } => ("trouble", None),
        }
    }

    #[test]
    fn another_album_goes_back_unless_an_unknown_edition_may_be_it() {
        let wrong = |release_group| Problem::WrongAlbum {
            album: Some("Other".to_owned()),
            artist: None,
            release_group,
        };
        let back = ("returned", Some("wrong_album"));
        assert_eq!(code(wrong(None), true), back);
        assert_eq!(code(wrong(Some(Uuid::nil())), false), back);
        assert_eq!(
            code(wrong(Some(WANTED)), true),
            ("unclear", Some("not_all_fit"))
        );
        let failed = Problem::Tagger {
            detail: "killed".to_owned(),
        };
        assert_eq!(code(failed, true), ("trouble", None));
        assert_eq!(code(wrong(None), false), ("unclear", Some("not_all_fit")));
    }

    #[test]
    fn damaged_files_go_back_and_what_broke_the_reader_does_not() {
        let unreadable = |reasons: &[BadReason]| {
            let files = reasons.iter().map(|&reason| starr_sort::report::BadFile {
                path: "1.mp3".to_owned(),
                reason,
            });
            code(
                Problem::Unreadable {
                    files: files.collect(),
                },
                true,
            )
        };
        let damaged = BadReason::Damaged;
        assert_eq!(
            unreadable(&[damaged, damaged]),
            ("returned", Some("incomplete"))
        );
        let rejected = ("rejected", Some("unreadable"));
        assert_eq!(unreadable(&[damaged, BadReason::Crashed]), rejected);
    }

    #[test]
    fn a_long_list_is_cut() {
        assert_eq!(names(["a", "b"].iter()), "a, b");
        assert_eq!(names(["a"; 9].iter()), "a, a, a, a, a, …");
    }
}
