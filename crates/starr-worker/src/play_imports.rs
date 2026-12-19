//! `listening.import`: writes the past plays members uploaded and confirmed
//! into their private history.
//!
//! A file is read on a blocking thread and written in batches, with pauses
//! in which other writers get the database. Nothing here names a song, an
//! artist or a member: not the logs, not the report.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::fs::File;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use starr_core::jobs::{Expectation, Report};
use starr_db::play_imports::{PastPlay, PlayImport};
use starr_db::plays::{Play, Song, WRITE_PAUSE};
use starr_db::{Database, DbError};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::play_uploads::PlayUploads;
use crate::spotify::{self, ReadError, SpotifyPlay};
use crate::{JobContext, JobError};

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

/// Import every confirmed upload, one after the other.
pub(crate) async fn run(
    ctx: &JobContext,
    uploads: Option<&PlayUploads>,
) -> Result<Report, JobError> {
    let uploads =
        uploads.ok_or_else(|| JobError::Failed("no directory for uploads is set".to_owned()))?;
    let (mut done, mut failed, mut ended) = (0, 0, 0);
    let (mut added, mut already_there, mut not_stored) = (0, 0, 0);
    loop {
        if ctx.cancel.is_cancelled() {
            return Err(JobError::Cancelled);
        }
        let Some(import) = ctx.db.start_play_import().await? else {
            break;
        };
        let outcome = if import.attempts > MAX_ATTEMPTS {
            tracing::error!(import = import.id, "import of past plays given up");
            Outcome::Failed
        } else {
            import_file(&ctx.db, uploads, &import, &ctx.cancel).await?
        };
        let finished = match outcome {
            Outcome::Imported => {
                ctx.db
                    .finish_play_import(import.id, true, Utc::now())
                    .await?
            }
            Outcome::Failed => {
                ctx.db
                    .finish_play_import(import.id, false, Utc::now())
                    .await?
            }
            Outcome::Ended => None,
        };
        if let Some(file) = &import.file {
            uploads.delete(file);
        }
        match finished {
            Some(import) if matches!(outcome, Outcome::Imported) => {
                done += 1;
                added += import.added;
                already_there += import.already_there();
                not_stored += import.not_stored;
            }
            Some(_) => failed += 1,
            None => ended += 1,
        }
    }
    let expectation = if failed > 0 {
        Expectation::Unmet("some uploads could not be imported".to_owned())
    } else {
        Expectation::NotApplicable
    };
    Ok(
        Report::new(done + failed + ended, done, failed, ended, expectation)?
            .with_counter("plays_added", added)
            .with_counter("plays_already_there", already_there)
            .with_counter("plays_without_room", not_stored),
    )
}

#[derive(Debug, Clone, Copy)]
enum Outcome {
    Imported,
    /// The file cannot be imported; trying again would not help.
    Failed,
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
        Some(Ok(file)) => Some(file),
        Some(Err(err)) => {
            tracing::error!(import = import.id, error = %err, "cannot open an upload of past plays");
            None
        }
        None => None,
    };
    let Some(file) = open() else {
        return Ok(Outcome::Failed);
    };
    // Only when the history would overflow: find out first which plays are
    // the newest that fit.
    let room = db.play_room(import.member_id).await?;
    let from = if import.summary.plays > room {
        let Some(first_pass) = open() else {
            return Ok(Outcome::Failed);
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
    let mut newest = BinaryHeap::new();
    let mut overflow = false;
    let mut batches = Batches::read(file, import.created_at);
    while let Some(batch) = batches.next(cancel).await? {
        for at in db.missing_play_times(import.member_id, &batch).await? {
            newest.push(Reverse(at));
            if newest.len() > room {
                newest.pop();
                overflow = true;
            }
        }
    }
    Ok(batches.end(import).await?.map(|()| {
        overflow.then(|| {
            newest
                .peek()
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
                Ok(Err(Outcome::Failed))
            }
            // Its message could quote the file.
            Err(_) => Err(JobError::Failed("reading an upload panicked".to_owned())),
        }
    }
}

fn past_play(play: SpotifyPlay) -> PastPlay {
    PastPlay {
        ms_heard: Some(play.ms_heard),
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
