//! The two lanes of one worker: each does one job at a time, and both stop
//! together.
#![allow(clippy::unwrap_used)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use starr_core::jobs::{Expectation, RunState};
use starr_db::runs::{Run, RunFilter};
use tokio::task::JoinHandle;

use super::*;
use crate::services_tests::TempDir;

/// Every job takes as long as its payload says (`ms`) and notes when it
/// began and ended.
#[derive(Debug, Default)]
struct Diary {
    entries: Mutex<Vec<(JobKind, bool)>>,
    scheduled: AtomicBool,
}

#[derive(Debug, Clone, Default)]
struct Busy(Arc<Diary>);

impl Busy {
    fn note(&self, kind: JobKind, begins: bool) {
        self.0.entries.lock().unwrap().push((kind, begins));
    }
}

impl JobHandler for Busy {
    fn spec(&self, kind: JobKind) -> JobSpec {
        let only_these = matches!(kind, JobKind::Noop | JobKind::AudioAnalyse);
        let scheduled = self.0.scheduled.load(Ordering::SeqCst) && only_these;
        JobSpec {
            schedule: scheduled.then_some(Duration::ZERO),
            timeout: Duration::from_mins(1),
            ..kind.spec()
        }
    }

    async fn run(&self, kind: JobKind, ctx: JobContext) -> Result<Report, JobError> {
        self.note(kind, true);
        let time = Duration::from_millis(ctx.payload["ms"].as_u64().unwrap_or(20));
        let done = ctx.cancel.run_until_cancelled(tokio::time::sleep(time));
        let done = done.await;
        self.note(kind, false);
        done.ok_or(JobError::Cancelled)?;
        Ok(Report::new(0, 0, 0, 0, Expectation::NotApplicable)?)
    }
}

struct Running {
    _dir: TempDir,
    db: Database,
    busy: Busy,
    wake: Arc<Notify>,
    stop: CancellationToken,
    task: JoinHandle<()>,
}

fn quick() -> WorkerConfig {
    WorkerConfig {
        poll_interval: Duration::from_millis(20),
        due_check: None,
        lease: Duration::from_millis(1_500),
        heartbeat: Duration::from_millis(100),
        shutdown_grace: Duration::from_secs(5),
    }
}

async fn start(name: &str, config: WorkerConfig, jobs: &[(JobKind, u64)]) -> Running {
    let dir = TempDir::new(&format!("lanes-{name}"));
    let (path, backups) = (dir.0.join("starr.db"), dir.0.join("backups"));
    let db = Database::open(&path, &backups).await.unwrap();
    for (kind, ms) in jobs {
        enqueue(&db, *kind, *ms).await;
    }
    let (busy, wake) = (Busy::default(), Arc::new(Notify::new()));
    let worker = Worker::new(db.clone(), busy.clone(), Arc::clone(&wake), config);
    let stop = CancellationToken::new();
    let shutdown = stop.clone();
    let task = tokio::spawn(async move { worker.run(shutdown).await });
    Running {
        _dir: dir,
        db,
        busy,
        wake,
        stop,
        task,
    }
}

async fn enqueue(db: &Database, kind: JobKind, ms: u64) {
    let now = Utc::now();
    let payload = format!("{{\"ms\":{ms}}}");
    let job = NewJob {
        kind: kind.name(),
        payload: &payload,
        // Two of a kind on purpose: the lane keeps them apart.
        unique_key: None,
        trigger: Trigger::Manual,
        run_after: now,
        max_attempts: 2,
    };
    db.enqueue_job(&job, now).await.unwrap();
}

impl Running {
    async fn runs(&self) -> Vec<Run> {
        let filter = RunFilter {
            limit: 100,
            ..RunFilter::default()
        };
        self.db.list_runs(filter).await.unwrap()
    }

    async fn until(&self, kind: JobKind, state: RunState, count: usize) -> Vec<Run> {
        for _ in 0..1_000 {
            let runs = self.runs().await;
            let fits = |r: &&Run| r.kind == kind.name() && r.state == state;
            if runs.iter().filter(fits).count() >= count {
                return runs;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("not reached: {:?}", self.runs().await);
    }

    /// Borrows, so that the database file outlives the worker.
    async fn stop(&mut self) -> Vec<(JobKind, bool)> {
        self.stop.cancel();
        tokio::time::timeout(Duration::from_secs(5), &mut self.task)
            .await
            .unwrap()
            .unwrap();
        self.busy.0.entries.lock().unwrap().clone()
    }
}

const LONG: u64 = 60_000;

#[tokio::test]
async fn a_long_analysis_holds_up_no_other_job() {
    let analysis = [(JobKind::AudioAnalyse, LONG)];
    let mut worker = start("beside", quick(), &analysis).await;
    let running = RunState::Running;
    worker.until(JobKind::AudioAnalyse, running, 1).await;
    for _ in 0..3 {
        enqueue(&worker.db, JobKind::Noop, 10).await;
    }
    let runs = worker.until(JobKind::Noop, RunState::Succeeded, 3).await;
    let analysis = runs.iter().find(|r| r.kind == "audio.analyse").unwrap();
    assert_eq!(analysis.state, running);
    worker.stop().await;
}

#[tokio::test]
async fn a_long_job_holds_up_no_analysis_not_even_its_schedule() {
    let mut worker = start("schedule", quick(), &[(JobKind::Noop, LONG)]).await;
    worker.until(JobKind::Noop, RunState::Running, 1).await;
    worker.busy.0.scheduled.store(true, Ordering::SeqCst);
    let done = RunState::Succeeded;
    let runs = worker.until(JobKind::AudioAnalyse, done, 2).await;
    assert!(
        runs.iter()
            .all(|r| r.kind != "system.noop" || r.state == RunState::Running)
    );
    worker.stop().await;
}

#[tokio::test]
async fn each_lane_does_one_job_at_a_time() {
    let (noop, analysis) = (JobKind::Noop, JobKind::AudioAnalyse);
    let jobs = [noop, analysis, noop, analysis, noop, analysis].map(|kind| (kind, 300));
    let mut worker = start("one", quick(), &jobs).await;
    worker.until(noop, RunState::Succeeded, 3).await;
    worker.until(analysis, RunState::Succeeded, 3).await;
    let entries = worker.stop().await;
    for kind in [noop, analysis] {
        let of_kind = entries.iter().filter(|(k, _)| *k == kind);
        let turns: Vec<bool> = of_kind.map(|(_, begins)| *begins).collect();
        assert_eq!(turns, [true, false].repeat(3), "{kind:?}");
    }
    // They did overlap, so the lanes had something to keep apart.
    let first = entries.iter().take(2);
    assert!(first.clone().all(|(_, begins)| *begins), "{entries:?}");
}

#[tokio::test]
async fn a_shutdown_stops_both_lanes_and_gives_their_jobs_back() {
    let jobs = [(JobKind::Noop, LONG), (JobKind::AudioAnalyse, LONG)];
    let mut worker = start("shutdown", quick(), &jobs).await;
    for (kind, _) in jobs {
        worker.until(kind, RunState::Running, 1).await;
    }
    worker.stop().await;
    let db = &worker.db;
    assert_eq!(db.worker_lease_holder().await.unwrap(), None);
    let kinds = JobKind::ALL.map(JobKind::name);
    for _ in jobs {
        let lease = Duration::from_secs(10);
        let job = db.claim_job("inspector", &kinds, Utc::now(), lease).await;
        assert_eq!(job.unwrap().unwrap().attempt, 1, "no attempt used up");
    }
}

#[tokio::test]
async fn losing_the_worker_lease_stops_both_lanes() {
    let jobs = [(JobKind::Noop, LONG), (JobKind::AudioAnalyse, LONG)];
    let mut worker = start("lease", quick(), &jobs).await;
    for (kind, _) in jobs {
        worker.until(kind, RunState::Running, 1).await;
    }
    let holder = worker.db.worker_lease_holder().await.unwrap().unwrap();
    assert!(worker.db.release_worker_lease(&holder.owner).await.unwrap());
    let minute = Duration::from_mins(1);
    let taken = worker
        .db
        .acquire_worker_lease("usurper", Utc::now(), minute);
    assert!(taken.await.unwrap());
    for (kind, _) in jobs {
        worker.until(kind, RunState::Aborted, 1).await;
    }
    worker.stop().await;
}

/// `notify_one` wakes one waiter, and that must not be the lane that has
/// nothing to do.
#[tokio::test]
async fn whoever_queues_a_job_wakes_the_main_lane() {
    let config = WorkerConfig {
        poll_interval: Duration::from_hours(1),
        ..quick()
    };
    let mut worker = start("wake", config, &[]).await;
    for done in 1..=4 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        enqueue(&worker.db, JobKind::Noop, 1).await;
        worker.wake.notify_one();
        worker.until(JobKind::Noop, RunState::Succeeded, done).await;
    }
    worker.stop().await;
}
