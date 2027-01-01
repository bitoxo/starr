//! Where an album without a download service is, for admins: exactly one
//! station, and the next step from there. Members see the journey instead
//! ([`crate::journey`]).

use crate::requests::AcquisitionState;
use crate::service_report::ReportStatus;

/// Where an album is on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Station {
    WaitingForApproval,
    NotOutYet,
    /// Nobody works on it yet, or only the admin can.
    Wanted,
    Fetching,
    /// Nothing found by any service; they look again later.
    NotFound,
    /// All services say that it cannot be had.
    Unavailable,
    /// Delivered, and with the sorter.
    Sorting,
    /// The sorter does not know which album or edition the files are.
    Unclear,
    WaitingForServer,
    PartlyThere,
    There,
    WentWrong,
}

/// What an admin can do there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NextStep {
    Approve,
    /// Bring the files themselves.
    BringFiles,
    /// Bring the tracks that are missing, or say that it is complete.
    BringTheRest,
    /// Say what the files are.
    Choose,
    /// The files are in place, and the music server does not show them.
    CheckServer,
    /// Say whether an album on the music server is this one.
    ConfirmMatch,
    /// The sorter has the files and is paused.
    ResumeSorter,
    TryAgain,
}

/// What the station of an album is read from.
#[allow(clippy::struct_excessive_bools)] // independent facts about one album
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Whereabouts {
    pub state: AcquisitionState,
    /// Not known to come out later.
    pub released: bool,
    /// The last report, while it counts.
    pub report: Option<ReportStatus>,
    /// The sorter has it.
    pub with_sorter: bool,
    /// The admin paused it before it began.
    pub sorter_paused: bool,
    /// There is an adapter that takes albums.
    pub adapters: bool,
    /// By the word of the sorter no track is missing.
    pub complete: bool,
    /// The files are in place, the libraries were read since, and no music
    /// server shows any of it, or not all although it is `complete`.
    pub not_recognised: bool,
    /// A music server has an album that may be this one, or had it: an admin
    /// is asked.
    pub match_asked: bool,
}

impl Whereabouts {
    /// `None` once nobody wants it.
    #[must_use]
    pub fn station(&self) -> Option<Station> {
        use ReportStatus as R;
        match self.state {
            AcquisitionState::Cancelled => return None,
            AcquisitionState::Available => return Some(Station::There),
            AcquisitionState::Failed => return Some(Station::WentWrong),
            _ => {}
        }
        // Work on it says more than what is there already.
        let working = match self.report {
            Some(R::Accepted | R::Searching | R::Downloading | R::Importing) => {
                Some(Station::Fetching)
            }
            Some(R::Failed | R::Rejected) => Some(Station::WentWrong),
            Some(R::Unclear) => Some(Station::Unclear),
            Some(R::Sorting) => Some(Station::Sorting),
            Some(R::Delivered) if self.with_sorter => Some(Station::Sorting),
            _ => None,
        };
        Some(working.unwrap_or_else(|| {
            if self.state == AcquisitionState::PartiallyAvailable {
                return if self.complete {
                    Station::WaitingForServer
                } else {
                    Station::PartlyThere
                };
            }
            match self.report {
                Some(R::Delivered | R::Sorted) => Station::WaitingForServer,
                Some(R::NotFound) => Station::NotFound,
                Some(R::Unavailable) => Station::Unavailable,
                _ if !self.released => Station::NotOutYet,
                _ => Station::Wanted,
            }
        }))
    }

    /// The next step at `station`; `None` while there is nothing to do.
    #[must_use]
    pub fn next_step(&self, station: Station) -> Option<NextStep> {
        match station {
            Station::WaitingForApproval => Some(NextStep::Approve),
            // What the files are, or what went wrong, comes before it.
            Station::Unclear => Some(NextStep::Choose),
            Station::WentWrong => Some(NextStep::TryAgain),
            _ if self.match_asked => Some(NextStep::ConfirmMatch),
            Station::Wanted if !self.adapters => Some(NextStep::BringFiles),
            Station::NotFound | Station::Unavailable => Some(NextStep::BringFiles),
            Station::WaitingForServer if self.not_recognised => Some(NextStep::CheckServer),
            Station::Sorting if self.sorter_paused => Some(NextStep::ResumeSorter),
            Station::PartlyThere => Some(NextStep::BringTheRest),
            Station::NotOutYet
            | Station::Wanted
            | Station::Fetching
            | Station::Sorting
            | Station::WaitingForServer
            | Station::There => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use AcquisitionState as A;
    use ReportStatus as R;

    const ALBUM: Whereabouts = Whereabouts {
        state: A::Submitted,
        released: true,
        report: None,
        with_sorter: false,
        sorter_paused: false,
        adapters: true,
        complete: false,
        not_recognised: false,
        match_asked: false,
    };

    fn at(album: Whereabouts) -> (Option<Station>, Option<NextStep>) {
        let station = album.station();
        (station, station.and_then(|s| album.next_step(s)))
    }

    #[test]
    fn every_report_leads_to_one_station_and_its_next_step() {
        let reported = |report| {
            at(Whereabouts {
                report: Some(report),
                with_sorter: report.role() == crate::turns::ServiceRole::Sorter,
                ..ALBUM
            })
        };
        for (report, station, next) in [
            (R::Accepted, Station::Fetching, None),
            (R::Searching, Station::Fetching, None),
            (R::Downloading, Station::Fetching, None),
            (R::Importing, Station::Fetching, None),
            (R::Failed, Station::WentWrong, Some(NextStep::TryAgain)),
            (R::NotFound, Station::NotFound, Some(NextStep::BringFiles)),
            (
                R::Unavailable,
                Station::Unavailable,
                Some(NextStep::BringFiles),
            ),
            (R::Delivered, Station::WaitingForServer, None),
            (R::Sorting, Station::Sorting, None),
            (R::Unclear, Station::Unclear, Some(NextStep::Choose)),
            (R::Rejected, Station::WentWrong, Some(NextStep::TryAgain)),
            (R::Sorted, Station::WaitingForServer, None),
        ] {
            assert_eq!(reported(report), (Some(station), next), "{report:?}");
        }
        let waiting = Whereabouts {
            report: Some(R::Delivered),
            with_sorter: true,
            ..ALBUM
        };
        assert_eq!(at(waiting), (Some(Station::Sorting), None));
        let paused = Whereabouts {
            sorter_paused: true,
            ..waiting
        };
        let resume = Some(NextStep::ResumeSorter);
        assert_eq!(at(paused), (Some(Station::Sorting), resume));
        let lost = Whereabouts {
            with_sorter: false,
            not_recognised: true,
            ..waiting
        };
        let check = Some(NextStep::CheckServer);
        assert_eq!(at(lost), (Some(Station::WaitingForServer), check));
    }

    #[test]
    fn a_question_about_an_album_on_the_server_is_the_next_step() {
        let asked = Whereabouts {
            match_asked: true,
            not_recognised: true,
            ..ALBUM
        };
        let confirm = Some(NextStep::ConfirmMatch);
        assert_eq!(at(asked), (Some(Station::Wanted), confirm));
        for (state, report, station, next) in [
            (
                A::Submitted,
                Some(R::Sorted),
                Station::WaitingForServer,
                confirm,
            ),
            (A::PartiallyAvailable, None, Station::PartlyThere, confirm),
            (A::Available, None, Station::There, confirm),
            (
                A::Submitted,
                Some(R::Unclear),
                Station::Unclear,
                Some(NextStep::Choose),
            ),
            (
                A::Failed,
                None,
                Station::WentWrong,
                Some(NextStep::TryAgain),
            ),
        ] {
            let album = Whereabouts {
                state,
                report,
                ..asked
            };
            assert_eq!(at(album), (Some(station), next), "{state:?} {report:?}");
        }
    }

    #[test]
    fn without_a_report_the_date_the_server_and_the_admin_decide() {
        assert_eq!(at(ALBUM), (Some(Station::Wanted), None));
        let alone = Whereabouts {
            adapters: false,
            ..ALBUM
        };
        assert_eq!(
            at(alone),
            (Some(Station::Wanted), Some(NextStep::BringFiles))
        );
        let early = Whereabouts {
            released: false,
            ..ALBUM
        };
        assert_eq!(at(early), (Some(Station::NotOutYet), None));
        let rest = Some(NextStep::BringTheRest);
        for report in [None, Some(R::NotFound), Some(R::Delivered)] {
            let half = Whereabouts {
                state: A::PartiallyAvailable,
                report,
                ..ALBUM
            };
            assert_eq!(at(half), (Some(Station::PartlyThere), rest), "{report:?}");
        }
        // Nothing is left to bring.
        let whole = Whereabouts {
            state: A::PartiallyAvailable,
            report: Some(R::Sorted),
            complete: true,
            ..ALBUM
        };
        assert_eq!(at(whole), (Some(Station::WaitingForServer), None));
        let stuck = Whereabouts {
            not_recognised: true,
            ..whole
        };
        let check = Some(NextStep::CheckServer);
        assert_eq!(at(stuck), (Some(Station::WaitingForServer), check));
        let more = Whereabouts {
            state: A::PartiallyAvailable,
            report: Some(R::Downloading),
            ..ALBUM
        };
        assert_eq!(at(more), (Some(Station::Fetching), None));
        for (state, station) in [
            (A::Available, Some(Station::There)),
            (A::Failed, Some(Station::WentWrong)),
            (A::Cancelled, None),
        ] {
            assert_eq!(Whereabouts { state, ..ALBUM }.station(), station);
        }
    }
}
