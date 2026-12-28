//! What an outcome of `starr-sort` means for the order. The codes are
//! explained in `docs/site/src/content/docs/sorter.md`.

use std::fmt::Write;

use starr_sort::Problem;
use starr_sort::choose::{OtherLength, Unclear};
use starr_sort::report::{BadReason, MissingTrack, Sorted};
use uuid::Uuid;

use super::client::Report;
use super::findings::{album, offered, replacement};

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
    let rejected = |code, text: &str| stays("rejected", code, text);
    let back = |code, text: &str| Verdict::Back(Report::new("returned", Some(code), Some(text)));
    let trouble = |line: String, all| Verdict::Trouble { line, all };
    match problem {
        Problem::AlreadyThere { .. } if asked.was_wrong => there_though_wrong(problem),
        Problem::AlreadyThere { album: old, .. } => {
            let text = format!(
                "The music folder had it already ({} of {} tracks). The delivered files stay in incoming",
                old.there, old.expected
            );
            Verdict::Done(Report {
                album: album(old),
                ..Report::new("sorted", None, Some(&text))
            })
        }
        Problem::NoAudio { .. } => back("incomplete", "There is no audio file Starr can sort"),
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
            ..
        } => wrong_album(album.as_ref(), artist.as_ref(), *release_group, asked),
        Problem::Unclear {
            reason: Unclear::OtherLength,
            lengths,
            ..
        } => other_length(lengths),
        Problem::Unclear { reason, .. } => which(*reason),
        Problem::OtherEdition {
            folder, missing, ..
        } => in_the_way(
            problem,
            "other_edition",
            missing,
            "Another edition is",
            folder,
        ),
        Problem::UnknownFiles {
            folder, missing, ..
        } => in_the_way(
            problem,
            "unknown_files",
            missing,
            "Files without IDs are",
            folder,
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
        Problem::StillWriting { .. } | Problem::Withdrawn => Verdict::Wait,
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

/// Files that say they are something else.
fn wrong_album(
    album: Option<&String>,
    artist: Option<&String>,
    release_group: Option<Uuid>,
    asked: Asked,
) -> Verdict {
    // The files say that they are this album, or may be an edition that was
    // not named.
    if release_group == Some(asked.album) || !asked.complete && release_group.is_none() {
        let text = "The files fit none of the editions Starr knows";
        return Verdict::Stays(Report::new("unclear", Some("not_all_fit"), Some(text)));
    }
    let text = if artist.is_none() && album.is_none() {
        "The titles of the files are none of this album's".to_owned()
    } else {
        let known = |name: Option<&String>| name.map_or("?", String::as_str).to_owned();
        format!("The files say: {} – {}", known(artist), known(album))
    };
    Verdict::Back(Report::new("returned", Some("wrong_album"), Some(&text)))
}

/// The wrong files may carry the IDs of this album by now.
fn there_though_wrong(problem: &Problem) -> Verdict {
    const THERE: &str =
        "The music folder has all of these tracks already. If they are the wrong ones,";
    let (status, way) = if replacement(problem).is_some() {
        ("unclear", "the new files can replace them")
    } else {
        ("rejected", "remove the album there, then make .done again")
    };
    let text = format!("{THERE} {way}");
    Verdict::Stays(Report::new(status, Some("already_there"), Some(&text)))
}

/// Old files, and what can be done about them.
fn in_the_way(
    problem: &Problem,
    code: &'static str,
    missing: &[MissingTrack],
    what: &str,
    folder: &str,
) -> Verdict {
    let way = if replacement(problem).is_some() {
        "The new files can replace the old ones"
    } else if offered(problem).is_some() {
        "There are too many old files to replace them from here"
    } else if missing.is_empty() {
        "The new files cannot replace the old ones"
    } else {
        "The new files lack tracks, so they cannot replace the old ones"
    };
    let text = format!("{way}. {what} in {folder}");
    Verdict::Stays(Report::new("unclear", Some(code), Some(&text)))
}

fn other_length(files: &[OtherLength]) -> Verdict {
    /// Of a path, its end, so that there is room for the lengths.
    const MOST: usize = 60;
    let clock = |ms: u32| format!("{}:{:02}", ms / 60_000, ms / 1_000 % 60);
    let files = files.iter().map(|file| {
        let before = file.path.chars().count().saturating_sub(MOST);
        let mut name: String = file.path.chars().skip(before).collect();
        if before > 0 {
            name.insert(0, '…');
        }
        let (is, should) = (clock(file.length_ms), clock(file.track_ms));
        format!("{name} ({is}, not {should})")
    });
    let text = format!("Another length than the track: {}", names(files));
    let code = code(Unclear::OtherLength);
    Verdict::Stays(Report::new("unclear", Some(code), Some(&text)))
}

fn which(reason: Unclear) -> Verdict {
    let text = match reason {
        Unclear::NoEdition => return no_editions(),
        Unclear::TooLittle => "The files say too little about what they are",
        Unclear::NotAllFit => "No edition has all of the files",
        Unclear::OtherLength => "A file is much shorter or longer than its track",
        Unclear::OtherNames => "The files name another artist or album",
        Unclear::SeveralFilesPerTrack => "Several files are the same track",
        Unclear::EditionsMissing => {
            "Starr does not know all editions, and the files have no IDs that tell which one they are"
        }
        Unclear::SeveralEditions => "Several editions fit equally well",
    };
    Verdict::Stays(Report::new("unclear", Some(code(reason)), Some(text)))
}

/// The word for it in Starr.
pub fn code(reason: Unclear) -> &'static str {
    match reason {
        Unclear::NoEdition => "no_editions",
        Unclear::TooLittle => "too_little",
        Unclear::NotAllFit => "not_all_fit",
        Unclear::OtherLength => "other_length",
        Unclear::OtherNames => "other_names",
        Unclear::SeveralFilesPerTrack => "several_files_per_track",
        Unclear::EditionsMissing => "editions_missing",
        Unclear::SeveralEditions => "several_editions",
    }
}

pub fn no_editions() -> Verdict {
    let text = "MusicBrainz has no edition of this album with its tracks";
    Verdict::Stays(Report::new("rejected", Some("no_editions"), Some(text)))
}

fn done(sorted: &Sorted) -> Report {
    let mut text = String::new();
    // First, as a long text is cut off.
    if !sorted.kept.is_empty() {
        text = format!(
            "Old files changed meanwhile and are still there: {}",
            names(sorted.kept.iter())
        );
    }
    if !sorted.missing.is_empty() {
        let _ = write!(
            text,
            "{} {} of {} tracks. Missing: {}",
            dot(&text),
            sorted.there,
            sorted.expected,
            titles(&sorted.missing)
        );
    }
    if !sorted.replaced.is_empty() {
        let count = sorted.replaced.len();
        let _ = write!(text, "{} Old files in the bin: {count}", dot(&text));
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
    Report {
        album: album(sorted),
        ..Report::new("sorted", None, (!text.is_empty()).then_some(text))
    }
}

fn dot(before: &str) -> &'static str {
    if before.is_empty() { "" } else { "." }
}

fn titles(tracks: &[MissingTrack]) -> String {
    names(tracks.iter().map(title))
}

/// `1-12 Title`.
pub fn title(track: &MissingTrack) -> String {
    format!("{}-{} {}", track.disc, track.position, track.title)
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
            candidates: Vec::new(),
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
    fn old_files_that_stayed_are_named_however_long_the_rest_is() {
        let sorted = Sorted {
            folder: "a/b".to_owned(),
            release: WANTED,
            sure: starr_sort::choose::Sure::Ids,
            added: 3,
            replaced: vec!["old.flac".to_owned()],
            kept: vec!["07 - Kept.flac".to_owned()],
            there: 3,
            expected: 6,
            missing: (1..=3)
                .map(|position| MissingTrack {
                    disc: 1,
                    position,
                    title: "Long ".repeat(30),
                })
                .collect(),
            left: None,
        };
        let text = done(&sorted).message.unwrap();
        assert!(text.contains("07 - Kept.flac"), "{text}");
        assert!(text.contains(" 3 of 6 tracks"), "{text}");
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
    fn a_file_of_another_length_is_named_with_both_lengths() {
        let text = |lengths| {
            let problem = Problem::Unclear {
                reason: Unclear::OtherLength,
                candidates: Vec::new(),
                lengths,
            };
            let asked = Asked {
                album: WANTED,
                complete: true,
                was_wrong: false,
            };
            match verdict(&Err(problem), asked) {
                Verdict::Stays(report) => report.message.unwrap(),
                other => panic!("{other:?}"),
            }
        };
        let cut = |path: &str| OtherLength {
            path: path.to_owned(),
            length_ms: 61_400,
            track_ms: 302_000,
        };
        assert_eq!(
            text(vec![cut("03 - Third.flac")]),
            "Another length than the track: 03 - Third.flac (1:01, not 5:02)"
        );
        // However long the path is, the file is there with its lengths.
        let long = format!("{}/03 - Third.flac", "Long ".repeat(50));
        let long = text(vec![cut(&long); 7]);
        let first = long.find("/03 - Third.flac (1:01, not 5:02), …");
        assert!(first.is_some_and(|at| at < 100), "{long}");
    }

    #[test]
    fn a_long_list_is_cut() {
        assert_eq!(names(["a", "b"].iter()), "a, b");
        assert_eq!(names(["a"; 9].iter()), "a, a, a, a, a, …");
    }
}
