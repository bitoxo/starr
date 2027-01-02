//! Status journeys in the request DTOs: the steps behind every status
//! chip, derived once per item by [`starr_core::journey::journey`] from
//! the request, its history and the acquisition. Members get their own
//! requests only and never anyone's name (the rule leaves names out for
//! [`Audience::Member`]).

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde::Serialize;
use starr_core::categories::WISHLIST;
use starr_core::journey::{
    self as rule, AcquisitionFacts, Audience, Journey, JourneyFacts, JourneyStep, Note,
    RequestFacts, Step, StepStatus,
};
use starr_core::members::Category;
use starr_core::requests::{
    AcquisitionState, Decision, DownloadStage, NotFound, SearchStop, TracksThere,
};
use starr_db::requests::{
    AcquisitionBrief, AcquisitionRecord, EventTrigger, FOUND_BY_ARTIST_FOLLOW, FOUND_BY_FOLLOW,
    FOUND_BY_LABEL_FOLLOW, FOUND_BY_PRIVATE_FOLLOW, RequestEvent, RequestFilter, RequestItemRecord,
    RequestRecord, UNLISTED_AFTER,
};
use utoipa::ToSchema;

use super::acquisition::ReportStatusDto;
use super::catalog::MediaKindDto;
use super::error::ApiError;
use crate::AppState;

macro_rules! from_core {
    ($(#[$meta:meta])* $name:ident from $core:ty { $($variant:ident),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($variant),+
        }

        impl From<$core> for $name {
            fn from(v: $core) -> Self {
                match v {
                    $(<$core>::$variant => Self::$variant),+
                }
            }
        }
    };
}

from_core!(
    /// One point of a status journey. Members see `requested` (or
    /// `awaiting_approval`), `coming` and `ready`, or how it ended; the other
    /// steps are for admins. `getting_it` stands for searching, downloading
    /// and importing while none of them is current.
    JourneyStepKind from Step {
        Requested, AwaitingApproval, ApprovedAutomatically, Approved, Declined, Withdrawn,
        Held, Searching, Downloading, Importing, GettingIt, Arriving, Listed, Coming, Ready,
        Cancelled, Revoked, Removed,
    }
);

from_core!(
    /// How far a journey step is. `warning`: current but needs attention;
    /// `failed` and `ended`: the journey stops there.
    JourneyStepStatus from StepStatus {
        Done, Current, Upcoming, Warning, Failed, Ended,
    }
);

from_core!(
    /// A sentence shown with a step.
    JourneyNote from Note {
        ByFollow, NewOnLabel, AdminTold, TakesLonger, NotOutYet, PartlyReady,
        RequestAgain, AwaitingMetadata, TryingAgain, NotFoundYet, NotFound,
        Unavailable,
    }
);

from_core!(
    /// Why an album that was not found is not searched again for now:
    /// the source does not monitor it (or its artist), or its writes are
    /// paused.
    SearchStopDto from SearchStop {
        Unmonitored, WritesPaused,
    }
);

/// The searches for an album that was not found so far.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotFoundDto {
    /// How often it was searched, the search at its submission included.
    searches: u32,
    last_at: DateTime<Utc>,
    /// The next search, in the past when it is due and goes out with one of
    /// the next runs; absent while `stopped`.
    next_at: Option<DateTime<Utc>>,
    stopped: Option<SearchStopDto>,
    /// The source did not take the last command to search it.
    failing: bool,
    /// Not found for a week or longer: counted in the Inbox
    /// (`albums_not_found`).
    overdue: bool,
}

impl From<NotFound> for NotFoundDto {
    fn from(n: NotFound) -> Self {
        Self {
            searches: n.searches,
            last_at: n.last_at,
            next_at: n.next_at,
            stopped: n.stopped.map(Into::into),
            failing: n.failing,
            overdue: n.overdue,
        }
    }
}

/// One point of a status journey.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct JourneyStepDto {
    step: JourneyStepKind,
    status: JourneyStepStatus,
    /// When it happened (done) or began (current), if known.
    at: Option<DateTime<Utc>>,
    /// Downloading and coming: downloaded fraction 0–1.
    progress: Option<f64>,
    note: Option<JourneyNote>,
    /// Shown as is: the reject or revoke reason; with note `new_on_label`
    /// the label's name; for admins also the source's message or error.
    detail: Option<String>,
    /// Admins only: who approved, declined, cancelled or revoked.
    actor: Option<String>,
    /// Admins only, with note `awaiting_metadata`: the day of the wait, from
    /// 1.
    wait_day: Option<u32>,
    /// Admins only, with note `trying_again` (it could not be handed to the
    /// source yet; `detail` says why): the next try, in the past when it is
    /// due and goes out with the next run.
    next_at: Option<DateTime<Utc>>,
    /// Admins only, with notes `not_found_yet` and `not_found`.
    not_found: Option<NotFoundDto>,
    /// Admins only, music without a download service: the service the admin
    /// runs that said so last; `detail` is its text.
    reported: Option<ReportedDto>,
    /// With note `partly_ready`: how many of the album's tracks are there;
    /// absent while that is not known.
    tracks: Option<TracksThereDto>,
    /// With note `not_out_yet`: `2027`, `2027-03` or `2027-03-12`, only as
    /// precisely as it is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    release: Option<String>,
}

/// How many of an album's tracks a music server has.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TracksThere)]
pub struct TracksThereDto {
    have: u32,
    /// As many as most releases of the album have at `MusicBrainz`.
    total: u32,
}

impl From<TracksThere> for TracksThereDto {
    fn from(t: TracksThere) -> Self {
        Self {
            have: t.have,
            total: t.total,
        }
    }
}

/// What a service the admin runs reported about an album, and when.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = Reported)]
pub struct ReportedDto {
    status: ReportStatusDto,
    at: DateTime<Utc>,
}

/// The steps behind a status chip, left to right.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct JourneyDto {
    steps: Vec<JourneyStepDto>,
    /// Admins only: the source instance's name.
    source: Option<String>,
    /// The media server(s) the title shows up in.
    library: Option<String>,
    /// Music without a download service: the album is wanted until the media
    /// server has it. Step `listed`: it waits for files, as no service of
    /// the admin's brings albums. Absent otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[schema(required = false)]
    wishlist: bool,
    /// The album counts as there, but no music server shows it under its
    /// `MusicBrainz` ID. Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    by_word: Option<ByWordDto>,
}

/// Why it counts as there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ByWord)]
pub enum ByWordDto {
    /// An admin said so. Starr does not see it itself.
    Marked,
    /// Admins only: an admin kept the files it had instead of those that
    /// came.
    Kept,
    /// An album on the music server was matched with it. It can have other
    /// tracks.
    Matched,
    /// The music server lists the matched album no longer; an admin is asked
    /// whether it is still there.
    Gone,
}

/// The journey of one unit of a title: the movie, a season or an album.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UnitJourney {
    /// The season; absent otherwise.
    season: Option<u32>,
    /// The album's release-group MBID; absent otherwise.
    album: Option<String>,
    /// The album's title; absent otherwise.
    album_title: Option<String>,
    journey: JourneyDto,
}

impl From<JourneyStep> for JourneyStepDto {
    fn from(s: JourneyStep) -> Self {
        Self {
            step: s.step.into(),
            status: s.status.into(),
            at: s.at,
            progress: s.progress,
            note: s.note.map(Into::into),
            detail: s.detail,
            actor: s.actor,
            wait_day: s.wait_day,
            next_at: s.next_at,
            not_found: s.not_found.map(Into::into),
            reported: s.reported.map(|(status, at)| ReportedDto {
                status: status.into(),
                at,
            }),
            tracks: s.tracks.map(Into::into),
            release: s.release.map(|r| r.to_string()),
        }
    }
}

impl From<Journey> for JourneyDto {
    fn from(j: Journey) -> Self {
        Self {
            steps: j.steps.into_iter().map(Into::into).collect(),
            source: j.source,
            library: j.library,
            wishlist: j.wishlist,
            by_word: j.by_word.map(|word| match word {
                rule::ByWord::Marked => ByWordDto::Marked,
                rule::ByWord::Kept => ByWordDto::Kept,
                rule::ByWord::Matched => ByWordDto::Matched,
                rule::ByWord::Gone => ByWordDto::Gone,
            }),
        }
    }
}

/// Today's day of a wait for the source's metadata that began at `since`.
pub(crate) fn metadata_wait_day(since: Option<DateTime<Utc>>) -> Option<u32> {
    // The last try is on the last day; a late run never reads past it.
    since.map(|since| {
        starr_core::requests::metadata_wait_day(since, Utc::now())
            .min(starr_core::requests::METADATA_WAIT_DAYS)
    })
}

/// Whether the request was made by the member's follow (its first event).
fn by_follow(events: &[RequestEvent]) -> bool {
    events
        .first()
        .and_then(|e| e.detail.as_deref())
        .is_some_and(|d| {
            d.split("; ").any(|part| {
                [
                    FOUND_BY_FOLLOW,
                    FOUND_BY_ARTIST_FOLLOW,
                    FOUND_BY_LABEL_FOLLOW,
                    FOUND_BY_PRIVATE_FOLLOW,
                ]
                .contains(&part)
            })
        })
}

/// The admin who decided the item: the admin event at its decision time.
fn decided_by<'a>(item: &RequestItemRecord, events: &'a [RequestEvent]) -> Option<&'a str> {
    let at = item.decided_at?;
    events
        .iter()
        .find(|e| e.trigger == EventTrigger::Admin && e.at == at)
        .and_then(|e| e.actor.as_deref())
}

/// Who ended the item (cancelled, revoked, removed): the event at its end.
fn ended_by<'a>(item: &RequestItemRecord, events: &'a [RequestEvent]) -> Option<&'a str> {
    let at = item.ended_at?;
    events
        .iter()
        .rev()
        .find(|e| e.at == at)
        .and_then(|e| e.actor.as_deref())
}

/// The acquisitions of `requests` that stand on the wishlist and wait for an
/// admin: what the members' journeys call taking longer.
pub(crate) async fn stuck_albums(
    state: &AppState,
    requests: &[RequestRecord],
) -> Result<BTreeSet<i64>, ApiError> {
    let waiting: Vec<i64> = requests
        .iter()
        .flat_map(|r| &r.items)
        .filter(|i| i.decision == Decision::Approved)
        .filter_map(|i| i.acquisition.as_ref())
        .filter(|a| a.wishlist && a.state == AcquisitionState::Submitted)
        .map(|a| a.id)
        .collect();
    if waiting.is_empty() {
        return Ok(BTreeSet::new());
    }
    let look = state.db.music_look().await?;
    let now = state.clock.now();
    Ok(state
        .db
        .wishlist_among(&waiting)
        .await?
        .into_iter()
        .filter(|e| e.needs_attention(look, now))
        .map(|e| e.id)
        .collect())
}

/// Whether the source has had the files for longer than the media server
/// should need to show them.
fn overdue(a: &AcquisitionBrief, now: DateTime<Utc>) -> bool {
    a.stage == Some(DownloadStage::Arriving)
        && a.stage_since
            .is_some_and(|since| now - since >= UNLISTED_AFTER)
}

/// The journey of `item` of `request` for `audience`; `stuck`: what
/// [`stuck_albums`] found (members).
pub(crate) fn item_journey(
    audience: Audience,
    request: &RequestRecord,
    item: &RequestItemRecord,
    events: &[RequestEvent],
    stuck: &BTreeSet<i64>,
) -> JourneyDto {
    let acquisition = item.acquisition.as_ref();
    let now = Utc::now();
    rule::journey(&JourneyFacts {
        audience,
        request: Some(RequestFacts {
            requested_at: request.created_at,
            by_follow: by_follow(events),
            by_label: request.follow_label.as_deref(),
            decision: item.decision,
            decided_at: item.decided_at,
            decided_by: decided_by(item, events),
            reject_reason: request
                .reject_reason
                .as_deref()
                .filter(|_| item.decision == Decision::Rejected),
            ended_at: item.ended_at,
            ended_by: ended_by(item, events),
            revoke_reason: request
                .revoke_reason
                .as_deref()
                .filter(|_| item.decision == Decision::Revoked),
        }),
        acquisition: acquisition.map(|a| AcquisitionFacts {
            state: a.state,
            stage: a.stage,
            progress: a.progress,
            held: a.held,
            source_message: a.source_message.as_deref(),
            last_error: a.last_error.as_deref(),
            created_at: a.created_at,
            submitted_at: a.submitted_at,
            available_at: a.available_at,
            stage_since: a.stage_since,
            metadata_wait_day: metadata_wait_day(a.metadata_wait_since),
            next_attempt_at: a.next_attempt_at,
            not_found: a.search.and_then(|s| s.not_found(now)),
            report: a.report.as_ref().filter(|r| r.counts(now)),
            tracks: a.tracks,
        }),
        source: acquisition.and_then(|a| a.service_name.as_deref()),
        library: acquisition.and_then(|a| a.library_name.as_deref()),
        direct: request.category == Category::Podcasts,
        wishlist: item.wishlist,
        adapters: request.adapters,
        by_word: acquisition.and_then(|a| a.by_word),
        stuck: acquisition.is_some_and(|a| stuck.contains(&a.id) || overdue(a, now)),
        release: item.released.filter(|r| r.still_to_come(now.date_naive())),
    })
    .into()
}

/// The journey of an acquisition on its own (admins).
pub(crate) fn acquisition_journey(a: &AcquisitionRecord) -> JourneyDto {
    rule::journey(&JourneyFacts {
        audience: Audience::Admin,
        request: None,
        acquisition: Some(AcquisitionFacts {
            state: a.state,
            stage: a.stage,
            progress: a.progress,
            held: a.held,
            source_message: a.source_message.as_deref(),
            last_error: a.last_error.as_deref(),
            created_at: a.created_at,
            submitted_at: a.submitted_at,
            available_at: a.available_at,
            stage_since: a.stage_since,
            metadata_wait_day: metadata_wait_day(a.metadata_wait_since),
            next_attempt_at: a.next_attempt_at,
            not_found: a.search.and_then(|s| s.not_found(Utc::now())),
            // The list of acquisitions leaves the wishlist out.
            report: None,
            tracks: a.tracks,
        }),
        source: a.service_name.as_deref(),
        library: a.library_name.as_deref(),
        direct: a.category == Category::Podcasts,
        wishlist: a.adapter_type.as_deref() == Some(WISHLIST),
        // Only failed ones come here, and those say nothing of files.
        adapters: false,
        by_word: None,
        stuck: false,
        release: None,
    })
    .into()
}

/// A member's own requests with their history, for the journeys on title
/// cards and the detail view.
pub(crate) struct MemberRequests {
    requests: Vec<RequestRecord>,
    events: BTreeMap<i64, Vec<RequestEvent>>,
    stuck: BTreeSet<i64>,
}

impl MemberRequests {
    /// The member's requests with open items: all of them (title cards), or
    /// those for one title (`catalog_item_id`, the detail view).
    pub(crate) async fn load(
        state: &AppState,
        member_id: i64,
        catalog_item_id: Option<i64>,
    ) -> Result<Self, ApiError> {
        let requests = state
            .db
            .list_requests(RequestFilter {
                member_id: Some(member_id),
                open: true,
                catalog_item_id,
                // Title cards and detail views outside the private area
                // never show a private request.
                without_category: Some(starr_core::members::Category::Adult),
                ..RequestFilter::default()
            })
            .await?;
        let ids: Vec<i64> = requests.iter().map(|r| r.id).collect();
        let events = state.db.requests_events(&ids).await?;
        let stuck = stuck_albums(state, &requests).await?;
        Ok(Self {
            requests,
            events,
            stuck,
        })
    }

    /// The journey of every unit of the title the member has an open
    /// (pending or approved) item for, by season; newest request first.
    pub(crate) fn title(&self, kind: MediaKindDto, title_id: &str) -> Vec<UnitJourney> {
        self.units(|r, _| {
            super::requests::title_id_of(r).as_deref() == Some(title_id)
                && super::requests::media(r.kind) == Some(kind)
        })
    }

    /// The journey of album `release_group` (an item of an artist's
    /// request), if the member has it open.
    pub(crate) fn album(&self, release_group: uuid::Uuid) -> Vec<UnitJourney> {
        self.units(|_, item| {
            item.album
                .as_ref()
                .is_some_and(|a| a.release_group == release_group)
        })
    }

    /// The journeys of the open items `wanted` picks, one per unit (season
    /// or album); newest request first.
    fn units(
        &self,
        wanted: impl Fn(&RequestRecord, &RequestItemRecord) -> bool,
    ) -> Vec<UnitJourney> {
        let mut units: BTreeMap<(Option<u32>, Option<uuid::Uuid>), UnitJourney> = BTreeMap::new();
        for request in &self.requests {
            let events = self.events.get(&request.id).map_or(&[][..], Vec::as_slice);
            for item in request.items.iter().filter(|i| {
                matches!(i.decision, Decision::PendingApproval | Decision::Approved)
                    && wanted(request, i)
            }) {
                let album = item.album.as_ref().map(|a| a.release_group);
                units
                    .entry((item.season_number, album))
                    .or_insert_with(|| UnitJourney {
                        season: item.season_number,
                        album: album.map(|a| a.hyphenated().to_string()),
                        album_title: item.album.as_ref().map(|a| a.title.clone()),
                        journey: item_journey(Audience::Member, request, item, events, &self.stuck),
                    });
            }
        }
        units.into_values().collect()
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use starr_core::requests::RequestState;

    use super::*;

    fn at(minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 2, 15, minute, 0)
            .single()
            .unwrap_or_default()
    }

    fn event(
        minute: u32,
        trigger: EventTrigger,
        actor: &str,
        detail: Option<&str>,
    ) -> RequestEvent {
        RequestEvent {
            at: at(minute),
            from_state: None,
            to_state: RequestState::PendingApproval,
            trigger,
            actor: Some(actor.to_owned()),
            detail: detail.map(str::to_owned),
        }
    }

    fn item(decided_at: Option<DateTime<Utc>>) -> RequestItemRecord {
        RequestItemRecord {
            id: 1,
            catalog_item_id: 1,
            season_number: Some(9),
            album: None,
            released: None,
            decision: Decision::Approved,
            state: RequestState::Approved,
            decided_at,
            ended_at: None,
            acquisition: None,
            wishlist: false,
            over_quota: None,
        }
    }

    #[test]
    fn follow_and_deciding_admin_come_from_the_history() {
        let found = format!("{FOUND_BY_FOLLOW}; 1 attached to running acquisitions");
        let events = [
            event(10, EventTrigger::System, "follows.check", Some(&found)),
            event(20, EventTrigger::Admin, "root", Some("1 item(s)")),
        ];
        assert!(by_follow(&events));
        assert!(!by_follow(&events[1..]));
        assert_eq!(decided_by(&item(Some(at(20))), &events), Some("root"));
        // Approved together with the request: no admin decided.
        assert_eq!(decided_by(&item(Some(at(10))), &events), None);
        assert_eq!(decided_by(&item(None), &events), None);
    }
}
