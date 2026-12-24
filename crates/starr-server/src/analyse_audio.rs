//! `starr analyse-audio`: one encoded track on stdin, one JSON object with
//! what it sounds like on stdout.
//!
//! The worker starts this as a child process, because a track is a file
//! nobody has checked: a broken or hostile one ends the child and nothing
//! else. It therefore reads no configuration, opens no database or key and
//! makes no network call.

use std::io::Write;

use starr_audio::{Analysis, Error, exit};

/// Runs the command and returns the exit code.
#[must_use]
pub fn run() -> i32 {
    let result = read_stdin().and_then(|analysis| {
        let mut json = serde_json::to_vec(&analysis)
            .map_err(|error| Error::Measure(format!("writing JSON: {error}")))?;
        json.push(b'\n');
        let mut stdout = std::io::stdout().lock();
        stdout
            .write_all(&json)
            .and_then(|()| stdout.flush())
            .map_err(|error| Error::Measure(format!("writing the result: {error}")))
    });
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            match error {
                Error::Unreadable(_) => exit::UNREADABLE,
                Error::NeedsSeeking => exit::NEEDS_SEEKING,
                Error::Read(_) | Error::Measure(_) => exit::FAILED,
            }
        }
    }
}

/// Stdin as a file, so that a redirected file can be searched: some MP4
/// files have their index at the end. A pipe is read as a stream.
#[cfg(unix)]
fn read_stdin() -> Result<Analysis, Error> {
    use std::os::fd::AsFd;
    let stdin = std::io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map_err(Error::Read)?;
    starr_audio::analyse(std::fs::File::from(stdin))
}

#[cfg(not(unix))]
fn read_stdin() -> Result<Analysis, Error> {
    starr_audio::analyse(starr_audio::ReadOnlySource::new(std::io::stdin()))
}
