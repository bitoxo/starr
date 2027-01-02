//! EXPERIMENTAL: `starr sort`, the process that sorts what adapters
//! delivered into the music folder. It has a container of its own, opens no
//! port and no database, and speaks to Starr as any other service does
//! ([`client`]). What is done with the files is decided in `starr-sort`.
//!
//! One order at a time: wait until its folder is finished and at rest,
//! report `sorting`, sort, report the outcome, and only then clear up. So
//! whatever ends the process, the next one finds either the finished folder
//! or, in `starr-sort`'s own notes, the success it has to report.

mod album;
mod client;
mod corrections;
mod decisions;
mod findings;
mod incoming;
mod text;
mod verdict;

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{NaiveDate, Utc};
use rustix::fs::{FlockOperation, Mode, flock};
use rustix::io::Errno;
use secrecy::{ExposeSecret, SecretString};
use starr_core::sorting::kept_old;
use starr_sort::choose::{HeardLength, Quality, Wishes};
use starr_sort::{Folders, Instead, Order, Problem, Rejected, Seen, Sorted, Tagger};
use tokio::time::{Instant, sleep};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use self::client::{About, Decision, Listed, RefusedFiles, Report, Standing, Starr, Status, Trip};
use self::corrections::Taking;
use self::decisions::{Wanted, delivered, returned, taken};
use self::findings::{basis, findings, held};
use self::incoming::{Incoming, KEPT_OLD, Pending, Place};
use self::text::CHANGED;
use self::verdict::{Asked, Verdict, no_editions, verdict};
use crate::config::SortSettings;

/// First pause after an outage and after trouble with an order; each doubles
/// up to its longest.
const AWAY: (Duration, Duration) = (Duration::from_secs(2), Duration::from_mins(5));
const TROUBLE: (Duration, Duration) = (Duration::from_mins(1), Duration::from_mins(30));
/// Between two tries to become the only sorter.
const LOCK_WAIT: Duration = Duration::from_secs(15);
/// How often a running sorter says that it runs, and how old that may be.
const BEAT: Duration = Duration::from_secs(30);
const BEAT_AGE: u64 = 180;
const MAX_KEY: u64 = 4096;
/// More orders than any wishlist has.
const MAX_ORDERS: usize = 100_000;
/// So often in a row files may change while they are sorted.
const MAX_WAITS: u32 = 3;
/// Names in one line of the log, and in all lines of one kind at a time.
const NAMES_IN_LINE: usize = 10;
const MAX_NAMES: usize = 100;

/// Why the sorter ends; every start would end the same way until somebody
/// changes something.
#[derive(Debug, thiserror::Error)]
pub enum Stop {
    #[error("{0}")]
    Settings(String),
    #[error(
        "Starr does not accept the key. Give the sorter the key Starr showed when it was added; a new key makes the old one stop"
    )]
    Key,
    #[error(
        "this is the key of the service \"{0}\", which is no sorter. Add a service with the role sorter and use its key"
    )]
    Role(String),
    #[error("{0}")]
    Folders(String),
    #[error(
        "Starr speaks version {0} of the interface and this sorter version 2. Run both from the same image"
    )]
    Version(u64),
    #[error("this Starr has nothing for a sorter: it needs 0.17.0 or later at STARR_SORT_URL")]
    NoInterface,
}

impl Stop {
    /// The exit code; documented in `sorter.md`.
    #[must_use]
    pub fn code(&self) -> i32 {
        match self {
            Self::Settings(_) => 2,
            Self::Key | Self::Role(_) => 3,
            Self::Folders(_) => 4,
            Self::Version(_) | Self::NoInterface => 5,
        }
    }
}

/// How long the sorter waits for what. Not for operators: a value of its own
/// so that tests need not wait.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// Between two looks at the list and the folders.
    pub poll: Duration,
    /// How long a finished folder must not change.
    pub settle: Duration,
    /// How long a delivered order may be without a finished folder, and a
    /// finished folder without rest.
    pub missing: Duration,
    /// Between two readings of the whole list.
    pub whole_list: Duration,
    /// Between two readings of an order's editions, which all services
    /// share a limit for.
    pub details: Duration,
    /// How long nothing may have changed in a folder an adapter left behind:
    /// one that was asleep may go on before it hears that it is too late.
    pub idle: Duration,
    /// Between two calls while a round goes on: by them Starr knows that the
    /// sorter runs (`SORTER_SILENT_AFTER`).
    pub call: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            poll: Duration::from_secs(30),
            settle: Duration::from_secs(10),
            missing: Duration::from_hours(1),
            whole_list: Duration::from_hours(12),
            details: Duration::from_secs(12),
            idle: Duration::from_hours(24),
            call: Duration::from_mins(1),
        }
    }
}

/// The filter for the sorter's log. Its own lines tell an outage once; the
/// HTTP client would tell each try.
#[must_use]
pub fn log_filter(chosen: &str) -> String {
    if chosen.contains("starr_adapter_kit") {
        chosen.to_owned()
    } else {
        format!("{chosen},starr_adapter_kit=off")
    }
}

/// Runs until `shutdown`, or carries out `--set-up`.
pub async fn run(settings: &SortSettings, shutdown: &CancellationToken) -> Result<(), Stop> {
    readable_for_others();
    let folders = Folders {
        incoming: settings.incoming.clone(),
        music: settings.music.clone(),
        bin: settings.bin.clone(),
    };
    if settings.set_up {
        check_folders(&folders)?;
        set_up(&folders)?;
        println!("The folders are set up. Start the sorter without --set-up now.");
        return Ok(());
    }
    let starr = connect(settings)?;
    check_folders(&folders)?;
    starr_sort::check(&folders).map_err(|problem| refused(&problem))?;
    if !Incoming::new(folders.incoming.clone()).is_set_up() {
        return Err(refused(&Problem::NotSetUp));
    }
    let program = std::env::current_exe()
        .map_err(|err| Stop::Settings(format!("cannot find Starr's own binary: {err}")))?;
    if rustix::process::geteuid().is_root() {
        tracing::warn!("the sorter runs as root; give it an ordinary user");
    }
    beating(async {
        let Some(_locks) = only_one(&folders, shutdown).await else {
            return Ok(());
        };
        tracing::info!(version = starr_core::VERSION, "sorter started");
        let mut sorter = Sorter::new(starr, folders, Tagger::new(program), Timing::default());
        while !shutdown.is_cancelled() {
            let wait = sorter.round(shutdown).await?;
            tokio::select! {
                () = sleep(wait) => {}
                () = shutdown.cancelled() => {}
            }
        }
        tracing::info!("sorter stopped");
        Ok(())
    })
    .await
}

/// Marks the folders, so that one that is not mounted is told from an empty
/// one. Only on the admin's word.
pub fn set_up(folders: &Folders) -> Result<(), Stop> {
    starr_sort::set_up(folders).map_err(|problem| refused(&problem))?;
    let marked = Incoming::new(folders.incoming.clone()).set_up();
    marked.map_err(|err| refused(&err.into()))
}

/// A music server under another user must be able to read what the sorter
/// makes. Whether the group may write is left as it was.
fn readable_for_others() {
    let writes = Mode::WGRP | Mode::WOTH;
    let before = rustix::process::umask(writes);
    rustix::process::umask(before & writes);
}

fn connect(settings: &SortSettings) -> Result<Starr, Stop> {
    let missing = |name: &str| Stop::Settings(format!("{name} is not set"));
    let url = settings
        .url
        .clone()
        .ok_or_else(|| missing("STARR_SORT_URL"))?;
    let key = settings
        .key
        .as_ref()
        .filter(|key| !key.expose_secret().trim().is_empty());
    let key = match (key, &settings.key_file) {
        (Some(_), Some(_)) => {
            let both = "set either STARR_SORT_KEY or STARR_SORT_KEY_FILE, not both";
            return Err(Stop::Settings(both.to_owned()));
        }
        (Some(key), None) => key.expose_secret().trim().into(),
        (None, Some(path)) => read_key(path)?,
        (None, None) => return Err(missing("STARR_SORT_KEY or STARR_SORT_KEY_FILE")),
    };
    Starr::new(url, key).map_err(|err| Stop::Settings(format!("cannot use the key: {err}")))
}

fn read_key(path: &Path) -> Result<SecretString, Stop> {
    use std::io::Read;
    let bad = |why: String| Stop::Settings(format!("the key file {}: {why}", path.display()));
    let file = File::open(path).map_err(|err| bad(err.kind().to_string()))?;
    let mut text = String::new();
    file.take(MAX_KEY)
        .read_to_string(&mut text)
        .map_err(|err| bad(err.kind().to_string()))?;
    match text.trim() {
        "" => Err(bad("is empty".to_owned())),
        key => Ok(key.into()),
    }
}

fn refused(problem: &Problem) -> Stop {
    Stop::Folders(match problem {
        Problem::NotSetUp => "one of the folders was never set up, or is not mounted. If all three are mounted, run `starr sort --set-up` once".to_owned(),
        Problem::FoldersOverlap => "incoming, music folder and bin must not lie inside each other".to_owned(),
        problem => problem.to_string(),
    })
}

/// All there, and files can be made and deleted in them.
fn check_folders(folders: &Folders) -> Result<(), Stop> {
    for (what, folder) in [
        ("incoming folder", &folders.incoming),
        ("music folder", &folders.music),
        ("bin", &folders.bin),
    ] {
        let bad = |why: &str| Stop::Folders(format!("the {what} {}: {why}", folder.display()));
        if !fs::metadata(folder).is_ok_and(|found| found.is_dir()) {
            return Err(bad("is no folder, or cannot be reached. Is it mounted?"));
        }
        let probe = folder.join(format!(".starr-probe-{}", Uuid::new_v4()));
        File::create_new(&probe)
            .and_then(|_| fs::remove_file(&probe))
            .map_err(|err| {
                let user = rustix::process::geteuid().as_raw();
                bad(&format!("user {user} cannot write there ({})", err.kind()))
            })?;
    }
    Ok(())
}

/// Waits until no other sorter uses these folders; a second one started by
/// mistake then does no harm, and one that is replaced ends first. The locks
/// end with the process. `None` on shutdown.
async fn only_one(folders: &Folders, shutdown: &CancellationToken) -> Option<Vec<File>> {
    let mut told = false;
    loop {
        match lock(folders) {
            Ok(locks) => {
                if locks.len() < 2 {
                    tracing::info!(
                        "the file system cannot lock folders: nothing would keep a second sorter from working on them too"
                    );
                }
                return Some(locks);
            }
            Err(folder) => {
                if !told {
                    tracing::warn!(folder = %folder.display(), "another sorter uses this folder; waiting for it to end");
                }
                told = true;
            }
        }
        tokio::select! {
            () = sleep(LOCK_WAIT) => {}
            () = shutdown.cancelled() => return None,
        }
    }
}

/// Locks both folders, or says which one is taken.
fn lock(folders: &Folders) -> Result<Vec<File>, PathBuf> {
    let mut locks = Vec::new();
    for folder in [&folders.incoming, &folders.music] {
        // Not every network share can lock. To refuse them would shut out
        // many; the admin is told instead.
        let Ok(open) = File::open(folder) else {
            continue;
        };
        match flock(&open, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => locks.push(open),
            Err(Errno::WOULDBLOCK) => return Err(folder.clone()),
            Err(_) => {}
        }
    }
    Ok(locks)
}

/// In the container's own temporary folder: the music disk may sleep.
fn beat_file() -> PathBuf {
    std::env::temp_dir().join("starr-sort.alive")
}

/// Whether a sorter in this container said lately that it runs.
#[must_use]
pub fn is_running() -> bool {
    let last = fs::read_to_string(beat_file()).ok();
    let last = last.and_then(|text| text.trim().parse::<u64>().ok());
    last.is_some_and(|last| now().abs_diff(last) <= BEAT_AGE)
}

fn now() -> u64 {
    u64::try_from(Utc::now().timestamp()).unwrap_or(0)
}

/// By a rename, which replaces a link instead of following it.
fn beat(file: &Path) -> io::Result<()> {
    let part = file.with_extension(std::process::id().to_string());
    let _ = fs::remove_file(&part);
    let mut new = File::create_new(&part)?;
    io::Write::write_all(&mut new, now().to_string().as_bytes())?;
    fs::rename(&part, file)
}

/// Says every now and then that `work` still goes on.
async fn beating<T>(work: impl Future<Output = T>) -> T {
    let file = beat_file();
    let mut work = std::pin::pin!(work);
    let mut told = false;
    loop {
        if let Err(err) = beat(&file)
            && !std::mem::replace(&mut told, true)
        {
            tracing::warn!(file = %file.display(), error = %err, "the health check cannot work");
        }
        tokio::select! {
            done = &mut work => {
                let _ = fs::remove_file(&file);
                return done;
            }
            () = sleep(BEAT) => {}
        }
    }
}

/// Calls Starr every now and then while `work` goes on, which can be silent
/// for long: a large album on a slow disk. What the answer is does not
/// matter: `work` finds out by itself.
async fn calling<T>(starr: &Starr, every: Duration, work: impl Future<Output = T>) -> T {
    let calls = async {
        loop {
            sleep(every).await;
            let _ = starr.folders().await;
        }
    };
    tokio::select! {
        done = work => done,
        never = calls => never,
    }
}

/// `first`, doubled with every failure before, up to `longest`.
fn pause((first, longest): (Duration, Duration), failures: u32) -> Duration {
    first
        .saturating_mul(2_u32.saturating_pow(failures.min(16)))
        .min(longest)
}

/// An order as the sorter has it.
#[derive(Debug)]
struct Open {
    /// `None` until Starr was asked for it.
    release_group: Option<Uuid>,
    id: i64,
    status: Option<Status>,
    /// Which delivery it is; `None` until Starr was asked for it.
    delivery: Option<i64>,
    /// The admin's last answer about it.
    decision: Option<Decision>,
    /// Its files went back as this delivery and are to be asked about.
    revived: Option<i64>,
    /// The admin has put files there, and the sorter may take the order but
    /// does not have it yet.
    candidate: bool,
    /// The files tried last were the admin's.
    own: bool,
    /// They went back once, and the admin takes them as they are.
    take: bool,
    /// The mark of the delivery an adapter reported, and what its folder
    /// looked like. Anything else in there was changed by the admin and does
    /// not go back.
    begun: Option<(String, u64)>,
    /// Since when there is no finished folder.
    missing: Option<Instant>,
    /// The folder as it was, and since when it has been so.
    look: Option<(u64, Instant)>,
    /// Since when it keeps changing.
    unrest: Option<Instant>,
    /// So often in a row it changed while it was sorted.
    waits: u32,
    /// The mark of the delivery that was tried and stays where it is.
    tried: Option<String>,
    /// What keeps the order from being sorted without being its fault.
    trouble: Option<String>,
    troubles: u32,
    not_before: Option<Instant>,
}

impl Open {
    fn new(listed: &Listed) -> Self {
        Self {
            release_group: listed.release_group,
            status: listed.status,
            delivery: Some(listed.delivery),
            decision: listed.decision.clone(),
            revived: listed.revived,
            candidate: false,
            ..Self::candidate(listed.id)
        }
    }

    fn candidate(id: i64) -> Self {
        Self {
            release_group: None,
            id,
            status: None,
            delivery: None,
            decision: None,
            revived: None,
            candidate: true,
            own: false,
            take: false,
            begun: None,
            missing: None,
            look: None,
            unrest: None,
            waits: 0,
            tried: None,
            trouble: None,
            troubles: 0,
            not_before: None,
        }
    }

    /// The files are as a service brought them, nobody said anything to them,
    /// and Starr knows of no question about them. After a restart nobody can
    /// tell.
    fn is_untouched(&self, mark: &str, look: u64) -> bool {
        let begun = self.begun.as_ref();
        begun.is_some_and(|(begun, before)| begun == mark && *before == look)
            && self.decision.is_none()
            && matches!(self.status, Some(Status::Delivered | Status::Sorting))
    }

    /// Nothing about it is new in the list.
    fn is_as(&self, listed: &Listed) -> bool {
        !self.candidate
            && self.status == listed.status
            && self.delivery == Some(listed.delivery)
            && self.decision == listed.decision
    }

    /// What the admin decided about files in this state, and whether there is
    /// a decision about another one.
    fn decision_on(&self, state: &str) -> (Option<Decision>, bool) {
        let decision = self.decision.clone();
        let decision = decision.filter(|d| d.edition.is_some() || d.replace.is_some());
        let changed = decision.as_ref().is_some_and(|d| d.basis != state);
        (decision.filter(|_| !changed), changed)
    }

    /// `starr-sort` remembers a success under it. Made of the album too, so
    /// that a number another Starr gave out is no success of this album.
    fn key(&self) -> Uuid {
        let id = u128::from(self.id.cast_unsigned());
        Uuid::from_u128(self.release_group.unwrap_or_default().as_u128() ^ id)
    }

    /// An adapter reported this delivery. What counts is how it was the
    /// first time: the admin may have changed it since.
    fn begin(&mut self, mark: &str, look: u64) {
        if self.begun.as_ref().is_none_or(|(begun, _)| begun != mark) {
            self.begun = Some((mark.to_owned(), look));
        }
    }

    /// The delivery that went back whose files are in question again and are
    /// not in their place yet. Once anything marked lies there, it is what
    /// the admin made of it.
    fn to_bring_back(&self, incoming: &Incoming, own: Place, brought: Place) -> Option<i64> {
        let begins = matches!(self.status, Some(Status::Delivered | Status::Sorting));
        let empty = |place| matches!(incoming.done(place), Ok(None));
        self.revived
            .filter(|_| begins && empty(own) && empty(brought))
    }

    /// Something changed while it was at work: look again, but not for ever.
    fn changed(&mut self, place: Place) -> Go {
        self.look = None;
        self.waits += 1;
        if self.waits < MAX_WAITS {
            return Go::Soon;
        }
        self.troubled(restless(place));
        Go::On
    }

    fn troubled(&mut self, line: String) {
        tracing::warn!(order = self.id, "{line}");
        self.trouble = Some(line);
        self.not_before = Some(Instant::now() + pause(TROUBLE, self.troubles));
        self.troubles += 1;
    }
}

impl From<client::Quality> for Quality {
    fn from(quality: client::Quality) -> Self {
        match quality {
            client::Quality::Best => Self::Best,
            client::Quality::Lossless => Self::Lossless,
            client::Quality::Compact => Self::Compact,
        }
    }
}

/// Whether the next order is worth a try.
#[derive(Debug, PartialEq, Eq)]
enum Go {
    On,
    /// Look again soon: a folder has to come to rest.
    Soon,
    /// What is wrong is wrong for all.
    Stop,
}

/// What Starr hears about the sorter itself.
#[derive(Debug, PartialEq, Eq)]
enum State {
    Ready,
    /// The admin has to do something: what it is.
    Attention(String),
}

/// The sorter between two rounds.
#[derive(Debug)]
pub struct Sorter {
    starr: Starr,
    folders: Folders,
    incoming: Incoming,
    tagger: Tagger,
    timing: Timing,
    orders: BTreeMap<i64, Open>,
    next: Option<String>,
    /// When the whole list was read because it was time to.
    whole_at: Option<Instant>,
    /// The list may have changed in a way `next` does not tell.
    relist: bool,
    /// What Starr was told last about this sorter.
    said: Option<State>,
    /// Starr answered once.
    welcome: Option<client::Welcome>,
    outages: u32,
    details_at: Option<Instant>,
    /// Folders the log has named.
    named: HashSet<String>,
    /// Reports on deliveries that were set aside and that Starr has not heard.
    returning: BTreeMap<i64, Report>,
    unfinished: Unfinished,
    /// Nobody has looked lately for what adapters left behind.
    may_be_abandoned: bool,
    /// What admins took back. The album of each waits for it.
    corrections: BTreeMap<Uuid, Taking>,
}

/// What an earlier run may have left half done in the music folder. It is
/// finished whether or not its order is still there.
#[derive(Debug)]
struct Unfinished {
    /// Nobody has looked since the start, or since something went wrong.
    may_be: bool,
    /// Why it cannot be finished.
    trouble: Option<String>,
    tries: u32,
    not_before: Option<Instant>,
}

impl Unfinished {
    fn troubled(&mut self, line: String) {
        tracing::warn!("{line}");
        self.trouble = Some(line);
        self.not_before = Some(Instant::now() + pause(TROUBLE, self.tries));
        self.tries += 1;
    }
}

impl Sorter {
    fn new(starr: Starr, folders: Folders, tagger: Tagger, timing: Timing) -> Self {
        Self {
            incoming: Incoming::new(folders.incoming.clone()),
            starr,
            folders,
            tagger,
            timing,
            orders: BTreeMap::new(),
            next: None,
            whole_at: None,
            relist: false,
            said: None,
            welcome: None,
            outages: 0,
            details_at: None,
            named: HashSet::new(),
            returning: BTreeMap::new(),
            unfinished: Unfinished {
                may_be: true,
                trouble: None,
                tries: 0,
                not_before: None,
            },
            may_be_abandoned: false,
            corrections: BTreeMap::new(),
        }
    }

    /// For tests: a sorter for `settings` with waits and a child of theirs.
    #[doc(hidden)]
    pub fn with(settings: &SortSettings, tagger: Tagger, timing: Timing) -> Result<Self, Stop> {
        let folders = Folders {
            incoming: settings.incoming.clone(),
            music: settings.music.clone(),
            bin: settings.bin.clone(),
        };
        Ok(Self::new(connect(settings)?, folders, tagger, timing))
    }

    /// Reads the list and does what can be done; returns how long to wait
    /// before the next round. Ends early, between two orders, on `shutdown`.
    pub async fn round(&mut self, shutdown: &CancellationToken) -> Result<Duration, Stop> {
        let (starr, call) = (self.starr.clone(), self.timing.call);
        let why = match calling(&starr, call, Box::pin(self.work(shutdown))).await {
            Ok(wait) => {
                if std::mem::take(&mut self.outages) > 0 {
                    tracing::info!("Starr answers again");
                }
                return Ok(wait);
            }
            Err(Trip::Stop(stop)) => return Err(stop),
            Err(Trip::Slow(wait)) => {
                tracing::debug!(?wait, "Starr asks to wait");
                self.relist = true;
                return Ok(wait);
            }
            Err(Trip::NotFound) if self.welcome.is_none() => return Err(Stop::NoInterface),
            Err(Trip::NotFound) => "404".to_owned(),
            Err(Trip::Away(why) | Trip::Refused(why)) => why,
        };
        if self.outages == 0 {
            tracing::warn!(why, "no answer from Starr; trying again until there is one");
        }
        let wait = pause(AWAY, self.outages);
        self.outages += 1;
        // It may be another Starr afterwards, or an older state of it.
        self.relist = true;
        self.said = None;
        Ok(wait)
    }

    async fn work(&mut self, shutdown: &CancellationToken) -> Result<Duration, Trip> {
        self.resume().await;
        self.say_state().await?;
        let due = self.read_list().await?;
        self.find_own().await?;
        if due {
            // The list said nothing of the bin if the sorter is paused.
            self.said = None;
            self.say_state().await?;
            self.tidy().await;
            self.may_be_abandoned = true;
        }
        self.correct(shutdown).await?;
        self.say_state().await?;
        let mut wait = self.timing.poll;
        let ids: Vec<i64> = self.orders.keys().copied().collect();
        for id in ids {
            if shutdown.is_cancelled() {
                break;
            }
            let go = self.step(id, shutdown).await?;
            self.say_state().await?;
            match go {
                Go::On => {}
                Go::Soon => wait = wait.min(self.timing.settle),
                Go::Stop => break,
            }
        }
        // Last, so that it holds up no album; and again if Starr goes away.
        if self.may_be_abandoned && !shutdown.is_cancelled() {
            self.put_abandoned_away(shutdown).await?;
            self.may_be_abandoned = false;
        }
        Ok(wait)
    }

    async fn resume(&mut self) {
        let left = &mut self.unfinished;
        if !left.may_be || left.not_before.is_some_and(|at| Instant::now() < at) {
            return;
        }
        let (folders, tagger) = (self.folders.clone(), self.tagger.clone());
        let done = off_thread(move || Ok(starr_sort::resume(&folders, &tagger, today()))).await;
        match done {
            Ok(Ok(())) => (left.may_be, left.trouble, left.tries) = (false, None, 0),
            Ok(Err(Problem::Unfinished { folder, detail })) => {
                left.troubled(format!("Cannot finish {folder}: {detail}"));
            }
            // The run of a container that is just being replaced.
            Ok(Err(Problem::Busy)) if left.tries == 0 => {
                left.not_before = Some(Instant::now() + pause(TROUBLE, 0));
                left.tries += 1;
            }
            Ok(Err(problem)) => {
                left.troubled(format!("Cannot look for unfinished work: {problem}"));
            }
            Err(err) => left.troubled(format!("Cannot look for unfinished work: {err}")),
        }
    }

    /// Tells Starr whether the admin is needed, when that has changed.
    async fn say_state(&mut self) -> Result<(), Trip> {
        let trouble = self.orders.values().find_map(|open| open.trouble.clone());
        let trouble = trouble.or_else(|| self.correction_trouble());
        let trouble = trouble.or_else(|| self.unfinished.trouble.clone());
        let state = trouble.map_or(State::Ready, State::Attention);
        if self.said.as_ref() == Some(&state) {
            return Ok(());
        }
        let attention = match &state {
            State::Ready => None,
            State::Attention(line) => Some(line.as_str()),
        };
        let welcome = self.starr.hello(attention).await?;
        if welcome.role != "sorter" {
            return Err(Trip::Stop(Stop::Role(welcome.name)));
        }
        if self.welcome.is_none() {
            tracing::info!(name = welcome.name, "connected to Starr");
        }
        self.welcome = Some(welcome);
        self.said = Some(state);
        Ok(())
    }

    /// Returns whether the whole list was read because it was time to.
    async fn read_list(&mut self) -> Result<bool, Trip> {
        let due = self
            .whole_at
            .is_none_or(|at| at.elapsed() >= self.timing.whole_list);
        let whole = due || self.relist;
        let mut since = self.next.clone().filter(|_| !whole);
        let mut found = Vec::new();
        let (mut corrections, mut editions);
        loop {
            let page = self.starr.page(since.as_deref()).await?;
            found.extend(page.orders);
            (corrections, editions) = (page.corrections, page.other_editions);
            let stuck = since.as_ref() == Some(&page.next) || found.len() > MAX_ORDERS;
            since = Some(page.next);
            if !page.more {
                break;
            }
            if stuck {
                return Err(Trip::Away("the list has no end".to_owned()));
            }
        }
        self.next = since;
        self.take_corrections(corrections, editions);
        let mut before = if whole {
            std::mem::take(&mut self.orders)
        } else {
            BTreeMap::new()
        };
        for listed in found.into_iter().filter(|listed| listed.id > 0) {
            let id = listed.id;
            let open = before.remove(&id).or_else(|| self.orders.remove(&id));
            let mut open = match open {
                Some(mut open) if open.is_as(&listed) => {
                    if !whole {
                        // In the list once more without any news: the admin
                        // wants it tried now.
                        open.not_before = None;
                        self.unfinished.not_before = None;
                    }
                    open
                }
                open => Open {
                    begun: open.and_then(|open| open.begun),
                    ..Open::new(&listed)
                },
            };
            if due {
                // Something else than the delivery may have changed, for
                // example the music folder.
                open.tried = None;
            }
            self.orders.insert(id, open);
        }
        // Whether the sorter may still take them is found out next.
        before.retain(|_, open| open.candidate);
        self.orders.append(&mut before);
        if whole {
            self.report_pending().await?;
        }
        self.relist = false;
        if due {
            self.whole_at = Some(Instant::now());
        }
        Ok(due)
    }

    /// Looks for files the admin put there, for orders the sorter may take.
    async fn find_own(&mut self) -> Result<(), Trip> {
        let incoming = self.incoming.clone();
        // What cannot be looked at is told by `tidy` and by each order.
        let found = off_thread(move || incoming.all()).await.unwrap_or_default();
        let is_held = |id: &i64| self.orders.get(id).is_some_and(|open| !open.candidate);
        // One that cannot be opened is told as soon as it is its turn.
        let own = found.finished.iter().chain(&found.closed);
        let own = own.filter(|place| place.own);
        let mut own: HashSet<i64> = own
            .map(|place| place.order)
            .filter(|id| *id > 0 && !is_held(id))
            .collect();
        if !own.is_empty() {
            let may_take: HashSet<i64> = self.starr.folders().await?.ids.into_iter().collect();
            own.retain(|id| may_take.contains(id));
        }
        self.orders
            .retain(|id, open| !open.candidate || own.contains(id));
        for id in own {
            self.orders.entry(id).or_insert_with(|| Open::candidate(id));
        }
        Ok(())
    }

    /// Tells Starr what an earlier run set aside but could not report.
    async fn report_pending(&mut self) -> Result<(), Trip> {
        let pending = self.incoming.pending().unwrap_or_else(|err| {
            tracing::warn!(error = %err, "cannot look at what was set aside");
            Vec::new()
        });
        for pending in pending {
            let begun = self.orders.get(&pending.order).is_some_and(|open| {
                let is_it = pending.delivery.is_none() || pending.delivery == open.delivery;
                open.status == Some(Status::Sorting) && is_it
            });
            if begun {
                let known = self.returning.remove(&pending.order);
                if pending.code == KEPT_OLD {
                    if let Some(report) = known.filter(|known| kept_old(&known.decisions)) {
                        self.give_back(&pending, &report).await?;
                    } else {
                        // What it was decided on is gone, and the next look
                        // leaves nothing to the sorter alone.
                        let back = self.incoming.undo(&pending, today());
                        let what = "cannot put a delivery back into its place";
                        log_failure(back, pending.order, what);
                    }
                    continue;
                }
                // After a restart nobody knows more than the code.
                let report = known
                    .filter(|report| report.code == Some(pending.code))
                    .unwrap_or_else(|| Report::new("returned", Some(pending.code), None));
                self.give_back(&pending, &report).await?;
            } else {
                // Starr knew, or wants something else by now.
                let settled = self.incoming.settle(&pending, today());
                log_failure(
                    settled,
                    pending.order,
                    "cannot put a returned delivery away",
                );
            }
        }
        Ok(())
    }

    /// Reports on the delivery as it was last read from Starr, so that Starr
    /// can tell when it has another one by now.
    async fn report(&self, id: i64, report: &Report) -> Result<Standing, Trip> {
        self.starr.report(id, report, &self.about(id)).await
    }

    fn about(&self, id: i64) -> About {
        let about = self.orders.get(&id).map(|open| About {
            delivery: open.delivery,
            decision: open.decision.as_ref().map(|decision| decision.id.clone()),
        });
        about.unwrap_or_default()
    }

    /// Files that went back as delivery `old` and are in question again
    /// return to their place. Returns whether they are there.
    async fn bring_back(&mut self, id: i64, old: i64) -> Result<bool, Trip> {
        // The list may be old: a service may have the album again, and write
        // there.
        if !self
            .is_taken(id, &Report::new("sorting", None, None))
            .await?
        {
            return Ok(false);
        }
        match self.incoming.bring_back(id, old, self.timing.idle, today()) {
            Ok(true) => Ok(true),
            Ok(false) => {
                let text = "The files that were sent back are no longer there";
                let gone = Report::new("returned", Some("incomplete"), Some(text));
                if self.is_taken(id, &gone).await? {
                    self.orders.remove(&id);
                }
                Ok(false)
            }
            Err(err) => {
                if let Some(open) = self.orders.get_mut(&id) {
                    let kind = err.kind();
                    open.troubled(format!("Cannot bring back what was sent back: {kind}"));
                }
                Ok(false)
            }
        }
    }

    /// Sets the delivery aside and reports.
    async fn give_back_as(
        &mut self,
        id: i64,
        code: &'static str,
        report: &Report,
    ) -> Result<(), Trip> {
        let Some(open) = self.orders.get_mut(&id) else {
            return Ok(());
        };
        let pending = Pending {
            order: id,
            delivery: open.delivery,
            code,
        };
        if let Err(err) = self.incoming.set_aside(&pending) {
            open.troubled(format!("Cannot move incoming/{id}: {}", err.kind()));
            return Ok(());
        }
        self.give_back(&pending, report).await
    }

    /// Reports a delivery that was set aside, as returned or as not needed.
    async fn give_back(&mut self, pending: &Pending, report: &Report) -> Result<(), Trip> {
        let id = pending.order;
        let standing = match self.report(id, report).await {
            Ok(standing) => standing,
            Err(Trip::Refused(why)) => {
                // All of it again later.
                let back = self.incoming.undo(pending, today());
                log_failure(back, id, "cannot put a delivery back into its place");
                if let Some(open) = self.orders.get_mut(&id) {
                    open.troubled(format!("Starr refused a report on order {id}: {why}"));
                }
                return Ok(());
            }
            Err(trip) => {
                self.returning.insert(id, report.clone());
                return Err(trip);
            }
        };
        self.orders.remove(&id);
        let put_away = if standing == Standing::Withdrawn {
            self.relist = true;
            self.incoming.undo(pending, today())
        } else {
            tracing::info!(
                order = id,
                code = report.code,
                message = report.message,
                "set aside"
            );
            self.incoming.settle(pending, today())
        };
        log_failure(put_away, id, "cannot put a returned delivery away");
        Ok(())
    }

    /// Twice a day: deletes what is old enough, and names in the log what
    /// lies in the incoming folder without an order: each folder once, and
    /// after [`MAX_NAMES`] the others the next time.
    async fn tidy(&mut self) {
        let (folders, incoming) = (self.folders.clone(), self.incoming.clone());
        let keep: Vec<Uuid> = self.albums_to_correct().collect();
        // Starr does not say then what admins took back.
        let paused = self.welcome.as_ref().is_some_and(|now| now.paused);
        let all = off_thread(move || {
            let emptied = if paused {
                Ok(0)
            } else {
                starr_sort::empty_bin(&folders, today(), &keep)
            };
            match emptied {
                Ok(0) => {}
                Ok(folders) => tracing::info!(folders, "deleted from the bin after 30 days"),
                Err(err) => tracing::warn!(error = %err, "cannot empty the bin"),
            }
            if let Err(err) = incoming.clean(today()) {
                tracing::warn!(error = %err, "cannot delete old returned deliveries");
            }
            incoming.all()
        });
        let all = match all.await {
            Ok(all) => all,
            Err(err) => {
                tracing::warn!(error = %err, "cannot look into the incoming folder");
                return;
            }
        };
        let idle = all
            .finished
            .iter()
            .filter(|place| !self.orders.contains_key(&place.order));
        let idle: Vec<String> = idle.map(ToString::to_string).collect();
        // One that is gone is named again when it comes back.
        let there: HashSet<&String> = all.nameless.iter().chain(&idle).collect();
        self.named.retain(|name| there.contains(name));
        let mut tell = |names: &[String], what: &str| {
            let (count, lines) = news(names, &mut self.named);
            for names in lines {
                tracing::info!(count, ?names, "{what}");
            }
        };
        tell(
            &all.nameless,
            "in the incoming folder, but not named after an order: left alone",
        );
        tell(
            &idle,
            "finished folders of albums the sorter has nothing to do for",
        );
    }

    /// Sets aside what adapters left in the folders of orders that nobody has
    /// any more. Any of them can be ordered again at any moment, and an
    /// adapter begin to write there: so Starr is asked anew before each, and
    /// the folder has to look then as it did before.
    async fn put_abandoned_away(&mut self, shutdown: &CancellationToken) -> Result<(), Trip> {
        let incoming = self.incoming.clone();
        // `tidy` has just told why nothing can be seen there.
        let found = off_thread(move || incoming.all()).await.unwrap_or_default();
        let brought = found.finished.iter().chain(&found.unfinished);
        let brought = brought.filter(|place| !place.own && place.order > 0);
        let mut left: Vec<i64> = brought
            .map(|place| place.order)
            .filter(|id| !self.orders.contains_key(id))
            .collect();
        if left.is_empty() {
            return Ok(());
        }
        let abandoned = self.starr.folders().await?.abandoned;
        left.retain(|id| abandoned.contains(id));
        for id in left {
            if shutdown.is_cancelled() {
                break;
            }
            if let Err(err) = self.put_away(id).await? {
                tracing::warn!(order = id, error = %err, "cannot put away what a service left in its folder");
            }
        }
        Ok(())
    }

    async fn put_away(&self, id: i64) -> Result<io::Result<()>, Trip> {
        let idle = self.timing.idle;
        let incoming = self.incoming.clone();
        let look = match off_thread(move || incoming.at_rest(id, idle)).await {
            Ok(Some(look)) => look,
            other => return Ok(other.map(drop)),
        };
        if !self.starr.folders().await?.abandoned.contains(&id) {
            return Ok(Ok(()));
        }
        let incoming = self.incoming.clone();
        let is_away =
            off_thread(move || {
                Ok(incoming.at_rest(id, idle)? == Some(look)
                    && incoming.put_away(id, look, today())?)
            });
        Ok(is_away.await.map(|is_away| {
            if is_away {
                tracing::info!(
                    order = id,
                    "nobody needs what a service left in its folder: kept in .starr-returned for 30 days"
                );
            }
        }))
    }

    /// Does what can be done now for order `id`.
    async fn step(&mut self, id: i64, shutdown: &CancellationToken) -> Result<Go, Trip> {
        let Some(open) = self.orders.get_mut(&id) else {
            return Ok(Go::On);
        };
        let now = Instant::now();
        if open.not_before.is_some_and(|at| now < at) {
            return Ok(Go::On);
        }
        if self.corrections.values().any(|taking| taking.is_for(id)) {
            return Ok(Go::On);
        }
        // Else every order would seem to be without files.
        if !self.incoming.is_set_up() {
            open.troubled("The incoming folder is not mounted, or was never set up".to_owned());
            return Ok(Go::Stop);
        }
        // What the admin put there counts more than what an adapter brought.
        let own = Place {
            order: id,
            own: true,
        };
        let brought = Place { own: false, ..own };
        if let Some(old) = open.to_bring_back(&self.incoming, own, brought)
            && !self.bring_back(id, old).await?
        {
            return Ok(Go::On);
        }
        let Some(open) = self.orders.get_mut(&id) else {
            return Ok(Go::On);
        };
        let found = match self.incoming.done(own) {
            Ok(None) if !open.candidate => (brought, self.incoming.done(brought)),
            found => (own, found),
        };
        let (place, mark) = match found {
            (place, Ok(Some(mark))) => (place, mark),
            (_, Ok(None)) => return self.without_files(own, brought).await,
            (place, Err(err)) => {
                open.troubled(format!("Cannot look into incoming/{place}: {}", err.kind()));
                return Ok(Go::On);
            }
        };
        open.missing = None;
        if open.tried.as_ref() == Some(&mark) {
            return Ok(Go::On);
        }
        let incoming = self.incoming.clone();
        let look = match off_thread(move || incoming.look(place)).await {
            Ok(look) => look,
            Err(err) => {
                open.troubled(format!("Cannot look into incoming/{place}: {}", err.kind()));
                return Ok(Go::On);
            }
        };
        match open.look {
            Some((before, since)) if before == look => {
                if now - since < self.timing.settle {
                    return Ok(Go::Soon);
                }
                open.unrest = None;
            }
            _ => {
                open.look = Some((look, now));
                if now - *open.unrest.get_or_insert(now) > self.timing.missing {
                    open.troubled(restless(place));
                    return Ok(Go::On);
                }
                return Ok(Go::Soon);
            }
        }
        self.attempt(place, mark, look, shutdown).await
    }

    /// There is no finished folder for the order.
    async fn without_files(&mut self, own: Place, brought: Place) -> Result<Go, Trip> {
        let id = own.order;
        let Some(open) = self.orders.get_mut(&id) else {
            return Ok(Go::On);
        };
        (open.look, open.tried, open.trouble) = (None, None, None);
        (open.unrest, open.waits) = (None, 0);
        if open.candidate {
            return Ok(Go::On);
        }
        let since = *open.missing.get_or_insert_with(Instant::now);
        if since.elapsed() < self.timing.missing {
            return Ok(Go::On);
        }
        // Of an order nobody delivered yet, nothing is missing.
        let expected = matches!(open.status, Some(Status::Delivered | Status::Sorting));
        if open.own && matches!(self.incoming.is_there(own), Ok(false)) {
            // The admin took the files away again: the adapters may try.
            let text = "The files put there by hand were taken away";
            let report = Report::new("returned", Some("incomplete"), Some(text));
            if self.is_taken(id, &report).await? {
                self.orders.remove(&id);
            }
        } else if expected {
            let text = format!(
                "There is no finished folder incoming/{brought} (with the file .done). Do adapter and sorter share the same incoming folder?"
            );
            let report = Report::new("rejected", Some("no_files"), Some(&text));
            self.stays(id, &report, None).await?;
        }
        Ok(Go::On)
    }

    /// Waits until Starr takes another question about editions. `false`:
    /// `shutdown` came first.
    async fn may_read_details(&self, shutdown: &CancellationToken) -> bool {
        let Some(at) = self.details_at else {
            return true;
        };
        tokio::select! {
            () = tokio::time::sleep_until(at + self.timing.details) => true,
            () = shutdown.cancelled() => false,
        }
    }

    /// The order as Starr has it now, taken over first if it is only a
    /// candidate; or what to do instead of sorting.
    async fn read_order(
        &mut self,
        place: Place,
        shutdown: &CancellationToken,
    ) -> Result<Result<client::Details, Go>, Trip> {
        let id = place.order;
        if !self.may_read_details(shutdown).await {
            return Ok(Err(Go::Stop));
        }
        let incoming = self.incoming.clone();
        let writable = off_thread(move || incoming.is_writable(place)).await;
        let Some(open) = self.orders.get_mut(&id) else {
            return Ok(Err(Go::On));
        };
        if !matches!(writable, Ok(true)) {
            let user = rustix::process::geteuid().as_raw();
            open.troubled(format!(
                "Cannot take files out of incoming/{place}: user {user} may not write there"
            ));
            return Ok(Err(Go::On));
        }
        // Only an order the sorter has can be looked at.
        if open.candidate {
            let begin = Report::new("sorting", None, None);
            if !self.is_taken(id, &begin).await? {
                return Ok(Err(Go::On));
            }
            tracing::info!(order = id, "takes the files put there by hand");
        }
        self.details_at = Some(Instant::now());
        let details = tokio::select! {
            details = self.starr.details(id) => details,
            () = shutdown.cancelled() => return Ok(Err(Go::Stop)),
        };
        let Some(open) = self.orders.get_mut(&id) else {
            return Ok(Err(Go::On));
        };
        let mut details = match details {
            Ok(details) => details,
            Err(Trip::NotFound) => {
                // Withdrawn, or the sorter is paused.
                self.orders.remove(&id);
                self.relist = true;
                return Ok(Err(Go::On));
            }
            // Mostly MusicBrainz, and perhaps for this album only: the others
            // go on. If Starr itself is away, the next call tells.
            Err(Trip::Refused(why) | Trip::Away(why)) => {
                open.troubled(format!("Starr cannot say what order {id} is: {why}"));
                return Ok(Err(Go::On));
            }
            Err(trip) => return Err(trip),
        };
        open.release_group = details.order.release_group;
        open.status = details.order.status;
        open.delivery = Some(details.order.delivery);
        open.decision.clone_from(&details.order.decision);
        open.revived = details.order.revived;
        // What an admin said of a delivery is not about files of their own.
        if place.own {
            (details.take, details.may_replace) = (None, None);
        }
        open.take = details.take.is_some();
        open.own = place.own;
        Ok(Ok(details))
    }

    /// Sorts the finished files in `place`.
    async fn attempt(
        &mut self,
        place: Place,
        mark: String,
        look: u64,
        shutdown: &CancellationToken,
    ) -> Result<Go, Trip> {
        let id = place.order;
        let details = match self.read_order(place, shutdown).await? {
            Ok(details) => details,
            Err(go) => return Ok(go),
        };
        let Some(open) = self.orders.get_mut(&id) else {
            return Ok(Go::On);
        };
        if !place.own && open.status == Some(Status::Delivered) {
            open.begin(&mark, look);
        }
        // It took a while to get here.
        if !matches!(self.incoming.done(place), Ok(Some(now)) if now == mark) {
            return Ok(open.changed(place));
        }
        let Some(album) = album::album(&details) else {
            let mut verdict = no_editions();
            if let Verdict::Stays(report) = &mut verdict {
                report.delivered = Some(delivered(&[], place.own));
            }
            return self.conclude(place, mark, verdict).await;
        };
        let again = details.order.again.as_ref();
        let asked = Asked {
            album: album.id,
            complete: album.complete,
            was_wrong: again.is_some_and(|again| again.reason == "wrong_album")
                || details.may_replace.is_some()
                || details.take.is_some(),
            revived: open.revived.is_some(),
            refused: &details.refused,
        };
        // The admin's own files, and those that are in question again, are
        // looked at whatever was said of them.
        let is_news = !place.own && !asked.revived;
        let rejected = if is_news {
            rejected(&details.refused)
        } else {
            Vec::new()
        };
        let wanted = Wanted::new(&album);
        let earlier = &details.order;
        let wishes = Wishes {
            wanted: earlier.earlier_edition,
            quality: earlier.quality.into(),
            heard: earlier
                .earlier_lengths
                .iter()
                .map(|known| HeardLength {
                    recording: known.recording,
                    length_ms: known.length_ms,
                })
                .collect(),
            ..Wishes::default()
        };
        let key = open.key();
        // Whatever an admin wanted of it, or of the old files, is theirs to
        // decide.
        let decide = details.old_files.filter(|_| {
            !place.own && !asked.was_wrong && !asked.revived && open.is_untouched(&mark, look)
        });
        // A delivery that waited for the admin is tried without a word:
        // `sorting` would hide on the next start that the admin changed it.
        let quiet = match open.status {
            Some(Status::Sorting) => true,
            Some(Status::Unclear | Status::Rejected) => !place.own,
            _ => false,
        };
        let state = basis(&mark, look);
        let (decision, changed) = open.decision_on(&state);
        let cover = self.starr.cover(id).await.map_err(Trip::Stop)?;
        let (edition, replace) = decision.map_or((None, None), |d| (d.edition, d.replace));
        let begin = Report::new("sorting", None, None);
        if (!quiet || replace.is_some()) && !self.is_taken(id, &begin).await? {
            return Ok(Go::On);
        }
        let order = Order {
            id: key,
            folder: place.to_string(),
            delivery: mark.clone(),
            album,
            wishes: Wishes {
                chosen: edition.or(details.take.as_ref().map(|take| take.edition)),
                ..wishes
            },
            rejected,
            only: details.take.map(|take| take.audio),
            instead: details.may_replace.map(|may| Instead {
                run: may.run,
                worse: may.worse,
            }),
            cover,
            replace,
            // Whatever was read above took its time.
            look: Some(look),
            decide: decide.map(|old| old.servers),
        };
        let verdict = self
            .sort(id, order, asked, (&wanted, place.own), state, changed)
            .await;
        self.conclude(place, mark, verdict).await
    }

    /// `basis`: the state of the files; `changed`: the admin had decided about
    /// another one.
    async fn sort(
        &mut self,
        id: i64,
        order: Order,
        asked: Asked<'_>,
        (wanted, own): (&Wanted, bool),
        basis: String,
        changed: bool,
    ) -> Verdict {
        let (folders, tagger) = (self.folders.clone(), self.tagger.clone());
        let take = order.only.is_some();
        // Making the copies can take long. Before old files go, Starr says
        // once more that the admin's word still holds, or that the same music
        // servers are there and nobody said a word.
        let servers = order.decide.clone();
        let (starr, about) = (self.starr.clone(), self.about(id));
        let runtime = tokio::runtime::Handle::current();
        let unasked = Arc::new(AtomicBool::new(false));
        let silent = Arc::clone(&unasked);
        let still = move || {
            let taken = runtime.block_on(starr.sorting(id, &about));
            silent.store(taken.is_err(), Ordering::Relaxed);
            taken.is_ok_and(|taken| {
                let now = taken.old_files.map(|old| old.servers);
                taken.order == Standing::Open && (servers.is_none() || servers == now)
            })
        };
        let sorting = tokio::task::spawn_blocking(move || {
            let mut seen = Vec::new();
            let result = starr_sort::sort(&order, &folders, &tagger, today(), &still, &mut seen);
            let holds = starr_sort::holds(&folders, order.album.id);
            (result, seen, holds)
        });
        match sorting.await {
            Ok((result, seen, holds)) => {
                if let Ok(sorted) = &result {
                    if !sorted.kept.is_empty() {
                        tracing::warn!(order = id, kept = ?sorted.kept, "old files changed while they were replaced, and are still there");
                    }
                    tracing::info!(order = id, folder = ?sorted.folder, tracks = sorted.there, of = sorted.expected, "sorted");
                }
                match &result {
                    Err(Problem::Withdrawn) if unasked.load(Ordering::Relaxed) => {
                        return Verdict::Trouble {
                            line: "Starr did not answer before old files were moved".to_owned(),
                            all: false,
                        };
                    }
                    Err(Problem::Unfinished { .. }) => self.unfinished.may_be = true,
                    _ => {}
                }
                let mut verdict = verdict(&result, asked);
                let came = (!seen.is_empty()).then(|| delivered(&seen, own));
                if let Verdict::Done(report) | Verdict::Kept(report) = &mut verdict {
                    let replaced = result.as_ref().is_ok_and(|done| !done.replaced.is_empty());
                    report.holds = holds.map(|holds| held(&holds, replaced));
                }
                match (&mut verdict, &result) {
                    (Verdict::Done(report), Ok(sorted)) => {
                        report.decisions = taken(sorted, &seen, wanted);
                        report.delivered = came;
                    }
                    (Verdict::Done(report), Err(_)) => report.delivered = came,
                    (Verdict::Kept(report), Err(Problem::OldKept { album, kept })) => {
                        report.decisions = vec![decisions::kept(album, kept, &seen, wanted)];
                        report.delivered = came;
                    }
                    (Verdict::Stays(report), Err(problem)) => {
                        // Of files it did not read, at least whose they are.
                        report.delivered = Some(delivered(&seen, own));
                        ask(report, problem, wanted, basis, changed);
                    }
                    (Verdict::Back { report, question }, Err(problem)) => {
                        report.decisions = returned(problem, &seen, wanted).into_iter().collect();
                        // Of files without a single good one, at least who
                        // brought them.
                        report.delivered = Some(delivered(&seen, own));
                        if let Some(question) = question {
                            question.delivered = came;
                            ask(question, problem, wanted, basis, changed);
                        }
                    }
                    _ => {}
                }
                if take {
                    verdict = verdict.of_taken(&result, &seen, (wanted, own));
                }
                verdict
            }
            Err(err) => {
                self.unfinished.may_be = true;
                Verdict::Trouble {
                    line: format!("Sorting crashed: {err}"),
                    all: false,
                }
            }
        }
    }

    async fn conclude(&mut self, place: Place, mark: String, verdict: Verdict) -> Result<Go, Trip> {
        let id = place.order;
        let now = self.incoming.done(place);
        let Some(open) = self.orders.get_mut(&id) else {
            return Ok(Go::On);
        };
        // Meanwhile the order can have been started over and delivered anew:
        // what was found is not about those files. An album that is in the
        // music folder may have lost its mark, though.
        let is_same = match &now {
            Ok(Some(now)) => *now == mark,
            Ok(None) => matches!(verdict, Verdict::Done(_)),
            // Nothing is known, so nothing is moved.
            Err(_) => !matches!(verdict, Verdict::Back { .. } | Verdict::Kept(_)),
        };
        if !is_same {
            // With a new delivery, the list has the order anew.
            self.relist = true;
            return Ok(open.changed(place));
        }
        let is_brought = match &open.begun {
            Some((begun, look)) if *begun == mark => {
                matches!(self.incoming.look(place), Ok(now) if now == *look)
            }
            _ => false,
        };
        if verdict != Verdict::Wait {
            open.waits = 0;
        }
        match verdict {
            Verdict::Done(report) => self.done(place, &report, &mark).await?,
            Verdict::Stays(report) => self.stays(id, &report, Some(mark)).await?,
            // Somebody was at them since: then it is not for the sorter alone.
            Verdict::Kept(_) if !is_brought => return Ok(open.changed(place)),
            Verdict::Kept(report) => self.give_back_as(id, KEPT_OLD, &report).await?,
            // Files the admin put there or changed, and those that went back
            // already, are nobody's: whoever may want them is asked.
            Verdict::Back {
                question: Some(question),
                ..
            } if (!is_brought || open.revived.is_some()) && !open.take => {
                self.stays(id, &question, Some(mark)).await?;
            }
            Verdict::Back { report, .. } if !is_brought && !open.take => {
                let text = report.message.unwrap_or_default();
                let text = format!("The files stay in incoming/{place}. {text}");
                let report = Report {
                    delivered: report.delivered,
                    ..Report::new("rejected", report.code, Some(&text))
                };
                self.stays(id, &report, Some(mark)).await?;
            }
            Verdict::Back { report, .. } => {
                let code = report.code.unwrap_or("incomplete");
                self.give_back_as(id, code, &report).await?;
            }
            Verdict::Wait => return Ok(open.changed(place)),
            Verdict::Trouble { line, all } => {
                open.troubled(if all {
                    line
                } else {
                    format!("{line} (delivery: incoming/{place})")
                });
                if all {
                    return Ok(Go::Stop);
                }
            }
        }
        Ok(Go::On)
    }

    /// The album is in the music folder: tells Starr, and clears up only
    /// then, since `starr-sort` gives the same answer until it is confirmed.
    async fn done(&mut self, place: Place, report: &Report, mark: &str) -> Result<(), Trip> {
        let id = place.order;
        let standing = match self.report(id, report).await {
            Ok(standing) => standing,
            Err(Trip::Refused(why)) => {
                if let Some(open) = self.orders.get_mut(&id) {
                    open.troubled(format!("Starr refused a report on order {id}: {why}"));
                }
                return Ok(());
            }
            Err(trip) => return Err(trip),
        };
        if standing == Standing::Withdrawn {
            tracing::info!(
                order = id,
                message = report.message,
                "withdrawn while it was sorted; the album stays in the music folder"
            );
            self.relist = true;
            // It may have been delivered anew, with the same mark: then the
            // note answers for that delivery too.
            if !self.starr.is_gone(id).await {
                self.orders.remove(&id);
                return Ok(());
            }
        }
        let Some(open) = self.orders.remove(&id) else {
            return Ok(());
        };
        match self.incoming.close(place, mark) {
            Ok(false) => {}
            Ok(true) => {
                tracing::info!(order = id, "there is something left in its incoming folder");
            }
            Err(err) => {
                tracing::warn!(order = id, error = %err, "cannot clear its incoming folder");
            }
        }
        let confirmed = starr_sort::confirm(&self.folders, open.key());
        log_failure(confirmed, id, "cannot clear a note in the music folder");
        Ok(())
    }

    /// The order waits for somebody. `mark`: of the delivery that is not
    /// tried again before it is marked anew.
    async fn stays(&mut self, id: i64, report: &Report, mark: Option<String>) -> Result<(), Trip> {
        if !self.is_taken(id, report).await? {
            return Ok(());
        }
        tracing::info!(
            order = id,
            status = report.status,
            code = report.code,
            message = report.message,
            "not sorted"
        );
        if let Some(open) = self.orders.get_mut(&id) {
            if let Some(decision) = &mut open.decision {
                // As Starr keeps it: a permit is good for one time, and an
                // edition as long as the files are the same.
                let basis = report.findings.as_ref().map(|asked| &asked.basis);
                decision.replace = None;
                if basis != Some(&decision.basis) {
                    decision.edition = None;
                }
                if basis.is_none() {
                    decision.basis.clear();
                }
            }
            open.tried = mark;
            (open.trouble, open.troubles) = (None, 0);
        }
        Ok(())
    }

    /// Reports, and drops the order if it is no longer the sorter's. Its
    /// folder stays: somebody else may be writing there already.
    async fn is_taken(&mut self, id: i64, report: &Report) -> Result<bool, Trip> {
        let standing = self.report(id, report).await;
        let Some(open) = self.orders.get_mut(&id) else {
            return Ok(false);
        };
        match standing {
            Ok(Standing::Open) => {
                open.candidate = false;
                open.status = match report.status {
                    "unclear" => Some(Status::Unclear),
                    "rejected" => Some(Status::Rejected),
                    _ => Some(Status::Sorting),
                };
                Ok(true)
            }
            Ok(standing) => {
                tracing::info!(
                    order = id,
                    ?standing,
                    "no longer the sorter's; its folder stays"
                );
                self.orders.remove(&id);
                // It may be back already, delivered anew.
                self.relist = true;
                Ok(false)
            }
            Err(Trip::Refused(why)) => {
                open.troubled(format!("Starr refused a report on order {id}: {why}"));
                Ok(false)
            }
            Err(trip) => Err(trip),
        }
    }
}

/// In the order they were refused, so that what matches is found again. Last
/// all that an admin called wrong: a service can mix them.
fn rejected(refused: &[RefusedFiles]) -> Vec<Rejected> {
    let is_wrong = |files: &&RefusedFiles| files.reason == "wrong";
    let one = |files: &RefusedFiles| Rejected {
        audio: files.audio.clone(),
        some: is_wrong(&files),
    };
    let mut all: Vec<_> = refused.iter().map(one).collect();
    if refused.iter().filter(is_wrong).count() > 1 {
        let wrong = refused.iter().filter(is_wrong);
        all.push(Rejected {
            audio: wrong.flat_map(|files| files.audio.clone()).collect(),
            some: true,
        });
    }
    all
}

impl Verdict {
    /// Files an admin takes as they are: only whether old files may go for
    /// them is still a question. Else they go back to where they were.
    fn of_taken(
        self,
        result: &Result<Sorted, Problem>,
        seen: &[Seen],
        (wanted, own): (&Wanted, bool),
    ) -> Self {
        let report = match self {
            Self::Stays(report) => report,
            Self::Back { report, .. } => {
                return Self::Back {
                    report,
                    question: None,
                };
            }
            other => return other,
        };
        let asks = |report: &Report| {
            let findings = report.findings.as_ref();
            findings.is_some_and(|findings| findings.replacement.is_some())
        };
        if asks(&report) {
            return Self::Stays(report);
        }
        let problem = result.as_ref().err();
        Self::Back {
            report: Report {
                decisions: problem
                    .and_then(|problem| returned(problem, seen, wanted))
                    .into_iter()
                    .collect(),
                delivered: Some(delivered(seen, own)),
                ..Report::new("returned", Some("incomplete"), report.message.as_deref())
            },
            question: None,
        }
    }
}

/// Adds to an `unclear` what the admin can decide.
fn ask(report: &mut Report, problem: &Problem, wanted: &Wanted, state: String, changed: bool) {
    if report.status != "unclear" {
        return;
    }
    if changed {
        let text = report.message.take().unwrap_or_default();
        let text = format!("{CHANGED}{text}");
        *report = Report::new(report.status, report.code, Some(&text));
    }
    report.findings = Some(findings(problem, wanted, state, changed));
}

/// How many of the names were in no line yet, and the lines that name them
/// now.
fn news(folders: &[String], told: &mut HashSet<String>) -> (usize, Vec<Vec<String>>) {
    let new = folders.iter().filter(|name| !told.contains(*name));
    let new: Vec<String> = new.cloned().collect();
    let now = &new[..new.len().min(MAX_NAMES)];
    told.extend(now.iter().cloned());
    let lines = now.chunks(NAMES_IN_LINE).map(<[String]>::to_vec);
    (new.len(), lines.collect())
}

fn restless(place: Place) -> String {
    format!(
        "The files in incoming/{place} change again and again although .done is there. Does somebody still write to them?"
    )
}

/// For work that a slow disk can make long: the health check and a stop go
/// on meanwhile.
async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|err| Err(io::Error::other(err)))
}

fn today() -> NaiveDate {
    Utc::now().date_naive()
}

fn log_failure(result: io::Result<()>, order: i64, what: &str) {
    match result {
        Err(err) if err.kind() != ErrorKind::NotFound => {
            tracing::warn!(order, error = %err, "{what}");
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_whole_after_the_files_changed() {
        let problem = Problem::UnknownFiles {
            folder: format!("{}/The Album (1997)", "Long ".repeat(50)),
            missing: Vec::new(),
            replacement: None,
        };
        let asked = Asked {
            album: Uuid::nil(),
            complete: true,
            ..Asked::default()
        };
        let Verdict::Stays(mut report) = verdict(&Err(problem.clone()), asked) else {
            panic!("it stays");
        };
        ask(
            &mut report,
            &problem,
            &Wanted::default(),
            "a".to_owned(),
            true,
        );
        let text = report.message.unwrap();
        assert!(text.starts_with(CHANGED), "{text}");
        assert!(text.ends_with("/The Album (1997)"), "{text}");
    }

    #[test]
    fn a_hundred_folders_are_named_at_a_time_and_each_once() {
        let folders: Vec<String> = (1..=215).map(|n| format!("Album {n}")).collect();
        let mut told = HashSet::new();
        let (mut lines_of_all, mut counts) = (Vec::new(), Vec::new());
        for _ in 0..4 {
            let (count, lines) = news(&folders, &mut told);
            assert!(lines.iter().all(|line| line.len() <= NAMES_IN_LINE));
            counts.push((count, lines.len()));
            lines_of_all.extend(lines.concat());
        }
        assert_eq!(counts, [(215, 10), (115, 10), (15, 2), (0, 0)]);
        assert_eq!(lines_of_all, folders);
    }
}
