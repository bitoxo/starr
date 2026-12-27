//! `artists.match`: finds the `MusicBrainz` artist behind each name a member
//! plays often ([`starr_core::heard_artists`]), so that they can follow them.
//!
//! Runs only for members who asked for it, the artists played most first. A
//! match is stored as soon as it is found, and what is not certain is the
//! member's to pick from the cached search answer: the list can be used while
//! it fills. So every run goes on where the last one stopped.
//!
//! - A run ends after [`RUN_FOR`], the schedule starts the next: the worker
//!   does one job at a time, and others wait meanwhile.
//! - The public `MusicBrainz` server allows one request a second for all of
//!   Starr, so names go out at half that ([`PACE`]) and pages get theirs.
//! - While `MusicBrainz` does not answer, matching pauses for [`PAUSE`].
//!   What has not been searched for within [`GIVE_UP`] waits until the member
//!   asks again.
//!
//! Only names go out, nothing about who asked. Neither logs nor the report
//! name an artist or a member.

use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use starr_adapter_musicbrainz::{MusicBrainz, is_public_host};
use starr_core::adapters::AdapterError;
use starr_core::heard_artists::{ArtistHit, HeardArtist, Judgement, Settled, judge, settled};
use starr_core::jobs::{Expectation, JobKind, Report, Trigger};
use starr_db::heard_artists::MatchRequest;
use starr_db::jobs::NewJob;
use starr_db::{Database, DbError};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::catalog::{CODE_CATALOG_KEY_UNAVAILABLE, CatalogOpenError, open_error_code};
use crate::handlers::SystemJobs;
use crate::{JobContext, JobError, mixes};

const RUN_FOR: Duration = Duration::from_secs(30);

/// Between two names sent to the public server; a mirror needs none.
const PACE: Duration = Duration::from_secs(2);

const PAUSE: TimeDelta = TimeDelta::minutes(5);

const GIVE_UP: TimeDelta = TimeDelta::days(1);

/// Longest wait for `MusicBrainz` within a run when it is only busy.
const MAX_BUSY: Duration = Duration::from_secs(10);

/// Searches for one name while it is busy.
const MAX_TRIES: u32 = 3;

/// So many refused names in a row are no longer about the names.
const MAX_REFUSED: u32 = 3;

/// Queue `artists.match` now.
pub async fn enqueue(db: &Database) -> Result<(), DbError> {
    let now = Utc::now();
    let kind = JobKind::ArtistsMatch;
    db.enqueue_job(
        &NewJob {
            kind: kind.name(),
            payload: "{}",
            unique_key: Some(&kind.unique_key()),
            trigger: Trigger::Manual,
            run_after: now,
            max_attempts: kind.spec().max_attempts,
        },
        now,
    )
    .await?;
    Ok(())
}

/// What came of the names.
#[derive(Default)]
struct Counts {
    matched: u64,
    /// The member has to pick, or nothing was found.
    unclear: u64,
    refused: u64,
}

/// How far a run came.
enum Ended {
    /// Through the names of everyone who asked.
    Done,
    /// The next run goes on.
    TimeUp,
    /// `MusicBrainz` cannot be asked now, with the code of the reason.
    Down(&'static str),
}

pub(crate) async fn run(ctx: &JobContext, jobs: &SystemJobs) -> Result<Report, JobError> {
    let now = Utc::now();
    let requests = ctx.db.due_artist_match_requests(now).await?;
    let mut counts = Counts::default();
    let ended = if requests.is_empty() {
        Ended::Done
    } else {
        match open(ctx, jobs).await? {
            Ok(search) => match_all(ctx, search, &requests, now, &mut counts).await?,
            Err(code) => {
                end_old(ctx, &requests, now).await?;
                Ended::Down(code)
            }
        }
    };
    let expectation = match ended {
        Ended::Done => Expectation::Met("every name was searched for".to_owned()),
        Ended::TimeUp => Expectation::Met("the next run goes on".to_owned()),
        Ended::Down(code) => {
            let until = Utc::now() + PAUSE;
            ctx.db.pause_artist_matching(until).await?;
            Expectation::Unmet(format!(
                "MusicBrainz cannot be asked ({code}); matching goes on in {} minutes",
                PAUSE.num_minutes()
            ))
        }
    };
    let total = counts.matched + counts.unclear + counts.refused;
    let report = Report::new(
        total,
        counts.matched,
        counts.refused,
        counts.unclear,
        expectation,
    )?;
    Ok(report
        .with_counter("matched", counts.matched)
        .with_counter("unclear", counts.unclear)
        .with_counter("refused", counts.refused))
}

struct Search {
    catalog: MusicBrainz,
    turns: Turns,
    refused_in_a_row: u32,
}

/// The operator's `MusicBrainz` service, or why there is none.
async fn open(
    ctx: &JobContext,
    jobs: &SystemJobs,
) -> Result<Result<Search, &'static str>, JobError> {
    let Some(access) = jobs.catalog.get() else {
        return Ok(Err(CODE_CATALOG_KEY_UNAVAILABLE));
    };
    let service = match access.musicbrainz_lookups(&ctx.db).await {
        Ok(service) => service,
        Err(CatalogOpenError::Db(err)) => return Err(err.into()),
        Err(err) => return Ok(Err(open_error_code(&err))),
    };
    Ok(Ok(Search {
        catalog: service.catalog,
        turns: Turns::of(&ctx.db, service.instance_id).await?,
        refused_in_a_row: 0,
    }))
}

/// End the requests nothing came of for too long.
async fn end_old(
    ctx: &JobContext,
    requests: &[MatchRequest],
    now: DateTime<Utc>,
) -> Result<(), JobError> {
    for request in requests.iter().filter(|r| is_old(r, now)) {
        ctx.db.end_artist_matching(request).await?;
    }
    Ok(())
}

fn is_old(request: &MatchRequest, now: DateTime<Utc>) -> bool {
    now - request.requested_at >= GIVE_UP
}

async fn match_all(
    ctx: &JobContext,
    mut search: Search,
    requests: &[MatchRequest],
    now: DateTime<Utc>,
    counts: &mut Counts,
) -> Result<Ended, JobError> {
    for request in requests {
        if !is_old(request, now) && mixes::may_have_music(&ctx.db, request.member_id).await? {
            match match_for(ctx, &mut search, request, now, counts).await? {
                Ended::Done => {}
                stopped => return Ok(stopped),
            }
        }
        ctx.db.end_artist_matching(request).await?;
    }
    Ok(Ended::Done)
}

async fn match_for(
    ctx: &JobContext,
    search: &mut Search,
    request: &MatchRequest,
    now: DateTime<Utc>,
    counts: &mut Counts,
) -> Result<Ended, JobError> {
    let known = ctx.db.known_artists(request.member_id).await?;
    let known = |artist: &HeardArtist| known.get(&artist.key).copied().unwrap_or_default();
    let mut artists = ctx.db.often_heard_artists(request.member_id, now).await?;
    artists.retain(|artist| settled(artist.sent, known(artist).matched) == Settled::Open);
    // Names refused before go last, or three of them would stop every run.
    artists.sort_by_key(|artist| known(artist).asked_lately(now));
    for artist in artists {
        let remembered = search.catalog.cached_artists_named(&artist.key).await;
        let hits = if let Some(hits) = remembered {
            hits
        } else {
            if !search.turns.take(&ctx.cancel).await? {
                return Ok(Ended::TimeUp);
            }
            // Gone when the member deleted their plays meanwhile.
            if !ctx.db.waits_for_artists(request).await? {
                return Ok(Ended::Done);
            }
            match search.ask(ctx, &artist.key).await? {
                Ok(hits) => hits,
                Err(err) if is_down(&err) => return Ok(Ended::Down(err.code())),
                // About this name; the next time it may work.
                Err(err) => {
                    counts.refused += 1;
                    ctx.db
                        .store_artist_search(request, &artist.key, None, Utc::now())
                        .await?;
                    search.refused_in_a_row += 1;
                    if search.refused_in_a_row >= MAX_REFUSED {
                        return Ok(Ended::Down(err.code()));
                    }
                    continue;
                }
            }
        };
        search.refused_in_a_row = 0;
        let found = match judge(&artist, hits) {
            Judgement::Match(mbid) => {
                counts.matched += 1;
                Some(mbid)
            }
            Judgement::Unclear(_) | Judgement::NotFound => {
                counts.unclear += 1;
                None
            }
        };
        ctx.db
            .store_artist_search(request, &artist.key, found, Utc::now())
            .await?;
    }
    Ok(Ended::Done)
}

pub(crate) fn is_down(err: &AdapterError) -> bool {
    match err {
        AdapterError::Transient(_)
        | AdapterError::Throttled { .. }
        | AdapterError::CredentialsInvalid
        | AdapterError::VersionUnsupported { .. } => true,
        AdapterError::NotFound(_) | AdapterError::Rejected(_) | AdapterError::Unknown(_) => false,
    }
}

/// When a job may ask `MusicBrainz`, for [`RUN_FOR`]: at half the pace of
/// the public server, so that members' pages get theirs.
pub(crate) struct Turns {
    pace: Duration,
    next: Instant,
    until: Instant,
}

impl Turns {
    /// The turns of a run that begins now and asks `MusicBrainz` service
    /// `instance_id`.
    pub(crate) async fn of(db: &Database, instance_id: i64) -> Result<Self, DbError> {
        let public = db
            .get_service(instance_id)
            .await?
            .and_then(|service| Url::parse(&service.base_url).ok())
            .is_none_or(|base| is_public_host(&base));
        let now = Instant::now();
        Ok(Self {
            pace: if public { PACE } else { Duration::ZERO },
            next: now,
            until: now + RUN_FOR,
        })
    }

    /// Wait for the next turn; false if the run ends before.
    pub(crate) async fn take(&mut self, cancel: &CancellationToken) -> Result<bool, JobError> {
        let Some(turn) = self.next(Instant::now()) else {
            return Ok(false);
        };
        tokio::select! {
            () = cancel.cancelled() => Err(JobError::Cancelled),
            () = tokio::time::sleep_until(turn) => Ok(true),
        }
    }

    fn next(&mut self, now: Instant) -> Option<Instant> {
        let turn = self.next.max(now);
        if turn >= self.until {
            return None;
        }
        self.next = turn + self.pace;
        Some(turn)
    }
}

impl Search {
    /// Search for a name, waiting while `MusicBrainz` is only busy.
    async fn ask(
        &self,
        ctx: &JobContext,
        name: &str,
    ) -> Result<Result<Vec<ArtistHit>, AdapterError>, JobError> {
        let mut tries = 1;
        loop {
            let found = tokio::select! {
                () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
                found = self.catalog.artists_named(name) => found,
            };
            match found {
                Err(AdapterError::Throttled {
                    retry_after: Some(wait),
                }) if wait <= MAX_BUSY && tries < MAX_TRIES => {
                    tries += 1;
                    tokio::select! {
                        () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
                        () = tokio::time::sleep(wait) => {}
                    }
                }
                found => return Ok(found),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_sends_a_name_every_two_seconds_for_half_a_minute() {
        let start = Instant::now();
        let mut turns = Turns {
            pace: PACE,
            next: start,
            until: start + RUN_FOR,
        };
        let mut last = start;
        let mut names = 0;
        while let Some(turn) = turns.next(last) {
            assert_eq!(turn, start + PACE * names);
            (last, names) = (turn, names + 1);
        }
        assert_eq!(names, 15);
    }
}
