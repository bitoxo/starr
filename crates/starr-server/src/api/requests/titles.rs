//! The admin's list of requests by title: one row per movie, series, podcast
//! or album with everybody who asked for it, in views that say who has to act.
//!
//! Everything is read before it is cut to a page: the numbers of the views,
//! the search and the order are of all requests.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};
use starr_core::categories::category_visible;
use starr_core::members::Category;
use starr_core::requests::{AcquisitionState, Decision, RequestState};
use starr_core::service_report::ReportStatus;
use starr_db::requests::{RequestFilter, RequestItemRecord, RequestRecord};
use starr_db::sorter_questions::NewestDecision;
use utoipa::ToSchema;

use super::{AdminRequest, DecidedWhen, RequestAlbum, RequestStateDto, admin_rows};
use crate::AppState;
use crate::api::album_questions::{DECIDED_LATELY, DecidedByStarr};
use crate::api::common::CategoryDto;
use crate::api::error::{ApiError, ErrorBody};
use crate::api::privacy;
use crate::api::stations::{AlbumWhereabouts, Stations};
use crate::api::wishlist::MusicShown;
use crate::auth::AdminSession;

/// Titles of one answer, if the page does not say.
const PAGE: u32 = 200;
/// The most titles of one answer.
const PAGE_MAX: u32 = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RequestView {
    /// Waits for an admin: an approval, a question, or a fault that does not
    /// settle itself.
    NeedsYou,
    /// Approved, and Starr or a service goes on by itself.
    OnTheWay,
    /// Available, or what there is of it so far.
    There,
    /// All of them, also those only with declined, revoked, withdrawn or
    /// removed requests.
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TitleSort {
    Title,
    /// By the first member.
    Member,
    /// By the newest request.
    Requested,
}

/// What to list. In the body, since a search can name a private title.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListRequestTitles {
    /// Absent: `needs_you` if there is something, else `on_the_way`.
    #[serde(default)]
    view: Option<RequestView>,
    /// Part of a title, an album's title, or a member's name.
    #[serde(default)]
    search: Option<String>,
    #[serde(default)]
    state: Option<RequestStateDto>,
    #[serde(default)]
    category: Option<CategoryDto>,
    /// Only this member's requests.
    #[serde(default)]
    member_id: Option<i64>,
    /// EXPERIMENTAL. Only albums about whose files Starr decided something by
    /// itself.
    #[serde(default)]
    decided: Option<DecidedWhen>,
    /// Only albums without a download service, by how they are.
    #[serde(default)]
    music: Option<MusicShown>,
    /// Absent: the newest first.
    #[serde(default)]
    sort: Option<TitleSort>,
    /// With `sort`.
    #[serde(default)]
    descending: bool,
    /// At most this many titles (1 to 5000, default 200).
    #[serde(default)]
    limit: Option<u32>,
}

/// How many titles each view has, with the filters and the search applied.
#[derive(Debug, Clone, Copy, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RequestTitleCounts {
    needs_you: usize,
    on_the_way: usize,
    there: usize,
    all: usize,
}

/// One member's request for a title.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TitleRequest {
    /// With the items of this title only.
    request: AdminRequest,
    /// What this request asks for besides and is not listed here: other
    /// albums, or seasons a filter left out. What is decided about the
    /// request is decided about them too.
    other_items: Vec<OtherItem>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OtherItem {
    /// Title of the album.
    album: Option<String>,
    season: Option<u32>,
    /// Waits for an admin's approval too.
    pending: bool,
}

/// A movie, a series, a podcast, a scene or an album, and who asked for it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RequestTitle {
    /// The same for as long as it is listed.
    key: String,
    /// Music: the album; `title` of its requests is the artist.
    album: Option<RequestAlbum>,
    /// EXPERIMENTAL. What Starr decided last about the album's files by
    /// itself.
    decided: Option<DecidedByStarr>,
    /// The requests, the newest first. In all views but `all` without those
    /// that have ended.
    requests: Vec<TitleRequest>,
    /// The items (`requests[].request.items[].id`) that put it into its view:
    /// the most urgent ones.
    because: Vec<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RequestTitles {
    /// The view listed.
    view: RequestView,
    counts: RequestTitleCounts,
    titles: Vec<RequestTitle>,
}

/// Where one requested thing stands, the most urgent first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Standing {
    NeedsYou,
    OnTheWay,
    There,
    Ended,
}

impl Standing {
    /// `at`: where an album without a download service is; `asked`: the
    /// sorter waits for an answer about it, maybe though it is there.
    fn of(i: &RequestItemRecord, at: Option<&AlbumWhereabouts>, asked: bool) -> Self {
        match i.decision {
            Decision::PendingApproval => return Self::NeedsYou,
            Decision::Approved => {}
            Decision::Rejected | Decision::Cancelled | Decision::Revoked | Decision::Removed => {
                return Self::Ended;
            }
        }
        let Some(a) = &i.acquisition else {
            return Self::OnTheWay;
        };
        let stuck = a.source_message.is_some()
            && matches!(
                a.state,
                AcquisitionState::Submitted | AcquisitionState::Downloading
            );
        let rejected = a
            .report
            .as_ref()
            .is_some_and(|r| r.status == ReportStatus::Rejected);
        if asked || a.held || stuck || at.is_some_and(|at| at.waits_for_admin(rejected)) {
            return Self::NeedsYou;
        }
        match a.state {
            AcquisitionState::Failed => Self::NeedsYou,
            AcquisitionState::Available | AcquisitionState::PartiallyAvailable => Self::There,
            // Of a cancelled one somebody wants again, a new try begins.
            AcquisitionState::Cancelled
            | AcquisitionState::Pending
            | AcquisitionState::Submitted
            | AcquisitionState::Downloading => Self::OnTheWay,
        }
    }

    fn is_in(self, view: RequestView) -> bool {
        match view {
            RequestView::NeedsYou => self == Self::NeedsYou,
            RequestView::OnTheWay => self == Self::OnTheWay,
            RequestView::There => self == Self::There,
            RequestView::All => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    /// A private request while it is locked: on its own, or the row would say
    /// that others asked for the same.
    Request(i64),
    Title(i64),
    Album(i64),
}

impl Key {
    fn text(self) -> String {
        match self {
            Self::Request(id) => format!("request:{id}"),
            Self::Title(id) => format!("title:{id}"),
            Self::Album(id) => format!("album:{id}"),
        }
    }
}

/// What one request asks for of one title.
struct Part<'a> {
    request: &'a RequestRecord,
    items: Vec<(&'a RequestItemRecord, Standing)>,
}

impl Part<'_> {
    fn standing(&self) -> Standing {
        let all = self.items.iter().map(|(_, standing)| *standing);
        all.min().unwrap_or(Standing::Ended)
    }
}

struct Title<'a> {
    key: Key,
    parts: Vec<Part<'a>>,
}

impl Title<'_> {
    fn standing(&self) -> Standing {
        let all = self.parts.iter().map(Part::standing);
        all.min().unwrap_or(Standing::Ended)
    }

    /// What it is sorted by; nothing for a locked one.
    fn sort_text(&self, sort: TitleSort) -> String {
        let Some(part) = self.parts.first() else {
            return String::new();
        };
        if matches!(self.key, Key::Request(_)) {
            return String::new();
        }
        let album = part.items.first().and_then(|(i, _)| i.album.as_ref());
        match sort {
            TitleSort::Member => part.request.member_display_name.to_lowercase(),
            _ => album
                .map_or(&part.request.title, |a| &a.title)
                .to_lowercase(),
        }
    }
}

fn contains(text: &str, lowercase: &str) -> bool {
    text.to_lowercase().contains(lowercase)
}

/// What the filters that SQL does not know ask of one item.
struct Wanted {
    search: String,
    state: Option<RequestState>,
    albums: Option<BTreeSet<i64>>,
    decided: Option<BTreeSet<i64>>,
}

impl Wanted {
    fn takes(&self, r: &RequestRecord, i: &RequestItemRecord, locked: bool) -> bool {
        let among = |ids: &Option<BTreeSet<i64>>| {
            ids.as_ref()
                .is_none_or(|ids| i.acquisition.as_ref().is_some_and(|a| ids.contains(&a.id)))
        };
        let q = self.search.as_str();
        let found = q.is_empty()
            || !locked
                && ([&r.title, &r.member_display_name, &r.member_username]
                    .iter()
                    .any(|text| contains(text, q))
                    || i.album.as_ref().is_some_and(|a| contains(&a.title, q)));
        // Several seasons have a state together that none of them has.
        let state = self
            .state
            .is_none_or(|s| i.state == s || i.album.is_none() && r.state == s);
        found && state && among(&self.albums) && among(&self.decided)
    }
}

/// Requests by title with everybody who asked for it, and how many titles
/// each view has. Changes nothing.
#[utoipa::path(post, path = "/api/v1/admin/requests/titles", tag = "requests",
    request_body = ListRequestTitles,
    responses(
        (status = 200, body = RequestTitles),
        (status = 422, body = ErrorBody, description = "`validation.limit`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (not an admin)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn list_request_titles(
    AdminSession(session): AdminSession,
    State(state): State<AppState>,
    Json(query): Json<ListRequestTitles>,
) -> Result<Json<RequestTitles>, ApiError> {
    let limit = query.limit.unwrap_or(PAGE);
    if !(1..=PAGE_MAX).contains(&limit) {
        return Err(ApiError::Validation("validation.limit"));
    }
    let adult = privacy::adult_open(&state, &session).await?;
    let shown = match query.music {
        Some(music) => Some(music.shown(&state).await?),
        None => None,
    };
    let records = state
        .db
        .list_requests(RequestFilter {
            among: shown.as_ref().map(|s| s.requests.as_slice()),
            category: query.category.map(Into::into),
            member_id: query.member_id,
            // Whose a locked request is must not be told by asking for it.
            without_category: (query.member_id.is_some() && !adult).then_some(Category::Adult),
            limit: Some(u32::MAX),
            ..RequestFilter::default()
        })
        .await?;
    let stations = Stations::for_requests(&state, &records).await?;
    let asked: BTreeSet<i64> = state
        .db
        .albums_asked_about(None)
        .await?
        .into_iter()
        .map(|album| album.id)
        .collect();
    let decided = state.db.decided_by_album().await?;
    let wanted = Wanted {
        search: query.search.unwrap_or_default().trim().to_lowercase(),
        state: query.state.map(Into::into),
        albums: shown.map(|s| s.albums),
        decided: query.decided.map(|when| {
            let since = state.clock.now() - DECIDED_LATELY;
            let any = matches!(when, DecidedWhen::Any);
            let albums = decided.iter().filter(|(_, d)| any || d.at >= since);
            albums.map(|(id, _)| *id).collect()
        }),
    };

    let titles = by_title(&records, &wanted, adult, &stations, &asked);
    let count = |view| titles.iter().filter(|t| t.standing().is_in(view)).count();
    let counts = RequestTitleCounts {
        needs_you: count(RequestView::NeedsYou),
        on_the_way: count(RequestView::OnTheWay),
        there: count(RequestView::There),
        all: titles.len(),
    };
    let view = query.view.unwrap_or(if counts.needs_you > 0 {
        RequestView::NeedsYou
    } else {
        RequestView::OnTheWay
    });
    let mut titles: Vec<Title<'_>> = titles
        .into_iter()
        .filter(|t| t.standing().is_in(view))
        .collect();
    if view != RequestView::All {
        for title in &mut titles {
            title.parts.retain(|p| p.standing() != Standing::Ended);
        }
    }
    titles.sort_by_key(|t| {
        Reverse(
            t.parts
                .first()
                .map(|p| (p.request.created_at, p.request.id)),
        )
    });
    match query.sort {
        Some(TitleSort::Requested) if !query.descending => titles.reverse(),
        None | Some(TitleSort::Requested) => {}
        Some(sort) => {
            titles.sort_by_cached_key(|t| t.sort_text(sort));
            if query.descending {
                titles.reverse();
            }
        }
    }
    titles.truncate(usize::try_from(limit).unwrap_or(usize::MAX));

    let trimmed = titles.iter().flat_map(|t| &t.parts).map(Part::record);
    // Only what is on the page gets its journeys.
    let rows = admin_rows(&state, trimmed.collect(), &stations, adult).await?;
    let mut rows = rows.into_iter();
    let titles = titles
        .iter()
        .map(|title| title.listed(&mut rows, &decided))
        .collect();
    Ok(Json(RequestTitles {
        view,
        counts,
        titles,
    }))
}

/// In the order of the requests, which is the newest first.
fn by_title<'a>(
    records: &'a [RequestRecord],
    wanted: &Wanted,
    adult: bool,
    stations: &Stations,
    asked: &BTreeSet<i64>,
) -> Vec<Title<'a>> {
    let mut titles: Vec<Title<'a>> = Vec::new();
    let mut places: HashMap<Key, usize> = HashMap::new();
    for request in records {
        let locked = !category_visible(request.category, adult);
        for item in &request.items {
            if !wanted.takes(request, item, locked) {
                continue;
            }
            let key = if locked {
                Key::Request(request.id)
            } else if item.album.is_some() {
                Key::Album(item.catalog_item_id)
            } else {
                Key::Title(request.catalog_item_id)
            };
            let place = *places.entry(key).or_insert_with(|| {
                titles.push(Title {
                    key,
                    parts: Vec::new(),
                });
                titles.len() - 1
            });
            let id = item.acquisition.as_ref().map(|a| a.id);
            let standing = Standing::of(
                item,
                stations.of(item).as_ref(),
                id.is_some_and(|id| asked.contains(&id)),
            );
            let parts = &mut titles[place].parts;
            match parts.last_mut() {
                Some(part) if part.request.id == request.id => part.items.push((item, standing)),
                _ => parts.push(Part {
                    request,
                    items: vec![(item, standing)],
                }),
            }
        }
    }
    titles
}

impl Part<'_> {
    /// The request with the items of this title only.
    fn record(&self) -> RequestRecord {
        RequestRecord {
            items: self.items.iter().map(|(i, _)| (*i).clone()).collect(),
            ..self.request.clone()
        }
    }

    fn other_items(&self) -> Vec<OtherItem> {
        let open = self.request.items.iter().filter(|i| i.decision.is_open());
        open.filter(|i| !self.items.iter().any(|(mine, _)| mine.id == i.id))
            .map(|i| OtherItem {
                album: i.album.as_ref().map(|a| a.title.clone()),
                season: i.season_number,
                pending: i.decision == Decision::PendingApproval,
            })
            .collect()
    }
}

impl Title<'_> {
    /// `rows`: the requests of all titles, in their order.
    fn listed(
        &self,
        rows: &mut impl Iterator<Item = Option<AdminRequest>>,
        decided: &BTreeMap<i64, NewestDecision>,
    ) -> RequestTitle {
        let locked = matches!(self.key, Key::Request(_));
        let standing = self.standing();
        let items = || self.parts.iter().flat_map(|p| &p.items);
        let first = items().next().filter(|_| !locked).map(|(i, _)| *i);
        RequestTitle {
            key: self.key.text(),
            album: first.and_then(|i| RequestAlbum::of(i.album.clone())),
            decided: first
                .filter(|i| i.album.is_some())
                .and_then(|i| decided.get(&i.acquisition.as_ref()?.id).copied())
                .map(Into::into),
            because: items()
                .filter(|(_, s)| *s == standing)
                .map(|(i, _)| i.id)
                .collect(),
            requests: self
                .parts
                .iter()
                .zip(rows)
                .filter_map(|(part, row)| {
                    Some(TitleRequest {
                        request: row?,
                        other_items: if locked {
                            Vec::new()
                        } else {
                            part.other_items()
                        },
                    })
                })
                .collect(),
        }
    }
}
