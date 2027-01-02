//! Where the albums are that no download service gets: one station each, who
//! has it and what an admin can do next. Every row that shows such an album
//! carries it ([`Stations`]).

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Utc};
use serde::Serialize;
use starr_core::requests::{AcquisitionState, Decision};
use starr_core::service_report::LibraryLook;
use starr_core::station::{NextStep, Station};
use starr_core::turns::ServiceRole;
use starr_db::requests::{RequestItemRecord, RequestRecord};
use starr_db::sorter_answers::Given;
use starr_db::wishlist::WishlistEntry;
use utoipa::ToSchema;

use super::album_questions::NO_FILES;
use super::error::ApiError;
use crate::AppState;

/// Where an album is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AlbumStation)]
pub enum StationDto {
    WaitingForApproval,
    /// It comes out later: no service gets it before.
    NotOutYet,
    /// Nobody works on it yet.
    Wanted,
    /// A service is getting it.
    Fetching,
    /// No service found it; they look again at `nextTryAt`.
    NotFound,
    /// Every service says that it cannot get it; asked again at
    /// `nextTryAt`.
    Unavailable,
    /// With the sorter.
    Sorting,
    /// The sorter does not know what the files are.
    Unclear,
    /// The files are in place; the music server does not show it yet.
    WaitingForServer,
    PartlyThere,
    There,
    WentWrong,
}

/// What an admin can do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AlbumNextStep)]
pub enum NextStepDto {
    Approve,
    /// Put the files where the music server finds them.
    BringFiles,
    /// Bring the missing tracks, or mark it as arrived.
    BringTheRest,
    /// Say what the files are.
    Choose,
    /// Let the music server scan and check the tags, or mark it as arrived.
    CheckServer,
    /// Say whether an album on the music server is this one (`albumMatches`
    /// of `GET /api/v1/admin/attention`).
    ConfirmMatch,
    /// The sorter is paused: let it go on.
    ResumeSorter,
    TryAgain,
}

/// What a requested thing waits for an admin for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AdminNeed {
    Approval,
    /// The sorter asks what the files are, or cannot sort them.
    Answer,
    /// `MusicBrainz` has no edition of it with its tracks: no answer helps
    /// before there is one.
    AddEdition,
    /// The sorter cannot read a file the album has in the music folder.
    CheckMusicFile,
    /// Another file in the music folder has a name the album needs.
    RenameFile,
    /// It was delivered, but the sorter found no finished folder: a fault of
    /// the set-up.
    CheckFolder,
    /// An album on the music server may be this one.
    ConfirmMatch,
    /// The files are in place, but the music server does not show it.
    CheckServer,
    /// The sorter is paused.
    ResumeSorter,
    /// Writes to the source are paused.
    ResumeWrites,
    /// The source reports a problem with the download.
    CheckSource,
    /// It failed.
    SubmitAgain,
}

impl AdminNeed {
    /// What the sorter waits for, by the `code` of its report: most questions
    /// have an answer, these need something done outside of Starr.
    pub(super) fn of_sorter(code: Option<&str>) -> Self {
        match code {
            Some(NO_FILES) => Self::CheckFolder,
            Some("no_editions") => Self::AddEdition,
            Some("library_unreadable") => Self::CheckMusicFile,
            Some("name_taken") => Self::RenameFile,
            _ => Self::Answer,
        }
    }
}

/// What an admin answered the sorter, while it can still be undone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AnswerGiven {
    /// The files are taken as they are.
    Take,
    /// What came goes back.
    Again,
    /// The old files stay, and the album is there with them.
    KeepOld,
}

impl From<Given> for AnswerGiven {
    fn from(given: Given) -> Self {
        match given {
            Given::Take => Self::Take,
            Given::Again => Self::Again,
            Given::KeepOld => Self::KeepOld,
        }
    }
}

/// Where an album is, who has it and what comes next.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumWhereabouts {
    station: StationDto,
    /// The name of the service the admin runs that has it.
    service: Option<String>,
    /// Absent while there is nothing for an admin to do.
    next_step: Option<NextStepDto>,
    /// No service has it: when the first one gets it again.
    next_try_at: Option<DateTime<Utc>>,
}

impl From<Station> for StationDto {
    fn from(s: Station) -> Self {
        match s {
            Station::WaitingForApproval => Self::WaitingForApproval,
            Station::NotOutYet => Self::NotOutYet,
            Station::Wanted => Self::Wanted,
            Station::Fetching => Self::Fetching,
            Station::NotFound => Self::NotFound,
            Station::Unavailable => Self::Unavailable,
            Station::Sorting => Self::Sorting,
            Station::Unclear => Self::Unclear,
            Station::WaitingForServer => Self::WaitingForServer,
            Station::PartlyThere => Self::PartlyThere,
            Station::There => Self::There,
            Station::WentWrong => Self::WentWrong,
        }
    }
}

impl From<NextStep> for NextStepDto {
    fn from(n: NextStep) -> Self {
        match n {
            NextStep::Approve => Self::Approve,
            NextStep::BringFiles => Self::BringFiles,
            NextStep::BringTheRest => Self::BringTheRest,
            NextStep::Choose => Self::Choose,
            NextStep::CheckServer => Self::CheckServer,
            NextStep::ConfirmMatch => Self::ConfirmMatch,
            NextStep::ResumeSorter => Self::ResumeSorter,
            NextStep::TryAgain => Self::TryAgain,
        }
    }
}

impl AlbumWhereabouts {
    fn at(station: Station, next_step: Option<NextStep>) -> Self {
        Self {
            station: station.into(),
            service: None,
            next_step: next_step.map(Into::into),
            next_try_at: None,
        }
    }
}

/// What all albums share when their stations are read.
pub(super) struct StationFacts {
    look: LibraryLook,
    adapters: bool,
    now: DateTime<Utc>,
}

impl StationFacts {
    pub(super) async fn read(state: &AppState) -> Result<Self, ApiError> {
        let services = state.db.acquisition_services().await?;
        Ok(Self {
            look: state.db.music_look().await?,
            adapters: services
                .iter()
                .any(|s| s.role == ServiceRole::Adapter && !s.paused),
            now: state.clock.now(),
        })
    }

    pub(super) fn of(&self, e: &WishlistEntry) -> Option<AlbumWhereabouts> {
        let facts = e.whereabouts(self.look, self.adapters, self.now);
        let station = facts.station()?;
        Some(AlbumWhereabouts {
            service: e.service.as_ref().map(|s| s.name.clone()),
            next_try_at: e.next_try_at,
            ..AlbumWhereabouts::at(station, facts.next_step(station))
        })
    }
}

/// The stations of the albums in a list of requests, by acquisition.
#[derive(Default)]
pub(super) struct Stations {
    albums: HashMap<i64, AlbumWhereabouts>,
    /// The sorter waits for the admin with them, maybe though they are there.
    asked: HashMap<i64, AdminNeed>,
    /// An admin answered that, and it does not count yet.
    answered: HashMap<i64, Given>,
    /// An album on a music server may be one of these, whatever else there is.
    to_confirm: BTreeSet<i64>,
}

impl Stations {
    pub(super) async fn for_requests(
        state: &AppState,
        requests: &[RequestRecord],
    ) -> Result<Self, ApiError> {
        let mut items = requests.iter().flat_map(|r| &r.items);
        if !items.any(|i| i.acquisition.as_ref().is_some_and(|a| a.wishlist)) {
            return Ok(Self::default());
        }
        let facts = StationFacts::read(state).await?;
        let albums = state.db.wishlist().await?;
        let asked = state.db.albums_asked_about(None).await?;
        Ok(Self {
            albums: albums
                .iter()
                .filter_map(|e| Some((e.id, facts.of(e)?)))
                .collect(),
            asked: asked
                .into_iter()
                .map(|album| {
                    let code = album.report.code.as_deref();
                    (album.id, AdminNeed::of_sorter(code))
                })
                .collect(),
            answered: state.db.waiting_answers().await?.into_iter().collect(),
            to_confirm: albums
                .iter()
                .filter(|e| e.match_asked.is_some())
                .map(|e| e.id)
                .collect(),
        })
    }

    /// `None` for anything a download service gets, or nobody wants any
    /// more.
    pub(super) fn of(&self, i: &RequestItemRecord) -> Option<AlbumWhereabouts> {
        match (i.decision, &i.acquisition) {
            (Decision::PendingApproval, _) if i.wishlist => Some(AlbumWhereabouts::at(
                Station::WaitingForApproval,
                Some(NextStep::Approve),
            )),
            (Decision::Approved, Some(a)) if a.wishlist => {
                self.albums.get(&a.id).cloned().or_else(|| {
                    // Recognised albums are on no list any more.
                    (a.state == AcquisitionState::Available)
                        .then(|| AlbumWhereabouts::at(Station::There, None))
                })
            }
            _ => None,
        }
    }

    /// What an admin answered about it, while that can still be undone.
    pub(super) fn answered(&self, i: &RequestItemRecord) -> Option<AnswerGiven> {
        let id = i.acquisition.as_ref()?.id;
        self.answered.get(&id).copied().map(Into::into)
    }

    /// What an item waits for an admin for; `None` while it goes on by itself,
    /// is there or has ended.
    pub(super) fn need(&self, i: &RequestItemRecord) -> Option<AdminNeed> {
        match i.decision {
            Decision::PendingApproval => return Some(AdminNeed::Approval),
            Decision::Approved => {}
            Decision::Rejected | Decision::Cancelled | Decision::Revoked | Decision::Removed => {
                return None;
            }
        }
        let a = i.acquisition.as_ref()?;
        if let Some(need) = self.asked.get(&a.id) {
            return Some(*need);
        }
        if a.held {
            return Some(AdminNeed::ResumeWrites);
        }
        let waits = matches!(
            a.state,
            AcquisitionState::Submitted | AcquisitionState::Downloading
        );
        if waits && a.source_message.is_some() {
            return Some(AdminNeed::CheckSource);
        }
        // Files they could bring help, but nothing waits for them; and a
        // service that failed is asked again by itself. What the sorter rejected
        // is among those it asks about.
        let album = match self.of(i).and_then(|at| at.next_step) {
            Some(NextStepDto::Approve) => Some(AdminNeed::Approval),
            Some(NextStepDto::Choose) => Some(AdminNeed::Answer),
            Some(NextStepDto::ConfirmMatch) => Some(AdminNeed::ConfirmMatch),
            Some(NextStepDto::CheckServer) => Some(AdminNeed::CheckServer),
            Some(NextStepDto::ResumeSorter) => Some(AdminNeed::ResumeSorter),
            Some(NextStepDto::BringFiles | NextStepDto::BringTheRest | NextStepDto::TryAgain)
            | None => None,
        };
        album
            .or(self
                .to_confirm
                .contains(&a.id)
                .then_some(AdminNeed::ConfirmMatch))
            .or((a.state == AcquisitionState::Failed).then_some(AdminNeed::SubmitAgain))
    }
}
