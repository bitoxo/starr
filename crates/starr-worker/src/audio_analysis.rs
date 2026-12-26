//! `audio.analyse`: measures the tracks of the music servers, one after the
//! other ([`crate::audio`]), while an admin has it on and only in its part of
//! the day.
//!
//! What came of a track is stored at once, so every run goes on where the
//! last one stopped, however that ended. A run begins no track after half an
//! hour, and the next one goes on. When the window closes or an admin
//! turns the analysis off, the track in progress is dropped.
//!
//! What a server or this machine cannot do ends the run and counts against no
//! track. Only the server tells whether a file that cannot be fetched is the
//! file's trouble or its own: it is asked for one that worked before.
//!
//! Reads from the servers only, so paused writes do not stop it. Neither logs
//! nor the report name a track.

use chrono::{DateTime, TimeDelta, Utc};
use starr_core::audio::AnalysisWindow;
use starr_core::jobs::{JobKind, RunState, Trigger};
use starr_db::jobs::NewJob;
use starr_db::runs::{Run, RunFilter};
use starr_db::track_sound::{Analyser, Pace, SoundCounts, Turn};
use starr_db::{Database, DbError};

use crate::{adapters, tracks};

#[cfg(unix)]
mod measure;
#[cfg(unix)]
pub(crate) use measure::run;

/// Why the tracks of a server cannot be measured now. Nothing here is a
/// track's fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// It does not answer, or does not hand out its files.
    Server,
    /// It refuses Starr's login.
    Login,
    /// Too little space for a temporary file, or it cannot be written.
    Disk,
    /// Starr's own analysis does not start, or fails with every track.
    Analysis,
}

impl Problem {
    const ALL: [Self; 4] = [Self::Server, Self::Login, Self::Disk, Self::Analysis];

    /// Its code in the report.
    const fn code(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Login => "login",
            Self::Disk => "disk",
            Self::Analysis => "analysis",
        }
    }
}

/// What the analysis is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Off,
    /// On, but no connected music server hands out its files.
    NoServer,
    /// On, but Starr has not read the list of tracks yet.
    NoTracks,
    Running,
    /// For the window, or within it for the next run.
    Waiting,
    /// The window is open, but the last run ended with a problem. It is tried
    /// again.
    Stuck,
    /// Every track is measured or left alone.
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub state: State,
    /// The window that is open, or the next one with work; `None` while the
    /// analysis is off.
    pub window: Option<AnalysisWindow>,
    /// What ended the last run early.
    pub problem: Option<Problem>,
    pub counts: SoundCounts,
    /// About how many more windows it takes, an open one included. `None`
    /// without enough to go by, and while nothing goes on.
    pub nights_left: Option<u32>,
}

/// The music servers whose tracks are measured. None where Starr has no way
/// to run its child process.
pub async fn services(db: &Database) -> Result<Vec<i64>, DbError> {
    let mut ids = Vec::new();
    if !cfg!(unix) {
        return Ok(ids);
    }
    for id in tracks::services(db).await? {
        if let Some(service) = db.get_service(id).await?
            && adapters::has_audio(&service.adapter_type)
        {
            ids.push(id);
        }
    }
    Ok(ids)
}

/// Queue a run now; it does nothing outside the window.
pub async fn enqueue(db: &Database) -> Result<(), DbError> {
    let now = Utc::now();
    let kind = JobKind::AudioAnalyse;
    let job = NewJob {
        kind: kind.name(),
        payload: "{}",
        unique_key: Some(&kind.unique_key()),
        trigger: Trigger::Manual,
        run_after: now,
        max_attempts: kind.spec().max_attempts,
    };
    db.enqueue_job(&job, now).await?;
    Ok(())
}

/// What [`crate::audio`] runs. A track is done once it is measured by this
/// one, its figures and its vector.
pub(crate) const ANALYSER: Analyser = Analyser {
    version: starr_audio::VERSION,
    model: starr_audio::MODEL,
    model_version: starr_audio::MODEL_VERSION,
};

fn turn(window: AnalysisWindow, now: DateTime<Utc>) -> Turn {
    Turn {
        analyser: ANALYSER,
        since: window.from,
        left: window.until - now,
    }
}

/// Whether the window is open and a track waits for its turn in it.
pub(crate) async fn has_work(db: &Database, now: DateTime<Utc>) -> Result<bool, DbError> {
    let Some(window) = db.analysis_setting().await?.open_window(now) else {
        return Ok(false);
    };
    for id in services(db).await? {
        let next = db.next_track_to_measure(id, turn(window, now)).await?;
        if next.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// What the analysis is doing and how far it is.
pub async fn status(db: &Database, now: DateTime<Utc>) -> Result<Status, DbError> {
    let setting = db.analysis_setting().await?;
    let services = services(db).await?;
    let mut counts = SoundCounts::default();
    for id in &services {
        counts += db.sound_counts(*id, ANALYSER, setting.length()).await?;
    }
    let runs = db.list_runs(RunFilter {
        kind: Some(JobKind::AudioAnalyse.name()),
        limit: 2,
        ..RunFilter::default()
    });
    let runs = runs.await?;
    let running = runs.first().is_some_and(|r| r.state == RunState::Running);
    let problem_of = |run: Option<&Run>| problem_in(run?.report.as_ref()?);
    let problem = problem_of(runs.first());
    // A run that is only trying again does not mean it goes on.
    let hindered = problem_of(runs.get(usize::from(running))).is_some();
    let mut window = setting.window(now);
    let state = if !setting.on {
        State::Off
    } else if services.is_empty() {
        State::NoServer
    } else if counts.total == 0 {
        State::NoTracks
    } else if running {
        State::Running
    } else if counts.waiting() == 0 {
        State::Done
    } else if has_work(db, now).await? {
        if problem.is_some() {
            State::Stuck
        } else {
            State::Waiting
        }
    } else {
        // Whatever is left was tried in this window already.
        if let Some(open) = window.filter(|window| window.is_open(now)) {
            window = setting.window(open.until);
        }
        State::Waiting
    };
    let nights_left = match state {
        // While something keeps it from going on, nobody knows.
        State::Running | State::Waiting if !hindered => {
            let open = window.filter(|window| window.is_open(now));
            let open = open.map(|window| window.until - now);
            let pace = db.sound_pace().await?;
            nights_left(counts.music_left, open, setting.length(), pace)
        }
        _ => None,
    };
    Ok(Status {
        state,
        window,
        problem,
        counts,
        nights_left,
    })
}

/// So much time of runs tells how fast they are; where a window is shorter,
/// most of one does.
const ENOUGH: TimeDelta = TimeDelta::hours(1);

/// Beyond this many nights an estimate is only told in steps of five.
const EXACT_NIGHTS: u32 = 10;

/// About how many windows of this `length` it takes to measure this much
/// music, at the pace of the latest runs, `open` being what is left of the one
/// that is open: that counts as one. The hours may have changed since those
/// runs, and nights that brought nothing do not slow it down.
fn nights_left(
    music: TimeDelta,
    open: Option<TimeDelta>,
    length: TimeDelta,
    pace: Pace,
) -> Option<u32> {
    let enough = ENOUGH.min(length * 3 / 4);
    let running = u128::try_from(pace.running.num_seconds()).ok()?;
    let measured = u128::try_from(pace.music.num_milliseconds()).ok()?;
    if pace.running < enough || measured == 0 {
        return None;
    }
    let music = u128::try_from(music.num_milliseconds()).ok()?;
    let needed = i64::try_from((music * running).div_ceil(measured)).ok()?;
    let after = needed - open.map_or(0, |open| open.num_seconds());
    let whole = u64::try_from(after.max(0)).ok()?;
    let nights = whole.div_ceil(u64::try_from(length.num_seconds()).ok()?);
    let nights = u32::try_from(nights).ok()? + u32::from(open.is_some());
    Some(if nights > EXACT_NIGHTS {
        nights.next_multiple_of(5)
    } else {
        nights.max(1)
    })
}

/// The problem a stored report names.
fn problem_in(report: &serde_json::Value) -> Option<Problem> {
    let items = report["items"].as_array()?;
    let mut codes = items.iter().filter_map(|item| item["code"].as_str());
    codes.find_map(|code| Problem::ALL.into_iter().find(|p| p.code() == code))
}
