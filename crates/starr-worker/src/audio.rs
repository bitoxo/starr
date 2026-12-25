//! Measures how a track sounds: fetches its file from the music server and
//! has a child process, `starr analyse-audio`, read it.
//!
//! A track is a file nobody has checked, so everything that touches its
//! content happens in the child. The child gets an empty environment (no key,
//! no configuration), the lowest CPU priority, [`MEMORY_LIMIT`] of memory and
//! [`TIME_LIMIT`] of time, and is the first process to go when the machine
//! runs out of memory. The limits of memory exist on Linux only; macOS, where
//! Starr is only developed, has no way to set them for another process.
//!
//! The file goes through a pipe and is never held in memory. Only an MP4
//! that a pipe cannot deliver is fetched once more, into a temporary file.
//!
//! Nothing here logs or returns what a track is called or where it lies.

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use rustix::process::{Pid, Signal};
use starr_audio::{Sound, exit};
use starr_core::adapters::AdapterError;
use starr_core::audio::AudioSource;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::Mutex;
use uuid::Uuid;

/// Address space of the child. Real tracks needed up to 219 MB before the
/// sound model, which adds some 40 MB; a hostile file that asks for more ends
/// the child.
pub const MEMORY_LIMIT: u64 = 512 * 1024 * 1024;
/// For one track, the download included. Eight hours of FLAC took 18 minutes
/// on a fast machine; a small home server needs several times as long.
pub const TIME_LIMIT: Duration = Duration::from_hours(3);
/// Largest file that is stored for a moment.
pub const MAX_STORED_FILE: u64 = 2 * 1024 * 1024 * 1024;
/// Stays free on the disk of the temporary file: the database lies there too.
pub const KEEP_FREE: u64 = 1024 * 1024 * 1024;
/// So much is written between two looks at the free space.
const LOOK_EVERY: u64 = 16 * 1024 * 1024;
/// Most the child may write to stdout and to stderr. A result has up to
/// 11,000 bytes, nearly all of it the vector.
const MAX_ANSWER: usize = 16 * 1024;
/// Most characters kept of the child's reason.
const MAX_REASON: usize = 200;
/// Of temporary files, in the data directory.
const FOLDER: &str = "audio-tmp";
const EXTENSION: &str = "audio";

/// What came out of measuring one track.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Measured(Box<Sound>),
    /// The same file gives the same answer: leave it until it changes.
    Unreadable(Unreadable),
    /// Nothing is known about the file.
    Later(Later),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unreadable {
    /// In the words of the decoder, which quotes nothing from the file.
    #[error("{0}")]
    Refused(String),
    #[error("the file crashed the analysis or needs too much memory")]
    Crashed,
    #[error("the file is too large to be stored for a moment")]
    TooLarge,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Later {
    #[error("the file could not be fetched: {0}")]
    Fetch(AdapterError),
    #[error("the analysis could not be started: {0}")]
    Start(ErrorKind),
    #[error("the analysis took too long")]
    TooSlow,
    #[error("the analysis was stopped from outside")]
    Stopped,
    #[error("the analysis failed")]
    Failed,
    #[error("the temporary file could not be written: {0}")]
    Store(ErrorKind),
    #[error("too little free disk space for a temporary file")]
    DiskFull,
}

/// Measures tracks, one at a time. Starr needs one of these, not one per job:
/// two would take turns only within themselves.
#[derive(Debug)]
pub struct AudioAnalyser {
    program: PathBuf,
    arguments: Vec<String>,
    folder: PathBuf,
    time_limit: Duration,
    max_stored_file: u64,
    keep_free: u64,
    turn: Mutex<()>,
}

impl AudioAnalyser {
    /// `program` is Starr's own binary ([`std::env::current_exe`]).
    #[must_use]
    pub fn new(program: PathBuf, data_dir: &Path) -> Self {
        Self {
            program,
            arguments: vec!["analyse-audio".to_owned()],
            folder: data_dir.join(FOLDER),
            time_limit: TIME_LIMIT,
            max_stored_file: MAX_STORED_FILE,
            keep_free: KEEP_FREE,
            turn: Mutex::new(()),
        }
    }

    /// With a shell script in the place of the child.
    #[cfg(test)]
    pub(crate) fn for_tests(script: &str, data_dir: &Path) -> Self {
        Self {
            program: "/bin/sh".into(),
            arguments: vec!["-c".into(), script.into()],
            time_limit: Duration::from_secs(20),
            ..Self::new(PathBuf::new(), data_dir)
        }
    }

    /// Measures the track with the server's ID `remote_id`; waits while
    /// another one is measured. Dropping the future ends the child and the
    /// download and leaves no file behind.
    pub async fn measure<S: AudioSource>(&self, source: &S, remote_id: &str) -> Outcome {
        let _turn = self.turn.lock().await;
        self.remove_leftovers();
        match tokio::time::timeout(self.time_limit, self.fetch_and_run(source, remote_id)).await {
            Ok(outcome) => outcome.unwrap_or_else(Outcome::Later),
            Err(_) => Outcome::Later(Later::TooSlow),
        }
    }

    async fn fetch_and_run<S: AudioSource>(
        &self,
        source: &S,
        remote_id: &str,
    ) -> Result<Outcome, Later> {
        let transfer = source.audio(remote_id).await.map_err(Later::Fetch)?;
        if let Answer::Final(outcome) = self.run::<S>(Input::Transfer(transfer)).await? {
            return Ok(outcome);
        }
        let Some(file) = self.store(source, remote_id).await? else {
            return Ok(Outcome::Unreadable(Unreadable::TooLarge));
        };
        Ok(match self.run::<S>(Input::File(file)).await? {
            Answer::Final(outcome) => outcome,
            Answer::NeedsFile => Outcome::Unreadable(Unreadable::Refused(
                "this file cannot be read even as a file".to_owned(),
            )),
        })
    }

    /// Runs the child on one input until it is gone.
    async fn run<S: AudioSource>(&self, input: Input<S::Transfer>) -> Result<Answer, Later> {
        let (stdin, transfer) = match input {
            Input::Transfer(transfer) => (Stdio::piped(), Some(transfer)),
            Input::File(file) => (file.into(), None),
        };
        let start = |err: io::Error| Later::Start(err.kind());
        let mut child = Command::new(&self.program)
            .args(&self.arguments)
            .env_clear()
            .current_dir("/")
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // When this future is dropped; Tokio then reaps it as well.
            .kill_on_drop(true)
            .spawn()
            .map_err(start)?;
        // It may have begun with a file already, but every byte it asks for
        // from here on counts.
        restrain(&child).map_err(start)?;

        let (stdin, stdout, stderr) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let ended = async {
            // A broken transfer first: what the child says then is about half
            // a file.
            tokio::select! {
                biased;
                fed = feed::<S>(transfer, stdin) => fed?,
                status = child.wait() => return status.map_err(start),
            }
            child.wait().await.map_err(start)
        };
        let ended = tokio::try_join!(ended, read(stdout), read(stderr));
        match ended {
            Ok((status, stdout, stderr)) => judge(status, &stdout, &stderr),
            Err(later) => {
                let _ = child.kill().await;
                Err(later)
            }
        }
    }

    /// The whole file, ready to be read; `None` if it is too large.
    async fn store<S: AudioSource>(
        &self,
        source: &S,
        remote_id: &str,
    ) -> Result<Option<File>, Later> {
        let store = |err: io::Error| Later::Store(err.kind());
        let (file, reader) = self.temporary_file().map_err(store)?;
        let mut transfer = source.audio(remote_id).await.map_err(Later::Fetch)?;
        let mut file = tokio::fs::File::from_std(file);
        let (mut size, mut look_at) = (0, 0);
        while let Some(piece) = S::next(&mut transfer).await.map_err(Later::Fetch)? {
            size += piece.len() as u64;
            if size > self.max_stored_file {
                return Ok(None);
            }
            if size > look_at {
                let disk = rustix::fs::fstatvfs(&file).map_err(|err| store(err.into()))?;
                if disk.f_bavail.saturating_mul(disk.f_frsize) < self.keep_free {
                    return Err(Later::DiskFull);
                }
                look_at = size + LOOK_EVERY;
            }
            file.write_all(&piece).await.map_err(store)?;
        }
        file.flush().await.map_err(store)?;
        Ok(Some(reader))
    }

    /// An empty file only Starr's user can read, once to write and once to
    /// read, so that the child cannot write to it. Its name is deleted at
    /// once: the file goes when the last process closes it, however that ends.
    fn temporary_file(&self) -> io::Result<(File, File)> {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.folder)?;
        let path = self.folder.join(format!("{}.{EXTENSION}", Uuid::new_v4()));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        let reader = File::open(&path);
        std::fs::remove_file(path)?;
        Ok((file, reader?))
    }

    /// Deletes the names a crash left between creating a file and deleting
    /// its name. Only files named by [`Self::temporary_file`].
    fn remove_leftovers(&self) {
        let Ok(entries) = std::fs::read_dir(&self.folder) else {
            return;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            let ours = path.extension().is_some_and(|e| e == EXTENSION)
                && path
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| Uuid::try_parse(name).is_ok());
            if ours && let Err(err) = std::fs::remove_file(path) {
                tracing::warn!(error = %err, "cannot delete a leftover temporary audio file");
            }
        }
    }
}

enum Input<T> {
    Transfer(T),
    File(File),
}

enum Answer {
    Final(Outcome),
    /// The child cannot read this from a pipe.
    NeedsFile,
}

/// Limits a child that has just started. Without the limit of memory it must
/// not go on; the rest is a courtesy to other processes some sandboxes refuse.
fn restrain(child: &Child) -> io::Result<()> {
    let pid = child
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .and_then(Pid::from_raw)
        .ok_or(ErrorKind::NotFound)?;
    #[cfg(target_os = "linux")]
    {
        use rustix::process::{Resource, Rlimit, prlimit};
        let limit = |most| Rlimit {
            current: Some(most),
            maximum: Some(most),
        };
        prlimit(Some(pid), Resource::As, limit(MEMORY_LIMIT))?;
        // Ends a child that spins even when Starr was killed and nobody is
        // left to look at the clock.
        prlimit(Some(pid), Resource::Cpu, limit(TIME_LIMIT.as_secs()))?;
        // A crash must not write the memory of the child to the disk.
        prlimit(Some(pid), Resource::Core, limit(0))?;
        let score = format!("/proc/{}/oom_score_adj", pid.as_raw_nonzero());
        if let Err(err) = std::fs::write(score, "1000") {
            tracing::debug!(error = %err, "cannot mark the audio analysis as first to go");
        }
    }
    if let Err(err) = rustix::process::setpriority_process(Some(pid), 19) {
        tracing::debug!(error = %err, "cannot lower the priority of the audio analysis");
    }
    Ok(())
}

/// Hands the transfer to the child and closes its stdin at the end. A child
/// that stops reading is no error: its exit code says why.
async fn feed<S: AudioSource>(
    transfer: Option<S::Transfer>,
    stdin: Option<ChildStdin>,
) -> Result<(), Later> {
    let (Some(mut transfer), Some(mut stdin)) = (transfer, stdin) else {
        return Ok(());
    };
    while let Some(piece) = S::next(&mut transfer).await.map_err(Later::Fetch)? {
        if stdin.write_all(&piece).await.is_err() {
            break;
        }
    }
    Ok(())
}

/// All the child writes, unless that is too much.
async fn read(pipe: Option<impl AsyncRead + Unpin>) -> Result<Vec<u8>, Later> {
    let mut text = Vec::new();
    if let Some(pipe) = pipe {
        let mut pipe = pipe.take(MAX_ANSWER as u64 + 1);
        pipe.read_to_end(&mut text)
            .await
            .map_err(|_| Later::Failed)?;
    }
    if text.len() > MAX_ANSWER {
        return Err(Later::Failed);
    }
    Ok(text)
}

fn judge(status: ExitStatus, stdout: &[u8], stderr: &[u8]) -> Result<Answer, Later> {
    let outcome = match (
        status.code(),
        status.signal().and_then(Signal::from_named_raw),
    ) {
        (Some(0), _) => {
            Outcome::Measured(serde_json::from_slice(stdout).map_err(|_| Later::Failed)?)
        }
        (Some(exit::UNREADABLE), _) => Outcome::Unreadable(Unreadable::Refused(reason(stderr))),
        (Some(exit::NEEDS_SEEKING), _) => return Ok(Answer::NeedsFile),
        // What a file can do to a process, unless good ones do it too. The message of a panic can quote
        // the file: not passed on.
        (Some(exit::PANIC), _)
        | (
            None,
            Some(
                Signal::ABORT
                | Signal::SEGV
                | Signal::BUS
                | Signal::ILL
                | Signal::FPE
                | Signal::TRAP
                | Signal::SYS,
            ),
        ) => Outcome::Unreadable(Unreadable::Crashed),
        (Some(_), _) => return Err(Later::Failed),
        // From outside: the machine ran out of memory, and the child was
        // marked as the first to go; or Starr is shutting down.
        (None, _) => return Err(Later::Stopped),
    };
    Ok(Answer::Final(outcome))
}

/// The first line of the child's own message.
fn reason(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let line = text.lines().next().unwrap_or_default();
    let line: String = line
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_REASON)
        .collect();
    if line.is_empty() {
        "unreadable audio".to_owned()
    } else {
        line
    }
}

#[cfg(test)]
#[path = "audio_tests.rs"]
mod tests;
