//! `follows.check`.
//!
//! Every hour, and right after a new artist follow, for every active
//! follow last checked a day ago or never (`follows::CHECK_INTERVAL`),
//! including those started while the run goes: read the series or artist from the
//! category's default catalog and request what is new in the member's name
//! with the member's request mode, exactly as the member would (after an
//! earlier rejection an admin decides again). Each follow is thus checked
//! daily, at its own time of day, so catalog reads spread over the day (no
//! synchronized polling of `MusicBrainz`).
//!
//! A run ends after [`RUN_FOR`]: the worker does one job at a time, and a
//! member can start two hundred follows at once. The next run goes on right
//! away, behind the jobs that became due meanwhile ([`Report::going_on_with`]).
//! Each follow checked is noted as such at once, so none is checked twice;
//! those still due although they were tried are carried along by ID.
//!
//! - A series: the seasons it lists with an air date after the follow's
//!   cutoff. Seasons that are available already or that the member has an
//!   open request for are left out. The cutoff moves past every new season
//!   handled, together with the request, so a season is acted on once.
//! - An artist: the release groups of the category's release types (album
//!   and EP without secondary types by default) first released after the
//!   follow's date (for a new follow the day before the 30 days that end on
//!   the day following started, `follows::artist_follow_cutoff`), read as the artist page's default view (one
//!   `MusicBrainz` search, shared through the cache). The artist's stored
//!   picture follows the newest album's cover it names. The search index
//!   trails the database by hours at most: an album entered today is
//!   found by a later daily check, still after the date cutoff. Albums the member has asked for before (whatever became
//!   of that) and albums available already are left out; the date stays,
//!   so an album announced later with an earlier date than another is
//!   still found. Albums are stored under the artist when they are
//!   requested, as on the artist page. The artist's recent albums (last
//!   30 days and announced, same types: `follows::recent_albums`) are kept
//!   for Discover's "New from your artists" (`artist_release`), which
//!   thus reads no catalog.
//! - A label: the label's own records (`catalog::label_albums`: the
//!   category's release types, no secondary types, no "Various Artists")
//!   among its newest releases, read as the label page reads them (cached
//!   a day, at most four `MusicBrainz` requests), whose release group was
//!   first released after the follow date: a reissue of an older record
//!   is not new. Albums the member has asked for before and albums
//!   available already are left out. Each is its own request under its
//!   first credited artist (as from the album page, so Lidarr adds it
//!   there), oldest first, at most the music category's weekly cap per
//!   follow, the rest noted as for studios below.
//! - A performer or studio: the scenes it lists released after the follow
//!   date, oldest first, without those the member asked for before or
//!   that are available. Each is its own request (as from the performer
//!   page), at most the private category's weekly cap per follow
//!   (`follows::split_by_cap`, counted over the follow's own requests of
//!   the last 7 days); the rest stay new for a later run or the member's
//!   own request, show as "N more new scenes this week" on the follow and
//!   notify `follow_capped` once a week. The catalog reads go to the
//!   private category's `StashDB` only, and nothing about the follow is
//!   logged or reported beyond its id.
//!
//! Each follow is its own unit: a member who lost the entitlement or was
//! suspended is skipped and keeps the cutoff (their seasons and albums
//! come once they may request again), a catalog failure fails only that
//! follow and its next check tries again: the next hourly run for an
//! artist follow never checked yet whose catalog could not be read
//! (unreachable or throttled), so a new follow does not wait a day. Every other follow
//! looked at is noted as checked, whatever came of it. The report says "checked n follows, m
//! new seasons, a new albums, s new scenes, k requests created, c scenes
//! and l albums over the weekly cap"; a run without a report is a failure.
//! Admins read it, and whom a member follows is close to a list of what
//! they like: music follows are only counted, and one that was skipped or
//! failed appears by its ID, with a code. These jobs log no name either; what
//! the HTTP client logs of a failed read is its own: the address, which has
//! the MBID, and the start of the answer.
//!
//! Requests created here carry a `request_event` with trigger `system`,
//! actor `follows.check` and the units as detail, and notify the member
//! (`follow_requested`).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use starr_core::adapters::AdapterError;
use starr_core::catalog::{
    Catalog, CatalogDetails, CatalogEntry, CatalogRef, Child, ExternalId, MediaKind, Relevance,
};
use starr_core::categories::{RoleKind, is_private};
use starr_core::follows;
use starr_core::jobs::{Expectation, ItemOutcome, JobKind, Report, ReportItem, Trigger};
use starr_core::members::{Category, MemberStatus, RequestMode};
use starr_core::requests::{self as rules, AcquisitionState, Availability, ConsumePresence};
use starr_db::artist_releases::ArtistRelease;
use starr_db::catalog::{CatalogItem, ItemKind, Provenance};
use starr_db::follows::{Cutoff, FollowRecord};
use starr_db::jobs::NewJob;
use starr_db::requests::{
    Actor, EventTrigger, NewRequest, RequestFollow, SourceTarget, TitlePresence, Unit, UnitFacts,
};
use starr_db::{Database, DbError};
use tokio::time::Instant;
use uuid::Uuid;

use crate::catalog::{CatalogOpenError, Discography, DiscographyRead};
use crate::handlers::SystemJobs;
use crate::requests::read_track_count;
use crate::{JobContext, JobError};

mod record;

pub(crate) use record::{has_work as record_has_work, record};

const CHECK: Actor<'static> = Actor {
    trigger: EventTrigger::System,
    name: JobKind::FollowsCheck.name(),
};

/// How long recorded catalog metadata is kept before it counts as stale
/// (as when a member requests).
const METADATA_TTL: TimeDelta = TimeDelta::days(30);

/// A run of `follows.check` or `follows.record` goes on in another one after
/// this long.
pub(crate) const RUN_FOR: Duration = Duration::from_secs(30);

/// Detail of a music follow that failed: the error itself quotes the address
/// it came from, and with it the MBID, which the report is not to say.
const SEE_LOG: &str = "the server log may say more";

/// Ends the summary of a run that stopped early.
const GOES_ON: &str = "; the next run goes on";

/// Payload key of [`tried_before`].
const TRIED: &str = "tried";

const CODE_NOT_ENTITLED: &str = "not_entitled";
const CODE_MEMBER_INACTIVE: &str = "member_inactive";
const CODE_CATEGORY_NOT_READY: &str = "category_not_ready";
const CODE_NO_TMDB_ID: &str = "no_tmdb_id";
const CODE_NO_TVDB_ID: &str = "no_tvdb_id";
const CODE_NO_MBID: &str = "no_mbid";
const CODE_NO_STASH_ID: &str = "no_stash_id";
const CODE_UNFOLLOWED: &str = "unfollowed";
const CODE_RETRY: &str = "retry";
const CODE_DATABASE: &str = "database";

/// What a category needs for follows: switched on, a default catalog and a
/// complete source.
pub(crate) struct Ready {
    /// Where titles are read from.
    metadata: Metadata,
    /// The adapter type of what `metadata` reads (recorded as the facts'
    /// source).
    catalog_adapter: String,
    /// Music with Deezer as its only catalog: artists are read from
    /// `MusicBrainz` by lookup and browse only
    /// (through the `MusicBrainz` service, which need not be a music
    /// catalog); labels are not followed.
    lookups_only: bool,
    /// The catalog's relevance; for music, the release types a follow
    /// asks for (default album and EP).
    relevance: Relevance,
    /// Label, performer and studio follows: automatic requests per follow
    /// and week, read anew every run.
    cap: u32,
    pub(crate) source: SourceTarget,
}

pub(crate) async fn ready(db: &Database, category: Category) -> Result<Option<Ready>, DbError> {
    // The private category takes requests only with its operator
    // statement.
    let enabled = db.list_categories().await?.into_iter().any(|c| {
        c.category == category
            && if is_private(category) {
                c.enabled_with_statement()
            } else {
                c.enabled
            }
    });
    if !enabled {
        return Ok(None);
    }
    let (Some(catalog), Some(source)) = (
        db.default_catalog(category).await?,
        db.source_target(category).await?,
    ) else {
        return Ok(None);
    };
    // The private catalog's key is used only while the service accepts it: a
    // key the check refused (write roles) stays unused, as in the private
    // area. An outage is no refusal; the checks of single follows fail then
    // and are repeated.
    if is_private(category)
        && !db
            .get_service(catalog.service_instance_id)
            .await?
            .is_some_and(|s| s.accepted())
    {
        return Ok(None);
    }
    // Only music follows filter by it; a series follow never reads it.
    let relevance = match (category, catalog.relevance()) {
        (Category::Music, Ok(Some(relevance))) => relevance,
        (Category::Music, Ok(None)) => Relevance::music_default(),
        (Category::Music, Err(err)) => {
            tracing::error!(error = %err, "the music relevance cannot be read");
            return Ok(None);
        }
        _ => Relevance::default(),
    };
    // Deezer as music's priority 1: follows read MusicBrainz all the same
    // (requests take MBIDs), the music catalog when it is one, else by
    // lookups (Deezer alone). Music needs a MusicBrainz service: without
    // one it is not ready.
    let musicbrainz = starr_adapter_musicbrainz::DESCRIPTOR.type_id;
    let deezer_first = catalog.adapter_type == starr_adapter_deezer::DESCRIPTOR.type_id;
    let (metadata, lookups_only) = if deezer_first {
        let role = db
            .list_roles(Some(Category::Music))
            .await?
            .into_iter()
            .find(|r| r.kind == RoleKind::Catalog && r.adapter_type == musicbrainz);
        if let Some(role) = role {
            (Metadata::Catalog(role.service_instance_id), false)
        } else {
            let Some(service) = db
                .list_services()
                .await?
                .into_iter()
                .find(|s| s.adapter_type == musicbrainz)
            else {
                return Ok(None);
            };
            (Metadata::Lookups(service.id), true)
        }
    } else {
        (Metadata::Catalog(catalog.service_instance_id), false)
    };
    let catalog_adapter = if deezer_first {
        musicbrainz.to_owned()
    } else {
        catalog.adapter_type
    };
    Ok(Some(Ready {
        cap: catalog
            .follow_cap_per_week
            .unwrap_or(follows::DEFAULT_CAP_PER_WEEK),
        metadata,
        catalog_adapter,
        lookups_only,
        relevance,
        source,
    }))
}

/// How one follow went.
enum Outcome {
    /// Checked; `new` seasons or albums found, `requested` of them asked
    /// for.
    Checked {
        new: usize,
        requested: usize,
    },
    Skipped {
        code: &'static str,
        detail: String,
    },
    Failed {
        code: &'static str,
        detail: String,
    },
    /// Failed because the catalog could not be read now (unreachable,
    /// overloaded or asking to slow down). An artist follow never checked
    /// yet stays due, so the next hourly run tries again; any other waits
    /// for its next daily check, as after any failure.
    Unreachable {
        code: &'static str,
        detail: String,
    },
}

#[derive(Default)]
struct Tally {
    /// When the run started: every follow it looks at is noted as checked
    /// at this time, so its next check is due a day after the run that
    /// checked it, however far into the run it came (reviewer: a later
    /// stamp would push it an hour back every day).
    started: DateTime<Utc>,
    checked: u64,
    ok: u64,
    skipped: u64,
    failed: u64,
    new_seasons: u64,
    new_albums: u64,
    new_scenes: u64,
    requests: u64,
    seasons_requested: u64,
    albums_requested: u64,
    scenes_requested: u64,
    scenes_capped: u64,
    albums_capped: u64,
    submit: bool,
    items: Vec<ReportItem>,
}

/// How the run report names a follow: member and title, or a private or a
/// music one by its id only.
fn report_target(follow: &FollowRecord) -> String {
    if is_private(follow.category) {
        format!("[adult] follow #{}", follow.id)
    } else if follow.category == Category::Music {
        format!("[music] follow #{}", follow.id)
    } else {
        format!("{}: {}", follow.member_username, follow.title)
    }
}

/// The report's line about `follow`; none for a music follow that went well.
fn report_item(
    follow: &FollowRecord,
    outcome: ItemOutcome,
    code: Option<&'static str>,
    detail: String,
) -> Option<ReportItem> {
    let detail = if is_private(follow.category) {
        "details withheld (private category)".to_owned()
    } else if follow.category == Category::Music {
        match outcome {
            ItemOutcome::Succeeded => return None,
            ItemOutcome::Skipped => detail,
            ItemOutcome::Failed => SEE_LOG.to_owned(),
        }
    } else {
        detail
    };
    Some(ReportItem {
        target: report_target(follow),
        outcome,
        code: code.map(str::to_owned),
        detail: Some(detail),
    })
}

/// What the runs this one goes on from tried and left as it was: not tried
/// again before the next scheduled run, or they would go on forever.
fn tried_before(ctx: &JobContext) -> BTreeSet<i64> {
    let ids = ctx.payload[TRIED].as_array().into_iter().flatten();
    ids.filter_map(serde_json::Value::as_i64).collect()
}

/// `report` of a run that goes on, see [`tried_before`].
fn go_on(report: Report, tried: &[i64]) -> Report {
    report.going_on_with(serde_json::json!({ TRIED: tried }).to_string())
}

pub(crate) async fn check(ctx: &JobContext, jobs: &SystemJobs) -> Result<Report, JobError> {
    let started = Utc::now();
    let until = Instant::now() + jobs.follow_runs;
    let mut categories: BTreeMap<&'static str, Option<Ready>> = BTreeMap::new();
    let mut tally = Tally {
        started,
        ..Tally::default()
    };
    // Each follow once: one left due (its catalog unreachable) waits for the
    // next scheduled run.
    let mut seen = tried_before(ctx);
    let due = async || ctx.db.due_follows(started - follows::CHECK_INTERVAL).await;
    let mut open = true;
    while open {
        // Follows started while the run goes (a member following one artist
        // after another) are checked by it too, not an hour later.
        let mut follows = due().await?;
        follows.retain(|f| !seen.contains(&f.id));
        if follows.is_empty() {
            break;
        }
        open = check_all(
            ctx,
            jobs,
            (&follows, until),
            &mut categories,
            &mut seen,
            &mut tally,
        )
        .await?;
    }
    if tally.submit {
        enqueue_submit(&ctx.db).await?;
    }
    let (tried, left): (Vec<i64>, Vec<i64>) = if open {
        Default::default()
    } else {
        let ids = due().await?.into_iter().map(|f| f.id);
        ids.partition(|id| seen.contains(id))
    };
    let report = report(tally, !left.is_empty())?;
    Ok(if left.is_empty() {
        report
    } else {
        go_on(report, &tried)
    })
}

/// Check `follows` in turn, reading each category's readiness once. False
/// when the time was up, which is after the first at the earliest.
async fn check_all(
    ctx: &JobContext,
    jobs: &SystemJobs,
    (follows, until): (&[FollowRecord], Instant),
    categories: &mut BTreeMap<&'static str, Option<Ready>>,
    seen: &mut BTreeSet<i64>,
    tally: &mut Tally,
) -> Result<bool, JobError> {
    for follow in follows {
        if ctx.cancel.is_cancelled() {
            return Err(JobError::Cancelled);
        }
        seen.insert(follow.id);
        tally.checked += 1;
        let key = follow.category.as_str();
        if !categories.contains_key(key) {
            categories.insert(key, ready(&ctx.db, follow.category).await?);
        }
        let ready = categories.get(key).and_then(Option::as_ref);
        let outcome = match check_one(ctx, jobs, follow, ready, tally).await {
            Ok(outcome) => outcome,
            // One follow's database trouble does not stop the others.
            Err(JobError::Db(err)) => {
                tracing::error!(follow = follow.id, error = %err, "follow check failed");
                Outcome::Failed {
                    code: CODE_DATABASE,
                    detail: err.to_string(),
                }
            }
            Err(other) => return Err(other),
        };
        let unit = match follow.kind {
            ItemKind::Artist | ItemKind::Label => "album",
            ItemKind::Performer | ItemKind::Studio => "scene",
            _ => "season",
        };
        let (outcome, code, detail) = match outcome {
            Outcome::Checked { new, requested } => {
                tally.ok += 1;
                (
                    ItemOutcome::Succeeded,
                    None,
                    format!("{new} new {unit}(s), {requested} requested"),
                )
            }
            Outcome::Skipped { code, detail } => {
                tally.skipped += 1;
                noted(&ctx.db, follow, tally.started).await;
                (ItemOutcome::Skipped, Some(code), detail)
            }
            Outcome::Unreachable { code, detail } => {
                tally.failed += 1;
                // A new artist follow's first check (right after following,
                // its last 30 days at stake) is tried again within the hour.
                if follow.checked_at.is_some() || follow.kind != ItemKind::Artist {
                    noted(&ctx.db, follow, tally.started).await;
                }
                (ItemOutcome::Failed, Some(code), detail)
            }
            Outcome::Failed { code, detail } => {
                tally.failed += 1;
                noted(&ctx.db, follow, tally.started).await;
                (ItemOutcome::Failed, Some(code), detail)
            }
        };
        if outcome == ItemOutcome::Failed {
            tracing::warn!(follow = follow.id, code, "a follow could not be checked");
        }
        tally
            .items
            .extend(report_item(follow, outcome, code, detail));
        if Instant::now() >= until {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The report of a run; `goes_on`: the next one does the rest.
fn report(tally: Tally, goes_on: bool) -> Result<Report, starr_core::jobs::ReportError> {
    let checked = tally.checked;
    let summary = format!(
        "checked {} follows, {} new seasons, {} new albums, {} new scenes, {} requests created, \
         {} scenes and {} albums over the weekly cap{}",
        checked,
        tally.new_seasons,
        tally.new_albums,
        tally.new_scenes,
        tally.requests,
        tally.scenes_capped,
        tally.albums_capped,
        if goes_on { GOES_ON } else { "" }
    );
    let expectation = if tally.failed == 0 {
        Expectation::Met(summary)
    } else {
        Expectation::Unmet(format!("{summary}; {} follows failed", tally.failed))
    };
    let mut report = Report::new(checked, tally.ok, tally.failed, tally.skipped, expectation)?
        .with_counter("follows_checked", checked)
        .with_counter("new_seasons", tally.new_seasons)
        .with_counter("new_albums", tally.new_albums)
        .with_counter("requests_created", tally.requests)
        .with_counter("seasons_requested", tally.seasons_requested)
        .with_counter("albums_requested", tally.albums_requested)
        .with_counter("new_scenes", tally.new_scenes)
        .with_counter("scenes_requested", tally.scenes_requested)
        .with_counter("scenes_capped", tally.scenes_capped)
        .with_counter("albums_capped", tally.albums_capped);
    for item in tally.items {
        report = report.with_item(item);
    }
    Ok(report)
}

/// Note that the run looked at `follow` without getting anywhere (skipped
/// or failed), so its next check is a day later, as for any other. Best
/// effort: the report already says what happened.
async fn noted(db: &Database, follow: &FollowRecord, now: DateTime<Utc>) {
    if let Err(err) = db
        .follow_checked(follow.id, follow.member_id, None, now)
        .await
    {
        tracing::error!(follow = follow.id, error = %err, "noting a follow check failed");
    }
    // A check that got nowhere says nothing about this week's scenes: the
    // hint of an earlier check goes (never a notification).
    if matches!(
        follow.kind,
        ItemKind::Label | ItemKind::Performer | ItemKind::Studio
    ) && let Err(err) = db.note_follow_cap(follow, 0, 0, now).await
    {
        tracing::error!(follow = follow.id, error = %err, "clearing a follow hint failed");
    }
}

async fn check_one(
    ctx: &JobContext,
    jobs: &SystemJobs,
    follow: &FollowRecord,
    ready: Option<&Ready>,
    tally: &mut Tally,
) -> Result<Outcome, JobError> {
    let (mode, ready) = match precheck(&ctx.db, follow, ready).await? {
        Ok(checked) => checked,
        Err(outcome) => return Ok(outcome),
    };
    match (follow.kind, follow.cutoff) {
        (_, Cutoff::Seasons(through)) => {
            check_series(ctx, jobs, follow, mode, ready, through, tally).await
        }
        (ItemKind::Performer | ItemKind::Studio, Cutoff::Date(known_through)) => {
            check_scenes(ctx, jobs, follow, mode, ready, known_through, tally).await
        }
        (ItemKind::Label, Cutoff::Date(known_through)) => {
            check_label(ctx, jobs, follow, mode, ready, known_through, tally).await
        }
        (_, Cutoff::Date(known_through)) => {
            check_artist(ctx, jobs, follow, mode, ready, known_through, tally).await
        }
    }
}

async fn check_series(
    ctx: &JobContext,
    jobs: &SystemJobs,
    follow: &FollowRecord,
    mode: RequestMode,
    ready: &Ready,
    seasons_through: u32,
    tally: &mut Tally,
) -> Result<Outcome, JobError> {
    let db = &ctx.db;
    let Some(tmdb_id) = follow.tmdb_id else {
        return Ok(Outcome::Failed {
            code: CODE_NO_TMDB_ID,
            detail: "the series has no TMDB ID".to_owned(),
        });
    };
    let reference = CatalogRef {
        kind: MediaKind::Series,
        id: tmdb_id.to_string(),
    };
    let details = match read_title(ctx, jobs, ready, &reference).await? {
        Ok(details) => details,
        Err(outcome) => return Ok(outcome),
    };
    let new = follows::new_seasons(details.seasons(), seasons_through);
    tally.new_seasons += new.len() as u64;
    let now = tally.started;
    let Some(&through) = new.last() else {
        db.follow_checked(follow.id, follow.member_id, Some(seasons_through), now)
            .await?;
        return Ok(Outcome::Checked {
            new: 0,
            requested: 0,
        });
    };

    // Record the series with its new seasons (catalog items to request).
    let title = db
        .upsert_catalog_item(&details, &provenance(ready), now)
        .await?;
    if title.tvdb_id.is_none() {
        return Ok(Outcome::Failed {
            code: CODE_NO_TVDB_ID,
            detail: "the series has no TVDB ID, which the source needs".to_owned(),
        });
    }
    let units = wanted_seasons(db, follow, &title, &new).await?;
    if units.is_empty() {
        db.follow_checked(follow.id, follow.member_id, Some(through), now)
            .await?;
        return Ok(Outcome::Checked {
            new: new.len(),
            requested: 0,
        });
    }
    let created = request(
        db,
        follow,
        (mode, ready),
        (title.id, Cutoff::Seasons(through)),
        &units,
        now,
    )
    .await?;
    Ok(match created {
        Ok(submit) => {
            tally.requests += 1;
            tally.seasons_requested += units.len() as u64;
            tally.submit |= submit;
            Outcome::Checked {
                new: new.len(),
                requested: units.len(),
            }
        }
        Err(outcome) => outcome,
    })
}

async fn check_artist(
    ctx: &JobContext,
    jobs: &SystemJobs,
    follow: &FollowRecord,
    mode: RequestMode,
    ready: &Ready,
    known_through: NaiveDate,
    tally: &mut Tally,
) -> Result<Outcome, JobError> {
    let db = &ctx.db;
    let Some(mbid) = follow.mb_artist else {
        return Ok(Outcome::Failed {
            code: CODE_NO_MBID,
            detail: "the artist has no MusicBrainz ID".to_owned(),
        });
    };
    let reference = CatalogRef {
        kind: MediaKind::Artist,
        id: mbid.hyphenated().to_string(),
    };
    let details = match read_title(ctx, jobs, ready, &reference).await? {
        Ok(details) => details,
        Err(outcome) => return Ok(outcome),
    };
    // The artist's picture follows their newest album (a follow recorded
    // without one gets it here).
    if let Some(poster) = details.entry.poster.as_deref()
        && follow.poster_path.as_deref() != Some(poster)
    {
        // A picture is no reason to skip the follow's albums.
        if let Err(err) = db.refresh_picture(follow.catalog_item_id, poster).await {
            tracing::warn!(error = %err, follow = follow.id, "refreshing an artist's picture failed");
        }
    }
    let now = tally.started;
    remember_recent(db, follow.catalog_item_id, &details, &ready.relevance, now).await;
    let new = follows::new_albums(details.albums(), known_through, &ready.relevance);
    // Asked for once (by the follow or by hand), never again by the follow:
    // only the others count as new (the date cutoff stays).
    let asked = db.requested_albums(follow.member_id).await?;
    let fresh: Vec<&CatalogEntry> = new
        .iter()
        .copied()
        .filter(|a| {
            uuid::Uuid::parse_str(&a.item.id)
                .is_ok_and(|release_group| !asked.contains(&release_group))
        })
        .collect();
    tally.new_albums += fresh.len() as u64;
    if fresh.is_empty() {
        db.follow_checked(follow.id, follow.member_id, None, now)
            .await?;
        return Ok(Outcome::Checked {
            new: fresh.len(),
            requested: 0,
        });
    }

    // Record the artist and the new albums under it (as a request from the
    // artist page does).
    let provenance = provenance(ready);
    let artist = db.upsert_catalog_item(&details, &provenance, now).await?;
    let albums = db
        .upsert_albums(artist.id, &fresh, &provenance, now)
        .await?;
    let units = wanted_albums(ctx, jobs, follow, artist.id, &albums).await?;
    if units.is_empty() {
        db.follow_checked(follow.id, follow.member_id, None, now)
            .await?;
        return Ok(Outcome::Checked {
            new: fresh.len(),
            requested: 0,
        });
    }
    let created = request(
        db,
        follow,
        (mode, ready),
        (artist.id, follow.cutoff),
        &units,
        now,
    )
    .await?;
    Ok(match created {
        Ok(submit) => {
            tally.requests += 1;
            tally.albums_requested += units.len() as u64;
            tally.submit |= submit;
            // One of them may be an album somebody noted as missing.
            db.recheck_album_notes(mbid, now).await?;
            Outcome::Checked {
                new: fresh.len(),
                requested: units.len(),
            }
        }
        Err(outcome) => outcome,
    })
}

async fn check_label(
    ctx: &JobContext,
    jobs: &SystemJobs,
    follow: &FollowRecord,
    mode: RequestMode,
    ready: &Ready,
    known_through: NaiveDate,
    tally: &mut Tally,
) -> Result<Outcome, JobError> {
    let db = &ctx.db;
    let Some(mbid) = follow.mb_label else {
        return Ok(Outcome::Failed {
            code: CODE_NO_MBID,
            detail: "the label has no MusicBrainz ID".to_owned(),
        });
    };
    let reference = CatalogRef {
        kind: MediaKind::Label,
        id: mbid.hyphenated().to_string(),
    };
    let details = match read_title(ctx, jobs, ready, &reference).await? {
        Ok(details) => details,
        Err(outcome) => return Ok(outcome),
    };
    let now = tally.started;
    let new = follows::new_label_albums(&ready.relevance, details.albums().cloned(), known_through);
    let wanted = unasked_albums(db, follow, &new).await?;
    tally.new_albums += wanted.len() as u64;
    let used = db
        .follow_requests_since(follow.id, now - follows::CAP_WINDOW)
        .await?;
    let room = follows::split_by_cap(wanted.len(), used, ready.cap).request;
    let mut requested = 0usize;
    let mut tried = 0usize;
    let mut stopped = None;
    for album in &wanted {
        if requested == room {
            break;
        }
        tried += 1;
        match request_album(ctx, jobs, follow, (mode, ready), album, now).await? {
            Ok(None) => {}
            Ok(Some(submit)) => {
                requested += 1;
                tally.submit |= submit;
            }
            Err(outcome) => {
                stopped = Some(outcome);
                break;
            }
        }
    }
    tally.requests += requested as u64;
    tally.albums_requested += requested as u64;
    if let Some(outcome) = stopped {
        return Ok(outcome);
    }
    let left = wanted.len() - tried;
    tally.albums_capped += left as u64;
    let over = u32::try_from(left).unwrap_or(u32::MAX);
    let week = follows::cap_week(follow.created_at, now);
    if !db
        .follow_checked(follow.id, follow.member_id, None, now)
        .await?
        || !db.note_follow_cap(follow, over, week, now).await?
    {
        return Ok(Outcome::Skipped {
            code: CODE_UNFOLLOWED,
            detail: "the member stopped following while the job ran".to_owned(),
        });
    }
    Ok(Outcome::Checked {
        new: wanted.len(),
        requested,
    })
}

/// The new albums still to ask for: asked for once (by any follow or by
/// hand), never again by the follow; available ones are not asked for
/// either. One that is there and has never been counted stays among them:
/// [`request_album`] finds out whether it is complete.
async fn unasked_albums<'a>(
    db: &Database,
    follow: &FollowRecord,
    new: &'a [CatalogEntry],
) -> Result<Vec<&'a CatalogEntry>, JobError> {
    let asked = db.requested_albums(follow.member_id).await?;
    let release_groups: Vec<Uuid> = new
        .iter()
        .filter_map(|a| Uuid::parse_str(&a.item.id).ok())
        .collect();
    let presence = db.album_presence(follow.category, &release_groups).await?;
    let counts = db.track_counts(&release_groups).await?;
    Ok(new
        .iter()
        .filter(|a| {
            Uuid::parse_str(&a.item.id).is_ok_and(|rg| {
                !asked.contains(&rg)
                    && rules::unit_availability(
                        None,
                        false,
                        presence.unit(None, Some(rg)),
                        Some(rules::album_tracks(counts.get(&rg).copied())),
                    ) != Availability::Available
            })
        })
        .collect())
}

/// Request one album of a label under its first credited artist, as from
/// the album page. `Ok(None)` when it is not asked for now (asked for or
/// available meanwhile, or its artist cannot be read); an outcome when the
/// member stopped following.
async fn request_album(
    ctx: &JobContext,
    jobs: &SystemJobs,
    follow: &FollowRecord,
    (mode, ready): (RequestMode, &Ready),
    album: &CatalogEntry,
    now: DateTime<Utc>,
) -> Result<Result<Option<bool>, Outcome>, JobError> {
    let db = &ctx.db;
    let Some(artist) = album.album.as_ref().and_then(|f| f.artist) else {
        return Ok(Ok(None));
    };
    // An artist that cannot be read now holds back only its own album: it
    // stays new and is tried again on the next check.
    let artist = match label_artist(ctx, jobs, ready, artist, now).await? {
        Ok(artist) => artist,
        Err(Outcome::Failed { code, .. } | Outcome::Unreachable { code, .. }) => {
            tracing::warn!(
                follow = follow.id,
                code,
                "the artist of a label's new album cannot be read"
            );
            return Ok(Ok(None));
        }
        Err(outcome) => return Ok(Err(outcome)),
    };
    let albums = db
        .upsert_albums(artist.id, &[album], &provenance(ready), now)
        .await?;
    let units = wanted_albums(ctx, jobs, follow, artist.id, &albums).await?;
    if units.is_empty() {
        return Ok(Ok(None));
    }
    Ok(
        match request(
            db,
            follow,
            (mode, ready),
            (artist.id, follow.cutoff),
            &units,
            now,
        )
        .await?
        {
            Ok(submit) => {
                if let Some(artist) = album.album.as_ref().and_then(|f| f.artist) {
                    db.recheck_album_notes(artist, now).await?;
                }
                Ok(Some(submit))
            }
            Err(
                outcome @ Outcome::Skipped {
                    code: CODE_UNFOLLOWED,
                    ..
                },
            ) => Err(outcome),
            Err(_) => Ok(None),
        },
    )
}

/// The artist a label's album is requested under, as recorded: the stored
/// one, or read (the artist page's default view) and recorded now. That
/// read goes through the catalog's cache and request budget like a visit
/// to the artist page; it costs a few `MusicBrainz` requests once per artist
/// Starr has not recorded yet, at most the weekly cap per label and run.
async fn label_artist(
    ctx: &JobContext,
    jobs: &SystemJobs,
    ready: &Ready,
    mbid: Uuid,
    now: DateTime<Utc>,
) -> Result<Result<CatalogItem, Outcome>, JobError> {
    if let Some(artist) = ctx
        .db
        .resolve_catalog_item(MediaKind::Artist, &[ExternalId::MbArtist(mbid)])
        .await?
    {
        return Ok(Ok(artist));
    }
    let reference = CatalogRef {
        kind: MediaKind::Artist,
        id: mbid.hyphenated().to_string(),
    };
    let details = match read_title(ctx, jobs, ready, &reference).await? {
        Ok(details) => details,
        Err(outcome) => return Ok(Err(outcome)),
    };
    Ok(Ok(ctx
        .db
        .upsert_catalog_item(&details, &provenance(ready), now)
        .await?))
}

async fn check_scenes(
    ctx: &JobContext,
    jobs: &SystemJobs,
    follow: &FollowRecord,
    mode: RequestMode,
    ready: &Ready,
    known_through: NaiveDate,
    tally: &mut Tally,
) -> Result<Outcome, JobError> {
    let db = &ctx.db;
    let Some(stash_id) = follow.stash_id else {
        return Ok(Outcome::Failed {
            code: CODE_NO_STASH_ID,
            detail: "the performer or studio has no StashDB ID".to_owned(),
        });
    };
    let reference = CatalogRef {
        kind: if follow.kind == ItemKind::Studio {
            MediaKind::Studio
        } else {
            MediaKind::Performer
        },
        id: stash_id.hyphenated().to_string(),
    };
    let details = match read_title(ctx, jobs, ready, &reference).await? {
        Ok(details) => details,
        Err(outcome) => return Ok(outcome),
    };
    let now = tally.started;
    // Asked for once (by the follow or by hand), never again by the follow;
    // available ones are not asked for either.
    let asked = db.requested_scenes(follow.member_id).await?;
    let mut wanted = Vec::new();
    for scene in follows::new_scenes(details.scenes(), known_through) {
        let Ok(uuid) = Uuid::parse_str(&scene.item.id) else {
            continue;
        };
        if !asked.contains(&uuid) && scene_wanted(db, follow, uuid).await? {
            wanted.push((uuid, scene));
        }
    }
    tally.new_scenes += wanted.len() as u64;
    let used = db
        .follow_requests_since(follow.id, now - follows::CAP_WINDOW)
        .await?;
    // Room this week: scenes requested meanwhile (by hand, or by another
    // follow of the member in this run) leave it to the next ones.
    let room = follows::split_by_cap(wanted.len(), used, ready.cap).request;
    let provenance = provenance(ready);
    let mut requested = 0usize;
    let mut tried = 0usize;
    for &(uuid, scene) in &wanted {
        if requested == room {
            break;
        }
        tried += 1;
        let item = db
            .upsert_catalog_item(&scene_details(scene, uuid), &provenance, now)
            .await?;
        let units = [Unit {
            catalog_item_id: item.id,
            season_number: None,
        }];
        match request(
            db,
            follow,
            (mode, ready),
            (item.id, follow.cutoff),
            &units,
            now,
        )
        .await?
        {
            Ok(submit) => {
                requested += 1;
                tally.submit |= submit;
            }
            Err(
                outcome @ Outcome::Skipped {
                    code: CODE_UNFOLLOWED,
                    ..
                },
            ) => {
                tally.requests += requested as u64;
                tally.scenes_requested += requested as u64;
                return Ok(outcome);
            }
            // Asked for or available meanwhile: no longer wanted.
            Err(_) => {}
        }
    }
    let left = wanted.len() - tried;
    tally.requests += requested as u64;
    tally.scenes_requested += requested as u64;
    tally.scenes_capped += left as u64;
    let over = u32::try_from(left).unwrap_or(u32::MAX);
    let week = follows::cap_week(follow.created_at, now);
    if !db
        .follow_checked(follow.id, follow.member_id, None, now)
        .await?
        || !db.note_follow_cap(follow, over, week, now).await?
    {
        return Ok(Outcome::Skipped {
            code: CODE_UNFOLLOWED,
            detail: "the member stopped following while the job ran".to_owned(),
        });
    }
    Ok(Outcome::Checked {
        new: wanted.len(),
        requested,
    })
}

/// Whether the member wants scene `uuid`: not theirs, not available. A
/// scene nobody recorded yet is wanted.
async fn scene_wanted(db: &Database, follow: &FollowRecord, uuid: Uuid) -> Result<bool, DbError> {
    let Some(item) = db
        .resolve_catalog_item(MediaKind::Scene, &[ExternalId::StashScene(uuid)])
        .await?
    else {
        return Ok(true);
    };
    Ok(db
        .unit_facts(item.id, follow.member_id)
        .await?
        .first()
        .is_none_or(|f| wanted(f, &TitlePresence::NoService)))
}

/// Where a follow check reads titles from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Metadata {
    /// The catalog of this service instance (the category's default, or
    /// music's `MusicBrainz` when Deezer is priority 1).
    Catalog(i64),
    /// `MusicBrainz` by lookups through the `MusicBrainz` service named.
    Lookups(i64),
}

impl Metadata {
    fn instance(self) -> i64 {
        match self {
            Self::Catalog(id) | Self::Lookups(id) => id,
        }
    }
}

/// A scene from a performer's or studio's list as catalog details to
/// record (the list carries every field a scene page shows).
fn scene_details(scene: &CatalogEntry, uuid: Uuid) -> CatalogDetails {
    CatalogDetails {
        entry: scene.clone(),
        external_ids: vec![ExternalId::StashScene(uuid)],
        genres: Vec::new(),
        trailer: None,
        certifications: Vec::new(),
        watch_offers: Vec::new(),
        children: Vec::new(),
        facts: starr_core::catalog::TitleFacts::default(),
    }
}

/// Keep artist `artist_id`'s recent albums in `details`
/// ([`follows::recent_albums`] on `now`'s day) for Discover's "New from
/// your artists", replacing what an earlier read kept. `details` come
/// from `MusicBrainz` (never Deezer). Best effort: a failure is logged and
/// the next read tries again. Whether they were kept.
pub(crate) async fn remember_recent(
    db: &Database,
    artist_id: i64,
    details: &CatalogDetails,
    relevance: &Relevance,
    now: DateTime<Utc>,
) -> bool {
    let today = now.date_naive();
    let releases: Vec<ArtistRelease> = follows::recent_albums(details.albums(), today, relevance)
        .into_iter()
        .filter_map(|album| {
            let facts = album.album.as_ref()?;
            Some(ArtistRelease {
                release_group: Uuid::parse_str(&album.item.id).ok()?,
                title: album.title.clone(),
                release_date: album.release_date?,
                poster: album.poster.clone(),
                artist_credit: facts.artist_credit.clone(),
                primary_type: facts.primary_type,
                secondary_types: facts.secondary_types.clone(),
                date_precision: facts.date_precision,
            })
        })
        .collect();
    match db
        .store_artist_releases(artist_id, &releases, follows::recent_since(today), now)
        .await
    {
        Ok(()) => true,
        Err(err) => {
            tracing::warn!(error = %err, artist = artist_id, "keeping an artist's recent albums failed");
            false
        }
    }
}

fn provenance(ready: &Ready) -> Provenance<'_> {
    let now = Utc::now();
    Provenance {
        adapter_type: &ready.catalog_adapter,
        instance_id: ready.metadata.instance(),
        fetched_at: now,
        expires_at: now + METADATA_TTL,
    }
}

/// Request `units` of title `title_id` for the follow's member, noting the
/// follow as checked at `now` with `cutoff`. Whether `requests.submit` has
/// work, or why nothing was created.
async fn request(
    db: &Database,
    follow: &FollowRecord,
    (mode, ready): (RequestMode, &Ready),
    (title_id, cutoff): (i64, Cutoff),
    units: &[Unit],
    now: DateTime<Utc>,
) -> Result<Result<bool, Outcome>, DbError> {
    let created = db
        .create_request(
            &NewRequest {
                member_id: follow.member_id,
                catalog_item_id: title_id,
                follow: RequestFollow::Found {
                    follow_id: follow.id,
                    cutoff,
                },
                units,
                mode,
                source: &ready.source,
            },
            CHECK,
            now,
        )
        .await;
    match created {
        Ok(created) => Ok(Ok(created.submit)),
        Err(DbError::FollowEnded) => Ok(Err(Outcome::Skipped {
            code: CODE_UNFOLLOWED,
            detail: "the member stopped following while the job ran".to_owned(),
        })),
        // The member asked for one of them meanwhile, or one became
        // available: the next check works out again which are still
        // wanted.
        Err(DbError::RequestOpen | DbError::AlreadyAvailable) => Ok(Err(Outcome::Skipped {
            code: CODE_RETRY,
            detail: "something new was requested or became available while the job ran; \
                     the next check asks for the rest"
                .to_owned(),
        })),
        Err(err) => Err(err),
    }
}

/// Whether the follow can be checked: an active, entitled member and a
/// ready category. Returns the member's request mode and the category, or
/// why not.
async fn precheck<'a>(
    db: &Database,
    follow: &FollowRecord,
    ready: Option<&'a Ready>,
) -> Result<Result<(RequestMode, &'a Ready), Outcome>, DbError> {
    if follow.member_status != MemberStatus::Active {
        return Ok(Err(Outcome::Skipped {
            code: CODE_MEMBER_INACTIVE,
            detail: format!("the member is {}", follow.member_status.as_str()),
        }));
    }
    let Some(mode) = request_mode(db, follow).await? else {
        return Ok(Err(Outcome::Skipped {
            code: CODE_NOT_ENTITLED,
            detail: format!(
                "the member may no longer request {}",
                follow.category.as_str()
            ),
        }));
    };
    let Some(ready) = ready else {
        return Ok(Err(Outcome::Skipped {
            code: CODE_CATEGORY_NOT_READY,
            detail: format!(
                "{} is switched off or lacks a catalog or source (music: or MusicBrainz)",
                follow.category.as_str()
            ),
        }));
    };
    Ok(Ok((mode, ready)))
}

/// The series or artist as the category's default catalog lists it now,
/// or why it could not be read.
async fn read_title(
    ctx: &JobContext,
    jobs: &SystemJobs,
    ready: &Ready,
    reference: &CatalogRef,
) -> Result<Result<CatalogDetails, Outcome>, JobError> {
    if ready.lookups_only && reference.kind == MediaKind::Label {
        return Ok(Err(Outcome::Skipped {
            code: CODE_CATEGORY_NOT_READY,
            detail: "labels are MusicBrainz's: music runs on Deezer alone".to_owned(),
        }));
    }
    let catalog = match jobs.catalog(&ctx.db, ready.metadata.instance()).await {
        Ok(catalog) => catalog,
        Err(CatalogOpenError::Db(err)) => return Err(err.into()),
        Err(CatalogOpenError::Unavailable { code, detail }) => {
            // About the service, not the title: the report of a music
            // follow leaves it out.
            tracing::warn!(code, detail, "the catalog for follows cannot be opened");
            return Ok(Err(Outcome::Unreachable { code, detail }));
        }
        Err(other) => {
            tracing::warn!(error = %other, "the catalog for follows cannot be opened");
            return Ok(Err(Outcome::Failed {
                code: CODE_CATEGORY_NOT_READY,
                detail: other.to_string(),
            }));
        }
    };
    // Recorded movies and series follow the instance's content language.
    let language = ctx.db.content_language_for(reference.kind).await?;
    // An artist: only the albums of the category's release types, the
    // artist page's default view (and its cache entry).
    let read = async {
        if reference.kind == MediaKind::Artist && ready.lookups_only {
            // Lookups and browse only: the whole discography, then the
            // albums the relevance admits.
            catalog
                .artist(
                    reference,
                    Discography::All,
                    DiscographyRead::FreshOnly,
                    language,
                )
                .await
                .map(|details| admitted_albums(details, &ready.relevance))
        } else if reference.kind == MediaKind::Artist {
            catalog
                .artist(
                    reference,
                    Discography::Relevant(&ready.relevance),
                    DiscographyRead::FreshOnly,
                    language,
                )
                .await
        } else {
            catalog.details(reference, language).await
        }
    };
    let details = tokio::select! {
        result = read => result,
        () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
    };
    Ok(details.map_err(|err| {
        let (code, detail) = (err.code(), err.to_string());
        match err {
            AdapterError::Transient(_) | AdapterError::Throttled { .. } => {
                Outcome::Unreachable { code, detail }
            }
            _ => Outcome::Failed { code, detail },
        }
    }))
}

/// `details` with only the albums `relevance` admits (its release types),
/// as the default view lists them.
fn admitted_albums(mut details: CatalogDetails, relevance: &Relevance) -> CatalogDetails {
    details.children.retain(|child| match child {
        Child::Album(album) => {
            let (primary, secondary) = album.album.as_ref().map_or((None, &[][..]), |a| {
                (a.primary_type, a.secondary_types.as_slice())
            });
            relevance.admits_album(primary, secondary)
        }
        Child::Season(_) | Child::Scene(_) => true,
    });
    details
}

/// Whether the member wants unit `f`: not asked for by them, not available.
fn wanted(f: &UnitFacts, presence: &starr_db::requests::TitlePresence) -> bool {
    !f.mine
        && rules::unit_availability(
            f.acquisition,
            f.open_requests,
            presence.unit(f.season_number, f.release_group),
            f.expected_episodes,
        ) != Availability::Available
}

/// Whether the number of tracks decides if the member wants album `f`: not
/// if they asked for it, or if it counts as available whatever is there.
fn wanted_once_counted(f: &UnitFacts) -> bool {
    !f.mine && f.acquisition != Some(AcquisitionState::Available)
}

/// The units of the `new` seasons of `title` to request for the member:
/// without those available already or with an open request of theirs.
async fn wanted_seasons(
    db: &Database,
    follow: &FollowRecord,
    title: &CatalogItem,
    new: &[u32],
) -> Result<Vec<Unit>, DbError> {
    let presence = db
        .title_presence(
            follow.category,
            ItemKind::Series,
            title.tmdb_id,
            title.tvdb_id,
            title.imdb_id.as_deref(),
        )
        .await?;
    let facts = db.unit_facts(title.id, follow.member_id).await?;
    Ok(facts
        .iter()
        .filter(|f| f.season_number.is_some_and(|n| new.contains(&n)))
        .filter(|f| wanted(f, &presence))
        .map(|f| Unit {
            catalog_item_id: f.catalog_item_id,
            season_number: f.season_number,
        })
        .collect())
}

/// The units of `albums` (stored under artist `artist_id`, or under the
/// artist they were first requested through) to request for the member:
/// without those available already or with an open request of theirs. Of an
/// album that is there and has no stored track count (the lists follows go
/// by never have one), `MusicBrainz` is asked how many tracks it has; while
/// it does not say, the album may be complete and is not asked for: it
/// stays new, and the next check tries again.
async fn wanted_albums(
    ctx: &JobContext,
    jobs: &SystemJobs,
    follow: &FollowRecord,
    artist_id: i64,
    albums: &[CatalogItem],
) -> Result<Vec<Unit>, JobError> {
    let db = &ctx.db;
    let ids: BTreeSet<i64> = albums.iter().map(|a| a.id).collect();
    let parents: BTreeSet<i64> = albums
        .iter()
        .map(|a| a.parent_id.unwrap_or(artist_id))
        .collect();
    let mut facts = Vec::new();
    for parent in parents {
        facts.extend(
            db.unit_facts(parent, follow.member_id)
                .await?
                .into_iter()
                .filter(|f| ids.contains(&f.catalog_item_id)),
        );
    }
    let release_groups: Vec<uuid::Uuid> = facts.iter().filter_map(|f| f.release_group).collect();
    let presence = db.album_presence(follow.category, &release_groups).await?;
    for fact in &mut facts {
        let there = presence.unit(None, fact.release_group);
        let Some(album) = fact.release_group else {
            continue;
        };
        if fact.expected_episodes.is_some_and(|tracks| tracks > 0)
            || !matches!(there, ConsumePresence::Present { episodes } if episodes > 0)
            || !wanted_once_counted(fact)
        {
            continue;
        }
        let read = tokio::select! {
            count = read_track_count(ctx, jobs.openers(), album) => count,
            () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
        };
        match read {
            Ok(Some(tracks)) if tracks > 0 => {
                db.record_track_count(album, tracks).await?;
                fact.expected_episodes = Some(tracks);
            }
            Ok(_) => {
                tracing::warn!(
                    follow = follow.id,
                    "MusicBrainz counts no tracks of a new album of which some are there"
                );
                fact.expected_episodes = None;
            }
            Err(reason) => {
                tracing::warn!(
                    follow = follow.id,
                    reason,
                    "the track count of a new album that is there could not be read"
                );
                fact.expected_episodes = None;
            }
        }
    }
    Ok(facts
        .iter()
        .filter(|f| wanted(f, &presence))
        .map(|f| Unit {
            catalog_item_id: f.catalog_item_id,
            season_number: None,
        })
        .collect())
}

/// The member's request mode in the follow's category, if still entitled.
async fn request_mode(
    db: &Database,
    follow: &FollowRecord,
) -> Result<Option<RequestMode>, DbError> {
    Ok(db
        .entitlements(follow.member_id)
        .await?
        .into_iter()
        .find(|e| e.category == follow.category && e.enabled)
        .map(|e| e.request_mode))
}

/// Enqueue `requests.submit` for what was approved right away
/// (deduplicated with a pending one).
pub(crate) async fn enqueue_submit(db: &Database) -> Result<(), DbError> {
    let now = Utc::now();
    let kind = JobKind::RequestsSubmit;
    let key = kind.unique_key();
    db.enqueue_job(
        &NewJob {
            kind: kind.name(),
            payload: "{}",
            unique_key: Some(&key),
            trigger: Trigger::Schedule,
            run_after: now,
            max_attempts: kind.spec().max_attempts,
        },
        now,
    )
    .await?;
    Ok(())
}
