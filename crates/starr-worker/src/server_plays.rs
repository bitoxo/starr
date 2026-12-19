//! The part of `listening.import` that reads a member's past plays from
//! their account on a music server.
//!
//! The password comes sealed from the web process and is good for one login.
//! It is deleted as soon as the server accepted or refused it; from then on
//! the session exists in this process's memory only. So an import that is
//! interrupted after the login cannot go on by itself: it fails as
//! [`ImportFailure::Interrupted`], what it added stays, and the member enters
//! the password again. That costs them a moment and saves keeping a foreign
//! password for longer than the login takes.
//!
//! Nothing is written to the music server. Neither the user name nor a song
//! appears in a log, a report or an error.

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::time::Duration;

use chrono::Utc;
use starr_core::adapters::AdapterError;
use starr_core::plays::{ImportFailure, PlayCursor, PlayHistory, Song, play_time};
use starr_db::Database;
use starr_db::play_imports::{PastPlay, PlayImport};
use starr_db::plays::{Play, WRITE_PAUSE};
use tokio::sync::Mutex;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::play_imports::Outcome;
use crate::secrets::CredentialKey;
use crate::{JobError, adapters};

/// Songs kept in memory, so that each is read once. Past that many the
/// reading begins to collect them anew.
const MAX_SONGS: usize = 50_000;

/// Longest wait a busy server may ask for.
const MAX_WAIT: Duration = Duration::from_mins(5);

/// How often members' logins go out and how long trouble is waited for.
///
/// Music servers count logins per address, Starr's own among them: Navidrome
/// refuses the sixth within 20 seconds, whoever asks. Members take at most
/// three of them, so that they can never lock Starr's own out.
#[derive(Debug)]
pub(crate) struct PlayLogins {
    /// When the last one was sent.
    last: Mutex<Option<Instant>>,
    pub(crate) gap: Duration,
    /// Before each further try when a server does not answer.
    pub(crate) retry: [Duration; 3],
}

impl Default for PlayLogins {
    fn default() -> Self {
        Self {
            last: Mutex::default(),
            gap: Duration::from_secs(10),
            retry: [5, 15, 45].map(Duration::from_secs),
        }
    }
}

impl PlayLogins {
    /// Wait until the next login may be sent, and count it as sent.
    async fn turn(&self) {
        let mut last = self.last.lock().await;
        if let Some(last) = *last {
            tokio::time::sleep_until(last + self.gap).await;
        }
        *last = Some(Instant::now());
    }
}

async fn unless_cancelled<T>(
    cancel: &CancellationToken,
    work: impl Future<Output = T>,
) -> Result<T, JobError> {
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(JobError::Cancelled),
        done = work => Ok(done),
    }
}

/// What to tell the member about an error of their server.
fn failure(err: &AdapterError) -> ImportFailure {
    match err {
        AdapterError::CredentialsInvalid => ImportFailure::WrongLogin,
        AdapterError::Throttled { .. } => ImportFailure::LoginLocked,
        AdapterError::Transient(_) => ImportFailure::Unreachable,
        AdapterError::VersionUnsupported { .. } => ImportFailure::TooOld,
        AdapterError::NotFound(_) | AdapterError::Rejected(_) | AdapterError::Unknown(_) => {
            ImportFailure::UnexpectedAnswer
        }
    }
}

/// Run import `import` from the member's account on its music server.
pub(crate) async fn import(
    db: &Database,
    key: &CredentialKey,
    logins: &PlayLogins,
    import: &PlayImport,
    cancel: &CancellationToken,
) -> Result<Outcome, JobError> {
    let failed = |why| Ok(Outcome::Failed(Some(why)));
    let service = match import.service_id {
        Some(id) => db.service_connection(id).await?,
        None => None,
    };
    let Some(service) = service else {
        return failed(ImportFailure::Unreachable);
    };
    let url = Url::parse(&service.base_url).ok();
    let opened = url.and_then(|url| {
        let history = adapters::play_history(&service.adapter_type, url.clone())?;
        Some((url, history.ok()?))
    });
    let Some((url, mut history)) = opened else {
        tracing::error!(
            import = import.id,
            "the service has no play history to import"
        );
        return failed(ImportFailure::UnexpectedAnswer);
    };
    if let Err(why) = log_in(
        db,
        key,
        logins,
        import,
        (service.id, &url),
        &mut history,
        cancel,
    )
    .await?
    {
        return failed(why);
    }
    let mut songs = Songs::default();
    let mut before = None;
    let mut waits = logins.retry.iter();
    // Not filled up again by progress: a history that keeps changing would
    // be read for ever.
    let mut restarts = logins.retry.iter();
    loop {
        let err = match read(db, import, &mut history, &mut songs, before, cancel).await? {
            Ok(Step::Next(cursor)) => {
                before = Some(cursor);
                waits = logins.retry.iter();
                tokio::time::sleep(WRITE_PAUSE).await;
                continue;
            }
            Ok(Step::Over(outcome)) => return Ok(outcome),
            Err(err) => err,
        };
        tracing::warn!(
            import = import.id,
            code = err.code(),
            "reading a play history failed"
        );
        let (why, wait) = match failure(&err) {
            // The session ended: the password was changed, for example.
            ImportFailure::WrongLogin => return failed(ImportFailure::Interrupted),
            // Only a login can be locked; this is a busy server.
            ImportFailure::LoginLocked | ImportFailure::Unreachable => {
                (ImportFailure::Unreachable, waits.next())
            }
            why => {
                // It changed, perhaps: from the start.
                before = None;
                (why, restarts.next())
            }
        };
        let Some(mut wait) = wait.copied() else {
            return failed(why);
        };
        if let AdapterError::Throttled {
            retry_after: Some(asked),
        } = err
        {
            wait = wait.max(asked.min(MAX_WAIT));
        }
        unless_cancelled(cancel, tokio::time::sleep(wait)).await?;
    }
}

/// Log in with the password the member entered, and delete it once the
/// server said yes or no.
async fn log_in(
    db: &Database,
    key: &CredentialKey,
    logins: &PlayLogins,
    import: &PlayImport,
    (service_id, url): (i64, &Url),
    history: &mut impl PlayHistory,
    cancel: &CancellationToken,
) -> Result<Result<(), ImportFailure>, JobError> {
    let mut waits = logins.retry.iter();
    loop {
        unless_cancelled(cancel, logins.turn()).await?;
        // Read again for each try: by now the member may have ended the
        // import, or the hour may be over.
        let Some(sealed) = db.play_import_login(import.id, Utc::now()).await? else {
            return Ok(Err(ImportFailure::Interrupted));
        };
        let Some(login) = key.open_play_login(import.member_id, service_id, url, &sealed) else {
            tracing::error!(
                import = import.id,
                "the login for an import does not open with this key, or its service moved; dropped"
            );
            return Ok(Err(ImportFailure::Interrupted));
        };
        let tried = history.log_in(&login.username, &login.password);
        let err = match unless_cancelled(cancel, tried).await? {
            Ok(()) => {
                db.delete_play_import_login(import.id).await?;
                return Ok(Ok(()));
            }
            Err(err) => err,
        };
        tracing::warn!(
            import = import.id,
            code = err.code(),
            "logging in for a play history failed"
        );
        let wait = match err {
            AdapterError::Transient(_) => waits.next(),
            _ => None,
        };
        let Some(wait) = wait else {
            // The import ends here, and its login with it.
            return Ok(Err(failure(&err)));
        };
        unless_cancelled(cancel, tokio::time::sleep(*wait)).await?;
    }
}

/// The songs read so far by the server's ID; `None` for one it does not
/// name.
#[derive(Default)]
struct Songs(HashMap<String, Option<Song>>);

impl Songs {
    fn unknown(&self, ids: &BTreeSet<&str>) -> Vec<String> {
        let unknown = ids.iter().filter(|id| !self.0.contains_key(**id));
        unknown.map(|id| (*id).to_owned()).collect()
    }

    /// Read those of `ids` that are not known yet.
    async fn learn(
        &mut self,
        history: &mut impl PlayHistory,
        ids: BTreeSet<&str>,
    ) -> Result<(), AdapterError> {
        let mut unknown = self.unknown(&ids);
        if self.0.len() + unknown.len() > MAX_SONGS {
            self.0.clear();
            unknown = self.unknown(&ids);
        }
        if unknown.is_empty() {
            return Ok(());
        }
        let mut found = history.songs(&unknown).await?;
        self.0.extend(unknown.into_iter().map(|id| {
            let song = found.remove(&id);
            (id, song)
        }));
        Ok(())
    }
}

enum Step {
    /// The plays before this one are next.
    Next(PlayCursor),
    Over(Outcome),
}

/// Read and import one page. The last recorded come first: when the
/// member's history gets full, the first recorded are left out.
async fn read(
    db: &Database,
    import: &PlayImport,
    history: &mut impl PlayHistory,
    songs: &mut Songs,
    before: Option<PlayCursor>,
    cancel: &CancellationToken,
) -> Result<Result<Step, AdapterError>, JobError> {
    let page = match unless_cancelled(cancel, history.plays(before)).await? {
        Ok(page) => page,
        Err(err) => return Ok(Err(err)),
    };
    let ids = page.plays.iter().map(|play| &*play.song_id).collect();
    if let Err(err) = unless_cancelled(cancel, songs.learn(history, ids)).await? {
        return Ok(Err(err));
    }
    if before.is_none() {
        if page.total == 0 {
            return Ok(Ok(Step::Over(Outcome::Failed(Some(
                ImportFailure::NoPlays,
            )))));
        }
        if !db.begin_server_history(import.id, page.total).await? {
            return Ok(Ok(Step::Over(Outcome::Ended)));
        }
    }
    let now = Utc::now();
    let plays: Vec<PastPlay> = page
        .plays
        .iter()
        .filter_map(|play| {
            Some(PastPlay {
                play: Play {
                    played_at: play_time(play.played_at, now)?,
                    song: songs.0.get(&play.song_id)?.clone()?,
                },
                ms_heard: None,
                skipped: None,
            })
        })
        .collect();
    if !db.import_plays(import.id, &plays, None).await? {
        return Ok(Ok(Step::Over(Outcome::Ended)));
    }
    let unreadable = page.plays.len() - plays.len();
    if unreadable > 0 {
        db.count_unreadable_plays(import.id, unreadable as u64)
            .await?;
    }
    Ok(Ok(match page.next {
        Some(cursor) => Step::Next(cursor),
        None => Step::Over(Outcome::Imported),
    }))
}
