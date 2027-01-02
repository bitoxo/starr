//! What the admin can decide about a delivery that is unclear, as Starr
//! shows it ([`starr_core::sorting`]).

use sha2::{Digest, Sha256};
use starr_core::sorting::{
    Candidate, Findings, HeldBin, Holds, MAX_CANDIDATES, MAX_FIRST_NAMES, MAX_OLD_BYTES,
    MAX_OLD_FILES, Names, OtherEdition, OtherEditions, Replacement, SortedAlbum, plain,
};
use starr_sort::Problem;
use starr_sort::There;
use starr_sort::choose;
use starr_sort::report;

use super::decisions::Wanted;
use super::text::start;
use super::verdict::{code, title};

/// Longest name in a list that is only there to help, in characters.
pub const MAX_NAME: usize = 120;

/// The state of a folder in one word: another one as soon as the mark or any
/// file is.
pub fn basis(mark: &str, look: u64) -> String {
    Sha256::digest(format!("{look} {mark}"))
        .iter()
        .fold(String::new(), |text, byte| format!("{text}{byte:02x}"))
}

/// `changed`: the admin had decided about another state of the files.
pub fn findings(problem: &Problem, wanted: &Wanted, basis: String, changed: bool) -> Findings {
    let candidates = match problem {
        Problem::Unclear { candidates, .. } | Problem::WrongAlbum { candidates, .. } => candidates,
        _ => &Vec::new(),
    };
    Findings {
        basis,
        changed,
        candidates: candidates
            .iter()
            .take(MAX_CANDIDATES)
            .map(|found| candidate(found, wanted))
            .collect(),
        replacement: replacement(problem),
    }
}

/// The old files that may go, if there are any and all can be shown.
pub fn replacement(problem: &Problem) -> Option<Replacement> {
    let old = offered(problem)?;
    let files: Vec<String> = old.files.iter().map(|name| plain(name)).collect();
    let bytes: usize = files.iter().map(String::len).sum();
    (files.len() <= MAX_OLD_FILES && bytes <= MAX_OLD_BYTES).then(|| Replacement {
        token: old.token.clone(),
        edition: old.release,
        folder: plain(&old.folder),
        files,
    })
}

/// As `starr-sort` offers it, however long the list is.
pub fn offered(problem: &Problem) -> Option<&report::Replacement> {
    match problem {
        Problem::AlreadyThere { replacement, .. }
        | Problem::OtherEdition { replacement, .. }
        | Problem::UnknownFiles { replacement, .. } => replacement.as_deref(),
        _ => None,
    }
}

/// What is in the music folder now. `None` if the numbers say nothing.
pub fn album(sorted: &report::Sorted) -> Option<SortedAlbum> {
    let album = SortedAlbum {
        edition: sorted.release,
        tracks: count(sorted.expected),
        missing: names(&sorted.missing.iter().map(title).collect::<Vec<_>>()),
    };
    album.check().is_ok().then_some(album)
}

/// The edition of files that returned, if it was known of them.
pub fn album_there(there: &There) -> Option<SortedAlbum> {
    let album = SortedAlbum {
        edition: there.release,
        tracks: count(there.expected),
        missing: names(&there.missing.iter().map(title).collect::<Vec<_>>()),
    };
    album.check().is_ok().then_some(album)
}

/// What can be taken back, as Starr keeps it.
pub fn held(holds: &starr_sort::Holds, replaced: bool) -> Holds {
    Holds {
        run: holds.run,
        replaced,
        bin: holds.bin.as_ref().and_then(|bin| {
            Some(HeldBin {
                day: bin.day?.to_string(),
                files: names(&bin.files),
                same: bin.same,
            })
        }),
    }
}

/// What an album could be instead, as Starr keeps it.
pub fn other_editions(offers: &starr_sort::Offers) -> OtherEditions {
    let offer = |offer: &starr_sort::Offer| OtherEdition {
        edition: offer.release,
        tracks: count(offer.tracks),
        fit: count(offer.fit),
        missing: names(&offer.missing.iter().map(title).collect::<Vec<_>>()),
        left: names(&offer.left),
        added: count(offer.added),
        renamed: count(offer.renamed),
        retitled: count(offer.retitled),
        plan: offer.plan.clone(),
    };
    OtherEditions {
        there: offers.there,
        day: offers.day.map(|day| day.to_string()),
        editions: offers.editions.iter().map(offer).collect(),
    }
}

fn candidate(found: &choose::Candidate, wanted: &Wanted) -> Candidate {
    Candidate {
        edition: found.release,
        date: wanted.date(found.release),
        tracks: count(found.tracks),
        fit: count(found.fit),
        missing: names(&found.missing.iter().map(title).collect::<Vec<_>>()),
        left: names(&found.left),
        reason: code(found.reason).to_owned(),
    }
}

/// The first of them, and how many there are.
pub fn names(all: &[String]) -> Names {
    let first = all.iter().take(MAX_FIRST_NAMES);
    Names {
        count: count(all.len()),
        first: first.map(|name| short(name, MAX_NAME)).collect(),
    }
}

/// `name` as Starr shows it, cut after `most` characters.
pub fn short(name: &str, most: usize) -> String {
    start(&plain(name), most)
}

pub fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use starr_sort::choose::Unclear;
    use starr_sort::report::MissingTrack;
    use uuid::Uuid;

    use super::*;

    fn in_the_way(files: Vec<String>) -> Problem {
        Problem::UnknownFiles {
            folder: "A/B".to_owned(),
            missing: Vec::new(),
            replacement: Some(Box::new(report::Replacement {
                token: "t".to_owned(),
                release: Uuid::nil(),
                folder: "A/B".to_owned(),
                files,
            })),
        }
    }

    /// Whatever the names are, Starr takes the report.
    #[test]
    fn what_is_asked_passes_the_check_of_starr() {
        let missing = (1..=50).map(|position| MissingTrack {
            disc: Some(1),
            position,
            title: "a\u{202e}\n\u{61c}".repeat(100),
        });
        let candidate = choose::Candidate {
            release: Uuid::nil(),
            tracks: 50,
            fit: 0,
            missing: missing.collect(),
            left: vec![String::new(), "漢".repeat(1_000)],
            reason: Unclear::NoEdition,
        };
        let unclear = Problem::Unclear {
            reason: Unclear::NotAllFit,
            candidates: vec![candidate; 12],
            lengths: Vec::new(),
        };
        let found = findings(&unclear, &Wanted::default(), basis("mark", 7), true);
        assert_eq!(found.check(), Ok(()));
        assert_eq!(found.candidates[0].missing.count, 50);
        assert!(serde_json::to_string(&found).unwrap().len() < 200_000);
        let found = findings(
            &in_the_way(vec!["a\u{61c}b".to_owned(); 1_000]),
            &Wanted::default(),
            basis("mark", 7),
            false,
        );
        assert_eq!(found.check(), Ok(()));
        assert_eq!(found.replacement.unwrap().files.len(), 1_000);
    }

    /// A list that is cut would be no list to agree to.
    #[test]
    fn too_many_old_files_are_not_offered() {
        for files in [vec!["a".to_owned(); 1_001], vec!["a".repeat(1_000); 101]] {
            assert_eq!(replacement(&in_the_way(files)), None);
        }
    }

    #[test]
    fn a_basis_is_for_one_mark_and_one_look() {
        assert_eq!(basis("a", 1), basis("a", 1));
        assert_ne!(basis("a", 1), basis("a", 2));
        assert_ne!(basis("a", 1), basis("b", 1));
    }
}
