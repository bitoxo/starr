//! `library.scan`: once the files of an album of the wishlist are in place,
//! has the music servers scan for it ([`Scan`]), waits for the end and reads
//! their albums at once.
//!
//! One run does what is due and ends; what is left is due again later
//! (`starr_core::scan`), so that other jobs get their turn while a large
//! library is scanned. A run looks once, or for two seconds after asking, and
//! never waits for the end. In order:
//! 1. A scan runs already: wait. It may have begun before the files were in
//!    place, and asking now could break it off.
//! 2. The server says that one of everything began after they were: none is
//!    needed.
//! 3. Else ask for one, see it begin, and look again a few seconds later.
//!
//! What it proves is remembered only when the end is certain and everything
//! was read after it: an album whose files were in place before that scan
//! began and which is not listed is not recognised. Else nothing is claimed,
//! and the album has its hour as without scans.

use std::time::Duration;

use chrono::{DateTime, Utc};
use starr_core::jobs::{Expectation, ItemOutcome, Report, ReportItem};
use starr_core::scan::{
    BETWEEN, CLOCK_MARGIN, ScanState, TRIED_FOR, WAITED_FOR, look_again, try_again,
};
use starr_db::library_scans::{ScanProgress, ServerScan};
use starr_db::{Database, DbError};
use tokio::time::Instant;

use crate::adapters::{AnyScan, has_scans};
use crate::services::{Failure, Openers, instance_client};
use crate::{JobContext, JobError, inventory};

/// The scan broke off or ended with an error.
pub const CODE_SCAN_FAILED: &str = "scan_failed";
/// The server has no library with music.
pub const CODE_NO_LIBRARY: &str = "no_music_library";

/// Between two looks in one run.
const LOOK: Duration = Duration::from_millis(200);

/// A run that asked for a scan watches this long for it to begin, which takes
/// half a second at most. The scan of a small library is over before the next
/// run, and Jellyfin and Emby keep no trace of it.
const SEEN_WITHIN: Duration = Duration::from_secs(2);

/// Between the scans of two libraries a server looks idle for a moment: it is
/// done if it still is after this.
const IDLE_FOR: Duration = Duration::from_secs(1);

/// What happened at one server.
#[derive(Debug, PartialEq, Eq)]
enum Done {
    /// Scanned, and its albums were read after that.
    Scanned {
        certain: bool,
    },
    /// A scan runs; look again later.
    Running,
    Skipped,
}

pub(crate) async fn has_work(db: &Database, now: DateTime<Utc>) -> Result<bool, DbError> {
    let servers = db.server_scans(now).await?;
    Ok(servers.iter().any(|server| is_due(server, now)))
}

fn is_due(server: &ServerScan, now: DateTime<Utc>) -> bool {
    has_scans(&server.adapter_type) && server.due_at().is_some_and(|at| at <= now)
}

pub(crate) async fn run(ctx: &JobContext, openers: Openers<'_>) -> Result<Report, JobError> {
    let servers = ctx.db.server_scans(Utc::now()).await?;
    let mut items = Vec::new();
    let (mut ok, mut failed, mut running) = (0u64, 0u64, 0u64);
    for id in servers.iter().map(|server| server.service_id) {
        // Anew: the one before took its time, and an admin may have paused it.
        let servers = ctx.db.server_scans(Utc::now()).await?;
        let Some(server) = servers.into_iter().find(|s| s.service_id == id) else {
            continue;
        };
        if !is_due(&server, Utc::now()) {
            continue;
        }
        let done = tokio::select! {
            done = one(ctx, openers, &server) => done?,
            () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
        };
        let (outcome, code, detail) = match done {
            Ok(Done::Scanned { certain: true }) => (ItemOutcome::Succeeded, None, "scanned"),
            Ok(Done::Scanned { certain: false }) => {
                (ItemOutcome::Succeeded, None, "scanned, its end not seen")
            }
            Ok(Done::Running) => (ItemOutcome::Succeeded, None, "still scanning"),
            Ok(Done::Skipped) => continue,
            Err(ref failure) => (
                ItemOutcome::Failed,
                Some(failure.code.to_owned()),
                failure.detail.as_str(),
            ),
        };
        running += u64::from(matches!(done, Ok(Done::Running)));
        if done.is_ok() {
            ok += 1;
        } else {
            failed += 1;
        }
        items.push(ReportItem {
            target: format!("{} ({})", server.name, server.adapter_type),
            outcome,
            code,
            detail: Some(detail.to_owned()),
        });
    }
    // A large library is looked at many times.
    ctx.db
        .delete_uneventful_runs(
            starr_core::jobs::JobKind::LibraryScan.name(),
            Utc::now() - chrono::TimeDelta::minutes(10),
        )
        .await?;
    let total = ok + failed;
    let expectation = if total == 0 {
        Expectation::NotApplicable
    } else if failed == 0 {
        Expectation::Met(format!("{ok} servers scanned or scanning"))
    } else {
        Expectation::Unmet(format!("{failed} of {total} servers could not be scanned"))
    };
    let mut report = Report::new(total, ok, failed, 0, expectation)?
        .with_counter("running", running)
        .with_counter("changed", total - running);
    for item in items {
        report = report.with_item(item);
    }
    Ok(report)
}

/// A server and what is known of its scans while the job is at it.
struct Turn<'a> {
    ctx: &'a JobContext,
    openers: Openers<'a>,
    server: &'a ServerScan,
    progress: ScanProgress,
    /// Since when there is a reason for a scan.
    since: DateTime<Utc>,
}

/// What is due at `server`. The outer error is the database's, the inner one
/// the service's.
async fn one(
    ctx: &JobContext,
    openers: Openers<'_>,
    server: &ServerScan,
) -> Result<Result<Done, Failure>, JobError> {
    let Some(conn) = ctx.db.service_connection(server.service_id).await? else {
        return Ok(Ok(Done::Skipped));
    };
    let now = Utc::now();
    let turn = Turn {
        ctx,
        openers,
        server,
        progress: server.progress.clone(),
        since: server
            .files
            .map(|(first, _)| first)
            .into_iter()
            .chain(server.round.wanted_at)
            .min()
            .or(server.progress.asked_at)
            .unwrap_or(now),
    };
    let client = match instance_client(openers, &conn) {
        Ok((_, client)) => client,
        Err(failure) => return turn.failed(failure).await,
    };
    let Some(scan) = AnyScan::new(&conn.adapter_type, client) else {
        return Ok(Ok(Done::Skipped));
    };
    let libraries = match libraries(&scan, server).await {
        Ok(libraries) => libraries,
        Err(failure) => return turn.failed(failure).await,
    };
    if turn.progress.under_way {
        turn.look(&scan, &libraries).await
    } else {
        turn.begin(&scan, &libraries).await
    }
}

/// The libraries to scan: those the category watches, else all with music.
async fn libraries(scan: &AnyScan, server: &ServerScan) -> Result<Vec<String>, Failure> {
    if !server.libraries.is_empty() {
        return Ok(server.libraries.clone());
    }
    let found = scan.music_libraries().await?;
    if found.is_empty() {
        return Err(Failure::starr(
            CODE_NO_LIBRARY,
            "the server has no library with music".to_owned(),
        ));
    }
    Ok(found)
}

impl Turn<'_> {
    async fn store(&self, answered: Option<DateTime<Utc>>) -> Result<(), JobError> {
        self.ctx
            .db
            .store_scan_progress(self.server.service_id, &self.progress, answered)
            .await?;
        Ok(())
    }

    /// The wish of an admin that is too old to go on trying.
    fn given_up(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let wanted_at = self.server.round.wanted_at?;
        (now - wanted_at > TRIED_FOR).then_some(wanted_at)
    }

    /// Whether this is the first run since an admin wants a scan.
    const fn first_answer(&self) -> bool {
        self.server.round.wanted_at.is_some()
            && (self.server.round.under_way || self.server.round.look_at.is_none())
    }

    /// The server could not be asked: try again later. An admin who waits is
    /// told, and gets the list as it is meanwhile.
    async fn failed(mut self, failure: Failure) -> Result<Result<Done, Failure>, JobError> {
        let now = Utc::now();
        tracing::warn!(
            service = self.server.service_id,
            code = failure.code,
            "library scan failed"
        );
        self.progress.error = Some(failure.code.to_owned());
        if self.progress.under_way {
            let asked_at = self.progress.asked_at.unwrap_or(now);
            self.progress.look_at = Some(look_again(asked_at, now));
            if now - asked_at > WAITED_FOR {
                self.progress.under_way = false;
                self.progress.settled_at = Some(asked_at);
                self.store(Some(asked_at)).await?;
            } else {
                self.store(None).await?;
            }
        } else {
            self.progress.look_at = Some(try_again(self.since, now));
            self.store(self.given_up(now)).await?;
            if self.first_answer() {
                self.read().await?;
            }
        }
        Ok(Err(failure))
    }

    /// Ask for a scan, unless one runs or ran since the files are in place.
    async fn begin(
        mut self,
        scan: &AnyScan,
        libraries: &[String],
    ) -> Result<Result<Done, Failure>, JobError> {
        let before = match scan.ready(libraries).await {
            Ok(state) => state,
            Err(err) => return self.failed(err.into()).await,
        };
        let now = Utc::now();
        if before.running {
            self.progress.look_at = Some(look_again(self.since, now));
            self.progress.error = None;
            self.store(self.given_up(now)).await?;
            // It may take hours; an admin who waits gets the list as it is.
            if self.first_answer() {
                self.read().await?;
            }
            return Ok(Ok(Done::Running));
        }
        let newest = self
            .server
            .files
            .map(|(_, last)| last)
            .into_iter()
            .chain(self.server.round.wanted_at)
            .max();
        // By the server's clock.
        if let Some(began) = before.last_began.map(|at| at - CLOCK_MARGIN)
            && newest.is_none_or(|at| began > at)
            && began < now
        {
            return self.ended(began, true).await;
        }

        // Noted first: if Starr stops now, it asks again, but not at once.
        self.progress = ScanProgress {
            asked_at: Some(now),
            under_way: false,
            seen: false,
            look_at: None,
            error: None,
            ..self.progress
        };
        self.store(None).await?;
        if let Err(err) = scan.start(libraries).await {
            return self.failed(err.into()).await;
        }
        self.progress.under_way = true;
        self.store(None).await?;
        tracing::info!(service = self.server.service_id, "library scan started");
        self.see_it_begin(scan, libraries, before).await
    }

    /// Right after asking. `before`: how the server was right before.
    async fn see_it_begin(
        mut self,
        scan: &AnyScan,
        libraries: &[String],
        before: ScanState,
    ) -> Result<Result<Done, Failure>, JobError> {
        let asked_at = self.progress.asked_at.unwrap_or(self.since);
        let asked = Instant::now();
        while !self.progress.seen && asked.elapsed() < SEEN_WITHIN {
            let state = match scan.state(libraries).await {
                Ok(state) => state,
                Err(err) => return self.failed(err.into()).await,
            };
            if state.last_began > before.last_began {
                // Over already.
                return self.ended(asked_at, true).await;
            }
            // An old failure may still be shown.
            self.progress.seen = state.running || state.failed && !before.failed;
            if !self.progress.seen {
                tokio::time::sleep(LOOK).await;
            }
        }
        self.still_running(asked_at).await
    }

    async fn still_running(
        mut self,
        since: DateTime<Utc>,
    ) -> Result<Result<Done, Failure>, JobError> {
        self.progress.look_at = Some(look_again(since, Utc::now()));
        self.progress.error = None;
        self.store(None).await?;
        Ok(Ok(Done::Running))
    }

    /// Look at the scan that was asked for in an earlier run.
    async fn look(
        mut self,
        scan: &AnyScan,
        libraries: &[String],
    ) -> Result<Result<Done, Failure>, JobError> {
        let asked_at = self.progress.asked_at.unwrap_or(self.since);
        let mut state = match scan.state(libraries).await {
            Ok(state) => state,
            Err(err) => return self.failed(err.into()).await,
        };
        if !state.running {
            tokio::time::sleep(IDLE_FOR).await;
            state = match scan.state(libraries).await {
                Ok(state) => state,
                Err(err) => return self.failed(err.into()).await,
            };
        }
        if state.running && Utc::now() - asked_at <= WAITED_FOR {
            self.progress.seen = true;
            return self.still_running(asked_at).await;
        }
        if state.failed {
            self.progress.under_way = false;
            return self
                .failed(Failure::starr(
                    CODE_SCAN_FAILED,
                    "the scan broke off or ended with an error".to_owned(),
                ))
                .await;
        }
        let certain = self.progress.seen && !state.running;
        self.ended(asked_at, certain).await
    }

    /// Files in place before `began` had their scan: read what came of it.
    async fn ended(
        mut self,
        began: DateTime<Utc>,
        certain: bool,
    ) -> Result<Result<Done, Failure>, JobError> {
        // Reading may take longer than a run has: not again at once then.
        self.progress = ScanProgress {
            under_way: true,
            seen: certain,
            look_at: Some(Utc::now() + BETWEEN),
            ..self.progress
        };
        self.store(None).await?;
        let complete = self.read().await?;
        self.progress = ScanProgress {
            asked_at: self.progress.asked_at,
            settled_at: Some(began),
            covered_at: if certain && complete {
                Some(began)
            } else {
                self.progress.covered_at
            },
            epoch: self.progress.epoch,
            ..ScanProgress::default()
        };
        self.store(Some(began)).await?;
        Ok(Ok(Done::Scanned { certain }))
    }

    /// Read the server's albums now, and look whether orders have arrived.
    /// Whether everything was read.
    async fn read(&self) -> Result<bool, JobError> {
        inventory::read_now(self.ctx, self.openers, self.server.service_id).await
    }
}
