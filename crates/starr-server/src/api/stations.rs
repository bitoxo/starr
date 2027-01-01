//! Where the albums are that no download service gets: one station each, who
//! has it and what an admin can do next. Every row that shows such an album
//! carries it ([`Stations`]).

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use starr_core::requests::{AcquisitionState, Decision};
use starr_core::service_report::LibraryLook;
use starr_core::station::{NextStep, Station};
use starr_core::turns::ServiceRole;
use starr_db::requests::{RequestItemRecord, RequestRecord};
use starr_db::wishlist::WishlistEntry;
use utoipa::ToSchema;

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
    /// It goes on only if an admin does something. Files they could bring
    /// help, but nothing waits for them; and a service that failed is asked
    /// again by itself, unlike the sorter that `rejected` the files.
    pub(super) fn waits_for_admin(&self, rejected: bool) -> bool {
        match self.next_step {
            Some(
                NextStepDto::Approve
                | NextStepDto::Choose
                | NextStepDto::CheckServer
                | NextStepDto::ConfirmMatch
                | NextStepDto::ResumeSorter,
            ) => true,
            Some(NextStepDto::TryAgain) => rejected,
            Some(NextStepDto::BringFiles | NextStepDto::BringTheRest) | None => false,
        }
    }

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
pub(super) struct Stations(HashMap<i64, AlbumWhereabouts>);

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
        Ok(Self(
            albums
                .iter()
                .filter_map(|e| Some((e.id, facts.of(e)?)))
                .collect(),
        ))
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
                self.0.get(&a.id).cloned().or_else(|| {
                    // Recognised albums are on no list any more.
                    (a.state == AcquisitionState::Available)
                        .then(|| AlbumWhereabouts::at(Station::There, None))
                })
            }
            _ => None,
        }
    }
}
