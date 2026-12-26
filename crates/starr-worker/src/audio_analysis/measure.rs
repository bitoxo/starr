//! A run of `audio.analyse`: one track after the other, until none is left
//! for this window, the time is up, or something ends it.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use starr_core::adapters::AdapterError;
use starr_core::audio::AudioSource;
use starr_core::jobs::{Expectation, ItemOutcome, Report, ReportItem};
use starr_db::track_sound::{Sound, TrackToMeasure, Vector};
use starr_db::{Database, DbError};
use starr_mix::Family;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{ANALYSER, Problem, services, turn};
use crate::audio::{AudioAnalyser, Later, Outcome, Unreadable};
use crate::services::{CODE_CREDENTIALS_UNREADABLE, Openers, instance_client};
use crate::{JobContext, JobError, adapters};

const RUN_FOR: Duration = Duration::from_mins(30);

/// How often a run looks whether it may still go on.
const LOOK_EVERY: Duration = Duration::from_secs(5);

/// So many failures in a row, with no track that ever worked, are no longer
/// about the tracks.
const MAX_IN_A_ROW: u32 = 5;

/// Time to measure tracks that worked before, after one failed. With the
/// longest track and [`RUN_FOR`] still within the job's timeout.
const CHECK_FOR: Duration = Duration::from_mins(10);

/// How a run ended for one server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    /// No track is left for this window.
    Through,
    /// The next run goes on.
    TimeUp,
    /// The window closed, or the analysis was turned off.
    Closed,
    Problem(Problem),
}

#[derive(Debug, Default)]
struct Counts {
    measured: u64,
    /// The file's fault, for good.
    unreadable: u64,
    /// The track's fault, to be tried again a few times.
    failed: u64,
    /// Dropped when the window closed, or nobody's fault.
    put_off: u64,
    /// Per code.
    reasons: BTreeMap<&'static str, u64>,
}

impl Counts {
    /// The counter `reason` belongs to is counted by the caller.
    fn because(&mut self, reason: &'static str) {
        *self.reasons.entry(reason).or_default() += 1;
    }
}

pub(crate) async fn run(
    ctx: &JobContext,
    openers: Openers<'_>,
    analyser: Option<&AudioAnalyser>,
) -> Result<Report, JobError> {
    let mut counts = Counts::default();
    let mut items = Vec::new();
    let mut last = Ended::Closed;
    let until = Instant::now() + RUN_FOR;
    for id in services(&ctx.db).await? {
        if ctx
            .db
            .analysis_setting()
            .await?
            .open_window(Utc::now())
            .is_none()
        {
            break;
        }
        let Some(conn) = ctx.db.service_connection(id).await? else {
            continue;
        };
        let source = instance_client(openers, &conn)
            .map(|(_, client)| adapters::audio_source(&conn.adapter_type, client));
        let ended = match (analyser, source) {
            (Some(analyser), Ok(Some(source))) => {
                let mut pass = Pass {
                    db: &ctx.db,
                    service: id,
                    source: &source,
                    analyser,
                    cancel: &ctx.cancel,
                    clock: Utc::now,
                    until,
                    counts: &mut counts,
                };
                pass.run().await?
            }
            (Some(_), Ok(None)) => continue,
            (Some(_), Err(failure)) if failure.code == CODE_CREDENTIALS_UNREADABLE => {
                Ended::Problem(Problem::Login)
            }
            (Some(_), Err(_)) => Ended::Problem(Problem::Server),
            (None, _) => Ended::Problem(Problem::Analysis),
        };
        let problem = match ended {
            Ended::Problem(problem) => Some(problem),
            _ => None,
        };
        if let Some(problem) = problem {
            tracing::warn!(
                service = id,
                code = problem.code(),
                "the sound analysis stopped"
            );
        }
        items.push(ReportItem {
            target: format!("{} ({})", conn.name, conn.adapter_type),
            outcome: if problem.is_some() {
                ItemOutcome::Failed
            } else {
                ItemOutcome::Succeeded
            },
            code: problem.map(|problem| problem.code().to_owned()),
            detail: None,
        });
        last = ended;
        if matches!(ended, Ended::TimeUp | Ended::Closed) {
            break;
        }
    }
    report(&counts, items, last)
}

fn report(counts: &Counts, items: Vec<ReportItem>, last: Ended) -> Result<Report, JobError> {
    let problems = items
        .iter()
        .filter(|item| item.outcome == ItemOutcome::Failed)
        .count();
    let expectation = if problems > 0 {
        Expectation::Unmet(format!(
            "the tracks of {problems} music server(s) cannot be measured now; tried again"
        ))
    } else if items.is_empty() {
        Expectation::NotApplicable
    } else {
        Expectation::Met(
            match last {
                Ended::TimeUp => "the next run goes on",
                Ended::Closed => "the time of the day is over, or it was turned off",
                Ended::Through | Ended::Problem(_) => "no track is left for now",
            }
            .to_owned(),
        )
    };
    let failed = counts.unreadable + counts.failed;
    let mut report = Report::new(
        counts.measured + failed + counts.put_off,
        counts.measured,
        failed,
        counts.put_off,
        expectation,
    )?
    .with_counter("measured", counts.measured)
    .with_counter("unreadable", counts.unreadable)
    .with_counter("failed", counts.failed)
    .with_counter("put_off", counts.put_off);
    for (reason, count) in &counts.reasons {
        report = report.with_counter(&format!("because_{reason}"), *count);
    }
    for item in items {
        report = report.with_item(item);
    }
    Ok(report)
}

/// The reason of [`Verdict::Crashed`].
const CRASHED: &str = "crashed";

/// What a track came to.
enum Verdict {
    /// The figures as JSON, and the vector if there is one.
    Measured(String, Option<Vector>),
    Unreadable(&'static str),
    /// By the file, or by an analysis that does not run on this machine.
    Crashed,
    Failed(&'static str),
    /// Could not be fetched.
    Unfetched(AdapterError),
    /// Something of this machine's.
    PutOff(&'static str, Problem),
}

fn verdict(outcome: Outcome, expected_ms: Option<u32>) -> Verdict {
    match outcome {
        Outcome::Measured(sound) => {
            if expected_ms.is_some_and(|ms| !fits(sound.analysis.duration_secs, ms)) {
                return Verdict::Failed("duration");
            }
            let vector = sound.vector.map(|vector| Vector {
                vector: vector.vector(),
                tag_logits: vector.logits(),
                tag_probabilities: vector.probabilities(),
                pooled: vector.pooled(),
            });
            match serde_json::to_string(&sound.analysis) {
                Ok(figures) => Verdict::Measured(figures, vector),
                Err(_) => Verdict::Failed("failed"),
            }
        }
        Outcome::Unreadable(reason) => match reason {
            Unreadable::Refused(_) => Verdict::Unreadable("refused"),
            Unreadable::Crashed => Verdict::Crashed,
            Unreadable::TooLarge => Verdict::Unreadable("too_large"),
        },
        Outcome::Later(later) => match later {
            Later::Fetch(err) => Verdict::Unfetched(err),
            Later::TooSlow => Verdict::Failed("too_slow"),
            Later::Stopped => Verdict::Failed("stopped"),
            Later::Failed => Verdict::Failed("failed"),
            Later::DiskFull | Later::Store(ErrorKind::StorageFull) => {
                Verdict::PutOff("disk_full", Problem::Disk)
            }
            Later::Store(_) => Verdict::PutOff("disk", Problem::Disk),
            Later::Start(_) => Verdict::PutOff("start", Problem::Analysis),
        },
    }
}

/// Whether a measured length is the one the library names: servers round, and
/// decoders differ by the silence some formats pad with.
fn fits(measured_secs: f64, expected_ms: u32) -> bool {
    let expected = f64::from(expected_ms) / 1000.0;
    (measured_secs - expected).abs() <= 2.0 + expected * 0.02
}

/// Whose fault a failure is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Blame {
    Track,
    Problem(Problem),
    /// No track worked yet that could tell, or those take too long.
    Unknown,
    /// The window closed before it was clear.
    Closed,
}

/// Measuring the tracks of one server in one run.
struct Pass<'a, S, C> {
    db: &'a Database,
    service: i64,
    source: &'a S,
    analyser: &'a AudioAnalyser,
    cancel: &'a CancellationToken,
    clock: C,
    /// No track begins after this.
    until: Instant,
    counts: &'a mut Counts,
}

impl<S: AudioSource, C: Fn() -> DateTime<Utc> + Send + Sync> Pass<'_, S, C> {
    async fn run(&mut self) -> Result<Ended, JobError> {
        let before = self.counts.measured;
        let ended = self.measure_all().await;
        let rebuilt = if self.counts.measured > before {
            // It may be enough now for the mixes for an occasion.
            let families = Family::ALL.into_iter();
            let families = families.filter(|family| matches!(family, Family::Occasion(_)));
            let families: Vec<&str> = families.map(Family::as_str).collect();
            let now = (self.clock)();
            self.db
                .rebuild_short_mixes(self.service, &families, now)
                .await
        } else {
            Ok(())
        };
        let ended = ended?;
        rebuilt?;
        Ok(ended)
    }

    async fn measure_all(&mut self) -> Result<Ended, JobError> {
        let mut in_a_row = 0;
        loop {
            if self.cancel.is_cancelled() {
                return Err(JobError::Cancelled);
            }
            if Instant::now() >= self.until {
                return Ok(Ended::TimeUp);
            }
            let now = (self.clock)();
            let Some(window) = self.db.analysis_setting().await?.open_window(now) else {
                return Ok(Ended::Closed);
            };
            let turn = turn(window, now);
            let Some(track) = self.db.next_track_to_measure(self.service, turn).await? else {
                return Ok(Ended::Through);
            };
            let outcome = tokio::select! {
                biased;
                () = self.cancel.cancelled() => return Err(JobError::Cancelled),
                () = self.closed() => {
                    self.stopped(&track, now).await?;
                    return Ok(Ended::Closed);
                }
                outcome = self.analyser.measure(self.source, &track.remote_id) => outcome,
            };
            // A signal to the whole process group ends the child first.
            if self.cancel.is_cancelled() {
                return Err(JobError::Cancelled);
            }
            let (reason, problem) = match verdict(outcome, track.duration_ms) {
                Verdict::Measured(figures, vector) => {
                    in_a_row = 0;
                    self.counts.measured += 1;
                    let sound = Sound::Measured(&figures, vector.as_ref());
                    self.store(&track, sound).await?;
                    continue;
                }
                Verdict::Unreadable(reason) => {
                    in_a_row = 0;
                    self.counts.unreadable += 1;
                    self.counts.because(reason);
                    self.store(&track, Sound::Unreadable(reason)).await?;
                    continue;
                }
                Verdict::Unfetched(AdapterError::CredentialsInvalid) => {
                    return Ok(Ended::Problem(Problem::Login));
                }
                Verdict::PutOff(reason, problem) => (reason, Some(problem)),
                Verdict::Unfetched(_) => ("fetch", None),
                Verdict::Crashed => (CRASHED, None),
                Verdict::Failed(reason) => (reason, None),
            };
            self.counts.because(reason);
            // Whatever it turns out to be, this one is not the first again
            // next time: others may work.
            self.store(&track, Sound::PassedOver(reason)).await?;
            let blame = match problem {
                Some(problem) => Blame::Problem(problem),
                None => self.blame(&track, reason).await?,
            };
            if blame == Blame::Track && reason == CRASHED {
                self.counts.unreadable += 1;
                self.store(&track, Sound::Unreadable(reason)).await?;
                continue;
            }
            if blame == Blame::Track {
                self.counts.failed += 1;
                self.store(&track, Sound::Failed(reason)).await?;
                continue;
            }
            self.counts.put_off += 1;
            in_a_row += 1;
            match blame {
                Blame::Problem(problem) => return Ok(Ended::Problem(problem)),
                Blame::Closed => return Ok(Ended::Closed),
                _ if in_a_row >= MAX_IN_A_ROW => {
                    return Ok(Ended::Problem(problem_behind(reason)));
                }
                _ => {}
            }
        }
    }

    async fn store(&self, track: &TrackToMeasure, sound: Sound<'_>) -> Result<(), DbError> {
        // False when the track was deleted meanwhile: nothing to keep.
        self.db
            .store_sound(track, ANALYSER, sound, (self.clock)())
            .await?;
        Ok(())
    }

    /// The window closed on a track that had begun at `began`.
    async fn stopped(
        &mut self,
        track: &TrackToMeasure,
        began: DateTime<Utc>,
    ) -> Result<(), DbError> {
        self.counts.put_off += 1;
        self.counts.because("window");
        // Turned off is no matter of time.
        if self.db.analysis_setting().await?.on {
            let after: TimeDelta = (self.clock)() - began;
            self.store(track, Sound::Stopped(after)).await?;
        }
        Ok(())
    }

    /// Resolves once the window is closed or the analysis turned off. Another
    /// process may do that, so it looks again and again.
    async fn closed(&self) {
        loop {
            tokio::time::sleep(LOOK_EVERY).await;
            match self.db.analysis_setting().await {
                Ok(setting) if setting.open_window((self.clock)()).is_none() => return,
                Ok(_) => {}
                Err(err) => tracing::warn!(error = %err, "looking at the sound analysis failed"),
            }
        }
    }

    /// Whose fault it is that `track` failed: its own if one that worked
    /// before still does, from the first byte to the result.
    async fn blame(&self, track: &TrackToMeasure, reason: &'static str) -> Result<Blame, JobError> {
        let known = self.db.proven_tracks(self.service, track).await?;
        if known.is_empty() {
            return Ok(Blame::Unknown);
        }
        let check = async {
            let mut problem = problem_behind(reason);
            for (id, duration_ms) in &known {
                let outcome = self.analyser.measure(self.source, id).await;
                problem = match verdict(outcome, *duration_ms) {
                    Verdict::Measured(..) => return Blame::Track,
                    Verdict::Unfetched(AdapterError::CredentialsInvalid) => {
                        return Blame::Problem(Problem::Login);
                    }
                    Verdict::PutOff(_, problem) => return Blame::Problem(problem),
                    Verdict::Unfetched(_) => Problem::Server,
                    Verdict::Failed(_) | Verdict::Crashed | Verdict::Unreadable(_) => {
                        Problem::Analysis
                    }
                };
            }
            Blame::Problem(problem)
        };
        tokio::select! {
            biased;
            () = self.cancel.cancelled() => Err(JobError::Cancelled),
            () = self.closed() => Ok(Blame::Closed),
            blame = tokio::time::timeout(CHECK_FOR, check) =>
                Ok(blame.unwrap_or(Blame::Unknown)),
        }
    }
}

/// What is behind a failure that is not the track's.
fn problem_behind(reason: &str) -> Problem {
    if reason == "fetch" {
        Problem::Server
    } else {
        Problem::Analysis
    }
}

#[cfg(test)]
#[path = "measure_tests.rs"]
mod tests;
