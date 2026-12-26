//! `mixes.build`: makes members' mixes of what they heard (`starr_mix`) and
//! stores them. Writing them to the music server is another job
//! (`crate::playlists`), so a server that is down delays only that.
//!
//! The scheduled run only looks whose mixes are due and queues one run for
//! each of them, so trouble with one member is nobody else's. The queue holds
//! the member's number; logs and reports name neither a member nor a title.
//!
//! Building is choosing the tracks and then ordering them by how they sound:
//! only the chosen ones' sounds are read, for those of a large library take
//! about a hundred megabytes. Only a mix for an occasion needs to know how all
//! of them sound, each boiled down to four numbers as it is read
//! ([`occasions`]): that is done when one is to be built, once for all three.
//!
//! What a member says about artists counts here (`starr_db::mix_statements`):
//! for every mix that is built, and for the current ones at once ([`settle`]).

pub(crate) mod occasions;
mod settle;

use std::collections::HashMap;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use starr_audio::read_vector;
use starr_core::jobs::{Expectation, JobKind, Report, Trigger};
use starr_core::libraries::entitled;
use starr_core::listening::TimeZone;
use starr_core::members::{Category, MemberStatus};
use starr_db::jobs::NewJob;
use starr_db::mix_statements::StatementKind;
use starr_db::mixes::{Built, MixAccount, MixTrack, NewEdition, StoredEdition};
use starr_db::{Database, DbError};
use starr_mix::{
    About, Artist, ArtistKey, ENGINE_VERSION, Edition, Editions, Family, History, Kept, Library,
    MIN_PLAYS, MIN_TRACKS, Mix, NoLead, Outcome, Phase, Play, Reason, Slot, Withdrawn, build,
    left_of,
};

use crate::audio_analysis::ANALYSER;
use crate::{JobContext, JobError, adapters, playlists, tracks};
use settle::settle;

/// When to look again at a member who cannot have mixes at the moment.
const LOOK_AGAIN: TimeDelta = TimeDelta::hours(6);

/// When to look again while the tracks of the server are not known yet.
const WAIT_FOR_TRACKS: TimeDelta = TimeDelta::minutes(15);

/// A track of a stored mix.
#[derive(Serialize)]
struct StoredPick {
    track: i64,
    reason: Reason,
    /// Everyone credited on it, as the mix told artists apart.
    artists: Vec<Artist>,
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
    /// Too few of the library's songs are measured for a mix for an occasion.
    Measured { found: usize, needed: usize },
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
            Withdrawn::TooLittleMeasured(why) => Self::Measured {
                found: why.measured,
                needed: why.needed(),
            },
        }
    }
}

/// Why nothing takes the place of a mix that what the member said emptied.
impl From<Kept> for Shortage {
    fn from(why: Kept) -> Self {
        match why {
            Kept::TooLittleMeasured(why) => Withdrawn::TooLittleMeasured(why).into(),
            Kept::TooFewTracks { found, needed } => {
                Withdrawn::TooFewTracks { found, needed }.into()
            }
            Kept::Current | Kept::NothingNew => Withdrawn::TooFewTracks {
                found: 0,
                needed: MIN_TRACKS,
            }
            .into(),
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

/// Whom the tracks of a stored mix are by, as the mixes of that service tell
/// artists apart. An edition of an earlier release does not say so: it is
/// worked out from the service's tracks, which takes a moment.
pub async fn artists(
    db: &Database,
    service_id: i64,
    edition: &StoredEdition,
) -> Result<HashMap<i64, Vec<Artist>>, JobError> {
    #[derive(Deserialize)]
    struct Read {
        track: i64,
        artists: Option<Vec<Artist>>,
    }
    let picks: Vec<Read> = serde_json::from_str(&edition.tracks).unwrap_or_default();
    if picks.iter().all(|pick| pick.artists.is_some()) {
        let known = |pick: Read| (pick.track, pick.artists.unwrap_or_default());
        return Ok(picks.into_iter().map(known).collect());
    }
    let tracks = db.mix_tracks(service_id).await?;
    tokio::task::spawn_blocking(move || {
        let library = library(&tracks);
        let known = |pick: Read| (pick.track, library.credited(pick.track));
        picks.into_iter().map(known).collect()
    })
    .await
    .map_err(|_| stopped())
}

fn library(tracks: &[MixTrack]) -> Library {
    Library::new(tracks.iter().map(|track| (track.id, &track.song))).with_genres(
        tracks
            .iter()
            .map(|track| (track.id, track.genres.as_slice())),
    )
}

fn stopped() -> JobError {
    JobError::Failed("building mixes stopped unexpectedly".to_owned())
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

impl Counts {
    const fn count(&mut self, change: &Change) {
        if matches!(change, Change::Withdrawn(_) | Change::Emptied(..)) {
            self.withdrawn += 1;
        } else {
            self.built += 1;
        }
    }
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

/// So often a run starts over because the member said something meanwhile;
/// after that the scheduled one goes on.
const PASSES: u32 = 3;

async fn build_for(ctx: &JobContext, member: i64, now: DateTime<Utc>) -> Result<Counts, JobError> {
    let db = &ctx.db;
    let mut counts = Counts::default();
    if db.mix_setting(member).await?.is_none() {
        return Ok(counts);
    }
    let accounts = if may_have_music(db, member).await? {
        accounts(db, member).await?
    } else {
        Vec::new()
    };
    let mut waiting = false;
    let mut ready = Vec::new();
    for account in accounts {
        if ctx.cancel.is_cancelled() {
            return Err(JobError::Cancelled);
        }
        // Until all songs were looked for, a mix would be made of the few
        // that were found.
        if !db.track_listing(account.service_id).await?.matched {
            waiting = true;
            continue;
        }
        // Songs heard for the first time, as after an import.
        if tracks::match_new_songs(db, account.service_id, &ctx.cancel).await? {
            db.rebuild_short_mixes(account.service_id, &Family::ALL.map(Family::as_str), now)
                .await?;
        }
        ready.push(account);
    }
    for _ in 0..PASSES {
        // Before anything the mixes are made of: what changes from here on
        // asks for another look.
        let Some(setting) = db.mix_setting(member).await? else {
            break;
        };
        let Some(zone) = TimeZone::parse(&setting.time_zone) else {
            return Err(JobError::Failed("a stored time zone is unknown".to_owned()));
        };
        let mut next = waiting.then(|| now + WAIT_FOR_TRACKS);
        for account in &ready {
            if ctx.cancel.is_cancelled() {
                return Err(JobError::Cancelled);
            }
            let at = build_in(db, member, account, &zone, now, &mut counts).await?;
            next = Some(next.map_or(at, |next| at.min(next)));
        }
        let next = next.unwrap_or(now + LOOK_AGAIN);
        let seen = &setting.build_after;
        if db.build_mixes_after(member, seen, next).await? {
            break;
        }
    }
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

/// A stored edition and what is in it.
struct Version {
    stored: StoredEdition,
    edition: Edition,
}

/// A mix that is on, with what was made earlier.
pub(crate) struct Known {
    family: Family,
    /// It is time for the next edition.
    due: bool,
    /// The edition the member has or gets.
    current: Option<i64>,
    /// They have none, since what they said left nothing of `current`.
    emptied: bool,
    versions: Vec<Version>,
}

impl Known {
    fn version(&self, id: i64) -> Option<&Version> {
        self.versions.iter().find(|version| version.stored.id == id)
    }

    /// The edition as it was built, if this one was shortened since.
    fn as_built<'a>(&'a self, version: &'a Version) -> &'a Version {
        let whole = version.stored.replaces.filter(|_| version.stored.shortened);
        whole.and_then(|id| self.version(id)).unwrap_or(version)
    }

    /// The current edition as it was built. What the next ones are compared
    /// with is never a shortened one: a mix that lost some tracks keeps its
    /// corner, and what it had yesterday was there yesterday.
    fn current(&self) -> Option<&Version> {
        Some(self.as_built(self.version(self.current?)?))
    }

    /// Whether it may take all the library's sounds to say what becomes of
    /// it: a mix for an occasion that is built, on time or because too little
    /// is left of the one there is.
    fn needs_sounds(&self, library: &Library) -> bool {
        matches!(self.family, Family::Occasion(_))
            && (self.due
                || self
                    .current()
                    .is_some_and(|current| !left_of(library, &current.edition).is_enough()))
    }

    /// Whether an edition is this one, or was made in its place.
    fn stems_from<'a>(&'a self, mut version: &'a Version, id: i64) -> bool {
        while version.stored.id != id {
            let before = version.stored.replaces.and_then(|id| self.version(id));
            // Each replaced an earlier one, so this ends.
            match before.filter(|before| before.stored.id < version.stored.id) {
                Some(before) => version = before,
                None => return false,
            }
        }
        true
    }

    /// All others, as they were built, the oldest first. One made in the
    /// current one's place and taken back does not count as shown.
    pub(crate) fn earlier(&self) -> Vec<Edition> {
        let current = self.current().map(|current| current.stored.id);
        let mut earlier: Vec<Edition> = self
            .versions
            .iter()
            .filter(|version| current.is_none_or(|current| !self.stems_from(version, current)))
            .filter(|version| self.as_built(version).stored.id == version.stored.id)
            .map(|version| version.edition.clone())
            .collect();
        earlier.sort_by_key(|edition| edition.built_at);
        earlier
    }
}

/// What the member says about artists.
#[derive(Default)]
struct Said {
    unwanted: Vec<ArtistKey>,
    phases: Vec<Phase>,
}

async fn said(db: &Database, member: i64) -> Result<Said, DbError> {
    let mut said = Said::default();
    for statement in db.mix_statements(member).await? {
        // The error could quote the name.
        let Ok(artist) = serde_json::from_str::<ArtistKey>(&statement.artist) else {
            tracing::warn!("a statement about an artist cannot be read and is left out");
            continue;
        };
        match statement.kind {
            StatementKind::NotArtist => said.unwanted.push(artist),
            StatementKind::Phase => said.phases.push(Phase {
                artist,
                until: statement.stated_at.timestamp(),
            }),
        }
    }
    Ok(said)
}

/// What is to be stored of a mix.
enum Change {
    Edition(NewMix),
    /// In place of that edition, before its time.
    Instead(i64, NewMix),
    /// That edition without some of its tracks.
    Shortened {
        replaces: i64,
        /// Both JSON.
        about: String,
        tracks: String,
    },
    /// That edition again.
    Restored(i64),
    Withdrawn(Shortage),
    /// None, since what the member said left nothing of that edition.
    Emptied(i64, Shortage),
}

impl Change {
    const fn new_mix(&mut self) -> Option<&mut NewMix> {
        match self {
            Self::Edition(new) | Self::Instead(_, new) => Some(new),
            _ => None,
        }
    }
}

/// What is to become of a mix, and whether it was due.
type Outlook = (Family, bool, Option<Change>);

fn new_mixes(changes: &mut [Outlook]) -> impl Iterator<Item = &mut NewMix> {
    let changes = changes.iter_mut();
    changes.filter_map(|(.., change)| change.as_mut()?.new_mix())
}

struct NewMix {
    seed: u64,
    mix: Mix,
}

impl NewMix {
    /// What is stored of it, both JSON: what it is about, and its tracks.
    fn json(&self, library: &Library) -> Result<(String, String), serde_json::Error> {
        let picks: Vec<StoredPick> = self
            .mix
            .tracks
            .iter()
            .map(|pick| StoredPick {
                track: pick.track,
                reason: pick.reason,
                artists: library.credited(pick.track),
            })
            .collect();
        Ok((
            serde_json::to_string(&self.mix.about)?,
            serde_json::to_string(&picks)?,
        ))
    }

    fn edition<'a>(&self, family: Family, (about, tracks): &'a (String, String)) -> NewEdition<'a> {
        NewEdition {
            // The same 64 bits: SQLite knows no unsigned ones.
            seed: self.seed.cast_signed(),
            engine_version: ENGINE_VERSION,
            about,
            tracks,
            keep_earlier: family.keeps_earlier(),
        }
    }
}

/// How these tracks sound, as far as they are measured.
async fn sounds(db: &Database, tracks: &[i64]) -> Result<HashMap<i64, Vec<f32>>, DbError> {
    let stored = db.sound_vectors(tracks, ANALYSER).await?.into_iter();
    // A damaged one is as good as none.
    let read = |(track, vector): (i64, Vec<u8>)| Some((track, read_vector(&vector)?));
    Ok(stored.filter_map(read).collect())
}

fn new_seed() -> u64 {
    uuid::Uuid::new_v4().as_u64_pair().0
}

/// What all mixes of a member in one account are built with.
struct Workshop<'a> {
    history: &'a History<'a>,
    library: &'a Library,
    zone: &'a TimeZone,
    now: i64,
    /// "Your mixes" share the member's corners out by what each one holds;
    /// a slot the member let go keeps the corner of its last edition.
    corners: &'a [Edition],
    closed: &'a [Slot],
}

impl Workshop<'_> {
    /// Run the engine with a mix's earlier editions.
    fn with_editions<T>(&self, mix: &Known, build: impl FnOnce(Editions<'_>) -> T) -> T {
        let earlier = mix.earlier();
        build(Editions {
            current: mix.current().map(|current| &current.edition),
            earlier: &earlier,
            beside: if matches!(mix.family, Family::YourMix(_)) {
                self.corners
            } else {
                &[]
            },
            closed: self.closed,
        })
    }

    /// The next edition if it is time for one, and what the member said
    /// about artists applied to the one that stays. `None`: all stays as it
    /// is.
    fn change(&self, mix: &Known) -> Result<Option<Change>, serde_json::Error> {
        if mix.due {
            let seed = new_seed();
            let outcome = self.with_editions(mix, |editions| {
                build(self.history, mix.family, editions, self.now, seed)
            });
            match outcome {
                Outcome::Build(mix) => {
                    return Ok(Some(Change::Edition(NewMix { seed, mix })));
                }
                Outcome::Withdraw(why) => return Ok(Some(Change::Withdrawn(why.into()))),
                Outcome::Leave(_) => {}
            }
        }
        settle(self, mix)
    }
}

/// Build what is due in one account, bring the rest in line with what the
/// member said, and say when something is due again.
async fn build_in(
    db: &Database,
    member: i64,
    account: &MixAccount,
    zone: &TimeZone,
    now: DateTime<Utc>,
    counts: &mut Counts,
) -> Result<DateTime<Utc>, JobError> {
    let at = now.timestamp();
    let Said { unwanted, phases } = said(db, member).await?;
    let mut next = i64::MAX;
    let mut mixes = Vec::new();
    let mut corners: Vec<Edition> = Vec::new();
    let mut closed: Vec<Slot> = Vec::new();
    for family in Family::ALL {
        let Some(mut mix) = known_mix(db, member, family, account).await? else {
            if let Family::YourMix(slot) = family {
                closed.push(slot);
                let last = db.last_mix_edition(member, family.as_str(), account.service_id);
                corners.extend(last.await?.as_ref().and_then(readable));
            }
            continue;
        };
        let current = mix.current().map(|current| &current.edition);
        if let (Family::YourMix(_), Some(current)) = (family, current) {
            corners.push(current.clone());
        }
        let renewed = current.map(|current| family.renewed_at(zone, current.built_at));
        mix.due = renewed.is_none_or(|renewed| renewed <= at);
        next = next.min(match renewed {
            Some(renewed) if !mix.due => renewed,
            _ => family.renewed_at(zone, at),
        });
        // One that is not due changes only by what the member said, or took
        // back.
        let current = mix.current.and_then(|id| mix.version(id));
        if mix.due
            || !unwanted.is_empty()
            || mix.emptied
            || current.is_some_and(|current| current.stored.replaces.is_some())
        {
            mixes.push(mix);
        }
    }
    let next = DateTime::from_timestamp(next, 0).unwrap_or(now + LOOK_AGAIN);
    if mixes.is_empty() {
        return Ok(next);
    }

    let tracks = db.mix_tracks(account.service_id).await?;
    let plays = db.track_plays(member, account.service_id).await?;
    let heard_enough = plays.len() >= MIN_PLAYS;
    let zone = zone.clone();
    // Seconds of work for a large library: off the threads that serve.
    let (mut library, mixes, needs_sounds) = tokio::task::spawn_blocking(move || {
        let library = library(&tracks).without(&unwanted);
        // With fewer plays there is no mix, however the library sounds.
        let needs_sounds = heard_enough && mixes.iter().any(|mix| mix.needs_sounds(&library));
        (library, mixes, needs_sounds)
    })
    .await
    .map_err(|_| stopped())?;
    let measured = if needs_sounds {
        occasions::measured(db, account.service_id).await?
    } else {
        Vec::new()
    };
    let (library, changes) = tokio::task::spawn_blocking(move || {
        if needs_sounds {
            library = library.with_sounds(measured);
        }
        let plays = plays.into_iter().map(|play| Play {
            at: play.at,
            track: play.track,
            streamed_ms: play.streamed_ms,
        });
        let history = History::with_phases(&library, &zone, plays, &phases);
        let workshop = Workshop {
            history: &history,
            library: &library,
            zone: &zone,
            now: at,
            corners: &corners,
            closed: &closed,
        };
        let changes = mixes
            .iter()
            .map(|mix| Ok((mix.family, mix.due, workshop.change(mix)?)))
            .collect::<Result<Vec<Outlook>, serde_json::Error>>()?;
        drop(history);
        Ok((library, changes))
    })
    .await
    .map_err(|_| stopped())?
    .map_err(|err: serde_json::Error| DbError::from(err))?;

    let (library, changes) = order_new(db, library, changes).await?;
    for (family, due, change) in changes {
        let Some(change) = change else {
            counts.unchanged += u64::from(due);
            continue;
        };
        counts.count(&change);
        store(db, member, account, &library, family, &change, now).await?;
    }
    Ok(next)
}

/// The mixes that are new in the order of how their tracks sound.
async fn order_new(
    db: &Database,
    library: Library,
    mut changes: Vec<Outlook>,
) -> Result<(Library, Vec<Outlook>), JobError> {
    let mut chosen: Vec<i64> = Vec::new();
    for new in new_mixes(&mut changes) {
        chosen.extend(new.mix.tracks.iter().map(|pick| pick.track));
    }
    let sounds = sounds(db, &chosen).await?;
    if sounds.is_empty() {
        return Ok((library, changes));
    }
    tokio::task::spawn_blocking(move || {
        for new in new_mixes(&mut changes) {
            new.mix.order_by_sound(&library, &sounds);
        }
        (library, changes)
    })
    .await
    .map_err(|_| stopped())
}

/// Keep what became of a mix.
async fn store(
    db: &Database,
    member: i64,
    account: &MixAccount,
    library: &Library,
    family: Family,
    change: &Change,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    let shortage;
    let json;
    let built = match change {
        Change::Edition(mix) => {
            json = mix.json(library)?;
            Built::Edition(mix.edition(family, &json))
        }
        Change::Instead(replaces, mix) => {
            json = mix.json(library)?;
            Built::Instead {
                replaces: *replaces,
                edition: mix.edition(family, &json),
            }
        }
        Change::Shortened {
            replaces,
            about,
            tracks,
        } => Built::Shortened {
            replaces: *replaces,
            about,
            tracks,
        },
        Change::Restored(id) => Built::Restored(*id),
        Change::Withdrawn(why) => {
            shortage = serde_json::to_string(why)?;
            Built::Withdrawn(&shortage)
        }
        Change::Emptied(edition, why) => {
            shortage = serde_json::to_string(why)?;
            Built::Emptied {
                edition: *edition,
                shortage: &shortage,
            }
        }
    };
    let stored = db.store_mix(member, family.as_str(), account, built, now);
    if !stored.await? {
        tracing::debug!("a mix was turned off while it was built");
    }
    Ok(())
}

/// The member's mix in this account; `None` while it is off.
pub(crate) async fn known_mix(
    db: &Database,
    member: i64,
    family: Family,
    account: &MixAccount,
) -> Result<Option<Known>, DbError> {
    let Some(stored) = db.mix_editions(member, family.as_str(), account).await? else {
        return Ok(None);
    };
    let versions = stored
        .editions
        .into_iter()
        .filter_map(|stored| {
            let edition = readable(&stored)?;
            Some(Version { stored, edition })
        })
        .collect();
    Ok(Some(Known {
        family,
        due: true,
        current: stored.current.or(stored.emptied),
        emptied: stored.emptied.is_some(),
        versions,
    }))
}
