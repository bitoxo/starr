//! What the sorter decided without asking, and what came, as Starr keeps it
//! ([`starr_core::sorting`]).

use std::collections::HashMap;

use starr_core::sorting::{
    DecidedDouble, DecidedEdition, DecidedLength, DecisionKind, Delivered, DeliveredFile,
    DeliveredTrack, MAX_DELIVERED_FILES, SorterDecision,
};
use starr_sort::album::{Album, ReleaseDate, credit_line};
use starr_sort::choose::{Candidate, Decision, OtherLength, Unclear};
use starr_sort::{Kept, Problem, Seen, Sorted, WhyKept};
use uuid::Uuid;

use super::findings::{count, names, short};

/// Longest tag, in characters: a hundred files have to fit into a report.
const MAX_TAG: usize = 80;

/// What there is to say about the album besides the files.
#[derive(Debug, Clone, Default)]
pub struct Wanted {
    title: String,
    artist: String,
    dates: HashMap<Uuid, ReleaseDate>,
    complete: bool,
}

impl Wanted {
    pub fn new(album: &Album) -> Self {
        let dates = album.editions.iter();
        Self {
            title: album.title.clone(),
            artist: credit_line(&album.artists),
            dates: dates.filter_map(|e| Some((e.id, e.date?))).collect(),
            complete: album.complete,
        }
    }

    /// When edition `id` came out, if the catalog says it.
    pub fn date(&self, id: Uuid) -> Option<String> {
        self.dates.get(&id).map(ToString::to_string)
    }

    fn edition(&self, id: Uuid, tracks: usize, fit: usize) -> DecidedEdition {
        DecidedEdition {
            id,
            date: self.date(id),
            tracks: count(tracks),
            fit: count(fit),
        }
    }

    fn best(&self, candidates: &[Candidate]) -> Option<DecidedEdition> {
        let best = candidates.first()?;
        Some(self.edition(best.release, best.tracks, best.fit))
    }
}

/// The files as they came.
pub fn delivered(seen: &[Seen], own: bool) -> Delivered {
    // An empty tag says nothing, and Starr takes no empty text.
    let tag = |text: &Option<String>| {
        let text = text.as_deref().map(|text| short(text, MAX_TAG));
        text.filter(|text| !text.is_empty())
    };
    let file = |file: &Seen| DeliveredFile {
        path: name(&file.path),
        format: file.format.extension().to_owned(),
        length_ms: file.length_ms,
        bitrate: file.bitrate,
        bit_depth: file.bit_depth,
        sample_rate: file.sample_rate,
        whole: file.whole,
        title: tag(&file.title),
        artist: tag(&file.artist),
        album: tag(&file.album),
        album_artist: tag(&file.album_artist),
        disc: file.disc,
        number: file.number,
        audio: file.audio.clone(),
        track: file.track.as_ref().map(|track| DeliveredTrack {
            disc: track.disc,
            position: track.position,
            title: short(&track.title, MAX_TAG),
            length_ms: track.length_ms,
        }),
    };
    Delivered {
        count: count(seen.len()),
        files: seen.iter().take(MAX_DELIVERED_FILES).map(file).collect(),
        own,
    }
}

/// What was decided about files that are in the music folder now.
pub fn taken(sorted: &Sorted, seen: &[Seen], wanted: &Wanted) -> Vec<SorterDecision> {
    let fit = seen.iter().filter(|file| file.track.is_some()).count();
    let edition = wanted.edition(sorted.release, sorted.expected, fit);
    let decide = |decision: &Decision| {
        let of = |kind| SorterDecision {
            edition: Some(edition.clone()),
            all_known: wanted.complete,
            ..SorterDecision::new(kind, count(seen.len()))
        };
        match decision {
            Decision::Edition { rivals, all_known } => {
                let others = rivals.iter();
                let others = others.map(|r| wanted.edition(r.release, r.tracks, r.fit));
                SorterDecision {
                    others: others.collect(),
                    all_known: *all_known,
                    ..of(DecisionKind::SeveralEditions)
                }
            }
            Decision::AsChosen => of(DecisionKind::EditionChosen),
            Decision::FilesLeft { left } => SorterDecision {
                left: names(left),
                ..of(DecisionKind::FilesLeft)
            },
            Decision::SameTrack { tracks } => {
                let doubles = tracks.iter().take(MAX_DELIVERED_FILES);
                let doubles = doubles.map(|track| DecidedDouble {
                    taken: name(&track.taken),
                    left: names(&track.left),
                });
                SorterDecision {
                    doubles: doubles.collect(),
                    ..of(DecisionKind::SameTrack)
                }
            }
            Decision::LengthsBelieved { lengths: found } => SorterDecision {
                lengths: lengths(found),
                ..of(DecisionKind::LengthsBelieved)
            },
            Decision::ByNumber => of(DecisionKind::ByNumber),
            Decision::ReplacedOld { there, old } => SorterDecision {
                others: there
                    .iter()
                    .map(|r| wanted.edition(r.release, r.tracks, r.fit))
                    .collect(),
                old: names(old),
                ..of(DecisionKind::ReplacedOld)
            },
        }
    };
    sorted.decisions.iter().map(decide).collect()
}

/// That the old files, which are the `album`, stay and those that came do not
/// take their place.
pub fn kept(album: &Sorted, kept: &Kept, seen: &[Seen], wanted: &Wanted) -> SorterDecision {
    let reason = match kept.why {
        WhyKept::Incomplete => "incomplete",
        WhyKept::OtherTracks => "other_tracks",
        WhyKept::Worse => "worse",
        WhyKept::NoBetter => "no_better",
        WhyKept::Unsure => "unsure",
        WhyKept::MembersLose => "members_lose",
        WhyKept::NotAllowed => "not_allowed",
    };
    SorterDecision {
        edition: Some(wanted.edition(kept.release, kept.tracks, kept.fit)),
        others: vec![wanted.edition(album.release, album.expected, album.there)],
        all_known: wanted.complete,
        old: names(&kept.old),
        reason: Some(reason.to_owned()),
        ..SorterDecision::new(DecisionKind::KeptOld, count(seen.len()))
    }
}

/// Why files go back to the service that brought them; `None` if they do not
/// for this problem.
pub fn returned(problem: &Problem, seen: &[Seen], wanted: &Wanted) -> Option<SorterDecision> {
    let of = |kind| SorterDecision {
        all_known: wanted.complete,
        ..SorterDecision::new(kind, count(seen.len()))
    };
    let fits_best = |kind, candidates: &[Candidate]| SorterDecision {
        edition: wanted.best(candidates),
        left: names(candidates.first().map_or(&[][..], |best| &best.left)),
        ..of(kind)
    };
    Some(match problem {
        Problem::NoAudio { other } => SorterDecision {
            left: names(other),
            ..of(DecisionKind::NoAudio)
        },
        Problem::Unreadable { files } => SorterDecision {
            files: count(seen.len() + files.len()),
            damaged: names(&files.iter().map(|f| f.path.clone()).collect::<Vec<_>>()),
            ..of(DecisionKind::Damaged)
        },
        Problem::WrongAlbum {
            album,
            artist,
            candidates,
            ..
        } => SorterDecision {
            named_artist: artist.as_deref().map(|name| short(name, MAX_TAG)),
            named_album: album.as_deref().map(|name| short(name, MAX_TAG)),
            ..fits_best(DecisionKind::WrongAlbum, candidates)
        },
        Problem::Unclear {
            reason,
            candidates,
            lengths: found,
        } => match reason {
            Unclear::NoEdition => return None,
            Unclear::TooLittle => fits_best(DecisionKind::TooLittle, candidates),
            Unclear::NotAllFit => fits_best(DecisionKind::NotAllFit, candidates),
            Unclear::OtherLength => SorterDecision {
                lengths: lengths(found),
                ..fits_best(DecisionKind::OtherLength, candidates)
            },
            Unclear::OtherNames => {
                let (named_artist, named_album) = wanted.other_names(seen);
                SorterDecision {
                    named_artist,
                    named_album,
                    ..fits_best(DecisionKind::OtherNames, candidates)
                }
            }
        },
        Problem::RejectedBefore { .. } => of(DecisionKind::RejectedBefore),
        Problem::NotBetter {
            release,
            tracks,
            fit,
        } => SorterDecision {
            edition: Some(wanted.edition(*release, *tracks, *fit)),
            ..of(DecisionKind::NotBetter)
        },
        _ => return None,
    })
}

impl Wanted {
    /// The artist and album in the first file that has others than ordered.
    fn other_names(&self, seen: &[Seen]) -> (Option<String>, Option<String>) {
        let artist = |file: &Seen| file.album_artist.clone().or_else(|| file.artist.clone());
        let other = |name: Option<&String>, wanted: &str| {
            name.is_some_and(|name| name.to_lowercase() != wanted.to_lowercase())
        };
        let found = seen.iter().find(|file| {
            other(file.album.as_ref(), &self.title) || other(artist(file).as_ref(), &self.artist)
        });
        let text = |name: Option<String>| name.map(|name| short(&name, MAX_TAG));
        found.map_or((None, None), |file| {
            (text(artist(file)), text(file.album.clone()))
        })
    }
}

fn lengths(found: &[OtherLength]) -> Vec<DecidedLength> {
    let found = found.iter().take(MAX_DELIVERED_FILES);
    found
        .map(|file| DecidedLength {
            file: name(&file.path),
            track: short(&file.track, MAX_TAG),
            recording: file.recording,
            length_ms: file.length_ms,
            track_ms: file.track_ms,
            whole: file.whole,
        })
        .collect()
}

/// As in a list of [`names`].
fn name(path: &str) -> String {
    short(path, super::findings::MAX_NAME)
}
