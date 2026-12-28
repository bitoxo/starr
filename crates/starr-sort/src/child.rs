//! Tags are read and written in a child process, `starr tag-audio`, one per
//! file: a damaged or hostile file then ends the child and nothing else.
//!
//! As with the audio analysis the child gets an empty environment, the
//! lowest CPU priority and limits of time and memory (memory on Linux only).
//! It never sees a path of the delivery: the parent opens the file and hands
//! it over as stdin.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal};
use serde::{Deserialize, Serialize};

use crate::tags::{self, FileFacts, TagError, Tags};

/// The hidden subcommand.
pub const COMMAND: &str = "tag-audio";

/// Address space of the child. `lofty` holds a whole M4A, Ogg or Opus file
/// in memory while writing it.
#[cfg(target_os = "linux")]
fn memory_limit(file_size: u64) -> u64 {
    512 * 1024 * 1024 + file_size.saturating_mul(3)
}

/// For one file, on a slow network share too.
const TIME_LIMIT: Duration = Duration::from_mins(10);
/// Most the child may write: 1,000 characters for each of some 30 texts are
/// far below it.
const MAX_ANSWER: u64 = 8 * 1024 * 1024;
const MAX_REASON: usize = 200;

/// Exit codes besides 0.
const FAILED: i32 = 1;
const UNREADABLE: i32 = 3;
/// Rust's own, after a panic.
const PANIC: i32 = 101;

/// What to write, in a file the child reads.
#[derive(Debug, Serialize, Deserialize)]
struct Order {
    tags: Tags,
    cover: Option<PathBuf>,
}

/// Why nothing is known about a file, or nothing was written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChildError {
    /// The file is at fault; the same file gives the same answer.
    #[error("{0}")]
    Refused(String),
    #[error("the file crashed the program or needs too much memory")]
    Crashed,
    #[error("reading the file took too long")]
    TooSlow,
    /// The file is not at fault.
    #[error("the program that reads tags failed: {0}")]
    Failed(String),
}

/// Starts the child for one file after another.
#[derive(Debug, Clone)]
pub struct Tagger {
    program: PathBuf,
    arguments: Vec<OsString>,
    time_limit: Duration,
    /// Does the work in this process: `cargo test` builds no `starr`.
    #[cfg(test)]
    inside: bool,
}

impl Tagger {
    /// `program` is Starr's own binary ([`std::env::current_exe`]).
    #[must_use]
    pub fn new(program: PathBuf) -> Self {
        Self {
            program,
            arguments: vec![COMMAND.into()],
            time_limit: TIME_LIMIT,
            #[cfg(test)]
            inside: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn inside() -> Self {
        Self {
            inside: true,
            ..Self::new(PathBuf::new())
        }
    }

    /// With a shell script in the place of the child.
    #[cfg(test)]
    fn script(script: &str) -> Self {
        Self {
            arguments: vec!["-c".into(), script.into()],
            ..Self::new("/bin/sh".into())
        }
    }

    pub(crate) fn read(&self, file: File) -> Result<FileFacts, ChildError> {
        #[cfg(test)]
        if self.inside {
            let mut file = file;
            return tags::read(&mut file).map_err(|err| ChildError::Refused(err.to_string()));
        }
        let answer = self.run(file, &[OsString::from("read")])?;
        serde_json::from_slice(&answer).map_err(|err| ChildError::Failed(err.to_string()))
    }

    /// A checksum of everything in the file but its tags; reads all of it.
    pub(crate) fn sum(&self, file: File) -> Result<String, ChildError> {
        #[cfg(test)]
        if self.inside {
            let mut file = file;
            return tags::sum(&mut file).map_err(|err| ChildError::Refused(err.to_string()));
        }
        text(self.run(file, &[OsString::from("sum")])?)
    }

    /// Writes into `file`, a copy opened for reading and writing. `order` is
    /// the path of a file this may use to talk to the child. Returns what
    /// [`Self::sum`] would.
    pub(crate) fn write(
        &self,
        file: File,
        tags: &Tags,
        cover: Option<&Path>,
        order: &Path,
    ) -> Result<String, ChildError> {
        let failed = |err: io::Error| ChildError::Failed(err.kind().to_string());
        #[cfg(test)]
        if self.inside {
            let mut file = file;
            let cover = cover.map(std::fs::read).transpose().map_err(failed)?;
            return tags::write(&mut file, tags, cover.as_deref())
                .map_err(|err| ChildError::Refused(err.to_string()));
        }
        let json = serde_json::to_vec(&Order {
            tags: tags.clone(),
            cover: cover.map(Path::to_owned),
        })
        .map_err(|err| ChildError::Failed(err.to_string()))?;
        std::fs::write(order, json).map_err(failed)?;
        text(self.run(file, &["write".into(), order.into()])?)
    }

    fn run(&self, file: File, arguments: &[OsString]) -> Result<Vec<u8>, ChildError> {
        let failed = |err: io::Error| ChildError::Failed(err.kind().to_string());
        let size = file.metadata().map_err(failed)?.len();
        let mut child = Command::new(&self.program)
            .args(&self.arguments)
            .args(arguments)
            .env_clear()
            .current_dir("/")
            .stdin(file)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(failed)?;
        let result = restrain(&child, size, self.time_limit)
            .map_err(failed)
            .and_then(|()| self.wait(&mut child));
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let (status, stdout, stderr) = result?;
        judge(status, stdout, &stderr)
    }

    fn wait(&self, child: &mut Child) -> Result<(ExitStatus, Vec<u8>, Vec<u8>), ChildError> {
        let (stdout, stderr) = (collect(child.stdout.take()), collect(child.stderr.take()));
        let until = Instant::now() + self.time_limit;
        let mut pause = Duration::from_millis(1);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < until => thread::sleep(pause),
                Ok(None) => return Err(ChildError::TooSlow),
                Err(err) => return Err(ChildError::Failed(err.kind().to_string())),
            }
            pause = (pause * 2).min(Duration::from_millis(50));
        };
        Ok((
            status,
            stdout.join().unwrap_or_default(),
            stderr.join().unwrap_or_default(),
        ))
    }
}

fn text(answer: Vec<u8>) -> Result<String, ChildError> {
    String::from_utf8(answer).map_err(|err| ChildError::Failed(err.to_string()))
}

/// Reads a pipe to its end in a thread, so that the child never waits for a
/// reader. What exceeds the limit breaks the pipe, and the child fails.
fn collect(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = pipe {
            let _ = pipe.take(MAX_ANSWER).read_to_end(&mut bytes);
        }
        bytes
    })
}

/// Limits a child that has just started. Without the limit of memory it must
/// not go on.
#[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
fn restrain(child: &Child, file_size: u64, time: Duration) -> io::Result<()> {
    let pid = i32::try_from(child.id())
        .ok()
        .and_then(Pid::from_raw)
        .ok_or(io::ErrorKind::NotFound)?;
    #[cfg(target_os = "linux")]
    {
        use rustix::process::{Resource, Rlimit, prlimit};
        let limit = |most| Rlimit {
            current: Some(most),
            maximum: Some(most),
        };
        prlimit(Some(pid), Resource::As, limit(memory_limit(file_size)))?;
        // First a signal that says why, a second later the end.
        let seconds = time.as_secs().max(1);
        let cpu = Rlimit {
            current: Some(seconds),
            maximum: Some(seconds + 1),
        };
        prlimit(Some(pid), Resource::Cpu, cpu)?;
        prlimit(Some(pid), Resource::Core, limit(0))?;
        // The first process to go when the machine runs out of memory.
        let _ = std::fs::write(
            format!("/proc/{}/oom_score_adj", pid.as_raw_nonzero()),
            "1000",
        );
    }
    // A courtesy to other processes that some sandboxes refuse.
    let _ = rustix::process::setpriority_process(Some(pid), 19);
    Ok(())
}

fn judge(status: ExitStatus, stdout: Vec<u8>, stderr: &[u8]) -> Result<Vec<u8>, ChildError> {
    let signal = status.signal().and_then(Signal::from_named_raw);
    match (status.code(), signal) {
        (Some(0), _) => Ok(stdout),
        (Some(UNREADABLE), _) => Err(ChildError::Refused(reason(stderr))),
        // The message of a panic may quote the file: not passed on.
        (Some(PANIC), _)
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
        ) => Err(ChildError::Crashed),
        (None, Some(Signal::XCPU)) => Err(ChildError::TooSlow),
        (Some(_), _) => Err(ChildError::Failed(reason(stderr))),
        (None, _) => Err(ChildError::Failed("stopped from outside".to_owned())),
    }
}

/// The first line of the child's own message.
fn reason(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    text.lines()
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_REASON)
        .collect()
}

/// The child: `starr tag-audio read`, `sum` or `write <order>`, the audio file as
/// stdin. Reads no configuration and opens nothing but the order and the
/// cover it names. Returns the exit code.
#[must_use]
pub fn run(arguments: &[OsString]) -> i32 {
    match work(arguments) {
        Ok(answer) => {
            let mut stdout = io::stdout().lock();
            match stdout.write_all(&answer).and_then(|()| stdout.flush()) {
                Ok(()) => 0,
                Err(_) => FAILED,
            }
        }
        Err(Failure::File(err)) if !matches!(err, TagError::Disk(_)) => {
            eprintln!("{err}");
            UNREADABLE
        }
        Err(Failure::File(err)) => {
            eprintln!("{err}");
            FAILED
        }
        Err(Failure::Other(err)) => {
            eprintln!("{err}");
            FAILED
        }
    }
}

enum Failure {
    File(TagError),
    Other(String),
}

fn work(arguments: &[OsString]) -> Result<Vec<u8>, Failure> {
    use std::os::fd::AsFd;
    let other = |err: &dyn std::fmt::Display| Failure::Other(err.to_string());
    let stdin = io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map_err(|err| other(&err))?;
    let mut file = File::from(stdin);
    match arguments {
        [verb] if verb == "read" => {
            let facts = tags::read(&mut file).map_err(Failure::File)?;
            serde_json::to_vec(&facts).map_err(|err| other(&err))
        }
        [verb] if verb == "sum" => tags::sum(&mut file)
            .map(String::into_bytes)
            .map_err(Failure::File),
        [verb, order] if verb == "write" => {
            let order = std::fs::read(order).map_err(|err| other(&err))?;
            let order: Order = serde_json::from_slice(&order).map_err(|err| other(&err))?;
            let cover = order
                .cover
                .map(std::fs::read)
                .transpose()
                .map_err(|err| other(&err))?;
            tags::write(&mut file, &order.tags, cover.as_deref())
                .map(String::into_bytes)
                .map_err(Failure::File)
        }
        _ => Err(Failure::Other(
            "expected `read`, `sum` or `write <order>`".to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(script: &str) -> Result<Vec<u8>, ChildError> {
        Tagger::script(script).run(File::open("/dev/null").unwrap(), &[])
    }

    #[test]
    fn every_end_of_the_child_has_its_meaning() {
        assert_eq!(run("printf hello"), Ok(b"hello".to_vec()));
        assert_eq!(
            run("echo not audio >&2; echo more >&2; exit 3"),
            Err(ChildError::Refused("not audio".to_owned()))
        );
        assert_eq!(run("exit 101"), Err(ChildError::Crashed));
        assert_eq!(run("kill -SEGV $$"), Err(ChildError::Crashed));
        let slow = Tagger {
            time_limit: Duration::from_millis(500),
            ..Tagger::script("exec sleep 60")
        };
        let result = slow.run(File::open("/dev/null").unwrap(), &[]);
        assert_eq!(result, Err(ChildError::TooSlow));
        assert_eq!(run("kill -XCPU $$"), Err(ChildError::TooSlow));
        assert!(matches!(run("exit 1"), Err(ChildError::Failed(_))));
        assert!(matches!(run("kill -KILL $$"), Err(ChildError::Failed(_))));
    }

    #[test]
    fn a_flood_of_output_is_cut() {
        // Without a limit it would run into that of time.
        let result = run("exec yes");
        assert!(matches!(result, Err(ChildError::Failed(_))), "{result:?}");
    }

    #[test]
    fn the_child_gets_no_environment() {
        let answer = String::from_utf8(run("env").unwrap()).unwrap();
        assert!(
            !answer.contains("HOME=") && !answer.contains("CARGO"),
            "{answer}"
        );
    }
}
