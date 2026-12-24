//! The input, watched: how much one step may read, and whether it was the
//! input that failed or what was in it.

use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use symphonia::core::io::MediaSource;

/// Bytes one step may read: opening the file with all its tags and cover art,
/// or fetching one packet. Symphonia keeps those in memory, whatever size the
/// file gives them. This limits what is read, not every byte of memory: a
/// buffer may have room for twice as much, and a tag needs more than its text.
const STEP_BYTES: u64 = 64 * 1024 * 1024;

pub(crate) struct Watched<S> {
    source: S,
    watch: Arc<Watch>,
}

/// The view from outside, after Symphonia has taken the source.
#[derive(Default)]
pub(crate) struct Watch {
    read: AtomicU64,
    failure: Mutex<Option<Error>>,
}

impl Watch {
    pub fn next_step(&self) {
        self.read.store(0, Ordering::Relaxed);
    }

    /// Why the step failed, if it was not the content.
    pub fn failure(&self) -> Option<Error> {
        self.failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    pub fn too_much(&self) -> bool {
        self.read.load(Ordering::Relaxed) > STEP_BYTES
    }

    /// Keeps the input's own error and hands on a copy.
    fn note(&self, error: Error) -> Error {
        let copy = Error::new(error.kind(), error.to_string());
        *self.failure.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
        copy
    }
}

impl<S: MediaSource> Watched<S> {
    pub fn new(source: S) -> (Self, Arc<Watch>) {
        let watch = Arc::new(Watch::default());
        let watched = Self {
            source,
            watch: Arc::clone(&watch),
        };
        (watched, watch)
    }
}

impl<S: Read> Read for Watched<S> {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        if self.watch.too_much() {
            return Err(Error::other("too much data in one piece"));
        }
        // One byte more than allowed shows that there is more.
        let left = STEP_BYTES + 1 - self.watch.read.load(Ordering::Relaxed);
        let room = usize::try_from(left).map_or(buffer.len(), |left| left.min(buffer.len()));
        let size = loop {
            match self.source.read(&mut buffer[..room]) {
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                result => break result.map_err(|error| self.watch.note(error))?,
            }
        };
        self.watch.read.fetch_add(size as u64, Ordering::Relaxed);
        Ok(size)
    }
}

/// A failed seek is not noted: files ask for places that do not exist.
impl<S: Seek> Seek for Watched<S> {
    fn seek(&mut self, to: SeekFrom) -> Result<u64> {
        self.source.seek(to)
    }
}

impl<S: MediaSource> MediaSource for Watched<S> {
    fn is_seekable(&self) -> bool {
        self.source.is_seekable()
    }

    fn byte_len(&self) -> Option<u64> {
        self.source.byte_len()
    }
}
