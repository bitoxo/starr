//! What an outcome of `starr-sort` means for the order. The codes are
//! explained in `docs/site/src/content/docs/sorter.md`.

use starr_sort::Problem;
use starr_sort::choose::{OtherLength, Unclear};
use starr_sort::report::{BadFile, BadReason, MissingTrack, Sorted};
use uuid::Uuid;

use super::client::{RefusedFiles, Report};
use super::findings::{album, offered, replacement};
use super::text::{MAX_QUESTION, MAX_TEXT, end, length, list, sentences, start};

/// Of a path that something else follows, in characters.
const MOST_OF_A_PATH: usize = 80;

/// What to do next.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The album is in the music folder.
    Done(Report),
    /// The order stays, and so do its files, until somebody does something.
    Stays(Report),
    /// Back to the adapter: the folder is set aside first.
    Back {
        report: Report,
        /// What to ask instead where nobody gets the files back.
        question: Option<Box<Report>>,
    },
    /// The old files are what was wanted. Those that came are set aside
    /// first, for as long as others that go back.
    Kept(Report),
    /// The files changed meanwhile: look again later.
    Wait,
    /// The order is not at fault. `all`: nor would any other fare better.
    Trouble { line: String, all: bool },
}

/// What was asked of `starr-sort`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Asked<'a> {
    /// The album ordered.
    pub album: Uuid,
    /// All of its editions were known.
    pub complete: bool,
    /// What is there is not what is wanted: another album was delivered
    /// before, or an admin wants better files, or these that went back once.
    pub was_wrong: bool,
    /// The files went back once already, and nothing better came.
    pub revived: bool,
    /// In the order of [`starr_sort::Order::rejected`].
    pub refused: &'a [RefusedFiles],
}

pub fn verdict(result: &Result<Sorted, Problem>, asked: Asked<'_>) -> Verdict {
    let problem = match result {
        Ok(sorted) => return Verdict::Done(done(sorted)),
        Err(problem) => problem,
    };
    let stays =
        |status, code, text: &str| Verdict::Stays(Report::new(status, Some(code), Some(text)));
    let rejected = |code, text: &str| stays("rejected", code, text);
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
        Problem::OldKept { album: old, .. } => {
            let text = format!(
                "The music folder has the whole album already ({} tracks), and its files stay. The new ones are kept for 30 days",
                old.expected
            );
            Verdict::Kept(Report {
                album: album(old),
                ..Report::new("sorted", None, Some(&text))
            })
        }
        Problem::NoAudio { .. } => {
            back("incomplete", "There is no audio file Starr can sort", None)
        }
        Problem::Unreadable { files } => unreadable(files),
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
            let folder = end(folder, MOST_OF_A_PATH);
            let text = with_list(
                &format!("Cannot be read in {folder}: "),
                &paths(files),
                MAX_TEXT,
            );
            rejected("library_unreadable", &text)
        }
        Problem::NameTaken { path } => {
            rejected("name_taken", &with_end("Already there: ", path, MAX_TEXT))
        }
        Problem::Tagging { path, detail } => {
            let path = end(path, MOST_OF_A_PATH);
            rejected("tagging_failed", &format!("Cannot tag {path}: {detail}"))
        }
        Problem::RejectedBefore { at } => rejected_before(asked.refused.get(*at)),
        Problem::NotBetter { .. } => back(
            "incomplete",
            "The files are no better than those that are there, or lack tracks",
            None,
        ),
        Problem::OtherFiles => back(
            "incomplete",
            "The files are not those that were sent back",
            None,
        ),
        problem => no_fault_of_it(problem),
    }
}

/// What would happen to any order now.
fn no_fault_of_it(problem: &Problem) -> Verdict {
    let trouble = |line: String, all| Verdict::Trouble { line, all };
    match problem {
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
            let folder = end(folder, MOST_OF_A_PATH);
            trouble(format!("Cannot finish {folder}: {detail}"), false)
        }
        Problem::Tagger { detail } => trouble(
            format!("The program that reads and writes tags failed: {detail}"),
            false,
        ),
        Problem::Disk { detail } => trouble(format!("The disk reports: {detail}"), false),
        Problem::DiskAt { path, detail } => {
            let path = end(path, MOST_OF_A_PATH);
            trouble(format!("The disk reports for {path}: {detail}"), false)
        }
        // Of the order, and handled above.
        problem => trouble(problem.to_string(), false),
    }
}

/// The service hears the same as the first time.
fn rejected_before(files: Option<&RefusedFiles>) -> Verdict {
    let wrong = files.is_none_or(|files| ["wrong", "wrong_album"].contains(&&*files.reason));
    let code = if wrong { "wrong_album" } else { "incomplete" };
    back(
        code,
        "The same files were refused for this album before",
        None,
    )
}

fn unreadable(files: &[BadFile]) -> Verdict {
    let text = with_list("Cannot be read: ", &paths(files), MAX_TEXT);
    if files.iter().all(|file| file.reason == BadReason::Damaged) {
        back("incomplete", &text, None)
    } else {
        Verdict::Stays(Report::new("rejected", Some("unreadable"), Some(&text)))
    }
}

/// `asks`: the code of the question to an admin who could take the files as
/// they are.
fn back(code: &'static str, text: &str, asks: Option<&'static str>) -> Verdict {
    Verdict::Back {
        report: Report::new("returned", Some(code), Some(text)),
        question: asks.map(|asks| Box::new(Report::new("unclear", Some(asks), Some(text)))),
    }
}

/// Files that say they are something else.
fn wrong_album(
    album: Option<&String>,
    artist: Option<&String>,
    release_group: Option<Uuid>,
    asked: Asked<'_>,
) -> Verdict {
    let not_all_fit = code(Unclear::NotAllFit);
    // The files say that they are this album, or may be an edition that was
    // not named.
    if release_group == Some(asked.album) || !asked.complete && release_group.is_none() {
        let text = "The files fit none of the editions Starr knows";
        return back("wrong_album", text, Some(not_all_fit));
    }
    let text = if artist.is_none() && album.is_none() {
        "The titles of the files are none of this album's".to_owned()
    } else {
        // Room for both.
        let known = |name: Option<&String>| start(name.map_or("?", String::as_str), 90);
        format!("The files say: {} – {}", known(artist), known(album))
    };
    // The admin's own files say plainly enough that they are in the wrong
    // folder.
    back("wrong_album", &text, asked.revived.then_some(not_all_fit))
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
    let text = with_end(&format!("{way}. {what} in "), folder, MAX_QUESTION);
    Verdict::Stays(Report::new("unclear", Some(code), Some(&text)))
}

fn other_length(files: &[OtherLength]) -> Verdict {
    /// Of a path, its end, so that there is room for the lengths.
    const MOST: usize = 60;
    let clock = |ms: u32| format!("{}:{:02}", ms / 60_000, ms / 1_000 % 60);
    let files = files.iter().map(|file| {
        let name = end(&file.path, MOST);
        let (is, should) = (clock(file.length_ms), clock(file.track_ms));
        format!("{name} ({is}, not {should})")
    });
    let files: Vec<String> = files.collect();
    let text = with_list("Another length than the track: ", &files, MAX_QUESTION);
    back("incomplete", &text, Some(code(Unclear::OtherLength)))
}

fn which(reason: Unclear) -> Verdict {
    let text = match reason {
        Unclear::NoEdition => return no_editions(),
        Unclear::TooLittle => "The files say too little about what they are",
        Unclear::NotAllFit => "No edition has enough of the files",
        Unclear::OtherLength => "A file is much shorter or longer than its track",
        Unclear::OtherNames => "The files name another artist or album",
    };
    back("wrong_album", text, Some(code(reason)))
}

/// The word for it in Starr.
pub fn code(reason: Unclear) -> &'static str {
    match reason {
        Unclear::NoEdition => "no_editions",
        Unclear::TooLittle => "too_little",
        Unclear::NotAllFit => "not_all_fit",
        Unclear::OtherLength => "other_length",
        Unclear::OtherNames => "other_names",
    }
}

pub fn no_editions() -> Verdict {
    let text = "MusicBrainz has no edition of this album with its tracks";
    Verdict::Stays(Report::new("rejected", Some("no_editions"), Some(text)))
}

fn done(sorted: &Sorted) -> Report {
    let mut parts = Vec::new();
    if !sorted.kept.is_empty() {
        let text = "Old files changed meanwhile and are still there: ";
        parts.push((text.to_owned(), sorted.kept.clone()));
    }
    if !sorted.missing.is_empty() {
        let (there, expected) = (sorted.there, sorted.expected);
        let text = format!("{there} of {expected} tracks. Missing: ");
        parts.push((text, sorted.missing.iter().map(title).collect()));
    }
    if !sorted.replaced.is_empty() {
        let text = format!("Old files in the bin: {}", sorted.replaced.len());
        parts.push((text, Vec::new()));
    }
    match &sorted.left {
        Some(left) if left.is_empty() => {}
        Some(left) => parts.push(("Left in incoming: ".to_owned(), left.clone())),
        None => parts.push(("Something may be left in incoming".to_owned(), Vec::new())),
    }
    let text = sentences(&parts);
    Report {
        album: album(sorted),
        ..Report::new("sorted", None, (!text.is_empty()).then_some(&text))
    }
}

fn paths(files: &[BadFile]) -> Vec<String> {
    files.iter().map(|file| file.path.clone()).collect()
}

fn with_list(before: &str, names: &[String], most: usize) -> String {
    let room = most.saturating_sub(length(before));
    format!("{before}{}", list(names, room))
}

fn with_end(before: &str, path: &str, most: usize) -> String {
    let room = most.saturating_sub(length(before));
    format!("{before}{}", end(path, room))
}

/// `12 Title`, or `1-12 Title` when there are several discs.
pub fn title(track: &MissingTrack) -> String {
    let disc = track.disc.map(|disc| format!("{disc}-"));
    let disc = disc.unwrap_or_default();
    format!("{disc}{} {}", track.position, track.title)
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
            revived: false,
            ..Asked::default()
        };
        match verdict(&Err(problem), asked) {
            Verdict::Done(report)
            | Verdict::Kept(report)
            | Verdict::Stays(report)
            | Verdict::Back { report, .. } => (report.status, report.code),
            Verdict::Wait => ("wait", None),
            Verdict::Trouble { .. } => ("trouble", None),
        }
    }

    /// Of files nobody gets back, those that may still be the album are asked
    /// about; of others only if nothing better came.
    #[test]
    fn what_is_of_no_use_goes_back_or_is_asked_about() {
        let wrong = |release_group| Problem::WrongAlbum {
            album: Some("Other".to_owned()),
            artist: None,
            release_group,
            candidates: Vec::new(),
        };
        let unclear = |reason| Problem::Unclear {
            reason,
            candidates: Vec::new(),
            lengths: Vec::new(),
        };
        let none = Problem::NoAudio { other: Vec::new() };
        for (problem, complete, revived, returned, question) in [
            (wrong(None), true, false, "wrong_album", None),
            (wrong(None), true, true, "wrong_album", Some("not_all_fit")),
            (wrong(Some(Uuid::nil())), false, false, "wrong_album", None),
            (
                wrong(Some(WANTED)),
                true,
                false,
                "wrong_album",
                Some("not_all_fit"),
            ),
            (
                wrong(None),
                false,
                false,
                "wrong_album",
                Some("not_all_fit"),
            ),
            (
                unclear(Unclear::NotAllFit),
                true,
                false,
                "wrong_album",
                Some("not_all_fit"),
            ),
            (
                unclear(Unclear::OtherNames),
                true,
                false,
                "wrong_album",
                Some("other_names"),
            ),
            (
                unclear(Unclear::TooLittle),
                true,
                false,
                "wrong_album",
                Some("too_little"),
            ),
            (
                unclear(Unclear::OtherLength),
                true,
                false,
                "incomplete",
                Some("other_length"),
            ),
            (none, true, true, "incomplete", None),
        ] {
            let asked = Asked {
                album: WANTED,
                complete,
                was_wrong: false,
                revived,
                ..Asked::default()
            };
            let told = format!("{problem:?}");
            let Verdict::Back {
                report,
                question: asks,
            } = verdict(&Err(problem), asked)
            else {
                panic!("{told} stays");
            };
            assert_eq!(
                (report.status, report.code),
                ("returned", Some(returned)),
                "{told}"
            );
            let asks = asks.map(|asks| (asks.status, asks.code));
            assert_eq!(asks, question.map(|code| ("unclear", Some(code))), "{told}");
        }
        // The catalog is at fault, not the files.
        let found = code(unclear(Unclear::NoEdition), true);
        assert_eq!(found, ("rejected", Some("no_editions")));
        let failed = Problem::Tagger {
            detail: "killed".to_owned(),
        };
        assert_eq!(code(failed, true), ("trouble", None));
        let shut = Problem::DiskAt {
            path: "/music/The Band/The Album".to_owned(),
            detail: "permission denied".to_owned(),
        };
        let line = "The disk reports for /music/The Band/The Album: permission denied";
        let (line, all) = (line.to_owned(), false);
        let told = verdict(&Err(shut), Asked::default());
        assert_eq!(told, Verdict::Trouble { line, all });
    }

    #[test]
    fn old_files_that_stayed_are_named_however_long_the_rest_is() {
        let sorted = Sorted {
            decisions: Vec::new(),
            seen: Vec::new(),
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
                    disc: None,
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
    fn the_disc_is_named_only_where_there_are_several() {
        let track = |disc| MissingTrack {
            disc,
            position: 12,
            title: "Last".to_owned(),
        };
        assert_eq!(title(&track(None)), "12 Last");
        assert_eq!(title(&track(Some(2))), "2-12 Last");
    }

    #[test]
    fn a_long_path_is_told_by_its_end() {
        let path = format!("{}/The Album (1997)", "Long ".repeat(50));
        let missing = Vec::new();
        for problem in [
            Problem::NameTaken { path: path.clone() },
            Problem::UnknownFiles {
                folder: path,
                missing,
                replacement: None,
            },
        ] {
            let asked = Asked {
                album: WANTED,
                complete: true,
                was_wrong: false,
                revived: false,
                ..Asked::default()
            };
            let Verdict::Stays(report) = verdict(&Err(problem), asked) else {
                panic!("it stays");
            };
            let text = report.message.unwrap();
            assert!(text.ends_with("/The Album (1997)"), "{text}");
        }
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
                revived: false,
                ..Asked::default()
            };
            match verdict(&Err(problem), asked) {
                Verdict::Back { report, .. } => report.message.unwrap(),
                other => panic!("{other:?}"),
            }
        };
        let cut = |path: &str| OtherLength {
            path: path.to_owned(),
            length_ms: 61_400,
            track_ms: 302_000,
            track: "Third".to_owned(),
            recording: WANTED,
            whole: true,
        };
        assert_eq!(
            text(vec![cut("03 - Third.flac")]),
            "Another length than the track: 03 - Third.flac (1:01, not 5:02)"
        );
        // However long the path is, the file is there with its lengths.
        let long = format!("{}/03 - Third.flac", "Long ".repeat(50));
        let long = text(vec![cut(&long); 7]);
        let both = "/03 - Third.flac (1:01, not 5:02) and 6 more";
        assert!(long.ends_with(both), "{long}");
    }

    /// What a report says about these tracks and files, as Starr takes it.
    fn told(missing: usize, left: &[&str]) -> String {
        let sorted = Sorted {
            decisions: Vec::new(),
            seen: Vec::new(),
            folder: "a/b".to_owned(),
            release: WANTED,
            sure: starr_sort::choose::Sure::Ids,
            added: 3,
            replaced: Vec::new(),
            kept: Vec::new(),
            there: 3,
            expected: 3 + missing,
            missing: (4..)
                .take(missing)
                .map(|position| MissingTrack {
                    disc: None,
                    position,
                    title: "What a Long Name".to_owned(),
                })
                .collect(),
            left: Some(left.iter().map(|&name| name.to_owned()).collect()),
        };
        done(&sorted).message.unwrap()
    }

    #[test]
    fn long_lists_end_with_how_many_more_there_are() {
        let left = ["12 - What a Long Name for a File.flac"; 9];
        let text = told(9, &left);
        assert!(text.chars().count() <= 200, "{text}");
        assert!(
            text.contains(" more. Left in incoming: 12 - What"),
            "{text}"
        );
        assert!(text.ends_with(".flac and 8 more"), "{text}");
        // A short list leaves its room to the long one.
        let text = told(9, &["a.pdf"]);
        assert!(text.ends_with(" more. Left in incoming: a.pdf"), "{text}");
        assert!(
            text.contains("What a Long Name, 6 What a Long Name"),
            "{text}"
        );
    }
}
