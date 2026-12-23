//! `mixes.build`: makes members' mixes of what they heard (`starr_mix`) and
//! stores them. Writing them to the music server is another job
//! (`crate::playlists`), so a server that is down delays only that.
//!
//! The scheduled run only looks whose mixes are due and queues one run for
//! each of them, so trouble with one member is nobody else's. The queue holds
//! the member's number; logs and reports name neither a member nor a title.

use std::collections::HashMap;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use starr_core::jobs::{Expectation, JobKind, Report, Trigger};
use starr_core::libraries::entitled;
use starr_core::listening::TimeZone;
use starr_core::members::{Category, MemberStatus};
use starr_db::jobs::NewJob;
use starr_db::mixes::{Built, MixAccount, NewEdition, StoredEdition};
use starr_db::{Database, DbError};
use starr_mix::{
    About, ENGINE_VERSION, Edition, Editions, Family, History, Library, MIN_TRACKS, NoLead,
    Outcome, Play, Reason, Slot, Withdrawn, build,
};

use crate::{JobContext, JobError, adapters, playlists, tracks};

/// When to look again at a member who cannot have mixes at the moment.
const LOOK_AGAIN: TimeDelta = TimeDelta::hours(6);

/// When to look again while the tracks of the server are not known yet.
const WAIT_FOR_TRACKS: TimeDelta = TimeDelta::minutes(15);

/// A track of a stored mix.
#[derive(Clone, Copy, Serialize, Deserialize)]
struct StoredPick {
    track: i64,
    reason: Reason,
}

/// Why there is no mix, as stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shortage {
    /// The member has not heard enough of what the library has.
    Heard { plays: usize, artists: usize },
    /// Too few tracks fit this mix.
    Tracks {
        found: usize,
        needed: usize,
        /// Of "Around an artist": no artist can lead it. Beside the figures,
        /// so that a release without it still reads them.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "known"
        )]
        no_lead: Option<NoLead>,
    },
}

/// `None` for a cause only a newer release knows: the figures still hold.
fn known<'de, D: serde::Deserializer<'de>>(cause: D) -> Result<Option<NoLead>, D::Error> {
    let cause = serde_json::Value::deserialize(cause)?;
    Ok(serde_json::from_value(cause).ok())
}

impl From<Withdrawn> for Shortage {
    fn from(why: Withdrawn) -> Self {
        match why {
            Withdrawn::TooLittleHeard { plays, artists } => Self::Heard { plays, artists },
            Withdrawn::TooFewTracks { found, needed } => Self::Tracks {
                found,
                needed,
                no_lead: None,
            },
            Withdrawn::NoLead(why) => Self::Tracks {
                found: 0,
                needed: MIN_TRACKS,
                no_lead: Some(why),
            },
        }
    }
}

/// What the stored mix is about; `None` if this release cannot read it.
#[must_use]
pub fn about(edition: &StoredEdition) -> Option<About> {
    serde_json::from_str(&edition.about).ok()
}

/// The stored mix's `track.id`s, in order; `None` if this release cannot
/// read it.
#[must_use]
pub fn track_ids(edition: &StoredEdition) -> Option<Vec<i64>> {
    Some(picks(edition)?.into_iter().map(|(id, _)| id).collect())
}

/// The stored mix's `track.id`s, in order, each with why it is there: `None`
/// for a reason only a newer release knows, which is no obstacle. `None` if
/// this release cannot read the mix at all.
#[must_use]
pub fn picks(edition: &StoredEdition) -> Option<Vec<(i64, Option<Reason>)>> {
    #[derive(Deserialize)]
    struct Read {
        track: i64,
        #[serde(default)]
        reason: serde_json::Value,
    }
    let picks: Vec<Read> = serde_json::from_str(&edition.tracks).ok()?;
    let read = |pick: Read| (pick.track, serde_json::from_value(pick.reason).ok());
    Some(picks.into_iter().map(read).collect())
}

/// Queue `mixes.build` for one member.
pub async fn enqueue(db: &Database, member_id: i64, trigger: Trigger) -> Result<(), DbError> {
    let now = Utc::now();
    let kind = JobKind::MixesBuild;
    let key = format!("{}:{member_id}", kind.unique_key());
    let payload = serde_json::json!({ "memberId": member_id }).to_string();
    db.enqueue_job(
        &NewJob {
            kind: kind.name(),
            payload: &payload,
            unique_key: Some(&key),
            trigger,
            run_after: now,
            max_attempts: kind.spec().max_attempts,
        },
        now,
    )
    .await?;
    Ok(())
}

/// Whether the member may have music at the moment: neither suspended nor
/// being deleted, entitled to it, and the category is on.
pub async fn may_have_music(db: &Database, member_id: i64) -> Result<bool, DbError> {
    let active = db
        .get_member(member_id)
        .await?
        .is_some_and(|member| member.status == MemberStatus::Active);
    if !active || !db.category_state(Category::Music).await?.enabled {
        return Ok(false);
    }
    let entitlements = db.entitlements(member_id).await?;
    Ok(entitled(&entitlements, &[Category::Music], Category::Music))
}

/// The member's accounts on music servers Starr can keep playlists in and
/// knows the tracks of. Whether the member may have music is not asked.
pub async fn accounts(db: &Database, member_id: i64) -> Result<Vec<MixAccount>, DbError> {
    let mut accounts = db.mix_accounts(member_id).await?;
    if !accounts.is_empty() {
        let able = services(db).await?;
        accounts.retain(|account| able.contains(&account.service_id));
    }
    Ok(accounts)
}

/// The music servers members can have mixes on.
pub async fn services(db: &Database) -> Result<Vec<i64>, DbError> {
    let mut able = Vec::new();
    for id in tracks::services(db).await? {
        if let Some(service) = db.get_service(id).await?
            && adapters::has_playlists(&service.adapter_type)
        {
            able.push(id);
        }
    }
    Ok(able)
}

/// What became of the mixes that were due.
#[derive(Debug, Default)]
struct Counts {
    built: u64,
    unchanged: u64,
    withdrawn: u64,
}

pub(crate) async fn run(ctx: &JobContext, now: DateTime<Utc>) -> Result<Report, JobError> {
    let Some(member) = ctx.payload.get("memberId") else {
        let due = ctx.db.members_with_due_mixes(now).await?;
        for member in &due {
            enqueue(&ctx.db, *member, Trigger::Schedule).await?;
        }
        let due = due.len() as u64;
        let queued = Expectation::Met(format!("{due} member(s) queued"));
        return Ok(Report::new(due, due, 0, 0, queued)?);
    };
    let member = member
        .as_i64()
        .ok_or_else(|| JobError::Failed("memberId must be an integer".to_owned()))?;
    let counts = build_for(ctx, member, now).await?;
    if counts.built + counts.withdrawn > 0 {
        playlists::enqueue(&ctx.db, Trigger::Schedule).await?;
    }
    let total = counts.built + counts.unchanged + counts.withdrawn;
    let expectation = if total == 0 {
        Expectation::NotApplicable
    } else {
        Expectation::Met(format!("{} mix(es) built", counts.built))
    };
    Ok(Report::new(total, total, 0, 0, expectation)?
        .with_counter("mixes_built", counts.built)
        .with_counter("mixes_unchanged", counts.unchanged)
        .with_counter("mixes_withdrawn", counts.withdrawn))
}

async fn build_for(ctx: &JobContext, member: i64, now: DateTime<Utc>) -> Result<Counts, JobError> {
    let db = &ctx.db;
    let mut counts = Counts::default();
    let Some(setting) = db.mix_setting(member).await? else {
        return Ok(counts);
    };
    let Some(zone) = TimeZone::parse(&setting.time_zone) else {
        return Err(JobError::Failed("a stored time zone is unknown".to_owned()));
    };
    let accounts = if may_have_music(db, member).await? {
        accounts(db, member).await?
    } else {
        Vec::new()
    };
    let mut next: Option<DateTime<Utc>> = None;
    let mut earlier = |at| next = Some(next.map_or(at, |next| at.min(next)));
    for account in &accounts {
        if ctx.cancel.is_cancelled() {
            return Err(JobError::Cancelled);
        }
        // Until all songs were looked for, a mix would be made of the few
        // that were found.
        if !db.track_listing(account.service_id).await?.matched {
            earlier(now + WAIT_FOR_TRACKS);
            continue;
        }
        // Songs heard for the first time, as after an import.
        if tracks::match_new_songs(db, account.service_id, &ctx.cancel).await? {
            db.rebuild_short_mixes(account.service_id, now).await?;
        }
        earlier(build_in(db, member, account, &zone, now, &mut counts).await?);
    }
    let next = next.unwrap_or(now + LOOK_AGAIN);
    db.build_mixes_after(member, now, next).await?;
    Ok(counts)
}

/// A stored edition as the engine reads it; `None`, with a warning, if a
/// newer release that knows more made it: as if it were not there.
fn readable(edition: &StoredEdition) -> Option<Edition> {
    let (Some(about), Some(tracks)) = (about(edition), track_ids(edition)) else {
        tracing::warn!("a stored mix cannot be read and is left out");
        return None;
    };
    Some(Edition {
        built_at: edition.built_at.timestamp(),
        about,
        tracks,
    })
}

/// A mix that is due, with what was made earlier.
struct Due {
    family: Family,
    current: Option<Edition>,
    earlier: Vec<Edition>,
}

/// Build what is due in one account, and say when something is due again.
async fn build_in(
    db: &Database,
    member: i64,
    account: &MixAccount,
    zone: &TimeZone,
    now: DateTime<Utc>,
    counts: &mut Counts,
) -> Result<DateTime<Utc>, JobError> {
    let at = now.timestamp();
    let mut next = i64::MAX;
    let mut due = Vec::new();
    // "Your mixes" share the member's corners out by what each one holds;
    // a slot the member let go keeps the corner of its last edition.
    let mut corners: Vec<Edition> = Vec::new();
    let mut closed: Vec<Slot> = Vec::new();
    for family in Family::ALL {
        let Some(mix) = due_mix(db, member, family, account).await? else {
            if let Family::YourMix(slot) = family {
                closed.push(slot);
                let last = db.last_mix_edition(member, family.as_str(), account.service_id);
                corners.extend(last.await?.as_ref().and_then(readable));
            }
            continue;
        };
        if let (Family::YourMix(_), Some(current)) = (family, &mix.current) {
            corners.push(current.clone());
        }
        let current = mix.current.as_ref().map(|current| current.built_at);
        match current.map(|built_at| family.renewed_at(zone, built_at)) {
            Some(renewed) if renewed > at => next = next.min(renewed),
            _ => {
                next = next.min(family.renewed_at(zone, at));
                due.push(mix);
            }
        }
    }
    let next = DateTime::from_timestamp(next, 0).unwrap_or(now + LOOK_AGAIN);
    if due.is_empty() {
        return Ok(next);
    }

    let tracks = db.mix_tracks(account.service_id).await?;
    let plays = db.track_plays(member, account.service_id).await?;
    let zone = zone.clone();
    // Seconds of work for a large library: off the threads that serve.
    let outcomes = tokio::task::spawn_blocking(move || {
        let library = Library::new(tracks.iter().map(|track| (track.id, &track.song))).with_genres(
            tracks
                .iter()
                .map(|track| (track.id, track.genres.as_slice())),
        );
        drop(tracks);
        let plays = plays.into_iter().map(|play| Play {
            at: play.at,
            track: play.track,
            streamed_ms: play.streamed_ms,
        });
        let history = History::new(&library, &zone, plays);
        due.into_iter()
            .map(|mix| {
                let (seed, _) = uuid::Uuid::new_v4().as_u64_pair();
                let editions = Editions {
                    current: mix.current.as_ref(),
                    earlier: &mix.earlier,
                    beside: if matches!(mix.family, Family::YourMix(_)) {
                        &corners
                    } else {
                        &[]
                    },
                    closed: &closed,
                };
                let outcome = build(&history, mix.family, editions, at, seed);
                (mix.family, seed, outcome)
            })
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|_| JobError::Failed("building mixes stopped unexpectedly".to_owned()))?;

    for (family, seed, outcome) in outcomes {
        store(db, member, account, family, seed, outcome, now, counts).await?;
    }
    Ok(next)
}

/// Keep what became of a mix.
#[allow(clippy::too_many_arguments)] // what there is to say about one outcome
async fn store(
    db: &Database,
    member: i64,
    account: &MixAccount,
    family: Family,
    seed: u64,
    outcome: Outcome,
    now: DateTime<Utc>,
    counts: &mut Counts,
) -> Result<(), DbError> {
    let stored = match outcome {
        Outcome::Leave(_) => {
            counts.unchanged += 1;
            return Ok(());
        }
        Outcome::Withdraw(why) => {
            let why = serde_json::to_string(&Shortage::from(why))?;
            counts.withdrawn += 1;
            db.store_mix(
                member,
                family.as_str(),
                account,
                Built::Withdrawn(&why),
                now,
            )
            .await?
        }
        Outcome::Build(mix) => {
            let picks: Vec<StoredPick> = mix
                .tracks
                .iter()
                .map(|pick| StoredPick {
                    track: pick.track,
                    reason: pick.reason,
                })
                .collect();
            let edition = NewEdition {
                // The same 64 bits: SQLite knows no unsigned ones.
                seed: seed.cast_signed(),
                engine_version: ENGINE_VERSION,
                about: &serde_json::to_string(&mix.about)?,
                tracks: &serde_json::to_string(&picks)?,
                keep_earlier: family.keeps_earlier(),
            };
            counts.built += 1;
            db.store_mix(
                member,
                family.as_str(),
                account,
                Built::Edition(edition),
                now,
            )
            .await?
        }
    };
    if !stored {
        tracing::debug!("a mix was turned off while it was built");
    }
    Ok(())
}

/// The member's mix in this account; `None` while it is off.
async fn due_mix(
    db: &Database,
    member: i64,
    family: Family,
    account: &MixAccount,
) -> Result<Option<Due>, DbError> {
    let Some((stored, current)) = db.mix_editions(member, family.as_str(), account).await? else {
        return Ok(None);
    };
    let mut editions: HashMap<i64, Edition> = HashMap::with_capacity(stored.len());
    for edition in stored {
        if let Some(readable) = readable(&edition) {
            editions.insert(edition.id, readable);
        }
    }
    let current = current.and_then(|id| editions.remove(&id));
    let mut earlier: Vec<Edition> = editions.into_values().collect();
    earlier.sort_by_key(|edition| edition.built_at);
    Ok(Some(Due {
        family,
        current,
        earlier,
    }))
}
