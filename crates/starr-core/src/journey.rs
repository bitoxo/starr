//! The status journey of one request item: which steps a member or an
//! admin sees behind a status chip, which of them are done, which one is
//! current and what comes next. Pure rule; the server computes it once per
//! item from the request's decision and history and the acquisition's live
//! state, the web only renders it.
//!
//! Members see three points, in every category: requested, coming, there. A
//! [`Note`] adds what is worth knowing, for example that it takes longer.
//! They never see other members, admins' names, source names, raw source
//! errors, or why something is held up: [`member_steps`] leaves them out
//! here, once.
//!
//! Admins see at most about five points: searching, downloading and
//! importing collapse into one "getting it" step unless one of them is current. Branches are
//! notes on a step, not extra paths: a declined or withdrawn item ends after
//! "requested", a failed one ends at the affected step. Items ended after
//! approval end after their last step: cancelled (muted), revoked (red, with
//! the reason) or removed from the library (muted, "you can request it
//! again").

use chrono::{DateTime, Utc};

use crate::album_notes::Released;
use crate::requests::{
    AcquisitionState, Decision, DownloadStage, NotFound, SearchStop, TracksThere,
};
use crate::service_report::{ReportStatus, ServiceReport};

/// Who looks at the journey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    Member,
    /// Technical labels, actor names and the source's messages.
    Admin,
}

/// One point of the journey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Requested,
    /// Waits for an admin (request mode `approval`).
    AwaitingApproval,
    /// Approved on request: request mode `auto`, or attached to a running
    /// acquisition.
    ApprovedAutomatically,
    /// Approved by an admin.
    Approved,
    Declined,
    Withdrawn,
    /// Admins only: pending at a source whose writes are paused.
    Held,
    /// Handed to the source, nothing downloading yet.
    Searching,
    Downloading,
    Importing,
    /// Searching, downloading and importing in one point while none of
    /// them is current ("Getting it", done: "Downloaded").
    GettingIt,
    /// The source has the files, the media server does not list them yet.
    Arriving,
    /// Members only: everything between the approval and the media server.
    Coming,
    /// Music by the wishlist, and no service of the admin's brings albums:
    /// it waits for files until the media server has it.
    Listed,
    Ready,
    /// The member cancelled after approval; for an acquisition on its own:
    /// nobody wants it any more.
    Cancelled,
    /// An admin revoked it, with a reason.
    Revoked,
    /// It left the library.
    Removed,
}

/// How far a step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    Done,
    Current,
    Upcoming,
    /// Current, but needs attention (held, stuck import).
    Warning,
    /// The journey ends here in failure (declined, failed).
    Failed,
    /// The journey ends here quietly (withdrawn).
    Ended,
}

/// A sentence the web shows with a step (by key).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Note {
    /// The request was made by the member's follow of the series.
    ByFollow,
    /// The request was made by the member's follow of a label: the album
    /// is new on it ([`JourneyStep::detail`] names the label).
    NewOnLabel,
    /// Members only: it failed, and the admin knows.
    AdminTold,
    /// Members only: it does not go on by itself as it should. Never why.
    TakesLonger,
    /// Members only: it comes out later ([`JourneyStep::release`]).
    NotOutYet,
    /// Some episodes are watchable, more follow.
    PartlyReady,
    /// No longer in the library: it can be requested again.
    RequestAgain,
    /// An album the source's metadata does not know yet: tried again daily
    /// ([`JourneyStep::wait_day`] says which day).
    AwaitingMetadata,
    /// It could not be handed to the source yet, and Starr keeps trying
    /// (admins: [`JourneyStep::next_at`], and why in
    /// [`JourneyStep::detail`]).
    TryingAgain,
    /// Nothing was found so far, and Starr keeps looking
    /// ([`JourneyStep::not_found`] has the admins' details).
    NotFoundYet,
    /// Nothing was found so far, and the source no longer looks for it.
    NotFound,
    /// Nobody can get the album at the moment.
    Unavailable,
}

/// One point with its status.
#[derive(Debug, Clone, PartialEq)]
pub struct JourneyStep {
    pub step: Step,
    pub status: StepStatus,
    /// When it happened (done steps) or began (current steps), if known.
    pub at: Option<DateTime<Utc>>,
    /// Downloading and coming: downloaded fraction 0–1.
    pub progress: Option<f64>,
    pub note: Option<Note>,
    /// Text shown as is: the reject reason (everyone), the source's message
    /// or error (admins only).
    pub detail: Option<String>,
    /// Admins only: who decided.
    pub actor: Option<String>,
    /// With [`Note::AwaitingMetadata`]: the day of the wait, from 1.
    pub wait_day: Option<u32>,
    /// Admins only, with [`Note::TryingAgain`]: the next try.
    pub next_at: Option<DateTime<Utc>>,
    /// Admins only, with [`Note::NotFoundYet`] and [`Note::NotFound`]: how
    /// often it was searched and when it is searched next.
    pub not_found: Option<NotFound>,
    /// Admins only: the step is where a service the admin runs says the
    /// album is, and when it said so; `detail` is its text.
    pub reported: Option<(ReportStatus, DateTime<Utc>)>,
    /// With [`Note::PartlyReady`]: how much of the album is there, if known.
    pub tracks: Option<TracksThere>,
    /// With [`Note::NotOutYet`].
    pub release: Option<Released>,
}

impl JourneyStep {
    const fn new(step: Step, status: StepStatus) -> Self {
        Self {
            step,
            status,
            at: None,
            progress: None,
            note: None,
            detail: None,
            actor: None,
            wait_day: None,
            next_at: None,
            not_found: None,
            reported: None,
            tracks: None,
            release: None,
        }
    }

    const fn at(mut self, at: Option<DateTime<Utc>>) -> Self {
        self.at = at;
        self
    }

    const fn note(mut self, note: Note) -> Self {
        self.note = Some(note);
        self
    }

    fn detail(mut self, detail: Option<&str>) -> Self {
        self.detail = detail.map(str::to_owned);
        self
    }
}

/// The journey of one item, with the names its labels need.
#[derive(Debug, Clone, PartialEq)]
pub struct Journey {
    pub steps: Vec<JourneyStep>,
    /// Admins only: the source instance ("Submitted to Radarr").
    pub source: Option<String>,
    /// The media server(s) it shows up in ("arriving in Jellyfin").
    pub library: Option<String>,
    /// See [`JourneyFacts::wishlist`].
    pub wishlist: bool,
    /// See [`JourneyFacts::by_word`].
    pub by_word: Option<ByWord>,
}

/// Why an album counts as there that no music server shows under its own ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByWord {
    /// An admin said so: where it is, and how much of it, Starr cannot see.
    Marked,
    /// An admin kept the files it had instead of those that came. Members
    /// read it as [`ByWord::Marked`].
    Kept,
    /// A music server has an album that was matched with it. It can have other
    /// tracks.
    Matched,
    /// That server lists the matched album no longer, and nobody has said yet
    /// whether it is still there.
    Gone,
}

/// What the request says about the item.
#[derive(Debug, Clone, Copy)]
pub struct RequestFacts<'a> {
    pub requested_at: DateTime<Utc>,
    /// Created by the member's follow of the series (`follows.check`).
    pub by_follow: bool,
    /// Created by the member's follow of this label (with `by_follow`).
    pub by_label: Option<&'a str>,
    pub decision: Decision,
    pub decided_at: Option<DateTime<Utc>>,
    /// The admin who decided, from the request's history; `None` when no
    /// admin did (request mode `auto`, attaching, withdrawing).
    pub decided_by: Option<&'a str>,
    pub reject_reason: Option<&'a str>,
    /// When an approved item was cancelled, revoked or removed.
    pub ended_at: Option<DateTime<Utc>>,
    /// Who ended it, from the request's history (shown to admins only).
    pub ended_by: Option<&'a str>,
    /// Why an admin revoked it (shown to everyone, like a reject reason).
    pub revoke_reason: Option<&'a str>,
}

/// The live state of the item's acquisition.
#[derive(Debug, Clone, Copy)]
pub struct AcquisitionFacts<'a> {
    pub state: AcquisitionState,
    pub stage: Option<DownloadStage>,
    pub progress: Option<f64>,
    /// Pending at a source whose writes are paused.
    pub held: bool,
    /// The source's message about a queue warning.
    pub source_message: Option<&'a str>,
    /// Why the submission failed (the last one, while it is tried again).
    pub last_error: Option<&'a str>,
    /// Pending: when a failed submission is tried again.
    pub next_attempt_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub submitted_at: Option<DateTime<Utc>>,
    pub available_at: Option<DateTime<Utc>>,
    /// When the current download stage began.
    pub stage_since: Option<DateTime<Utc>>,
    /// Pending: the day of its wait for the source's metadata, if it waits
    /// ([`crate::requests::metadata_wait_day`]).
    pub metadata_wait_day: Option<u32>,
    /// Submitted: what there is to say once an album was not found
    /// ([`crate::requests::AlbumSearch::not_found`]).
    pub not_found: Option<NotFound>,
    /// On the wishlist: the last report of a service the admin runs, while
    /// it counts ([`ServiceReport::counts`]).
    pub report: Option<&'a ServiceReport>,
    /// Partly available: how much of the album is there, if known.
    pub tracks: Option<TracksThere>,
}

/// Everything the journey is derived from.
#[derive(Debug, Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // independent facts about one item
pub struct JourneyFacts<'a> {
    pub audience: Audience,
    /// `None` for an acquisition on its own (the admin's acquisitions).
    pub request: Option<RequestFacts<'a>>,
    pub acquisition: Option<AcquisitionFacts<'a>>,
    /// The source instance's name.
    pub source: Option<&'a str>,
    /// The category's media servers by name.
    pub library: Option<&'a str>,
    /// The source is the library too (podcasts in Audiobookshelf): there
    /// is no arriving in a media server after getting it.
    pub direct: bool,
    /// The source is the wishlist: the item is wanted until the media
    /// server has it, and how it gets there is what is reported
    /// ([`AcquisitionFacts::report`]).
    pub wishlist: bool,
    /// With `wishlist`: a service the admin runs brings albums.
    pub adapters: bool,
    /// With `wishlist`, once it is there.
    pub by_word: Option<ByWord>,
    /// It waits for an admin, or for longer than it should. Admins read why
    /// from the facts above.
    pub stuck: bool,
    /// When it comes out, if that is still ahead.
    pub release: Option<Released>,
}

impl JourneyFacts<'_> {
    /// On the wishlist, and nobody but the admin brings the files.
    const fn waits_for_files(&self) -> bool {
        self.wishlist && !self.adapters
    }
}

/// Where an approved item stands.
enum Phase {
    /// Approved, not handed to the source yet.
    Waiting {
        held: bool,
    },
    Searching,
    Downloading,
    Importing,
    StuckImport,
    Arriving,
    PartlyReady,
    Ready,
    Failed,
    /// Nobody wants it any more.
    Cancelled,
}

fn phase(acquisition: Option<&AcquisitionFacts<'_>>) -> Phase {
    let Some(a) = acquisition else {
        return Phase::Waiting { held: false };
    };
    match (a.state, a.stage) {
        (AcquisitionState::Pending, _) => Phase::Waiting { held: a.held },
        (AcquisitionState::Submitted, _) => Phase::Searching,
        (AcquisitionState::Downloading, Some(DownloadStage::Importing)) => Phase::Importing,
        (AcquisitionState::Downloading, Some(DownloadStage::Arriving)) => Phase::Arriving,
        // A blocked import shows as a finished download with a warning.
        (AcquisitionState::Downloading, None)
            if a.source_message.is_some() && a.progress.is_some_and(|p| p >= 1.0) =>
        {
            Phase::StuckImport
        }
        (AcquisitionState::Downloading, None) => Phase::Downloading,
        (AcquisitionState::PartiallyAvailable, _) => Phase::PartlyReady,
        (AcquisitionState::Available, _) => Phase::Ready,
        (AcquisitionState::Failed, _) => Phase::Failed,
        (AcquisitionState::Cancelled, _) => Phase::Cancelled,
    }
}

/// The journey of one item for `facts.audience`.
#[must_use]
pub fn journey(facts: &JourneyFacts<'_>) -> Journey {
    let phase = phase(facts.acquisition.as_ref());
    let admin = facts.audience == Audience::Admin;
    Journey {
        steps: if admin {
            admin_steps(facts, &phase)
        } else {
            facts
                .request
                .map_or_else(Vec::new, |r| member_steps(&r, facts, &phase))
        },
        source: facts.source.filter(|_| admin).map(str::to_owned),
        library: facts.library.map(str::to_owned),
        wishlist: facts.wishlist,
        by_word: facts.by_word.map(|word| match word {
            ByWord::Kept if !admin => ByWord::Marked,
            word => word,
        }),
    }
}

/// Three points: requested, coming, there. What happens in between is the
/// admins' business; a note says what a member wants to know of it.
fn member_steps(r: &RequestFacts<'_>, facts: &JourneyFacts<'_>, phase: &Phase) -> Vec<JourneyStep> {
    let acquisition = facts.acquisition.as_ref();
    let requested = requested_step(r);
    let coming = |status| JourneyStep::new(Step::Coming, status);
    let ready = |status| JourneyStep::new(Step::Ready, status);
    match r.decision {
        Decision::PendingApproval => vec![
            JourneyStep {
                step: Step::AwaitingApproval,
                status: StepStatus::Current,
                ..requested
            },
            coming(StepStatus::Upcoming),
            ready(StepStatus::Upcoming),
        ],
        Decision::Removed => vec![
            requested,
            coming(StepStatus::Done),
            ready(StepStatus::Done).at(acquisition.and_then(|a| a.available_at)),
            end_step(r, acquisition),
        ],
        Decision::Rejected | Decision::Cancelled | Decision::Revoked => {
            vec![requested, end_step(r, acquisition)]
        }
        Decision::Approved => match phase {
            Phase::Cancelled => vec![
                requested,
                JourneyStep::new(Step::Cancelled, StepStatus::Ended),
            ],
            Phase::Failed => vec![requested, coming(StepStatus::Failed).note(Note::AdminTold)],
            Phase::PartlyReady => {
                let mut partly = ready(StepStatus::Current).note(Note::PartlyReady);
                partly.tracks = acquisition.and_then(|a| a.tracks);
                vec![requested, coming(StepStatus::Done), partly]
            }
            Phase::Ready => vec![
                requested,
                coming(StepStatus::Done),
                ready(StepStatus::Done)
                    .at(since_approval(r, acquisition.and_then(|a| a.available_at))),
            ],
            Phase::Waiting { .. }
            | Phase::Searching
            | Phase::Downloading
            | Phase::Importing
            | Phase::StuckImport
            | Phase::Arriving => {
                let mut step =
                    coming(StepStatus::Current).at(r.decided_at.filter(|at| *at != r.requested_at));
                step.note = member_note(facts, phase);
                if step.note == Some(Note::NotOutYet) {
                    step.release = facts.release;
                }
                if step.note.is_none() {
                    step.progress = loaded(facts, phase);
                }
                vec![requested, step, ready(StepStatus::Upcoming)]
            }
        },
    }
}

/// How much of an item that is coming has been loaded, as far as it is known.
fn loaded(facts: &JourneyFacts<'_>, phase: &Phase) -> Option<f64> {
    let acquisition = facts.acquisition.as_ref()?;
    match phase {
        Phase::Downloading => acquisition.progress,
        Phase::Importing | Phase::Arriving => Some(1.0),
        Phase::Searching if facts.wishlist => match acquisition.report?.status {
            ReportStatus::Downloading => acquisition.report?.progress,
            ReportStatus::Importing
            | ReportStatus::Delivered
            | ReportStatus::Sorting
            | ReportStatus::Sorted => Some(1.0),
            _ => None,
        },
        _ => None,
    }
}

/// What there is to say to a member about an item that is coming.
fn member_note(facts: &JourneyFacts<'_>, phase: &Phase) -> Option<Note> {
    let acquisition = facts.acquisition.as_ref();
    if facts.stuck {
        return Some(Note::TakesLonger);
    }
    let report = acquisition
        .and_then(|a| a.report)
        .filter(|_| facts.wishlist)
        .map(|r| r.status);
    // A service has found it: it is out, whatever the date says ("2027").
    let found = matches!(
        report,
        Some(
            ReportStatus::Downloading
                | ReportStatus::Importing
                | ReportStatus::Delivered
                | ReportStatus::Sorting
                | ReportStatus::Sorted
        )
    );
    if facts.release.is_some()
        && !found
        && matches!(phase, Phase::Waiting { .. } | Phase::Searching)
    {
        return Some(Note::NotOutYet);
    }
    let waits = match phase {
        Phase::Waiting { held } => {
            *held
                || acquisition
                    .is_some_and(|a| a.metadata_wait_day.is_some() || a.next_attempt_at.is_some())
        }
        Phase::StuckImport => true,
        Phase::Downloading => acquisition.is_some_and(|a| a.source_message.is_some()),
        _ => false,
    };
    if waits {
        return Some(Note::TakesLonger);
    }
    if !matches!(phase, Phase::Searching) {
        return None;
    }
    if !facts.wishlist {
        return acquisition.and_then(|a| a.not_found).map(not_found_note);
    }
    match report {
        // The services are asked again later.
        Some(ReportStatus::NotFound) => Some(Note::NotFoundYet),
        Some(ReportStatus::Unavailable) => Some(Note::Unavailable),
        _ => None,
    }
}

/// While writes are paused the source goes on looking at new releases
/// itself; unmonitored, nobody looks.
fn not_found_note(not_found: NotFound) -> Note {
    if not_found.stopped == Some(SearchStop::Unmonitored) {
        Note::NotFound
    } else {
        Note::NotFoundYet
    }
}

/// `at`, unless it is from before the member asked or an admin approved.
/// Shared acquisitions may predate both (attached to one running or
/// available already), and the steps would read as if they went back in time.
fn since_approval(r: &RequestFacts<'_>, at: Option<DateTime<Utc>>) -> Option<DateTime<Utc>> {
    let since = r
        .decided_at
        .map_or(r.requested_at, |d| d.max(r.requested_at));
    at.filter(|t| *t >= since)
}

fn admin_steps(facts: &JourneyFacts<'_>, phase: &Phase) -> Vec<JourneyStep> {
    let mut steps = Vec::with_capacity(6);
    // The decision step is current while the source has not got it yet.
    let decided = match phase {
        Phase::Waiting { held: false } => StepStatus::Current,
        _ => StepStatus::Done,
    };
    let approved = if let Some(r) = facts.request {
        request_steps(&r, facts, decided, &mut steps)
    } else {
        let at = facts.acquisition.map(|a| a.created_at);
        steps.push(JourneyStep::new(Step::Approved, decided).at(at));
        true
    };
    if let (Phase::Waiting { held: false }, Some(a)) = (phase, facts.acquisition)
        && let Some(step) = steps.iter_mut().find(|s| s.status == StepStatus::Current)
    {
        if let Some(day) = a.metadata_wait_day {
            step.note = Some(Note::AwaitingMetadata);
            step.wait_day = Some(day);
        } else if let Some(next) = a.next_attempt_at {
            step.note = Some(Note::TryingAgain);
            step.next_at = Some(next);
            step.detail = a.last_error.map(str::to_owned);
        }
    }
    if approved {
        acquisition_steps(facts, phase, &mut steps);
    }
    if facts.direct {
        steps.retain(|s| s.step != Step::Arriving);
    }
    steps
}

/// What comes after the approval.
const fn ahead(facts: &JourneyFacts<'_>) -> &'static [Step] {
    if facts.waits_for_files() {
        &[Step::Listed, Step::Ready]
    } else {
        &[Step::GettingIt, Step::Arriving, Step::Ready]
    }
}

fn requested_step(r: &RequestFacts<'_>) -> JourneyStep {
    let requested = JourneyStep::new(Step::Requested, StepStatus::Done).at(Some(r.requested_at));
    match r.by_label {
        Some(label) if r.by_follow => requested.note(Note::NewOnLabel).detail(Some(label)),
        _ if r.by_follow => requested.note(Note::ByFollow),
        _ => requested,
    }
}

/// The approval step: automatic (mode `auto`, attached) or by an admin.
fn approved_step(r: &RequestFacts<'_>, status: StepStatus) -> JourneyStep {
    // Approved together with the request and by no admin: mode `auto`, or
    // attached to a running acquisition. `decided_at` is always written
    // with the decision; without it (no such rows today) the approval
    // counts as automatic.
    let automatic = r.decided_by.is_none() && r.decided_at.is_none_or(|at| at == r.requested_at);
    let mut approved = if automatic {
        JourneyStep::new(Step::ApprovedAutomatically, status)
    } else {
        let mut step = JourneyStep::new(Step::Approved, status);
        step.actor = r.decided_by.map(str::to_owned);
        step
    };
    approved.at = r.decided_at;
    approved
}

/// The end of an item declined, withdrawn, cancelled, revoked or removed,
/// without who ended it.
fn end_step(r: &RequestFacts<'_>, acquisition: Option<&AcquisitionFacts<'_>>) -> JourneyStep {
    match r.decision {
        Decision::Rejected => JourneyStep::new(Step::Declined, StepStatus::Failed)
            .at(r.decided_at)
            .detail(r.reject_reason),
        // Withdrawn before approval: no acquisition was ever linked.
        Decision::Cancelled if acquisition.is_none() => {
            JourneyStep::new(Step::Withdrawn, StepStatus::Ended).at(r.ended_at.or(r.decided_at))
        }
        Decision::Revoked => JourneyStep::new(Step::Revoked, StepStatus::Failed)
            .at(r.ended_at)
            .detail(r.revoke_reason),
        Decision::Removed => JourneyStep::new(Step::Removed, StepStatus::Ended)
            .at(r.ended_at)
            .note(Note::RequestAgain),
        Decision::Cancelled | Decision::PendingApproval | Decision::Approved => {
            JourneyStep::new(Step::Cancelled, StepStatus::Ended).at(r.ended_at)
        }
    }
}

/// "Requested" and the decision; `false` when the journey ends there
/// (waiting, declined, withdrawn, or ended after approval).
fn request_steps(
    r: &RequestFacts<'_>,
    facts: &JourneyFacts<'_>,
    decided: StepStatus,
    steps: &mut Vec<JourneyStep>,
) -> bool {
    let acquisition = facts.acquisition.as_ref();
    steps.push(requested_step(r));
    match r.decision {
        Decision::PendingApproval => {
            steps.push(JourneyStep::new(
                Step::AwaitingApproval,
                StepStatus::Current,
            ));
            upcoming(steps, ahead(facts));
            false
        }
        Decision::Approved => {
            steps.push(approved_step(r, decided));
            true
        }
        Decision::Rejected | Decision::Cancelled | Decision::Revoked | Decision::Removed => {
            let mut end = end_step(r, acquisition);
            end.actor = match end.step {
                Step::Declined => r.decided_by,
                Step::Withdrawn => None,
                _ => r.ended_by,
            }
            .map(str::to_owned);
            if acquisition.is_some() && r.decision != Decision::Rejected {
                steps.push(approved_step(r, StepStatus::Done));
            }
            if r.decision == Decision::Removed {
                steps.push(
                    JourneyStep::new(Step::Ready, StepStatus::Done)
                        .at(acquisition.and_then(|a| a.available_at)),
                );
            }
            steps.push(end);
            false
        }
    }
}

/// The steps after approval, from the acquisition's live state.
fn acquisition_steps(facts: &JourneyFacts<'_>, phase: &Phase, steps: &mut Vec<JourneyStep>) {
    let acquisition = facts.acquisition.as_ref();
    let after = |at| match facts.request {
        Some(r) => since_approval(&r, at),
        None => at,
    };
    let message = acquisition.and_then(|a| a.source_message);
    let stage_since = after(acquisition.and_then(|a| a.stage_since));
    let handed = if facts.waits_for_files() {
        Step::Listed
    } else {
        Step::Searching
    };
    match *phase {
        Phase::Waiting { held } => {
            if held {
                steps.push(JourneyStep::new(Step::Held, StepStatus::Warning));
            }
            upcoming(steps, ahead(facts));
        }
        Phase::Searching if facts.wishlist => {
            let wanted = JourneyStep::new(handed, StepStatus::Current)
                .at(after(acquisition.and_then(|a| a.submitted_at)));
            wanted_steps(acquisition.and_then(|a| a.report), wanted, steps);
        }
        Phase::Searching => {
            let mut step = JourneyStep::new(Step::Searching, StepStatus::Current)
                .at(after(acquisition.and_then(|a| a.submitted_at)));
            if let Some(not_found) = acquisition.and_then(|a| a.not_found) {
                step = step.note(not_found_note(not_found));
                step.not_found = Some(not_found);
            }
            current(steps, step, &[Step::Arriving, Step::Ready]);
        }
        Phase::Downloading => {
            let status = if message.is_some() {
                StepStatus::Warning
            } else {
                StepStatus::Current
            };
            let mut step = JourneyStep::new(Step::Downloading, status).detail(message);
            step.progress = acquisition.and_then(|a| a.progress);
            current(steps, step, &[Step::Arriving, Step::Ready]);
        }
        Phase::Importing => current(
            steps,
            JourneyStep::new(Step::Importing, StepStatus::Current).at(stage_since),
            &[Step::Arriving, Step::Ready],
        ),
        Phase::StuckImport => {
            let step = JourneyStep::new(Step::Importing, StepStatus::Warning).detail(message);
            current(steps, step, &[Step::Arriving, Step::Ready]);
        }
        Phase::Arriving => {
            steps.push(JourneyStep::new(Step::GettingIt, StepStatus::Done).at(stage_since));
            current(
                steps,
                JourneyStep::new(Step::Arriving, StepStatus::Current).at(stage_since),
                &[Step::Ready],
            );
        }
        Phase::PartlyReady => {
            steps.push(JourneyStep::new(Step::GettingIt, StepStatus::Done));
            let mut ready =
                JourneyStep::new(Step::Ready, StepStatus::Current).note(Note::PartlyReady);
            ready.tracks = acquisition.and_then(|a| a.tracks);
            steps.push(ready);
        }
        Phase::Ready => {
            steps.push(JourneyStep::new(Step::GettingIt, StepStatus::Done));
            steps.push(
                JourneyStep::new(Step::Ready, StepStatus::Done)
                    .at(after(acquisition.and_then(|a| a.available_at))),
            );
        }
        Phase::Cancelled => {
            steps.push(JourneyStep::new(Step::Cancelled, StepStatus::Ended));
        }
        // Only a submission fails today (`record_submit_failure`), so the
        // failure belongs to "searching" (handing it to the source).
        Phase::Failed => {
            steps.push(
                JourneyStep::new(handed, StepStatus::Failed)
                    .detail(acquisition.and_then(|a| a.last_error)),
            );
        }
    }
}

/// An album on the wishlist: `wanted`, or where a service the admin runs
/// reports it to be.
fn wanted_steps(report: Option<&ServiceReport>, wanted: JourneyStep, steps: &mut Vec<JourneyStep>) {
    let next = |step: Step| -> &'static [Step] {
        match step {
            Step::Listed | Step::Arriving => &[Step::Ready],
            _ => &[Step::Arriving, Step::Ready],
        }
    };
    let Some(report) = report else {
        let next = next(wanted.step);
        current(steps, wanted, next);
        return;
    };
    let mut step = match report.status {
        ReportStatus::Failed => JourneyStep {
            status: StepStatus::Warning,
            ..wanted
        },
        ReportStatus::Unavailable => {
            JourneyStep::new(Step::Searching, StepStatus::Current).note(Note::Unavailable)
        }
        ReportStatus::Accepted => JourneyStep {
            step: Step::Searching,
            ..wanted
        },
        ReportStatus::Searching => JourneyStep::new(Step::Searching, StepStatus::Current),
        ReportStatus::NotFound => {
            JourneyStep::new(Step::Searching, StepStatus::Current).note(Note::NotFound)
        }
        ReportStatus::Downloading => JourneyStep::new(Step::Downloading, StepStatus::Current),
        ReportStatus::Importing => JourneyStep::new(Step::Importing, StepStatus::Current),
        ReportStatus::Delivered
        | ReportStatus::Sorting
        | ReportStatus::Sorted
        | ReportStatus::Unclear
        | ReportStatus::Rejected
        | ReportStatus::Returned => {
            steps.push(JourneyStep::new(Step::GettingIt, StepStatus::Done));
            let stuck = matches!(
                report.status,
                ReportStatus::Unclear | ReportStatus::Rejected
            );
            let status = if stuck {
                StepStatus::Warning
            } else {
                StepStatus::Current
            };
            JourneyStep::new(Step::Arriving, status)
        }
    };
    step.progress = report.progress;
    step.detail.clone_from(&report.text);
    step.reported = Some((report.status, report.at));
    let next = next(step.step);
    current(steps, step, next);
}

/// The current step and what follows it.
fn current(steps: &mut Vec<JourneyStep>, step: JourneyStep, next: &[Step]) {
    steps.push(step);
    upcoming(steps, next);
}

fn upcoming(steps: &mut Vec<JourneyStep>, next: &[Step]) {
    steps.extend(
        next.iter()
            .map(|step| JourneyStep::new(*step, StepStatus::Upcoming)),
    );
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    use AcquisitionState as A;
    use Step::{
        Approved, ApprovedAutomatically, Arriving, AwaitingApproval, Coming, Declined, Downloading,
        GettingIt, Held, Importing, Ready, Requested, Searching, Withdrawn,
    };
    use StepStatus::{Current, Done, Ended, Failed, Upcoming, Warning};

    fn t(minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 2, 15, minute, 0)
            .single()
            .unwrap_or_default()
    }

    fn request(decision: Decision, decided_at: Option<DateTime<Utc>>) -> RequestFacts<'static> {
        RequestFacts {
            requested_at: t(10),
            by_follow: false,
            by_label: None,
            decision,
            decided_at,
            decided_by: Some("root"),
            reject_reason: None,
            ended_at: None,
            ended_by: None,
            revoke_reason: None,
        }
    }

    fn ended(decision: Decision, by: &'static str) -> RequestFacts<'static> {
        let mut r = request(decision, Some(t(30)));
        r.ended_at = Some(t(50));
        r.ended_by = Some(by);
        r
    }

    #[test]
    fn items_ended_after_approval_end_after_their_last_step() {
        use Step::{Cancelled, Removed, Revoked};
        let cancelled = journey(&facts(
            Audience::Member,
            Some(ended(Decision::Cancelled, "alice")),
            Some(acquisition(A::Submitted)),
        ));
        assert_eq!(
            shape(&cancelled),
            vec![(Requested, Done), (Cancelled, Ended)]
        );
        assert_eq!(cancelled.steps[1].at, Some(t(50)));
        // Members never see who ended it.
        assert!(cancelled.steps.iter().all(|s| s.actor.is_none()));

        let mut revoked_facts = ended(Decision::Revoked, "root");
        revoked_facts.revoke_reason = Some("not for this server");
        for (audience, before) in [
            (Audience::Member, vec![(Requested, Done)]),
            (Audience::Admin, vec![(Requested, Done), (Approved, Done)]),
        ] {
            let revoked = journey(&facts(
                audience,
                Some(revoked_facts),
                Some(acquisition(A::Downloading)),
            ));
            assert_eq!(shape(&revoked), [before, vec![(Revoked, Failed)]].concat());
            let end = revoked.steps.last().unwrap();
            // The reason is for everyone, like a reject reason.
            assert_eq!(end.detail.as_deref(), Some("not for this server"));
            let actor = end.actor.as_deref();
            assert_eq!(actor, (audience == Audience::Admin).then_some("root"));
        }

        // Revoked while it waited for approval: no approval step.
        let mut pending = ended(Decision::Revoked, "root");
        pending.decided_at = None;
        let early = journey(&facts(Audience::Member, Some(pending), None));
        assert_eq!(shape(&early), vec![(Requested, Done), (Revoked, Failed)]);

        let mut gone = acquisition(A::Cancelled);
        gone.available_at = Some(t(40));
        let removed = journey(&facts(
            Audience::Member,
            Some(ended(Decision::Removed, "acquisitions.sync")),
            Some(gone),
        ));
        assert_eq!(
            shape(&removed),
            vec![
                (Requested, Done),
                (Coming, Done),
                (Ready, Done),
                (Removed, Ended)
            ]
        );
        assert_eq!(removed.steps[2].at, Some(t(40)));
        assert_eq!(removed.steps[3].note, Some(Note::RequestAgain));

        // An acquisition nobody wants any more ends cancelled.
        let unwanted = journey(&facts(
            Audience::Admin,
            None,
            Some(acquisition(A::Cancelled)),
        ));
        assert_eq!(shape(&unwanted), vec![(Approved, Done), (Cancelled, Ended)]);
    }

    fn acquisition(state: AcquisitionState) -> AcquisitionFacts<'static> {
        AcquisitionFacts {
            state,
            stage: None,
            progress: None,
            held: false,
            source_message: None,
            last_error: None,
            created_at: t(20),
            submitted_at: None,
            available_at: None,
            stage_since: None,
            metadata_wait_day: None,
            next_attempt_at: None,
            not_found: None,
            report: None,
            tracks: None,
        }
    }

    #[test]
    fn a_report_shows_on_the_wishlist_with_its_words_to_admins_only() {
        use ReportStatus as R;
        let arriving = |status| vec![(GettingIt, Done), (Arriving, status)];
        for (status, admin, note) in [
            (R::Accepted, vec![(Searching, Current)], None),
            (R::Searching, vec![(Searching, Current)], None),
            (R::Downloading, vec![(Downloading, Current)], None),
            (R::Importing, vec![(Importing, Current)], None),
            (R::Delivered, arriving(Current), None),
            (
                R::NotFound,
                vec![(Searching, Current)],
                Some(Note::NotFoundYet),
            ),
            (
                R::Unavailable,
                vec![(Searching, Current)],
                Some(Note::Unavailable),
            ),
            (R::Sorting, arriving(Current), None),
            (R::Sorted, arriving(Current), None),
            (R::Unclear, arriving(Warning), None),
            (R::Failed, vec![(Searching, Warning)], None),
        ] {
            let report = ServiceReport {
                status,
                progress: (status == R::Downloading).then_some(0.6),
                code: None,
                text: Some("no source".to_owned()),
                at: t(50),
            };
            let mut listed = acquisition(A::Submitted);
            listed.report = Some(&report);
            let reached = |j: &Journey| -> Vec<_> {
                let steps = shape(j).into_iter().skip(2);
                steps.filter(|(_, s)| *s != Upcoming).collect()
            };
            let told = |j: &Journey| {
                let step = j.steps.iter().rfind(|s| s.status != Upcoming).cloned();
                step.unwrap()
            };

            let mut f = facts(Audience::Member, Some(auto()), Some(listed));
            f.wishlist = true;
            f.adapters = true;
            let step = told(&journey(&f));
            assert_eq!((step.step, step.status), (Coming, Current));
            assert_eq!((step.detail, step.reported), (None, None));
            assert_eq!(step.note, note);
            if status == R::Downloading {
                assert_eq!(step.progress, Some(0.6));
            }
            // Delivered before, and not recognised: that is what holds it up.
            f.stuck = true;
            assert_eq!(told(&journey(&f)).note, Some(Note::TakesLonger));
            f.stuck = false;

            f.audience = Audience::Admin;
            let j = journey(&f);
            assert_eq!(reached(&j), admin);
            let step = told(&j);
            assert_eq!(step.progress, report.progress);
            assert_eq!(step.detail.as_deref(), Some("no source"));
            assert_eq!(step.reported, Some((status, t(50))));

            // Only while it waits there: not once the server has some of it,
            // and not at another source.
            f.acquisition = Some(AcquisitionFacts {
                state: A::PartiallyAvailable,
                ..listed
            });
            assert_eq!(reached(&journey(&f)), [(GettingIt, Done), (Ready, Current)]);
            f.acquisition = Some(listed);
            f.wishlist = false;
            assert_eq!(told(&journey(&f)).reported, None);
        }
    }

    #[test]
    fn an_album_not_found_says_so_and_details_only_to_admins() {
        let mut searching = acquisition(A::Submitted);
        let told = NotFound {
            searches: 3,
            last_at: t(30),
            next_at: Some(t(40)),
            stopped: None,
            failing: false,
            overdue: false,
        };
        let step = |a: AcquisitionFacts<'static>, audience| {
            let j = journey(&facts(audience, Some(auto()), Some(a)));
            j.steps.into_iter().find(|s| s.status == Current).unwrap()
        };
        assert_eq!(step(searching, Audience::Member).note, None);
        searching.not_found = Some(told);
        let member = step(searching, Audience::Member);
        assert_eq!(member.status, Current);
        assert_eq!(member.note, Some(Note::NotFoundYet));
        assert_eq!(member.not_found, None);
        let admin = step(searching, Audience::Admin);
        assert_eq!(admin.note, Some(Note::NotFoundYet));
        assert_eq!(admin.not_found, Some(told));
        // "Keeps looking" is not said where nobody looks.
        for (stopped, note) in [
            (SearchStop::Unmonitored, Note::NotFound),
            (SearchStop::WritesPaused, Note::NotFoundYet),
        ] {
            searching.not_found = Some(NotFound {
                next_at: None,
                stopped: Some(stopped),
                ..told
            });
            assert_eq!(step(searching, Audience::Member).note, Some(note));
        }
    }

    #[test]
    fn an_album_waiting_for_metadata_says_which_day() {
        let mut waiting = acquisition(A::Pending);
        waiting.metadata_wait_day = Some(3);
        waiting.last_error = Some("Lidarr's metadata does not know album x");
        for request in [Some(auto()), None] {
            let j = journey(&facts(Audience::Admin, request, Some(waiting)));
            let current: Vec<_> = j.steps.iter().filter(|s| s.status == Current).collect();
            assert_eq!(current.len(), 1, "{j:?}");
            assert_eq!(current[0].note, Some(Note::AwaitingMetadata));
            assert_eq!(current[0].wait_day, Some(3));
            // Waiting, not failed: no error shown.
            assert!(
                j.steps
                    .iter()
                    .all(|s| s.status != Failed && s.detail.is_none())
            );
        }
        // Held (writes paused) says so instead; failed for good is a failure.
        let mut held = waiting;
        held.held = true;
        let j = journey(&facts(Audience::Admin, Some(auto()), Some(held)));
        assert!(
            j.steps
                .iter()
                .all(|s| s.note != Some(Note::AwaitingMetadata))
        );
        let mut failed = waiting;
        failed.state = A::Failed;
        let j = journey(&facts(Audience::Admin, Some(auto()), Some(failed)));
        assert!(
            j.steps
                .iter()
                .all(|s| s.note != Some(Note::AwaitingMetadata))
        );
        assert_eq!(j.steps.last().map(|s| s.status), Some(Failed));
    }

    #[test]
    fn a_failed_submission_says_when_it_is_tried_again_and_why_to_admins() {
        let mut trying = acquisition(A::Pending);
        trying.next_attempt_at = Some(t(35));
        trying.last_error = Some("transient failure: connection refused");
        let step = |audience, a| {
            let j = journey(&facts(audience, Some(auto()), Some(a)));
            j.steps.into_iter().find(|s| s.status == Current)
        };
        let admin = step(Audience::Admin, trying).unwrap();
        assert_eq!(admin.note, Some(Note::TryingAgain));
        assert_eq!(admin.next_at, Some(t(35)));
        assert_eq!(admin.detail.as_deref(), trying.last_error);
        // Members: that it takes longer, not why or when.
        let member = step(Audience::Member, trying).unwrap();
        assert_eq!(member.note, Some(Note::TakesLonger));
        assert_eq!((member.next_at, member.detail), (None, None));
        // The wait for metadata and a pause say so instead.
        let mut waiting = trying;
        waiting.metadata_wait_day = Some(1);
        assert_eq!(
            step(Audience::Admin, waiting).unwrap().note,
            Some(Note::AwaitingMetadata)
        );
        let mut held = trying;
        held.held = true;
        assert_eq!(step(Audience::Admin, held), None);
    }

    #[test]
    fn members_read_that_it_takes_longer_and_never_why() {
        let with = |state, f: fn(&mut AcquisitionFacts<'static>)| {
            let mut a = acquisition(state);
            f(&mut a);
            a
        };
        for (name, a) in [
            ("writes paused", with(A::Pending, |a| a.held = true)),
            (
                "the source does not know it",
                with(A::Pending, |a| a.metadata_wait_day = Some(3)),
            ),
            (
                "not handed over",
                with(A::Pending, |a| {
                    a.next_attempt_at = Some(t(35));
                    a.last_error = Some("connection refused");
                }),
            ),
            (
                "stalled download",
                with(A::Downloading, |a| {
                    a.progress = Some(0.3);
                    a.source_message = Some("Stalled");
                }),
            ),
            (
                "import blocked",
                with(A::Downloading, |a| {
                    a.progress = Some(1.0);
                    a.source_message = Some("Sample file");
                }),
            ),
        ] {
            let j = journey(&facts(Audience::Member, Some(approved_by_admin()), Some(a)));
            let expected = JourneyStep::new(Coming, Current)
                .at(Some(t(30)))
                .note(Note::TakesLonger);
            assert_eq!(j.steps[1], expected, "{name}");
        }
        // Nothing to say while all goes well, nor once it is there.
        let mut f = facts(
            Audience::Member,
            Some(approved_by_admin()),
            Some(acquisition(A::Downloading)),
        );
        assert_eq!(journey(&f).steps[1].note, None);
        f.stuck = true;
        assert_eq!(journey(&f).steps[1].note, Some(Note::TakesLonger));
        f.acquisition = Some(acquisition(A::Available));
        assert!(journey(&f).steps.iter().all(|s| s.note.is_none()));
    }

    #[test]
    fn what_is_not_out_yet_says_when_instead_of_a_delay() {
        let out = Released::parse("2027-03");
        let mut waiting = acquisition(A::Pending);
        waiting.metadata_wait_day = Some(3);
        for a in [None, Some(waiting), Some(acquisition(A::Submitted))] {
            let mut f = facts(Audience::Member, Some(auto()), a);
            f.release = out;
            let step = journey(&f).steps.remove(1);
            assert_eq!((step.note, step.release), (Some(Note::NotOutYet), out));
        }
        // Some of it is there already, or it came early.
        for state in [A::PartiallyAvailable, A::Available, A::Failed] {
            let mut f = facts(Audience::Member, Some(auto()), Some(acquisition(state)));
            f.release = out;
            assert!(journey(&f).steps.iter().all(|s| s.release.is_none()));
        }
        // A service has found it: only the year was known.
        let mut report = ServiceReport {
            status: ReportStatus::Downloading,
            progress: Some(0.6),
            code: None,
            text: None,
            at: t(50),
        };
        for (status, note) in [
            (ReportStatus::Downloading, None),
            (ReportStatus::Sorted, None),
            (ReportStatus::Searching, Some(Note::NotOutYet)),
            (ReportStatus::NotFound, Some(Note::NotOutYet)),
        ] {
            report.status = status;
            let mut listed = acquisition(A::Submitted);
            listed.report = Some(&report);
            let mut f = facts(Audience::Member, Some(auto()), Some(listed));
            f.wishlist = true;
            f.release = Released::parse("2027");
            assert_eq!(journey(&f).steps[1].note, note, "{status:?}");
        }
        // Somebody has to do something: the date explains nothing then.
        let mut f = facts(Audience::Member, Some(auto()), Some(waiting));
        f.release = out;
        f.stuck = true;
        assert_eq!(journey(&f).steps[1].note, Some(Note::TakesLonger));
    }

    fn facts<'a>(
        audience: Audience,
        request: Option<RequestFacts<'a>>,
        acquisition: Option<AcquisitionFacts<'a>>,
    ) -> JourneyFacts<'a> {
        JourneyFacts {
            audience,
            request,
            acquisition,
            source: Some("Radarr"),
            library: Some("Jellyfin"),
            direct: false,
            wishlist: false,
            adapters: false,
            by_word: None,
            stuck: false,
            release: None,
        }
    }

    fn shape(j: &Journey) -> Vec<(Step, StepStatus)> {
        j.steps.iter().map(|s| (s.step, s.status)).collect()
    }

    fn auto() -> RequestFacts<'static> {
        let mut r = request(Decision::Approved, Some(t(10)));
        r.decided_by = None;
        r
    }

    fn approved_by_admin() -> RequestFacts<'static> {
        request(Decision::Approved, Some(t(30)))
    }

    #[test]
    fn a_direct_source_has_no_arriving_step() {
        // Podcasts: Audiobookshelf is source and library in one.
        for acquisition in [None, Some(acquisition(A::Submitted))] {
            let mut f = facts(Audience::Admin, Some(auto()), acquisition);
            f.direct = true;
            assert!(
                journey(&f).steps.iter().all(|s| s.step != Arriving),
                "{acquisition:?}"
            );
            f.direct = false;
            assert!(journey(&f).steps.iter().any(|s| s.step == Arriving));
        }
    }

    #[test]
    fn an_album_nobody_brings_waits_for_files() {
        use Step::Listed;
        let pending = request(Decision::PendingApproval, None);
        let mut failed = acquisition(A::Failed);
        failed.last_error = Some("no release group");
        let cases = [
            (
                Some(pending),
                None,
                vec![
                    (Requested, Done),
                    (AwaitingApproval, Current),
                    (Listed, Upcoming),
                    (Ready, Upcoming),
                ],
            ),
            (
                Some(auto()),
                Some(acquisition(A::Pending)),
                vec![
                    (Requested, Done),
                    (ApprovedAutomatically, Current),
                    (Listed, Upcoming),
                    (Ready, Upcoming),
                ],
            ),
            (
                Some(auto()),
                Some(acquisition(A::Submitted)),
                vec![
                    (Requested, Done),
                    (ApprovedAutomatically, Done),
                    (Listed, Current),
                    (Ready, Upcoming),
                ],
            ),
            (
                None,
                Some(acquisition(A::PartiallyAvailable)),
                vec![(Approved, Done), (GettingIt, Done), (Ready, Current)],
            ),
            (
                None,
                Some(acquisition(A::Available)),
                vec![(Approved, Done), (GettingIt, Done), (Ready, Done)],
            ),
            (None, Some(failed), vec![(Approved, Done), (Listed, Failed)]),
        ];
        for (request, acquisition, expected) in &cases {
            let mut f = facts(Audience::Admin, *request, *acquisition);
            f.wishlist = true;
            let j = journey(&f);
            assert_eq!(shape(&j), *expected);
            assert!(j.wishlist);
        }
    }

    #[test]
    fn an_album_a_service_brings_is_searched_for_like_any_other() {
        let mut failed = acquisition(A::Failed);
        failed.last_error = Some("no release group");
        for audience in [Audience::Member, Audience::Admin] {
            for (request, acquisition) in [
                (Some(request(Decision::PendingApproval, None)), None),
                (Some(auto()), Some(acquisition(A::Pending))),
                (Some(auto()), Some(acquisition(A::Submitted))),
                (Some(auto()), Some(acquisition(A::PartiallyAvailable))),
                (Some(auto()), Some(acquisition(A::Available))),
                (Some(auto()), Some(failed)),
            ] {
                let mut f = facts(audience, request, acquisition);
                let elsewhere = shape(&journey(&f));
                f.wishlist = true;
                f.adapters = true;
                assert_eq!(shape(&journey(&f)), elsewhere, "{acquisition:?}");
            }
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)] // one table of cases
    fn steps_follow_the_request_and_its_acquisition() {
        type Case = (
            &'static str,
            Option<RequestFacts<'static>>,
            Option<AcquisitionFacts<'static>>,
            Vec<(Step, StepStatus)>,
            Vec<(Step, StepStatus)>,
        );
        let with = |state, f: fn(&mut AcquisitionFacts<'static>)| {
            let mut a = acquisition(state);
            f(&mut a);
            Some(a)
        };
        let cases: Vec<Case> = vec![
            (
                "waiting for approval",
                Some(request(Decision::PendingApproval, None)),
                None,
                vec![
                    (Requested, Done),
                    (AwaitingApproval, Current),
                    (GettingIt, Upcoming),
                    (Arriving, Upcoming),
                    (Ready, Upcoming),
                ],
                vec![
                    (AwaitingApproval, Current),
                    (Coming, Upcoming),
                    (Ready, Upcoming),
                ],
            ),
            (
                "declined ends after requested",
                Some(request(Decision::Rejected, Some(t(30)))),
                None,
                vec![(Requested, Done), (Declined, Failed)],
                vec![(Requested, Done), (Declined, Failed)],
            ),
            (
                "withdrawn ends quietly",
                Some(request(Decision::Cancelled, Some(t(30)))),
                None,
                vec![(Requested, Done), (Withdrawn, Ended)],
                vec![(Requested, Done), (Withdrawn, Ended)],
            ),
            (
                "approved, not submitted yet",
                Some(approved_by_admin()),
                with(A::Pending, |_| {}),
                vec![
                    (Requested, Done),
                    (Approved, Current),
                    (GettingIt, Upcoming),
                    (Arriving, Upcoming),
                    (Ready, Upcoming),
                ],
                vec![(Requested, Done), (Coming, Current), (Ready, Upcoming)],
            ),
            (
                "auto mode",
                Some(auto()),
                with(A::Pending, |_| {}),
                vec![
                    (Requested, Done),
                    (ApprovedAutomatically, Current),
                    (GettingIt, Upcoming),
                    (Arriving, Upcoming),
                    (Ready, Upcoming),
                ],
                vec![(Requested, Done), (Coming, Current), (Ready, Upcoming)],
            ),
            (
                "writes paused",
                Some(approved_by_admin()),
                with(A::Pending, |a| a.held = true),
                vec![
                    (Requested, Done),
                    (Approved, Done),
                    (Held, Warning),
                    (GettingIt, Upcoming),
                    (Arriving, Upcoming),
                    (Ready, Upcoming),
                ],
                vec![(Requested, Done), (Coming, Current), (Ready, Upcoming)],
            ),
            (
                "searching",
                Some(approved_by_admin()),
                with(A::Submitted, |_| {}),
                vec![
                    (Requested, Done),
                    (Approved, Done),
                    (Searching, Current),
                    (Arriving, Upcoming),
                    (Ready, Upcoming),
                ],
                vec![(Requested, Done), (Coming, Current), (Ready, Upcoming)],
            ),
            (
                "downloading",
                Some(approved_by_admin()),
                with(A::Downloading, |a| a.progress = Some(0.4)),
                vec![
                    (Requested, Done),
                    (Approved, Done),
                    (Downloading, Current),
                    (Arriving, Upcoming),
                    (Ready, Upcoming),
                ],
                vec![(Requested, Done), (Coming, Current), (Ready, Upcoming)],
            ),
            (
                "importing",
                Some(approved_by_admin()),
                with(A::Downloading, |a| a.stage = Some(DownloadStage::Importing)),
                vec![
                    (Requested, Done),
                    (Approved, Done),
                    (Importing, Current),
                    (Arriving, Upcoming),
                    (Ready, Upcoming),
                ],
                vec![(Requested, Done), (Coming, Current), (Ready, Upcoming)],
            ),
            (
                "import blocked by the source",
                Some(approved_by_admin()),
                with(A::Downloading, |a| {
                    a.progress = Some(1.0);
                    a.source_message = Some("No files found are eligible for import");
                }),
                vec![
                    (Requested, Done),
                    (Approved, Done),
                    (Importing, Warning),
                    (Arriving, Upcoming),
                    (Ready, Upcoming),
                ],
                vec![(Requested, Done), (Coming, Current), (Ready, Upcoming)],
            ),
            (
                "arriving",
                Some(approved_by_admin()),
                with(A::Downloading, |a| a.stage = Some(DownloadStage::Arriving)),
                vec![
                    (Requested, Done),
                    (Approved, Done),
                    (GettingIt, Done),
                    (Arriving, Current),
                    (Ready, Upcoming),
                ],
                vec![(Requested, Done), (Coming, Current), (Ready, Upcoming)],
            ),
            (
                "partly ready",
                Some(approved_by_admin()),
                with(A::PartiallyAvailable, |_| {}),
                vec![
                    (Requested, Done),
                    (Approved, Done),
                    (GettingIt, Done),
                    (Ready, Current),
                ],
                vec![(Requested, Done), (Coming, Done), (Ready, Current)],
            ),
            (
                "ready",
                Some(approved_by_admin()),
                with(A::Available, |_| {}),
                vec![
                    (Requested, Done),
                    (Approved, Done),
                    (GettingIt, Done),
                    (Ready, Done),
                ],
                vec![(Requested, Done), (Coming, Done), (Ready, Done)],
            ),
            (
                "failed at the source",
                Some(approved_by_admin()),
                with(A::Failed, |a| a.last_error = Some("Radarr refused")),
                vec![(Requested, Done), (Approved, Done), (Searching, Failed)],
                vec![(Requested, Done), (Coming, Failed)],
            ),
        ];
        for (name, request, acquisition, admins, members) in cases {
            let j = journey(&facts(Audience::Admin, request, acquisition));
            assert_eq!(shape(&j), admins, "{name}");
            let j = journey(&facts(Audience::Member, request, acquisition));
            assert_eq!(shape(&j), members, "{name}");
            let current = j.steps.iter().filter(|s| s.status == Current).count();
            assert!(current <= 1, "{name}: one current step");
        }
    }

    #[test]
    fn notes_and_times_for_members() {
        let mut r = request(Decision::PendingApproval, None);
        r.by_follow = true;
        let j = journey(&facts(Audience::Member, Some(r), None));
        assert_eq!(j.steps[0].note, Some(Note::ByFollow));
        assert_eq!(j.steps[0].at, Some(t(10)));

        // A label follow's request names the label it is new on.
        r.by_label = Some("Nordlicht Records");
        let j = journey(&facts(Audience::Member, Some(r), None));
        assert_eq!(j.steps[0].note, Some(Note::NewOnLabel));
        assert_eq!(j.steps[0].detail.as_deref(), Some("Nordlicht Records"));

        let mut declined = request(Decision::Rejected, Some(t(30)));
        declined.reject_reason = Some("Not in 4K");
        let j = journey(&facts(Audience::Member, Some(declined), None));
        assert_eq!(j.steps[1].detail.as_deref(), Some("Not in 4K"));
        assert_eq!(j.steps[1].at, Some(t(30)));

        let mut a = acquisition(A::Downloading);
        a.progress = Some(0.42);
        let j = journey(&facts(Audience::Member, Some(approved_by_admin()), Some(a)));
        assert_eq!(j.steps[1].progress, Some(0.42));
        assert_eq!(j.steps[1].at, Some(t(30)));
        // All of it is loaded: nothing of the way is left but waiting.
        a.stage = Some(DownloadStage::Importing);
        let j = journey(&facts(Audience::Member, Some(approved_by_admin()), Some(a)));
        assert_eq!(j.steps[1].progress, Some(1.0));
        // Approved on request: not a second time of its own.
        let j = journey(&facts(Audience::Member, Some(auto()), Some(a)));
        assert_eq!(j.steps[1].at, None);

        // Ready: the time it became available.
        let mut a = acquisition(A::Available);
        a.available_at = Some(t(50));
        let j = journey(&facts(Audience::Member, Some(approved_by_admin()), Some(a)));
        assert_eq!(j.steps[2].at, Some(t(50)));
        assert_eq!(j.library.as_deref(), Some("Jellyfin"));

        let j = journey(&facts(
            Audience::Member,
            Some(approved_by_admin()),
            Some(acquisition(A::PartiallyAvailable)),
        ));
        assert_eq!(j.steps[2].note, Some(Note::PartlyReady));
    }

    #[test]
    fn shared_acquisition_times_never_predate_the_request() {
        // Another member's acquisition was submitted before this request.
        let mut a = acquisition(A::Submitted);
        a.submitted_at = Some(t(5));
        let j = journey(&facts(Audience::Admin, Some(auto()), Some(a)));
        assert_eq!(j.steps[2].at, None);
        a.submitted_at = Some(t(15));
        let j = journey(&facts(Audience::Admin, Some(auto()), Some(a)));
        assert_eq!(j.steps[2].at, Some(t(15)));
    }

    #[test]
    fn shared_acquisition_times_never_predate_the_approval() {
        // Mia asked at :10, Noah's acquisition was submitted at :20, an
        // admin approved Mia's request at :30 (it attached then).
        let mut a = acquisition(A::Submitted);
        a.submitted_at = Some(t(20));
        let j = journey(&facts(Audience::Admin, Some(approved_by_admin()), Some(a)));
        assert_eq!(j.steps[1].at, Some(t(30)));
        assert_eq!(j.steps[2].at, None);
        // Attached to an acquisition that was available already.
        let mut a = acquisition(A::Available);
        a.available_at = Some(t(25));
        for audience in [Audience::Admin, Audience::Member] {
            let j = journey(&facts(audience, Some(approved_by_admin()), Some(a)));
            assert_eq!(j.steps.last().unwrap().at, None);
        }
    }

    #[test]
    fn members_never_see_names_or_raw_source_errors() {
        let mut declined = request(Decision::Rejected, Some(t(30)));
        declined.reject_reason = Some("Not now");
        let mut failed = acquisition(A::Failed);
        failed.last_error = Some("401 from radarr.internal");
        let mut stuck = acquisition(A::Downloading);
        stuck.progress = Some(1.0);
        stuck.source_message = Some("Sample file, not importing");
        let mut warn = acquisition(A::Downloading);
        warn.progress = Some(0.3);
        warn.source_message = Some("Stalled");
        for (request, acquisition) in [
            (declined, None),
            (approved_by_admin(), Some(failed)),
            (approved_by_admin(), Some(stuck)),
            (approved_by_admin(), Some(warn)),
            (approved_by_admin(), Some(acquisition(A::Submitted))),
        ] {
            let j = journey(&facts(Audience::Member, Some(request), acquisition));
            assert_eq!(j.source, None);
            for step in &j.steps {
                assert_eq!(step.actor, None, "{step:?}");
                let detail = step.detail.as_deref();
                assert!(detail.is_none() || detail == Some("Not now"), "{step:?}");
            }
        }
        let j = journey(&facts(
            Audience::Member,
            Some(approved_by_admin()),
            Some(failed),
        ));
        assert_eq!(j.steps[1].note, Some(Note::AdminTold));
    }

    #[test]
    fn admins_see_held_names_and_the_sources_messages() {
        let mut held = acquisition(A::Pending);
        held.held = true;
        let j = journey(&facts(
            Audience::Admin,
            Some(approved_by_admin()),
            Some(held),
        ));
        assert_eq!(
            shape(&j),
            vec![
                (Requested, Done),
                (Approved, Done),
                (Held, Warning),
                (GettingIt, Upcoming),
                (Arriving, Upcoming),
                (Ready, Upcoming)
            ]
        );
        assert_eq!(j.steps[1].actor.as_deref(), Some("root"));
        assert_eq!(j.source.as_deref(), Some("Radarr"));

        // An admin's approval in the same instant is still the admin's.
        let j = journey(&facts(
            Audience::Admin,
            Some(request(Decision::Approved, Some(t(10)))),
            Some(acquisition(A::Pending)),
        ));
        assert_eq!(j.steps[1].step, Approved);
        // Approved automatically: no admin to name.
        let j = journey(&facts(
            Audience::Admin,
            Some(auto()),
            Some(acquisition(A::Pending)),
        ));
        assert_eq!(j.steps[1].step, ApprovedAutomatically);
        assert_eq!(j.steps[1].actor, None);

        let mut failed = acquisition(A::Failed);
        failed.last_error = Some("Radarr refused: exists");
        let j = journey(&facts(
            Audience::Admin,
            Some(approved_by_admin()),
            Some(failed),
        ));
        assert_eq!(j.steps[2].detail.as_deref(), Some("Radarr refused: exists"));
        assert_eq!(j.steps[2].note, None);

        let mut stuck = acquisition(A::Downloading);
        stuck.progress = Some(1.0);
        stuck.source_message = Some("Sample file");
        let j = journey(&facts(
            Audience::Admin,
            Some(approved_by_admin()),
            Some(stuck),
        ));
        assert_eq!((j.steps[2].step, j.steps[2].status), (Importing, Warning));
        assert_eq!(j.steps[2].detail.as_deref(), Some("Sample file"));

        let mut warn = acquisition(A::Downloading);
        warn.progress = Some(0.3);
        warn.source_message = Some("Stalled");
        let j = journey(&facts(
            Audience::Admin,
            Some(approved_by_admin()),
            Some(warn),
        ));
        assert_eq!((j.steps[2].step, j.steps[2].status), (Downloading, Warning));
        assert_eq!(j.steps[2].detail.as_deref(), Some("Stalled"));

        let mut declined = request(Decision::Rejected, Some(t(30)));
        declined.reject_reason = Some("No");
        let j = journey(&facts(Audience::Admin, Some(declined), None));
        assert_eq!(j.steps[1].actor.as_deref(), Some("root"));
    }

    #[test]
    fn an_acquisition_on_its_own_starts_at_approval() {
        let mut a = acquisition(A::Downloading);
        a.stage = Some(DownloadStage::Arriving);
        a.stage_since = Some(t(40));
        let j = journey(&facts(Audience::Admin, None, Some(a)));
        assert_eq!(
            shape(&j),
            vec![
                (Approved, Done),
                (GettingIt, Done),
                (Arriving, Current),
                (Ready, Upcoming)
            ]
        );
        assert_eq!(j.steps[0].at, Some(t(20)));
        assert_eq!(j.steps[2].at, Some(t(40)));
        let mut held = acquisition(A::Pending);
        held.held = true;
        let j = journey(&facts(Audience::Admin, None, Some(held)));
        assert_eq!(j.steps[1], JourneyStep::new(Held, Warning));
    }
}
