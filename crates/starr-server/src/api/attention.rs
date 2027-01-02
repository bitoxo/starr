//! The admin attention model: one server-side list of what needs an
//! admin, used by the Inbox, its badge, `document.title` and the admin
//! bell, so their counts never disagree.
//!
//! `GET /api/v1/admin/attention` composes what the other admin endpoints
//! already know: requests waiting for approval, failed and stuck downloads,
//! albums at which the sorter waits for an answer, what a service the admin
//! runs left undone on the wishlist,
//! categories that take no requests, account provisioning that needs a
//! hand, services that do not work or are not checked, libraries and albums nobody maps,
//! writes that are paused (with what they hold back) and the first-run
//! checklist. Private items stay
//! neutral rows while the session has not unlocked the private category:
//! they are listed and counted, but name nothing.

use std::collections::BTreeSet;

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use starr_core::categories::{RoleKind, has_request_flow, is_private};
use starr_core::members::Category;
use starr_core::provisioning::WritesMode;
use starr_core::requests::AcquisitionState;
use starr_core::service_report::{ReportStatus, ServiceReport};
use starr_core::turns::ServiceRole;
use starr_db::members::MemberFilter;
use starr_db::requests::RequestFilter;
use starr_db::sorter_questions::AskedAlbum;
use starr_db::wishlist::WishlistEntry;
use starr_worker::adapters;
use utoipa::ToSchema;

use super::account_writes::{
    AccountConflict, AccountDeviation, AccountWithoutPassword, FailedAccountWrite, HeldPlan,
    StaleLibrary, account_attention,
};
use super::acquisition_services::RoleDto;
use super::album_matches::AlbumMatch;
use super::album_notes_admin::AdminAlbumNote;
use super::album_questions::{
    AlbumQuestion, DECIDED_LATELY, DecidedThisWeek, NO_FILES, NamedAlbum,
};
use super::common::CategoryDto;
use super::error::{ApiError, ErrorBody};
use super::libraries::{UnmappedLibrary, unmapped_libraries};
use super::privacy;
use super::requests::{
    AcquisitionDto, AdminRequest, UnlistedAlbumDto, admin_requests, source_target, unlisted_albums,
};
use super::services::{HeldAcquisitions, held_acquisitions};
use super::wishlist::released;
use super::writes::WritesKind;
use crate::AppState;
use crate::auth::{AdminSession, Session};

/// What an item is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AttentionKind {
    /// A request waits for approval (`request`).
    Approval,
    /// An album members noted as missing may be one `MusicBrainz` has
    /// (`albumNote`, with its `suggestions`): confirm or refuse it.
    AlbumSuggested,
    /// Albums without a `MusicBrainz` ID on a music server that may be
    /// ordered ones, or were and are gone (`albumMatches`; `count`: the
    /// orders). One item for all.
    AlbumsMatched,
    /// The sorter waits for an admin with the files of one album
    /// (`albumQuestion`). One item for each album.
    AlbumQuestion,
    /// A download failed at the source (`acquisition`): submit it again. An
    /// album without a download service is named in `albums`, with its request.
    Failed,
    /// A download is stuck, e.g. its import is blocked (`acquisition`).
    Stuck,
    /// A switched-on category takes no requests: its source is missing or
    /// lacks a setting (`category`).
    CategoryClosed,
    /// The checks of a service fail (`service`): it cannot be reached, or
    /// refuses Starr. Gone once a check passes.
    ServiceFailing,
    /// No service checks for over an hour (`since`: the oldest last check):
    /// how the services are is not known. One item for all, naming none.
    ChecksOverdue,
    /// A media-server account Starr manages or would create needs a
    /// decision (`conflict`), e.g. the name is taken.
    AccountConflict,
    /// An account write failed (`accountFailure`).
    AccountFailed,
    /// A change made in the media server that the next live run undoes
    /// (`deviation`).
    AccountDeviation,
    /// An account Starr created never got the member's password
    /// (`withoutPassword`).
    AccountWithoutPassword,
    /// A library no category maps (`library`).
    LibraryUnmapped,
    /// A mapped library the media server no longer lists (`staleLibrary`).
    LibraryStale,
    /// An album the music source has that no library lists (`album`).
    AlbumUnlisted,
    /// Albums the music source has not found for a week or longer (`count`
    /// says how many; `since`: the first of them). One item for all.
    AlbumsNotFound,
    /// A service the admin runs (`ownService`) needs them: it says so about
    /// itself, or could not get albums (`count`, absent when there is none;
    /// `albums`: the first of them). `message`: its latest words. For the
    /// sorter, `code` `no_files`: these albums were reported as delivered, but
    /// it finds no finished folder. One item for each service.
    OwnServiceFailed,
    /// A service the admin runs (`ownService`) has not called for a day, the
    /// sorter for ten minutes (`since`: its last call; absent if there was
    /// none with its key), while albums wait (`count`).
    OwnServiceSilent,
    /// The sorter (`ownService`) is paused while albums wait for it
    /// (`count`).
    OwnServicePaused,
    /// Delivered albums (`since`: the first of them) that no music server
    /// shows (`count`; `albums`: the first of them), though they have scanned
    /// since or an hour has passed. One item for all.
    AlbumsNotRecognised,
    /// Writes to a service are paused (`writes`), with nothing held back
    /// (sources) or with account changes waiting (media servers).
    WritesPaused,
    /// Approved requests wait because the source's writes are paused
    /// (`writes`, with the held titles).
    Held,
    /// A live account plan waits for an admin's approval (`plan`).
    AccountPlanHeld,
    /// The first-run checklist (`setup`).
    Setup,
}

/// Where an item is listed in the Inbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AttentionSection {
    Decide,
    Fix,
    Paused,
    Setup,
}

impl AttentionKind {
    #[must_use]
    pub const fn section(self) -> AttentionSection {
        match self {
            Self::Approval | Self::AlbumSuggested | Self::AlbumsMatched | Self::AlbumQuestion => {
                AttentionSection::Decide
            }
            Self::Failed
            | Self::Stuck
            | Self::CategoryClosed
            | Self::ServiceFailing
            | Self::ChecksOverdue
            | Self::AccountConflict
            | Self::AccountFailed
            | Self::AccountDeviation
            | Self::AccountWithoutPassword
            | Self::LibraryUnmapped
            | Self::LibraryStale
            | Self::AlbumUnlisted
            | Self::AlbumsNotFound
            | Self::OwnServiceFailed
            | Self::OwnServiceSilent
            | Self::AlbumsNotRecognised => AttentionSection::Fix,
            Self::OwnServicePaused | Self::WritesPaused | Self::Held | Self::AccountPlanHeld => {
                AttentionSection::Paused
            }
            Self::Setup => AttentionSection::Setup,
        }
    }
}

/// Which writes are paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PausedWritesKind {
    /// Adding, monitoring and searching at a source (Radarr, Sonarr, …).
    Source,
    /// Account writes to a media server (Jellyfin, Emby, Navidrome).
    Accounts,
    /// Only the playlists of members' mixes, on a music server whose account
    /// writes were never live.
    Playlists,
}

/// Paused writes of one service.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PausedWrites {
    service_id: i64,
    service_name: String,
    adapter_type: String,
    kind: PausedWritesKind,
    paused_at: Option<DateTime<Utc>>,
    /// The admin who paused them; absent when Starr did (`automatic`).
    paused_by: Option<String>,
    /// Starr paused them by itself: an active admin has no two-step
    /// verification.
    automatic: bool,
    /// Account writes: active admins still without two-step verification.
    admins_without_totp: Vec<String>,
    /// The reason is gone: an admin may resume (account writes need every
    /// active admin to have two-step verification).
    can_resume: bool,
    /// Sources (and Audiobookshelf as the podcast source): what resuming
    /// sends out.
    held: Option<HeldAcquisitions>,
    /// Playlists of members' mixes that wait there.
    playlists: u32,
}

/// A category that takes no requests.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClosedCategory {
    category: CategoryDto,
    /// Its source when it has one (then a setting is missing).
    source_name: Option<String>,
}

/// A service whose checks fail (`since` of the item: since when).
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FailingService {
    service_id: i64,
    service_name: String,
    /// Error code of its last check, as the service's `lastError`.
    error: String,
    /// Approved requests that wait to be handed to it (not those held by a
    /// pause).
    waiting: u32,
}

/// One step of the first-run checklist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SetupStepKind {
    /// Connect a service.
    Services,
    /// Switch a category on.
    Categories,
    /// Two-step verification for the signed-in admin.
    TwoStep,
    /// Invite or add a member.
    Members,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetupStep {
    step: SetupStepKind,
    done: bool,
}

/// One thing that needs an admin. `kind` says which of the optional
/// fields carries its details.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AttentionItem {
    /// Stable within its subject, e.g. `approval:12`: the Inbox's
    /// `?open=` value.
    id: String,
    kind: AttentionKind,
    section: AttentionSection,
    /// Since when it waits.
    since: Option<DateTime<Utc>>,
    /// About the private category while this session has not unlocked it:
    /// names nothing; show "Private category · request #12".
    redacted: bool,
    /// Nobody has to do anything: a service that brings albums had trouble
    /// with some, and it or the next one tries again. Listed, but not counted
    /// in `total` and `sections`. Absent when it is not so.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    settles_itself: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    request: Option<AdminRequest>,
    #[serde(skip_serializing_if = "Option::is_none")]
    acquisition: Option<AcquisitionDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<ClosedCategory>,
    /// Absent while `redacted`.
    #[serde(skip_serializing_if = "Option::is_none")]
    service: Option<FailingService>,
    #[serde(skip_serializing_if = "Option::is_none")]
    conflict: Option<AccountConflict>,
    #[serde(skip_serializing_if = "Option::is_none")]
    account_failure: Option<FailedAccountWrite>,
    #[serde(skip_serializing_if = "Option::is_none")]
    deviation: Option<AccountDeviation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    without_password: Option<AccountWithoutPassword>,
    #[serde(skip_serializing_if = "Option::is_none")]
    library: Option<UnmappedLibrary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stale_library: Option<StaleLibrary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    album: Option<UnlistedAlbumDto>,
    /// Without a title when it would have to be read from Deezer.
    #[serde(skip_serializing_if = "Option::is_none")]
    album_note: Option<AdminAlbumNote>,
    #[serde(skip_serializing_if = "Option::is_none")]
    album_matches: Option<Vec<AlbumMatch>>,
    /// How many albums the item stands for, where it is one for all of
    /// them.
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<u32>,
    /// The name of the service the admin runs that the item is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    own_service: Option<String>,
    /// What that service does: brings albums, or sorts them.
    #[serde(skip_serializing_if = "Option::is_none")]
    own_service_role: Option<RoleDto>,
    /// The first five of the albums `count` stands for, the one that waits
    /// longest first; or the one the item is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    albums: Option<Vec<NamedAlbum>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    album_question: Option<AlbumQuestion>,
    /// Why the sorter could not go on, as a short word.
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<String>,
    /// What that service said, one line of plain text.
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    writes: Option<PausedWrites>,
    #[serde(skip_serializing_if = "Option::is_none")]
    plan: Option<HeldPlan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    setup: Option<Vec<SetupStep>>,
}

impl AttentionItem {
    fn new(id: String, kind: AttentionKind, since: Option<DateTime<Utc>>) -> Self {
        Self {
            id,
            kind,
            section: kind.section(),
            since,
            redacted: false,
            settles_itself: false,
            request: None,
            acquisition: None,
            category: None,
            service: None,
            conflict: None,
            account_failure: None,
            deviation: None,
            without_password: None,
            library: None,
            stale_library: None,
            album: None,
            album_note: None,
            album_matches: None,
            count: None,
            own_service: None,
            own_service_role: None,
            albums: None,
            album_question: None,
            code: None,
            message: None,
            writes: None,
            plan: None,
            setup: None,
        }
    }
}

/// Items per section, without those that settle themselves.
#[derive(Debug, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SectionCounts {
    decide: u32,
    fix: u32,
    paused: u32,
    setup: u32,
}

/// Everything that needs an admin now.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminAttention {
    /// Items in all sections: the one count for the Inbox badge, heading,
    /// `document.title` and the admin bell. Neutral private rows count, items
    /// that settle themselves (`settlesItself`) do not.
    total: u32,
    sections: SectionCounts,
    /// By section (decide, fix, paused, setup), oldest first within one.
    items: Vec<AttentionItem>,
    /// Tell the admins that there is a sound analysis: nobody ever
    /// turned it on or set its hours, and it could run. An invitation, not something that needs them: it is
    /// no item and counts nowhere. Dismissed for good with `DELETE
    /// /api/v1/audio-analysis/hint`.
    sound_analysis_hint: bool,
    /// Music goes without a download service, or albums from before a switch
    /// still wait that way. Nothing that needs an admin either.
    wishlist: bool,
    /// Members noted albums they miss. Nothing that needs an admin either.
    album_notes: bool,
    /// What Starr decided about files by itself; absent when it was nothing.
    /// Nothing that needs an admin either.
    decided_this_week: Option<DecidedThisWeek>,
}

/// Everything that needs an admin, by section and oldest first: approvals,
/// failed and stuck downloads, closed categories, services that do not
/// work, account and library problems, paused writes with what they hold back, and the first-run
/// checklist. Private items are neutral rows unless this session unlocked
/// the private category (`redacted`).
#[utoipa::path(get, path = "/api/v1/admin/attention", tag = "admin",
    responses(
        (status = 200, body = AdminAttention),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn admin_attention(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
) -> Result<Json<AdminAttention>, ApiError> {
    state.db.settle_answers(state.clock.now()).await?;
    let mut items = Vec::new();
    approvals(&state, &session, &mut items).await?;
    downloads(&state, &session, &mut items).await?;
    let asked = album_matches(&state, &mut items).await?;
    own_services(&state, &asked, &mut items).await?;
    closed_categories(&state, &mut items).await?;
    services(&state, &session, &mut items).await?;
    accounts(&state, &mut items).await?;
    for library in unmapped_libraries(&state).await? {
        let mut item = AttentionItem::new(
            format!("library:{}:{}", library.service_id, library.library_id),
            AttentionKind::LibraryUnmapped,
            None,
        );
        item.library = Some(library);
        items.push(item);
    }
    for album in unlisted_albums(&state).await? {
        let mut item = AttentionItem::new(
            format!("album:{}", album.acquisition_id),
            AttentionKind::AlbumUnlisted,
            Some(album.since),
        );
        item.album = Some(album);
        items.push(item);
    }
    for record in state.db.suggested_album_notes().await? {
        let note = AdminAlbumNote::unread(record);
        let mut item = AttentionItem::new(
            format!("album-note:{}", note.id()),
            AttentionKind::AlbumSuggested,
            Some(note.since()),
        );
        item.album_note = Some(note);
        items.push(item);
    }
    paused_writes(&state, &session, &mut items).await?;
    setup(&state, &session, &mut items).await?;

    // By section, oldest first; items without a time after the others.
    items.sort_by(|a, b| {
        a.section
            .cmp(&b.section)
            .then_with(|| match (a.since, b.since) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            })
    });
    let mut sections = SectionCounts::default();
    let mut total = 0;
    for item in items.iter().filter(|item| !item.settles_itself) {
        total += 1;
        match item.section {
            AttentionSection::Decide => sections.decide += 1,
            AttentionSection::Fix => sections.fix += 1,
            AttentionSection::Paused => sections.paused += 1,
            AttentionSection::Setup => sections.setup += 1,
        }
    }
    Ok(Json(AdminAttention {
        total,
        sections,
        items,
        sound_analysis_hint: super::audio_analysis::hint(&state).await?,
        wishlist: state.db.wishlist_in_use().await?,
        album_notes: state.db.album_note_numbers().await?.made > 0,
        decided_this_week: decided_this_week(&state).await?,
    }))
}

async fn decided_this_week(state: &AppState) -> Result<Option<DecidedThisWeek>, ApiError> {
    let since = state.clock.now() - DECIDED_LATELY;
    let decided = state.db.decided_since(since).await?;
    Ok((decided.albums > 0).then_some(DecidedThisWeek {
        albums: decided.albums,
        replaced: decided.replaced,
    }))
}

/// Requests with items waiting for a decision, oldest first.
async fn approvals(
    state: &AppState,
    session: &Session,
    items: &mut Vec<AttentionItem>,
) -> Result<(), ApiError> {
    let waiting = state
        .db
        .list_requests(RequestFilter {
            needs_decision: true,
            oldest_first: true,
            ..RequestFilter::default()
        })
        .await?;
    for request in admin_requests(state, session, waiting).await? {
        let mut item = AttentionItem::new(
            format!("approval:{}", request.id),
            AttentionKind::Approval,
            Some(request.created_at),
        );
        item.redacted = request.redacted;
        item.request = Some(request);
        items.push(item);
    }
    Ok(())
}

/// Downloads someone still wants that failed at the source, or that the
/// source reports stuck (a blocked import, a stalled download), and one
/// item for all albums it has not found for a week.
async fn downloads(
    state: &AppState,
    session: &Session,
    items: &mut Vec<AttentionItem>,
) -> Result<(), ApiError> {
    let adult = privacy::adult_open(state, session).await?;
    // The same clock as the journeys, which say the same about each album.
    let now = Utc::now();
    let mut not_found: Vec<DateTime<Utc>> = Vec::new();
    let acquisitions = state.db.list_acquisitions(None, None).await?;
    let failed: Vec<i64> = acquisitions
        .iter()
        .filter(|a| a.state == AcquisitionState::Failed)
        .map(|a| a.id)
        .collect();
    let listed = state.db.on_wishlist(&failed).await?;
    for a in acquisitions {
        if a.requests == 0 {
            continue;
        }
        if let Some(search) = a.search
            && search.not_found(now).is_some_and(|n| n.overdue)
        {
            not_found.push(search.start());
        }
        let kind = match a.state {
            AcquisitionState::Failed => AttentionKind::Failed,
            AcquisitionState::Submitted | AcquisitionState::Downloading
                if a.source_message.is_some() =>
            {
                AttentionKind::Stuck
            }
            _ => continue,
        };
        let since = a.stage_since.unwrap_or(a.updated_at);
        let prefix = if kind == AttentionKind::Failed {
            "failed"
        } else {
            "stuck"
        };
        let named = listed
            .get(&a.id)
            .map(|request| NamedAlbum::new(&a, *request));
        let dto = AcquisitionDto::new(a, adult);
        let mut item = AttentionItem::new(format!("{prefix}:{}", dto.id), kind, Some(since));
        item.redacted = dto.redacted;
        item.acquisition = Some(dto);
        item.albums = named.map(|album| vec![album]);
        items.push(item);
    }
    if let Some(first) = not_found.iter().min() {
        let mut item = AttentionItem::new(
            "albums-not-found".to_owned(),
            AttentionKind::AlbumsNotFound,
            Some(*first),
        );
        item.count = Some(u32::try_from(not_found.len()).unwrap_or(u32::MAX));
        items.push(item);
    }
    Ok(())
}

/// Albums on the music servers that may be ordered ones. Returns the orders.
async fn album_matches(
    state: &AppState,
    items: &mut Vec<AttentionItem>,
) -> Result<BTreeSet<i64>, ApiError> {
    let open = state.db.open_matches().await?;
    let matches: Vec<AlbumMatch> = open.into_iter().map(Into::into).collect();
    let orders: BTreeSet<i64> = matches.iter().map(AlbumMatch::order_id).collect();
    if let Some(since) = matches.iter().map(AlbumMatch::since).min() {
        let mut item = AttentionItem::new(
            "albums-matched".to_owned(),
            AttentionKind::AlbumsMatched,
            Some(since),
        );
        item.count = Some(u32::try_from(orders.len()).unwrap_or(u32::MAX));
        item.album_matches = Some(matches);
        items.push(item);
    }
    Ok(orders)
}

/// How many albums an item names that stands for more.
const NAMED: usize = 5;

/// One item for each album at which the sorter waits for an admin. Returns
/// those without a finished folder: they are a fault of the set-up.
async fn album_questions(
    state: &AppState,
    items: &mut Vec<AttentionItem>,
) -> Result<Vec<AskedAlbum>, ApiError> {
    let waiting = state.db.albums_asked_about(None).await?;
    let (without_files, questions): (Vec<AskedAlbum>, Vec<_>) = waiting
        .into_iter()
        .partition(|album| album.report.code.as_deref() == Some(NO_FILES));
    for question in questions {
        let mut item = AttentionItem::new(
            format!("album-question:{}", question.id),
            AttentionKind::AlbumQuestion,
            Some(question.report.at),
        );
        item.album_question = Some(question.into());
        items.push(item);
    }
    Ok(without_files)
}

/// What the services an admin runs left undone: each question
/// about an album by itself, and once for all albums what a service needs or
/// has a problem with, that it does not call any more, and files Starr does
/// not recognise. Orders in `asked` are recognised but for an admin's word,
/// which another item asks for.
async fn own_services(
    state: &AppState,
    asked: &BTreeSet<i64>,
    items: &mut Vec<AttentionItem>,
) -> Result<(), ApiError> {
    let now = state.clock.now();
    let mut list = state.db.wishlist().await?;
    // Marked as arrived by hand: nothing waits for them.
    list.retain(|e| e.state != AcquisitionState::Available);
    let number = |n: usize| Some(u32::try_from(n).unwrap_or(u32::MAX));

    let without_files = album_questions(state, items).await?;
    for service in state.db.acquisition_services().await? {
        if service.paused && service.role == ServiceRole::Adapter {
            continue;
        }
        let its: Vec<_> = list
            .iter()
            .filter(|e| e.service.as_ref().is_some_and(|s| s.id == service.id))
            .collect();
        if service.paused || service.silent(state.up_since, now) {
            // What a silent adapter had goes to the next one: any album
            // without files in place may wait for it.
            let reported = |e: &WishlistEntry| e.report.as_ref().map(|r| r.status);
            let waiting = match service.role {
                ServiceRole::Adapter => list
                    .iter()
                    .filter(|e| released(e.release_date, now))
                    .filter(|e| e.service.as_ref().is_none_or(|s| !s.sorter))
                    .filter(|e| {
                        let status = reported(e);
                        !matches!(status, Some(ReportStatus::Delivered | ReportStatus::Sorted))
                    })
                    .count(),
                // Paused, it may finish what it began.
                ServiceRole::Sorter if service.paused => its
                    .iter()
                    .filter(|e| reported(e) == Some(ReportStatus::Delivered))
                    .count(),
                ServiceRole::Sorter => its
                    .iter()
                    .filter(|e| reported(e) != Some(ReportStatus::Sorted))
                    .count(),
            };
            if waiting > 0 {
                let mut item = if service.paused {
                    let id = format!("own-service-paused:{}", service.id);
                    AttentionItem::new(id, AttentionKind::OwnServicePaused, None)
                } else {
                    let id = format!("own-service-silent:{}", service.id);
                    AttentionItem::new(id, AttentionKind::OwnServiceSilent, service.last_used_at)
                };
                item.count = number(waiting);
                item.own_service = Some(service.name.clone());
                item.own_service_role = Some(service.role.into());
                items.push(item);
            }
            if !service.paused {
                // What it said before is old news.
                continue;
            }
        }
        // At the sorter, only what its set-up is to blame for: the rest are
        // questions of their own.
        let failed: Vec<(&ServiceReport, NamedAlbum)> = match service.role {
            ServiceRole::Adapter => its
                .iter()
                .filter_map(|e| Some((e.stuck(now)?, NamedAlbum::from(*e))))
                .collect(),
            ServiceRole::Sorter => without_files
                .iter()
                .map(|album| (&album.report, album.into()))
                .collect(),
        };
        let needs = service.needs_attention().cloned();
        if needs.is_none() && failed.is_empty() {
            continue;
        }
        let mut item = AttentionItem::new(
            format!("own-service-failed:{}", service.id),
            AttentionKind::OwnServiceFailed,
            failed.iter().map(|(r, _)| r.at).min(),
        );
        item.count = number(failed.len()).filter(|n| *n > 0);
        let latest = failed.iter().filter(|(r, _)| r.text.is_some());
        let latest = latest.max_by_key(|(r, _)| r.at).map(|(r, _)| *r);
        // What it needs explains the rest.
        if service.role == ServiceRole::Sorter && needs.is_none() {
            item.code = Some(NO_FILES.to_owned());
        }
        // It says it tries again, and a day without news gives the album to
        // the next one.
        item.settles_itself = service.role == ServiceRole::Adapter && needs.is_none();
        item.message = needs
            .and_then(|hello| hello.text)
            .or_else(|| latest.and_then(|r| r.text.clone()));
        item.own_service = Some(service.name);
        item.own_service_role = Some(service.role.into());
        let named: Vec<_> = failed.into_iter().map(|(_, album)| album).collect();
        item.albums = first_albums(named);
        items.push(item);
    }

    not_recognised(state, &list, asked, items).await
}

/// One item for all delivered albums the music server doesn't show.
async fn not_recognised(
    state: &AppState,
    list: &[WishlistEntry],
    asked: &BTreeSet<i64>,
    items: &mut Vec<AttentionItem>,
) -> Result<(), ApiError> {
    let now = state.clock.now();
    let look = state.db.music_look().await?;
    let delivered: Vec<_> = list
        .iter()
        .filter(|e| !asked.contains(&e.id) && e.not_recognised(look, now))
        .collect();
    if delivered.is_empty() {
        return Ok(());
    }
    let mut item = AttentionItem::new(
        "albums-not-recognised".to_owned(),
        AttentionKind::AlbumsNotRecognised,
        delivered.iter().filter_map(|e| e.delivered_at).min(),
    );
    item.count = Some(u32::try_from(delivered.len()).unwrap_or(u32::MAX));
    item.albums = first_albums(delivered.into_iter().map(Into::into).collect());
    items.push(item);
    Ok(())
}

fn first_albums(mut albums: Vec<NamedAlbum>) -> Option<Vec<NamedAlbum>> {
    albums.truncate(NAMED);
    (!albums.is_empty()).then_some(albums)
}

/// Switched-on categories with a request flow but no ready source, whether
/// they were never set up or lost a setting. None while no service is
/// connected: the checklist asks for the first one.
async fn closed_categories(
    state: &AppState,
    items: &mut Vec<AttentionItem>,
) -> Result<(), ApiError> {
    if state.db.list_services().await?.is_empty() {
        return Ok(());
    }
    for category in Category::ALL {
        if !has_request_flow(category) || !state.db.category_state(category).await?.enabled {
            continue;
        }
        if source_target(state, category).await?.is_some() {
            continue;
        }
        let source_name = state
            .db
            .list_roles(Some(category))
            .await?
            .into_iter()
            .find(|r| r.kind == starr_core::categories::RoleKind::Source)
            .map(|r| r.service_name);
        let mut item = AttentionItem::new(
            format!("category:{}", category.as_str()),
            AttentionKind::CategoryClosed,
            None,
        );
        item.category = Some(ClosedCategory {
            category: category.into(),
            source_name,
        });
        items.push(item);
    }
    Ok(())
}

/// How long a service may only be busy (`throttled`) before it is listed.
const BUSY_KEPT_QUIET: TimeDelta = TimeDelta::hours(1);

/// How long after its last check nobody knows how a service is. The
/// Services page says "Not checked" by the same rule (`serviceStatus` in
/// `web/src/lib/services.ts`).
const CHECK_OVERDUE: TimeDelta = TimeDelta::hours(1);

/// Services whose checks fail, and one item if checks are overdue. A service
/// that is only busy is left out for an hour, unless its last clear answer
/// was a refusal; private ones are left out while the category is off, as
/// nothing uses them.
async fn services(
    state: &AppState,
    session: &Session,
    items: &mut Vec<AttentionItem>,
) -> Result<(), ApiError> {
    let services = state.db.list_services().await?;
    if services.is_empty() {
        return Ok(());
    }
    let now = state.clock.now();
    let (category_on, _) =
        privacy::gate_inputs(state, session.subject.kind, session.subject.id).await?;
    let adult = privacy::adult_open(state, session).await?;
    let roles = state.db.list_roles(None).await?;
    let mut oldest_check = None;
    for service in services {
        // Private: of a type that serves nothing else, or used for nothing
        // else here.
        let used: Vec<Category> = roles
            .iter()
            .filter(|r| r.service_instance_id == service.id)
            .map(|r| r.category)
            .collect();
        let private = [adapters::categories(&service.adapter_type), &used]
            .iter()
            .any(|c| !c.is_empty() && c.iter().all(|c| is_private(*c)));
        if private && !category_on {
            continue;
        }
        // One without a check waits for it since it was added or changed.
        let checked = service.last_check_at.unwrap_or(service.updated_at);
        oldest_check = Some(oldest_check.map_or(checked, |at: DateTime<Utc>| at.min(checked)));

        let only_busy = service.last_error.as_deref() == Some("throttled")
            && service.accepted()
            && service
                .failing_since
                .is_some_and(|at| now - at < BUSY_KEPT_QUIET);
        let Some(error) = service.last_error.filter(|_| !only_busy) else {
            continue;
        };
        let mut item = AttentionItem::new(
            format!("service:{}", service.id),
            AttentionKind::ServiceFailing,
            service.failing_since.or(service.last_check_at),
        );
        item.redacted = private && !adult;
        if !item.redacted {
            item.service = Some(FailingService {
                service_id: service.id,
                service_name: service.name,
                error,
                waiting: state.db.requests_waiting_for(service.id).await?,
            });
        }
        items.push(item);
    }
    if let Some(at) = oldest_check.filter(|at| now - *at > CHECK_OVERDUE) {
        items.push(AttentionItem::new(
            "checks-overdue".to_owned(),
            AttentionKind::ChecksOverdue,
            Some(at),
        ));
    }
    Ok(())
}

/// Account provisioning that needs a hand.
async fn accounts(state: &AppState, items: &mut Vec<AttentionItem>) -> Result<(), ApiError> {
    let a = account_attention(state).await?;
    for c in a.conflicts {
        let mut item = AttentionItem::new(
            format!("conflict:{}:{}", c.service_id, c.member_id),
            AttentionKind::AccountConflict,
            c.since,
        );
        item.conflict = Some(c);
        items.push(item);
    }
    for f in a.failures {
        let mut item = AttentionItem::new(
            format!("account-failed:{}:{}", f.service_id, f.member_id),
            AttentionKind::AccountFailed,
            Some(f.at),
        );
        item.account_failure = Some(f);
        items.push(item);
    }
    for d in a.deviations {
        let mut item = AttentionItem::new(
            format!("deviation:{}:{}", d.service_id, d.member_id),
            AttentionKind::AccountDeviation,
            None,
        );
        item.deviation = Some(d);
        items.push(item);
    }
    for w in a.without_password {
        let mut item = AttentionItem::new(
            format!("password:{}:{}", w.service_id, w.member_id),
            AttentionKind::AccountWithoutPassword,
            None,
        );
        item.without_password = Some(w);
        items.push(item);
    }
    for s in a.stale_libraries {
        let mut item = AttentionItem::new(
            format!("stale:{}:{}", s.service_id, s.library_id),
            AttentionKind::LibraryStale,
            None,
        );
        item.stale_library = Some(s);
        items.push(item);
    }
    for p in a.held {
        let mut item = AttentionItem::new(
            format!("plan:{}", p.service_id),
            AttentionKind::AccountPlanHeld,
            Some(p.computed_at),
        );
        item.plan = Some(p);
        items.push(item);
    }
    Ok(())
}

/// Services whose writes are paused: sources (with what they hold back,
/// Audiobookshelf's podcasts too while its account writes were never live),
/// media servers' account writes (with whether the reason is gone), and the
/// playlists of music servers without those, if members have mixes there.
/// Account writes to a server no category watches in are left out: without
/// a plan they cannot be resumed until one does again.
async fn paused_writes(
    state: &AppState,
    session: &Session,
    items: &mut Vec<AttentionItem>,
) -> Result<(), ApiError> {
    let adult = privacy::adult_open(state, session).await?;
    let missing = super::service_accounts::admins_without_totp(state).await?;
    let account_instances: Vec<i64> = starr_worker::provisioning::account_instances(&state.db)
        .await?
        .into_iter()
        .map(|(id, ..)| id)
        .collect();
    for service in state.db.list_services().await? {
        let Some(paused_at) = service.writes_paused_at else {
            continue;
        };
        let (paused_by, automatic) =
            super::writes::paused_by_admin(service.writes_paused_by.as_deref());
        let playlists = if adapters::has_playlists(&service.adapter_type) {
            state.db.playlists_to_write(service.id).await?
        } else {
            None
        };
        let accounts_live = state
            .db
            .account_writes(service.id)
            .await?
            .is_some_and(|w| w.mode() != WritesMode::PlanOnly);
        // Audiobookshelf is a podcast source too: what its pause holds is
        // listed like a source's.
        let held = if super::writes::is_source(&service.adapter_type) {
            Some(held_acquisitions(state, service.id, adult).await?)
        } else {
            None
        };
        let any_held = held
            .as_ref()
            .is_some_and(|h| h.total > 0 || h.stop_total > 0);
        let mut writes = PausedWrites {
            service_id: service.id,
            service_name: service.name,
            kind: PausedWritesKind::Source,
            paused_at: Some(paused_at),
            paused_by,
            automatic: false,
            admins_without_totp: vec![],
            can_resume: true,
            held,
            playlists: playlists.unwrap_or(0),
            adapter_type: service.adapter_type,
        };
        // Audiobookshelf while its account writes were never live: only its
        // podcasts are paused, like a source's.
        let podcasts_only = !accounts_live && super::writes::is_source(&writes.adapter_type);
        if super::writes::kind_of(&writes.adapter_type) != WritesKind::Source && !podcasts_only {
            writes.held = writes.held.filter(|_| any_held);
            if accounts_live && account_instances.contains(&service.id) {
                writes.kind = PausedWritesKind::Accounts;
                writes.automatic = automatic;
                writes.admins_without_totp.clone_from(&missing);
                writes.can_resume = missing.is_empty();
            } else if !accounts_live && playlists.is_some() {
                writes.kind = PausedWritesKind::Playlists;
            } else {
                continue;
            }
        }
        let kind = if any_held {
            AttentionKind::Held
        } else {
            AttentionKind::WritesPaused
        };
        let redacted = writes.held.as_ref().is_some_and(HeldAcquisitions::redacted);
        let prefix = if kind == AttentionKind::Held {
            "held"
        } else {
            "writes"
        };
        let mut item = AttentionItem::new(
            format!("{prefix}:{}", writes.service_id),
            kind,
            Some(paused_at),
        );
        item.redacted = redacted;
        item.writes = Some(writes);
        items.push(item);
    }
    Ok(())
}

/// The first-run checklist, while a step is open: services, categories,
/// two-step verification for this admin, members.
async fn setup(
    state: &AppState,
    session: &Session,
    items: &mut Vec<AttentionItem>,
) -> Result<(), ApiError> {
    let services = !state.db.list_services().await?.is_empty();
    // A switched-on category counts once it has something to offer: a
    // request flow or a service to watch or listen in.
    let mut categories = false;
    for category in Category::ALL {
        if categories || !state.db.category_state(category).await?.enabled {
            continue;
        }
        categories = has_request_flow(category)
            || state
                .db
                .list_roles(Some(category))
                .await?
                .iter()
                .any(|r| r.kind == RoleKind::Consume);
    }
    let two_step = !super::service_accounts::admins_without_totp(state)
        .await?
        .contains(&session.subject.username);
    let members = !state
        .db
        .list_members(MemberFilter::default())
        .await?
        .is_empty()
        || state
            .db
            .list_invitations()
            .await?
            .iter()
            .any(|i| i.used_at.is_none() && i.revoked_at.is_none());
    let steps = vec![
        SetupStep {
            step: SetupStepKind::Services,
            done: services,
        },
        SetupStep {
            step: SetupStepKind::Categories,
            done: categories,
        },
        SetupStep {
            step: SetupStepKind::TwoStep,
            done: two_step,
        },
        SetupStep {
            step: SetupStepKind::Members,
            done: members,
        },
    ];
    if steps.iter().all(|s| s.done) {
        return Ok(());
    }
    let mut item = AttentionItem::new("setup".to_owned(), AttentionKind::Setup, None);
    item.setup = Some(steps);
    items.push(item);
    Ok(())
}
