//! Mono audio from the file's sample rate to the one a measurement needs.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler as _, WindowFunction};

use crate::Error;

/// Frames per step. Longer steps cut closer to the highest frequency the
/// target rate can hold.
const CHUNK: usize = 4096;

pub(crate) struct Resampler {
    /// `None` when both rates are the same.
    fft: Option<Fft<f32>>,
    waiting: Vec<f32>,
    /// Frames the filter puts before the first real one, still to be dropped.
    skip: usize,
    received: u64,
    returned: u64,
    from: u32,
    to: u32,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Result<Self, Error> {
        let fft = if from == to {
            None
        } else {
            // One block per step. The short blocks of `Fft::new` cut off the
            // top tenth of the spectrum, and flatness and brightness with it.
            Some(
                Fft::new_custom(
                    from as usize,
                    to as usize,
                    CHUNK,
                    1,
                    1,
                    WindowFunction::BlackmanHarris2,
                    FixedSync::Input,
                )
                .map_err(|error| failed(&error))?,
            )
        };
        Ok(Self {
            skip: fft.as_ref().map_or(0, rubato::Resampler::output_delay),
            fft,
            waiting: Vec::new(),
            received: 0,
            returned: 0,
            from,
            to,
        })
    }

    /// Appends what is ready to `out`.
    pub fn push(&mut self, mono: &[f32], out: &mut Vec<f32>) -> Result<(), Error> {
        self.received += mono.len() as u64;
        let Some(fft) = &mut self.fft else {
            out.extend_from_slice(mono);
            return Ok(());
        };
        self.waiting.extend_from_slice(mono);
        let mut read = 0;
        while self.waiting.len() - read >= fft.input_frames_next() {
            let size = fft.input_frames_next();
            let ready = step(fft, &self.waiting[read..read + size], None)?;
            read += size;
            let skip = self.skip.min(ready.len());
            self.skip -= skip;
            self.returned += (ready.len() - skip) as u64;
            out.extend_from_slice(&ready[skip..]);
        }
        self.waiting.drain(..read);
        Ok(())
    }

    /// Appends the rest, so that the output is as long as the input was.
    pub fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), Error> {
        let Some(fft) = &mut self.fft else {
            return Ok(());
        };
        let length = (self.received * u64::from(self.to)).div_ceil(u64::from(self.from));
        while self.returned < length {
            let partial = self.waiting.len();
            self.waiting.resize(fft.input_frames_next(), 0.0);
            let ready = step(fft, &self.waiting, Some(partial))?;
            self.waiting.clear();
            let skip = self.skip.min(ready.len());
            self.skip -= skip;
            let missing = usize::try_from(length - self.returned).unwrap_or(usize::MAX);
            let ready = &ready[skip..];
            let ready = &ready[..missing.min(ready.len())];
            self.returned += ready.len() as u64;
            out.extend_from_slice(ready);
        }
        Ok(())
    }
}

fn step(fft: &mut Fft<f32>, input: &[f32], partial: Option<usize>) -> Result<Vec<f32>, Error> {
    let input = InterleavedSlice::new(input, 1, input.len()).map_err(|error| failed(&error))?;
    let indexing = Indexing {
        partial_len: partial,
        ..Indexing::default()
    };
    Ok(fft
        .process(&input, Some(&indexing))
        .map_err(|error| failed(&error))?
        .take_data())
}

fn failed(error: &impl std::fmt::Display) -> Error {
    Error::Measure(format!("resampling: {error}"))
}
