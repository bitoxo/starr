//! `listening.import`: writes members' past plays into their private
//! history, from uploads they confirmed and from music servers they entered
//! their password for (`server_plays.rs`).
//!
//! A file is read on a blocking thread and written in batches, with pauses
//! in which other writers get the database. Nothing here names a song, an
//! artist or a member: not the logs, not the report.

use std::collections::BTreeSet;
use std::fs::File;
use std::hash::{BuildHasher, RandomState};
use std::io::ErrorKind;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use starr_core::jobs::{Expectation, JobKind, Report, Trigger};
use starr_core::plays::ImportFailure;
use starr_db::jobs::NewJob;
use starr_db::play_imports::{ImportSource, PastPlay, PlayImport};
use starr_db::plays::{Play, Song, WRITE_PAUSE};
use starr_db::{Database, DbError};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::play_uploads::PlayUploads;
use crate::secrets::CredentialKey;
pub(crate) use crate::server_plays::PlayLogins;
use crate::spotify::{self, ReadError, SpotifyPlay};
use crate::{JobContext, JobError, server_plays};

/// Plays written in one transaction. Other writers wait for it, 5 s at most.
const BATCH: usize = 5_000;

/// How often the job starts on an import before giving it up. Only Starr's
/// own trouble (database, crash, restart) makes it start again.
const MAX_ATTEMPTS: u32 = 5;

/// An upload that was never confirmed is deleted after this.
const UNCONFIRMED_KEPT: TimeDelta = TimeDelta::days(1);

/// A file no import knows is deleted once nothing was written to it for
/// this long; until then it may be an upload still arriving or being
/// checked.
const ORPHANS_KEPT: Duration = Duration::from_hours(1);

/// `listening.remind`: ask each member whose request to Spotify is old enough
/// whether the file has come.
pub(crate) async fn remind(ctx: &JobContext) -> Result<Report, JobError> {
    let reminded = ctx.db.remind_of_spotify_requests(Utc::now()).await?;
    let expectation = if reminded == 0 {
        Expectation::NotApplicable
    } else {
        Expectation::Met(format!("{reminded} member(s) asked about their file"))
    };
    Ok(Report::new(reminded, reminded, 0, 0, expectation)?)
}

/// Import everything that waits for it, one after the other. After one from
/// a music server the rest is left to another run: foreign servers can be
/// slow, and other jobs get their turn in between.
pub(crate) async fn run(
    ctx: &JobContext,
    uploads: Option<&PlayUploads>,
    key: &CredentialKey,
    logins: &PlayLogins,
) -> Result<Report, JobError> {
    let (mut done, mut failed, mut ended) = (0, 0, 0);
    let (mut added, mut already_there, mut not_stored, mut unreadable) = (0, 0, 0, 0);
    loop {
        if ctx.cancel.is_cancelled() {
            return Err(JobError::Cancelled);
        }
        let Some(import) = ctx.db.start_play_import().await? else {
            break;
        };
        let outcome = if import.attempts > MAX_ATTEMPTS {
            tracing::error!(import = import.id, "import of past plays given up");
            Outcome::Failed(None)
        } else {
            let outcome = match import.source {
                ImportSource::MusicServer => {
                    server_plays::import(&ctx.db, key, logins, &import, &ctx.cancel).await
                }
                ImportSource::Spotify | ImportSource::Unknown => match uploads {
                    Some(uploads) => import_file(&ctx.db, uploads, &import, &ctx.cancel).await,
                    None => Err(JobError::Failed(
                        "no directory for uploads is set".to_owned(),
                    )),
                },
            };
            if matches!(outcome, Err(JobError::Cancelled)) {
                // Stopping Starr is not the import's fault.
                if let Err(err) = ctx.db.return_play_import_attempt(import.id).await {
                    tracing::warn!(import = import.id, error = %err, "a stopped import keeps its attempt");
                }
            }
            outcome?
        };
        let finished = match outcome {
            Outcome::Imported => {
                ctx.db
                    .finish_play_import(import.id, Ok(()), Utc::now())
                    .await?
            }
            Outcome::Failed(why) => {
                ctx.db
                    .finish_play_import(import.id, Err(why), Utc::now())
                    .await?
            }
            Outcome::Ended => None,
        };
        if let (Some(uploads), Some(file)) = (uploads, &import.file) {
            uploads.delete(file);
        }
        match finished {
            Some(import) if matches!(outcome, Outcome::Imported) => {
                done += 1;
                added += import.added;
                already_there += import.already_there();
                not_stored += import.not_stored;
                unreadable += import.unreadable;
            }
            Some(_) => failed += 1,
            None => ended += 1,
        }
        if import.source == ImportSource::MusicServer {
            if ctx.db.has_play_imports_under_way().await? {
                run_again(&ctx.db).await?;
            }
            break;
        }
    }
    let expectation = if failed > 0 {
        Expectation::Unmet("some histories could not be imported".to_owned())
    } else {
        Expectation::NotApplicable
    };
    Ok(
        Report::new(done + failed + ended, done, failed, ended, expectation)?
            .with_counter("plays_added", added)
            .with_counter("plays_already_there", already_there)
            .with_counter("plays_without_room", not_stored)
            .with_counter("plays_unreadable", unreadable),
    )
}

/// Queue the job once more, behind what is due already. Without a unique
/// key, which this run still holds.
async fn run_again(db: &Database) -> Result<(), JobError> {
    let (kind, now) = (JobKind::ListeningImport, Utc::now());
    let job = NewJob {
        kind: kind.name(),
        payload: "{}",
        unique_key: None,
        trigger: Trigger::Schedule,
        run_after: now,
        max_attempts: kind.spec().max_attempts,
    };
    db.enqueue_job(&job, now).await?;
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Outcome {
    Imported,
    /// It cannot be imported, and trying again by itself would not help; why,
    /// if the member can be told more than that.
    Failed(Option<ImportFailure>),
    /// The import was ended meanwhile, with the member's plays or account.
    Ended,
}

async fn import_file(
    db: &Database,
    uploads: &PlayUploads,
    import: &PlayImport,
    cancel: &CancellationToken,
) -> Result<Outcome, JobError> {
    let open = || match import.file.as_deref().map(|name| uploads.open(name)) {
        Some(Ok(file)) => Ok(Some(file)),
        Some(Err(err)) if err.kind() != ErrorKind::NotFound => {
            Err(JobError::Failed(format!("opening an upload failed: {err}")))
        }
        _ => {
            tracing::error!(import = import.id, "an upload of past plays is missing");
            Ok(None)
        }
    };
    let Some(file) = open()? else {
        return Ok(Outcome::Failed(None));
    };
    // Only when the history would overflow: find out first which plays are
    // the newest that fit.
    let room = db.play_room(import.member_id).await?;
    let from = if import.summary.plays > room {
        let Some(first_pass) = open()? else {
            return Ok(Outcome::Failed(None));
        };
        match newest_that_fit(db, first_pass, import, room, cancel).await? {
            Ok(from) => from,
            Err(outcome) => return Ok(outcome),
        }
    } else {
        None
    };
    let mut batches = Batches::read(file, import.created_at);
    while let Some(batch) = batches.next(cancel).await? {
        if !db.import_plays(import.id, &batch, from).await? {
            return Ok(Outcome::Ended);
        }
        tokio::time::sleep(WRITE_PAUSE).await;
    }
    Ok(batches
        .end(import)
        .await?
        .map_or_else(|o| o, |()| Outcome::Imported))
}

/// The time from which on the file's plays fit into `room`, counting only
/// those the history does not have yet. `None` if all fit. An import that
/// starts over finds the same time: what it added is neither missing any
/// more nor part of the room.
async fn newest_that_fit(
    db: &Database,
    file: File,
    import: &PlayImport,
    room: u64,
    cancel: &CancellationToken,
) -> Result<Result<Option<DateTime<Utc>>, Outcome>, JobError> {
    let room = usize::try_from(room).unwrap_or(usize::MAX);
    // A play that is in the file twice needs room once. A hash stands for
    // the song, so that a million of them stay small in memory.
    let hasher = RandomState::new();
    let mut newest = BTreeSet::new();
    let mut overflow = false;
    let mut batches = Batches::read(file, import.created_at);
    while let Some(batch) = batches.next(cancel).await? {
        for play in db.missing_plays(import.member_id, batch).await? {
            newest.insert((play.played_at, hasher.hash_one(&play.song)));
            if newest.len() > room {
                newest.pop_first();
                overflow = true;
            }
        }
    }
    Ok(batches.end(import).await?.map(|()| {
        overflow.then(|| {
            newest
                .first()
                .map_or(DateTime::<Utc>::MAX_UTC, |oldest| oldest.0)
        })
    }))
}

/// The plays of a file, read on a blocking thread one batch ahead. The
/// thread stops when this is dropped.
struct Batches {
    receiver: mpsc::Receiver<Vec<PastPlay>>,
    reader: JoinHandle<Result<(), ReadError>>,
}

impl Batches {
    /// `now` is the time of the check, so that the plays are the ones the
    /// member was shown.
    fn read(file: File, now: DateTime<Utc>) -> Self {
        let (sender, receiver) = mpsc::channel(1);
        let reader = tokio::task::spawn_blocking(move || {
            let mut batch = Vec::with_capacity(BATCH);
            spotify::read(file, now, &mut |play| {
                batch.push(past_play(play));
                batch.len() < BATCH
                    || sender
                        .blocking_send(std::mem::replace(&mut batch, Vec::with_capacity(BATCH)))
                        .is_ok()
            })?;
            // Nobody listens any more: it was cancelled, and this is moot.
            let _ = sender.blocking_send(batch);
            Ok(())
        });
        Self { receiver, reader }
    }

    /// `None` when the file was read, to the end or to an error.
    async fn next(
        &mut self,
        cancel: &CancellationToken,
    ) -> Result<Option<Vec<PastPlay>>, JobError> {
        tokio::select! {
            biased;
            () = cancel.cancelled() => Err(JobError::Cancelled),
            batch = self.receiver.recv() => Ok(batch),
        }
    }

    /// How reading ended, after [`Batches::next`] returned `None`.
    async fn end(self, import: &PlayImport) -> Result<Result<(), Outcome>, JobError> {
        match self.reader.await {
            Ok(Ok(())) => Ok(Ok(())),
            Ok(Err(ReadError::Io(err))) => {
                Err(JobError::Failed(format!("reading an upload failed: {err}")))
            }
            Ok(Err(err)) => {
                tracing::error!(import = import.id, error = %err, "an upload that was checked cannot be imported");
                Ok(Err(Outcome::Failed(None)))
            }
            // Its message could quote the file.
            Err(_) => Err(JobError::Failed("reading an upload panicked".to_owned())),
        }
    }
}

fn past_play(play: SpotifyPlay) -> PastPlay {
    PastPlay {
        ms_heard: Some(play.ms_heard),
        skipped: play.skipped,
        play: Play {
            played_at: play.played_at,
            song: Song {
                artist: play.artist,
                title: play.title,
                album: play.album,
                track_number: None,
                duration_ms: None,
                recording_mbid: None,
                release_mbid: None,
                release_group_mbid: None,
                artist_names: Vec::new(),
                artist_mbids: Vec::new(),
            },
        },
    }
}

/// Housekeeping: forget uploads nobody confirmed for a day, then delete
/// every file no import knows, whatever left it behind. Returns the number
/// of files deleted.
pub(crate) async fn tidy(
    db: &Database,
    uploads: &PlayUploads,
    now: DateTime<Utc>,
) -> Result<u64, DbError> {
    db.delete_unconfirmed_play_imports(now - UNCONFIRMED_KEPT)
        .await?;
    // Listed before the imports are, so a file recorded in between is not
    // taken for an orphan.
    let idle = {
        let uploads = uploads.clone();
        tokio::task::spawn_blocking(move || uploads.idle(ORPHANS_KEPT)).await
    };
    let mut files = match idle {
        Ok(Ok(files)) => files,
        Ok(Err(err)) => {
            tracing::warn!(error = %err, "cannot list the uploads of past plays");
            return Ok(0);
        }
        Err(err) => {
            tracing::warn!(error = %err, "listing the uploads of past plays panicked");
            return Ok(0);
        }
    };
    let known = db.play_import_files().await?;
    files.retain(|file| !known.contains(file));
    for file in &files {
        uploads.delete(file);
    }
    Ok(files.len() as u64)
}
