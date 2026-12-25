//! `playlists.write`: brings the playlists in members' accounts in line with
//! their mixes (`crate::mixes`), and removes those nobody wants any more.
//!
//! The playlist belongs to the member. Before every write it is read and
//! compared with what Starr wrote; once the member changed it, Starr lets go
//! of it for good. Not a member's change, and told apart from one:
//! - a write that was interrupted: what it was to write is noted first;
//! - new IDs of the playlist or the tracks after an update of the server;
//! - tracks the server no longer has.
//!
//! What may be either waits until Starr has read the server's tracks anew.
//!
//! An update of the server may also give the accounts new IDs (Navidrome
//! 0.64.0 did). So a playlist counts as deleted, or as given away, only once
//! a listing of the accounts newer than that finding still has its owner
//! under the ID Starr knows; until then it waits, and a listing is asked
//! for. Where the server no longer lists the account, nothing is written,
//! made, removed or decided: the account may be back under another ID, and
//! only an admin can tell whose that is. Once they link it, the playlists
//! go along to it (`starr_db::mixes`).
//!
//! Its cover (`crate::mix_covers`) is an extra: it is set last, once the
//! playlist is recorded as written, and no trouble with it is the
//! playlist's. Which picture was set is remembered, so that a check sends it
//! again only if it is another one by now. A cover the member uploads
//! cannot be seen in what the server says of a playlist; it stays until the
//! picture changes.
//!
//! Editions a member keeps are playlists of their own ([`kept`]): made here
//! too, and never touched again.
//!
//! Logs and reports count playlists and name none.

mod kept;

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use chrono::{DateTime, TimeDelta, Utc};
use sha2::{Digest, Sha256};
use starr_core::adapters::AdapterError;
use starr_core::auth::SubjectKind;
use starr_core::jobs::{Expectation, ItemOutcome, JobKind, Report, ReportItem, Trigger};
use starr_core::language::Language;
use starr_core::members::Category;
use starr_core::playlists::{CoverOutcome, Playlist, PlaylistRef, PlaylistText, Playlists};
use starr_db::jobs::NewJob;
use starr_db::kept_mixes::KeptMix;
use starr_db::mixes::{
    AccountOwner, Content, MixTarget, PlaylistTrack, StoredEdition, TargetCover, TargetState,
};
use starr_db::{Database, DbError};

use crate::services::{Failure, Openers, instance_client};
use crate::{JobContext, JobError, adapters, mix_covers, mixes};

/// When to try again after trouble, or while writes are paused.
const RETRY_AFTER: TimeDelta = TimeDelta::minutes(30);

/// A playlist that is as it should be is looked at this often, so that the
/// member's page tells what is there.
const CHECK_EVERY: TimeDelta = TimeDelta::days(1);

/// When to look again at the playlists of a member who cannot have mixes at
/// the moment.
const ON_HOLD: TimeDelta = TimeDelta::hours(6);

/// When to try a cover again on a server too old to take one: it may have
/// been updated.
const COVERS_AGAIN: TimeDelta = TimeDelta::days(7);

/// Counters of the report. A cover that failed is no failed playlist.
const COVERS_SET: &str = "covers_set";
const COVERS_FAILED: &str = "covers_failed";

/// Writes to this service are paused.
const CODE_PAUSED: &str = starr_db::mixes::PAUSED;
/// The server did not list the account the last time.
const CODE_UNLISTED: &str = starr_db::mixes::ACCOUNT_UNLISTED;
/// Only a new listing of the accounts can tell what became of the playlist.
const CODE_ACCOUNT_UNCLEAR: &str = starr_db::mixes::ACCOUNT_UNCLEAR;
/// The playlist differs, and only a new list of the tracks can tell why.
const CODE_UNCLEAR: &str = "unclear";
/// The stored mix cannot be read, or the server has none of its tracks.
pub const CODE_NOTHING_TO_WRITE: &str = "nothing_to_write";

/// Whether a target's trouble is that the music server cannot be written to,
/// not that Starr still has something to find out.
#[must_use]
pub fn is_held_up(trouble: &str) -> bool {
    !matches!(
        trouble,
        CODE_UNCLEAR | CODE_NOTHING_TO_WRITE | CODE_ACCOUNT_UNCLEAR
    )
}

/// Queue `playlists.write` (deduplicated with a pending one).
pub async fn enqueue(db: &Database, trigger: Trigger) -> Result<(), DbError> {
    let now = Utc::now();
    let kind = JobKind::PlaylistsWrite;
    let key = kind.unique_key();
    db.enqueue_job(
        &NewJob {
            kind: kind.name(),
            payload: "{}",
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

/// What happened to one playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Done {
    Created,
    Updated,
    Unchanged,
    Removed,
    LetGo,
    Deleted,
    Waiting,
}

impl Done {
    const ALL: [Self; 7] = [
        Self::Created,
        Self::Updated,
        Self::Unchanged,
        Self::Removed,
        Self::LetGo,
        Self::Deleted,
        Self::Waiting,
    ];

    const fn counter(self) -> &'static str {
        match self {
            Self::Created => "playlists_created",
            Self::Updated => "playlists_updated",
            Self::Unchanged => "playlists_unchanged",
            Self::Removed => "playlists_removed",
            Self::LetGo => "playlists_let_go",
            Self::Deleted => "playlists_deleted_by_member",
            Self::Waiting => "playlists_waiting",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum WriteError {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error(transparent)]
    Server(#[from] AdapterError),
    /// Another run holds the target now.
    #[error("another run took over")]
    TakenOver,
}

/// What became of the covers on one service.
#[derive(Default)]
pub(crate) struct Covers {
    set: u64,
    failed: u64,
    /// The server had trouble with one: no more of them in this run. The
    /// playlists go on: their own requests tell whether it takes nothing at
    /// all, and then they wait. A full disk or a proxy may stop uploads only.
    stopped: bool,
}

/// One service's part of a run.
#[derive(Default)]
struct Outcome {
    done: BTreeMap<Done, u64>,
    covers: Covers,
    failed: u64,
    /// It takes nothing at the moment; by its error code.
    down: Option<(&'static str, String)>,
}

/// A playlist that is due.
enum Due {
    Mix(Box<MixTarget>),
    Kept(Box<KeptMix>),
}

impl Due {
    /// What the member waits for comes first.
    async fn next(
        db: &Database,
        except: &[i64],
        now: DateTime<Utc>,
    ) -> Result<Option<Self>, DbError> {
        if let Some(kept) = db.claim_kept_mix(except, now).await? {
            return Ok(Some(Self::Kept(Box::new(kept))));
        }
        let target = db.claim_mix_target(except, now).await?;
        Ok(target.map(|target| Self::Mix(Box::new(target))))
    }

    const fn service_id(&self) -> i64 {
        match self {
            Self::Mix(target) => target.service_id,
            Self::Kept(kept) => kept.service_id,
        }
    }

    async fn write(
        &mut self,
        db: &Database,
        server: &impl Playlists,
        covers: &mut Covers,
        now: DateTime<Utc>,
    ) -> Result<Done, WriteError> {
        match self {
            Self::Mix(target) => write_one(db, server, target, covers, now).await,
            Self::Kept(kept) => kept::write_one(db, server, kept, covers, now).await,
        }
    }

    /// The server cannot take it at the moment.
    async fn wait(
        &mut self,
        db: &Database,
        code: &str,
        next: DateTime<Utc>,
    ) -> Result<(), DbError> {
        match self {
            Self::Mix(target) => wait(db, target, code, next).await?,
            Self::Kept(kept) => kept::wait(db, kept, code, next).await?,
        };
        Ok(())
    }

    /// The server is fine, this one is not.
    async fn failed(
        &mut self,
        db: &Database,
        code: &str,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        match self {
            Self::Mix(target) => wait(db, target, code, now + RETRY_AFTER).await.map(drop),
            Self::Kept(kept) => kept::failed(db, kept, code, now).await,
        }
    }
}

pub(crate) async fn write(ctx: &JobContext, openers: Openers<'_>) -> Result<Report, JobError> {
    let db = &ctx.db;
    let mut servers = HashMap::new();
    let mut outcomes: BTreeMap<i64, Outcome> = BTreeMap::new();
    let mut down: Vec<i64> = Vec::new();
    loop {
        if ctx.cancel.is_cancelled() {
            return Err(JobError::Cancelled);
        }
        let now = Utc::now();
        let Some(mut due) = Due::next(db, &down, now).await? else {
            break;
        };
        let id = due.service_id();
        if let Entry::Vacant(entry) = servers.entry(id) {
            let Some(conn) = db.service_connection(id).await? else {
                // Deleted, and what was due with it.
                continue;
            };
            let opened = if conn.writes_paused {
                Err(paused())
            } else {
                instance_client(openers, &conn).and_then(|(_, client)| {
                    adapters::playlists(&conn.adapter_type, client).ok_or_else(|| {
                        let detail = "this service keeps no playlists".to_owned();
                        Failure::starr(crate::services::CODE_ADAPTER_UNKNOWN, detail)
                    })
                })
            };
            entry.insert(opened);
        } else if is_paused(db, id).await? {
            // Since this run began.
            servers.insert(id, Err(paused()));
        }
        let outcome = outcomes.entry(id).or_default();
        let failure = match servers.get(&id) {
            Some(Ok(server)) => match due.write(db, server, &mut outcome.covers, now).await {
                Ok(done) => {
                    *outcome.done.entry(done).or_default() += 1;
                    continue;
                }
                Err(WriteError::Db(err)) => return Err(err.into()),
                Err(WriteError::TakenOver) => continue,
                Err(WriteError::Server(err)) => {
                    let of_the_server = is_of_the_server(&err);
                    let code = err.code();
                    tracing::warn!(service = id, code, "writing a playlist failed");
                    if !of_the_server {
                        outcome.failed += 1;
                        due.failed(db, code, now).await?;
                        continue;
                    }
                    Failure::from(err)
                }
            },
            Some(Err(failure)) => Failure::starr(failure.code, failure.detail.clone()),
            None => continue,
        };
        // The others there would fare the same.
        let next = now + RETRY_AFTER;
        due.wait(db, failure.code, next).await?;
        let others = db.postpone_playlists(id, failure.code, now, next).await?;
        if failure.code == CODE_PAUSED {
            *outcome.done.entry(Done::Waiting).or_default() += 1 + others;
        } else {
            outcome.failed += 1 + others;
        }
        outcome.down = Some((failure.code, failure.detail));
        down.push(id);
    }
    report(db, outcomes).await
}

/// Trouble with the server, not with one playlist.
const fn is_of_the_server(err: &AdapterError) -> bool {
    matches!(
        err,
        AdapterError::Transient(_)
            | AdapterError::Throttled { .. }
            | AdapterError::CredentialsInvalid
            | AdapterError::VersionUnsupported { .. }
    )
}

async fn is_paused(db: &Database, service_id: i64) -> Result<bool, DbError> {
    let writes = db.account_writes(service_id).await?;
    Ok(writes.is_some_and(|writes| writes.paused_at.is_some()))
}

fn paused() -> Failure {
    let detail = "writes to this service are paused".to_owned();
    Failure::starr(CODE_PAUSED, detail)
}

async fn report(db: &Database, outcomes: BTreeMap<i64, Outcome>) -> Result<Report, JobError> {
    let (mut ok, mut failed, mut waiting) = (0, 0, 0);
    let mut items = Vec::new();
    let mut counters: BTreeMap<Done, u64> = BTreeMap::new();
    let (mut covers_set, mut covers_failed) = (0, 0);
    for (id, outcome) in outcomes {
        let mut detail = Vec::new();
        for done in Done::ALL {
            let Some(count) = outcome.done.get(&done) else {
                continue;
            };
            *counters.entry(done).or_default() += count;
            detail.push(format!("{} {count}", done.counter()));
            if done == Done::Waiting {
                waiting += count;
            } else {
                ok += count;
            }
        }
        let Covers {
            set,
            failed: not_set,
            ..
        } = outcome.covers;
        for (name, count) in [(COVERS_SET, set), (COVERS_FAILED, not_set)] {
            if count > 0 {
                detail.push(format!("{name} {count}"));
            }
        }
        covers_set += set;
        covers_failed += not_set;
        failed += outcome.failed;
        let code = outcome.down.map(|(code, why)| {
            detail.insert(0, why);
            code.to_owned()
        });
        let state = if outcome.failed > 0 {
            detail.push(format!("failed {}", outcome.failed));
            ItemOutcome::Failed
        } else if code.is_some() {
            ItemOutcome::Skipped
        } else {
            ItemOutcome::Succeeded
        };
        let target = match db.get_service(id).await? {
            Some(service) => format!("{} ({})", service.name, service.adapter_type),
            None => continue,
        };
        items.push(ReportItem {
            target,
            outcome: state,
            code,
            detail: Some(detail.join(", ")),
        });
    }
    let expectation = if failed > 0 {
        Expectation::Unmet(format!("{failed} playlist(s) could not be written"))
    } else if ok == 0 {
        Expectation::NotApplicable
    } else {
        Expectation::Met(format!("{ok} playlist(s) as they should be"))
    };
    let mut report = Report::new(ok + failed + waiting, ok, failed, waiting, expectation)?;
    for (done, count) in counters {
        report = report.with_counter(done.counter(), count);
    }
    for (name, count) in [(COVERS_SET, covers_set), (COVERS_FAILED, covers_failed)] {
        if count > 0 {
            report = report.with_counter(name, count);
        }
    }
    for item in items {
        report = report.with_item(item);
    }
    Ok(report)
}

/// Nothing to be done before `next`, because of `code`.
async fn wait(
    db: &Database,
    target: &mut MixTarget,
    code: &str,
    next: DateTime<Utc>,
) -> Result<Done, DbError> {
    target.trouble = Some(code.to_owned());
    db.finish_mix_target(target, Some(next)).await?;
    Ok(Done::Waiting)
}

/// Record the state before going on; an error if somebody else is at it.
async fn save(db: &Database, target: &MixTarget) -> Result<(), WriteError> {
    if db.save_mix_target(target).await? {
        Ok(())
    } else {
        Err(WriteError::TakenOver)
    }
}

/// Bring one playlist in line.
pub(crate) async fn write_one(
    db: &Database,
    server: &impl Playlists,
    target: &mut MixTarget,
    covers: &mut Covers,
    now: DateTime<Utc>,
) -> Result<Done, WriteError> {
    let owner = db.mix_target_owner(target).await?;
    if target.released || owner.account == AccountOwner::SomebodyElses {
        // Not theirs any more: hands off, whatever is in there.
        if target.edition_id.is_none() {
            db.mix_playlist_removed(target, now).await?;
        } else {
            db.finish_mix_target(target, None).await?;
        }
        return Ok(Done::Unchanged);
    }
    if owner.account == AccountOwner::Unlisted {
        // Gone, or back under another ID: nothing is decided until an admin
        // tells.
        target.differs_since = None;
        return Ok(wait(db, target, CODE_UNLISTED, now + ON_HOLD).await?);
    }
    let Some(edition_id) = target.edition_id else {
        return remove(db, server, target, now).await;
    };
    let wanted = match target.member_id {
        Some(member) if owner.active && owner.account == AccountOwner::Theirs => {
            mixes::may_have_music(db, member).await?
                && db.watches_in(Category::Music, target.service_id).await?
        }
        _ => false,
    };
    if !wanted {
        db.finish_mix_target(target, Some(now + ON_HOLD)).await?;
        return Ok(Done::Unchanged);
    }
    let Some(wish) = wish(db, target, edition_id).await? else {
        return Ok(wait(db, target, CODE_NOTHING_TO_WRITE, now + CHECK_EVERY).await?);
    };

    let Some(playlist) = locate(db, server, target).await? else {
        if target.playlist_id.is_some() {
            if !owner_is_there(db, target, now).await? {
                return Ok(ask_for_accounts(db, target, now).await?);
            }
            db.end_mix_target(target, TargetState::Deleted).await?;
            return Ok(Done::Deleted);
        }
        return create(db, server, target, &wish, covers, now).await;
    };
    if playlist.owner_id != target.owner_id && !owner_is_there(db, target, now).await? {
        return Ok(ask_for_accounts(db, target, now).await?);
    }
    match judge(db, target, &playlist, now).await? {
        Verdict::Ours => {}
        Verdict::Theirs => {
            db.end_mix_target(target, TargetState::LetGo).await?;
            return Ok(Done::LetGo);
        }
        Verdict::Unsure => return Ok(wait(db, target, CODE_UNCLEAR, now + CHECK_EVERY).await?),
    }
    update(db, server, target, &wish, &playlist, covers, now).await
}

/// Whether the server listed the owner's account under its ID after the
/// playlist was first found missing or in another account; that is noted
/// now if it was not.
async fn owner_is_there(
    db: &Database,
    target: &mut MixTarget,
    now: DateTime<Utc>,
) -> Result<bool, DbError> {
    // A time noted for another question says nothing about the accounts.
    if target.trouble.as_deref() != Some(CODE_ACCOUNT_UNCLEAR) {
        target.differs_since = None;
    }
    let since = *target.differs_since.get_or_insert(now);
    Ok(db.owner_listed_since(target, since).await? == Some(true))
}

/// Wait for the next listing of the accounts, and ask for one.
async fn ask_for_accounts(
    db: &Database,
    target: &mut MixTarget,
    now: DateTime<Utc>,
) -> Result<Done, DbError> {
    crate::accounts::enqueue(db, target.service_id).await?;
    wait(db, target, CODE_ACCOUNT_UNCLEAR, now + RETRY_AFTER).await
}

/// What the playlist is to be.
struct Wish {
    edition: StoredEdition,
    language: Language,
    text: PlaylistText,
    /// `track.id`s.
    tracks: Vec<i64>,
    /// The same ones by the server's IDs.
    remote: Vec<String>,
}

/// `None` if the mix is gone or unreadable, or none of its tracks is there.
async fn wish(db: &Database, target: &MixTarget, edition_id: i64) -> Result<Option<Wish>, DbError> {
    let Some(edition) = db.mix_edition(edition_id).await? else {
        return Ok(None);
    };
    let (Some(about), Some(ids)) = (mixes::about(&edition), mixes::track_ids(&edition)) else {
        return Ok(None);
    };
    let language = match target.member_id {
        Some(member) => db.ui_language(SubjectKind::Member, member).await?,
        None => None,
    };
    let language = Language::or_default(language.as_deref());
    let mut rows = db.playlist_tracks(&ids).await?;
    let (tracks, remote): (Vec<i64>, Vec<String>) = ids
        .into_iter()
        .filter_map(|id| rows.remove(&id))
        .filter(|track| track.present)
        .map(|track| (track.id, track.remote_id))
        .unzip();
    Ok((!remote.is_empty()).then(|| Wish {
        edition,
        language,
        text: PlaylistText {
            name: about.title(language),
            description: about.description(language).to_owned(),
        },
        tracks,
        remote,
    }))
}

/// The playlist, under another ID if need be. Not found under its own ID, it
/// may have got a new one from an updated server; without an ID, the answer
/// to creating it may have got lost.
///
/// The only one of its names in the account is known by its ID from then on,
/// even before it is clear whose it is: gone later, it was deleted. So it is
/// after an admin linked the account anew while the tracks were unclear.
async fn locate(
    db: &Database,
    server: &impl Playlists,
    target: &mut MixTarget,
) -> Result<Option<Playlist>, WriteError> {
    if let Some(id) = &target.playlist_id
        && let Some(playlist) = server.playlist(id).await?
    {
        return Ok(Some(playlist));
    }
    let mut found = Vec::new();
    for name in names(target) {
        let named = server.find_playlists(&target.owner_id, name).await?;
        found.extend(named);
    }
    // The member had these before, or keeps them, whatever they call them.
    let kept = db.kept_playlists(target.service_id, None).await?;
    found.retain(|playlist| {
        let id = &playlist.remote_id;
        !target.namesakes.contains(id) && !kept.contains(id)
    });
    if let [only] = found.as_slice() {
        target.playlist_id = Some(only.remote_id.clone());
    }
    // Best the one that looks like Starr's. If none does, the member changed
    // it since, so any will do to say so.
    let mut best: Option<(Verdict, Playlist)> = None;
    for playlist in found {
        let verdict = compare(db, target, &playlist).await?;
        if best.as_ref().is_none_or(|(so_far, _)| verdict < *so_far) {
            best = Some((verdict, playlist));
        }
    }
    Ok(best.map(|(_, playlist)| playlist))
}

/// The names the playlist may have from Starr.
fn names(target: &MixTarget) -> Vec<&str> {
    let mut names: Vec<&str> = [&target.written, &target.pending]
        .into_iter()
        .flatten()
        .map(|content| content.name.as_str())
        .collect();
    names.dedup();
    names
}

/// Whose work a playlist is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Verdict {
    Ours,
    /// It differs in a way that may be the server's doing.
    Unsure,
    Theirs,
}

/// [`compare`], with what is unsure decided by a complete list of the
/// server's tracks newer than the difference.
async fn judge(
    db: &Database,
    target: &mut MixTarget,
    playlist: &Playlist,
    now: DateTime<Utc>,
) -> Result<Verdict, DbError> {
    let verdict = compare(db, target, playlist).await?;
    if verdict == Verdict::Ours {
        target.differs_since = None;
        target.playlist_id = Some(playlist.remote_id.clone());
        return Ok(verdict);
    }
    if verdict == Verdict::Theirs {
        return Ok(verdict);
    }
    if target.trouble.as_deref() == Some(CODE_ACCOUNT_UNCLEAR) {
        // Noted for the accounts, not for the tracks.
        target.differs_since = None;
    }
    let since = *target.differs_since.get_or_insert(now);
    let listing = db.track_listing(target.service_id).await?;
    Ok(if listing.completed_at.is_some_and(|at| at > since) {
        Verdict::Theirs
    } else {
        verdict
    })
}

async fn compare(
    db: &Database,
    target: &MixTarget,
    playlist: &Playlist,
) -> Result<Verdict, DbError> {
    if playlist.public
        || playlist.owner_id != target.owner_id
        || !names(target).contains(&playlist.text.name.as_str())
    {
        return Ok(Verdict::Theirs);
    }
    let rows = db.track_rows(target.service_id, &playlist.tracks).await?;
    let there: Vec<Option<i64>> = playlist
        .tracks
        .iter()
        .map(|id| rows.get(id).copied())
        .collect();
    let tracks = |content: &Option<Content>| {
        content
            .as_ref()
            .map_or_else(Vec::new, |content| content.tracks.clone())
    };
    let (written, pending) = (tracks(&target.written), tracks(&target.pending));
    let both: Vec<i64> = written.iter().chain(&pending).copied().collect();
    let known = db.playlist_tracks(&both).await?;
    Ok(whose(&there, &written, &pending, &known))
}

/// Whose work the tracks of a playlist are, given what Starr last wrote and
/// what it was about to write when it was interrupted. `there`: `None` is a
/// track Starr does not know.
pub(crate) fn whose(
    there: &[Option<i64>],
    written: &[i64],
    pending: &[i64],
    known: &HashMap<i64, PlaylistTrack>,
) -> Verdict {
    // The server no longer has it, so it left the playlist by itself.
    let left = |id: &i64| known.get(id).is_none_or(|track| !track.present);
    let is_written = |part: &[Option<i64>]| is_part_of(part, written, left);
    // What a server takes of a new list is known only from its answer, and
    // that did not arrive. New tracks come after the old ones at first.
    let is_pending = |part: &[Option<i64>]| is_part_of(part, pending, |_| true);
    let ours = is_written(there)
        || (!pending.is_empty()
            && (0..there.len()).any(|at| {
                let (old, new) = there.split_at(at);
                (old.is_empty() || is_written(old)) && is_pending(new)
            }));
    if ours {
        return Verdict::Ours;
    }
    // Unknown tracks may be known ones under new IDs, and missing ones may
    // be gone from the server since it was last read.
    let all: Vec<i64> = written.iter().chain(pending).copied().collect();
    if there.contains(&None) || is_part_of(there, &all, |_| true) {
        Verdict::Unsure
    } else {
        Verdict::Theirs
    }
}

/// Whether `part` is `whole` without some of those that `may_miss`, in the
/// same order.
fn is_part_of(part: &[Option<i64>], whole: &[i64], may_miss: impl Fn(&i64) -> bool) -> bool {
    let mut part = part.iter().peekable();
    for id in whole {
        if part.peek() == Some(&&Some(*id)) {
            part.next();
        } else if !may_miss(id) {
            return false;
        }
    }
    part.next().is_none()
}

async fn create(
    db: &Database,
    server: &impl Playlists,
    target: &mut MixTarget,
    wish: &Wish,
    covers: &mut Covers,
    now: DateTime<Utc>,
) -> Result<Done, WriteError> {
    // The member's own ones are not to be taken for Starr's later.
    target.namesakes = server
        .find_playlists(&target.owner_id, &wish.text.name)
        .await?
        .into_iter()
        .map(|playlist| playlist.remote_id)
        .collect();
    target.pending = Some(Content {
        name: wish.text.name.clone(),
        tracks: wish.tracks.clone(),
    });
    save(db, target).await?;
    let made = server
        .create_playlist(&target.owner_id, &wish.text, &wish.remote)
        .await?;
    target.playlist_id = Some(made.playlist.remote_id.clone());
    target.written = Some(read(db, target, &made.playlist).await?);
    finish(db, server, target, wish, covers, now).await?;
    Ok(Done::Created)
}

async fn update(
    db: &Database,
    server: &impl Playlists,
    target: &mut MixTarget,
    wish: &Wish,
    playlist: &Playlist,
    covers: &mut Covers,
    now: DateTime<Utc>,
) -> Result<Done, WriteError> {
    let is_new = target.pending.is_some() || target.written_edition_id != Some(wish.edition.id);
    let retitle = playlist.text.name != wish.text.name;
    target.written = Some(read(db, target, playlist).await?);
    if !is_new && !retitle {
        finish(db, server, target, wish, covers, now).await?;
        return Ok(Done::Unchanged);
    }
    target.pending = Some(Content {
        name: wish.text.name.clone(),
        tracks: wish.tracks.clone(),
    });
    save(db, target).await?;
    let owner_id = target.owner_id.clone();
    let at = PlaylistRef {
        remote_id: &playlist.remote_id,
        owner_id: &owner_id,
    };
    if is_new {
        let written = server.replace_tracks(at, &wish.remote).await?;
        target.written = Some(read(db, target, &written.playlist).await?);
        save(db, target).await?;
    }
    if retitle {
        let described = server.describe_playlist(at, &wish.text).await?;
        target.written = Some(read(db, target, &described).await?);
    }
    finish(db, server, target, wish, covers, now).await?;
    Ok(Done::Updated)
}

/// The playlist as it was just read, in Starr's terms. What the server left
/// out is not missed at the next read.
async fn read(db: &Database, target: &MixTarget, playlist: &Playlist) -> Result<Content, DbError> {
    let rows = db.track_rows(target.service_id, &playlist.tracks).await?;
    Ok(Content {
        name: playlist.text.name.clone(),
        tracks: playlist
            .tracks
            .iter()
            .filter_map(|id| rows.get(id).copied())
            .collect(),
    })
}

/// The playlist is as it should be; only its cover may be missing.
async fn finish(
    db: &Database,
    server: &impl Playlists,
    target: &mut MixTarget,
    wish: &Wish,
    covers: &mut Covers,
    now: DateTime<Utc>,
) -> Result<(), WriteError> {
    target.written_edition_id = Some(wish.edition.id);
    target.pending = None;
    target.trouble = None;
    set_cover(db, server, target, wish, covers, now).await?;
    let waits = target.trouble.is_some();
    let mut next = now + if waits { RETRY_AFTER } else { CHECK_EVERY };
    if let Some(cover) = target.cover.not_before {
        next = next.min(cover);
    }
    db.finish_mix_target(target, Some(next)).await?;
    Ok(())
}

/// Give the playlist its cover, unless it has it or an attempt is put off.
/// The only errors are Starr's own.
async fn set_cover(
    db: &Database,
    server: &impl Playlists,
    target: &mut MixTarget,
    wish: &Wish,
    covers: &mut Covers,
    now: DateTime<Utc>,
) -> Result<(), WriteError> {
    if target.cover.not_before.is_some_and(|at| at > now) {
        return Ok(());
    }
    target.cover.not_before = None;
    let Some(remote_id) = target.playlist_id.clone() else {
        return Ok(());
    };
    let image = match mix_covers::of_edition(&wish.edition, wish.language).await {
        Ok(Some(image)) => image,
        Ok(None) => return Ok(()),
        Err(err) => {
            tracing::warn!(error = %err, "a cover could not be drawn");
            put_off(target, covers, now);
            return Ok(());
        }
    };
    let picture = fingerprint(&remote_id, &image);
    if target.cover.set.as_ref() == Some(&picture) {
        target.cover.failures = 0;
        return Ok(());
    }
    if covers.stopped {
        // Not its failure: it is due before the one that failed again and
        // again, which would otherwise keep all others waiting.
        target.cover.not_before = Some(now + RETRY_AFTER);
        return Ok(());
    }
    // An interruption from here on costs the cover at most. Which one is
    // there is unknown until the server has answered.
    target.cover.set = None;
    save(db, target).await?;
    if is_paused(db, target.service_id).await? {
        // Since the tracks were written: due again once the pause is over.
        target.trouble = Some(CODE_PAUSED.to_owned());
        return Ok(());
    }
    let at = PlaylistRef {
        remote_id: &remote_id,
        owner_id: &target.owner_id,
    };
    match server.set_cover(at, &image).await {
        Ok(CoverOutcome::Set) => {
            covers.set += 1;
            target.cover = TargetCover {
                set: Some(picture),
                ..TargetCover::default()
            };
        }
        Ok(CoverOutcome::Unsupported) => {
            target.cover = TargetCover {
                not_before: Some(now + COVERS_AGAIN),
                ..TargetCover::default()
            };
        }
        Err(err) => {
            tracing::warn!(
                service = target.service_id,
                code = err.code(),
                "setting a cover failed"
            );
            put_off(target, covers, now);
            covers.stopped |= is_of_the_server(&err);
        }
    }
    Ok(())
}

/// The cover failed: try again later, and later still the more often it did.
fn put_off(target: &mut MixTarget, covers: &mut Covers, now: DateTime<Utc>) {
    covers.failed += 1;
    let cover = &mut target.cover;
    let wait = RETRY_AFTER * 2_i32.pow(cover.failures.min(6));
    cover.failures = cover.failures.saturating_add(1);
    cover.not_before = Some(now + wait.min(CHECK_EVERY));
}

/// Tells a picture on a playlist from every other, also from the same one on
/// a playlist that took its place.
fn fingerprint(remote_id: &str, image: &[u8]) -> String {
    let mut hash = Sha256::new();
    hash.update(remote_id.as_bytes());
    hash.update([0]);
    hash.update(image);
    hash.finalize()
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// Nobody wants the playlist any more: delete it, unless the member made it
/// theirs.
async fn remove(
    db: &Database,
    server: &impl Playlists,
    target: &mut MixTarget,
    now: DateTime<Utc>,
) -> Result<Done, WriteError> {
    // Without an ID it may be one that went along to another account.
    let known =
        target.playlist_id.is_some() || target.pending.is_some() || target.written.is_some();
    let playlist = if known {
        locate(db, server, target).await?
    } else {
        None
    };
    let mine = playlist
        .as_ref()
        .is_none_or(|playlist| playlist.owner_id == target.owner_id);
    // Not found, or in another account: that may be an update of the
    // server. Unless the account is not listed: then it is nobody's (a
    // member's would wait above), and what may be left in it under a new
    // ID nobody can link any more.
    let unsure = known && (playlist.is_none() || !mine);
    if unsure
        && db.is_listed(target.service_id, &target.owner_id).await?
        && !owner_is_there(db, target, now).await?
    {
        return Ok(ask_for_accounts(db, target, now).await?);
    }
    if let Some(playlist) = playlist {
        match judge(db, target, &playlist, now).await? {
            Verdict::Ours => {
                let at = PlaylistRef {
                    remote_id: &playlist.remote_id,
                    owner_id: &target.owner_id,
                };
                match server.delete_playlist(at).await {
                    Ok(()) | Err(AdapterError::NotFound(_)) => {}
                    Err(err) => return Err(err.into()),
                }
            }
            Verdict::Theirs => {
                db.end_mix_target(target, TargetState::LetGo).await?;
                return Ok(Done::LetGo);
            }
            Verdict::Unsure => {
                return Ok(wait(db, target, CODE_UNCLEAR, now + CHECK_EVERY).await?);
            }
        }
    }
    db.mix_playlist_removed(target, now).await?;
    Ok(Done::Removed)
}
