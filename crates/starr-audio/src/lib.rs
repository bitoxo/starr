//! How a track sounds: tempo, key, loudness, seven signal features and what
//! a neural network hears in it.
//!
//! [`analyse`] reads one encoded track, decodes it as a stream and holds no
//! more than [`PIECE_SECS`] of it and 48 possible excerpts of ten seconds, so
//! memory does not grow with the length. A file with more than 64 MiB of tags and cover art, or with a packet
//! that large, is refused. What a hostile file can still do to the decoder's
//! memory is for the parent process to limit. No network, no database, no file writes: this code meets files
//! nobody has checked and runs in a process of its own.
//!
//! The track is cut into pieces. Each piece is measured alone, and the
//! track's values are what most of the pieces agree on (tempo, key) or their
//! mean (features). The network hears three excerpts of it, once all is
//! decoded.

mod decode;
mod excerpts;
mod features;
mod mel;
mod musicnn;
mod occasions;
mod resample;
mod sound_vector;
mod source;
mod tonal;

use ebur128::{EbuR128, Mode};
use serde::{Deserialize, Serialize};
use symphonia::core::io::MediaSource;

pub use features::Features;
pub use occasions::{OccasionScorer, OccasionScores};
pub use sound_vector::{SoundVector, read_vector};
pub use symphonia::core::io::ReadOnlySource;
pub use tonal::{Key, KeyMode, Tempo};

use decode::Decoder;
use excerpts::Excerpts;
use resample::Resampler;

/// Raise it whenever [`analyse`] gives another [`Analysis`] for the same file,
/// or can read files it could not: results of another version are measured
/// again.
pub const VERSION: u32 = 1;

/// The model behind a [`SoundVector`].
pub const MODEL: &str = "MSD_musicnn";
/// Raise it whenever the same model gives another [`SoundVector`] for the same
/// file, as with other excerpts. Vectors of another model or version cannot be
/// compared; such tracks are measured again.
pub const MODEL_VERSION: u32 = 1;

/// Length of the pieces a track is measured in.
pub const PIECE_SECS: u32 = 45;
/// The shortest piece worth measuring. A track below it has a loudness, but
/// no tempo, key or features.
pub const MIN_PIECE_SECS: u32 = 6;

/// What `starr analyse-audio` says with its exit code besides 0, for the
/// process that starts it. (2 is what clap uses for wrong arguments.)
pub mod exit {
    /// Something failed that may work next time: reading stdin, writing
    /// stdout.
    pub const FAILED: i32 = 1;
    /// The input is no audio Starr can read. Trying again gives the same
    /// answer. A panic ([`PANIC`]) can be the file's fault as well, or the
    /// machine's, if the model does not run on it.
    pub const UNREADABLE: i32 = 3;
    /// The file cannot be read from a pipe: give it as a redirected file.
    pub const NEEDS_SEEKING: i32 = 4;
    /// Rust's own.
    pub const PANIC: i32 = 101;
}

/// What [`analyse`] answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sound {
    pub analysis: Analysis,
    /// `None` when there is too little for the model to hear: less than three
    /// seconds, or silence once mixed to mono. The same file gives the same answer.
    // Said, not left out: a missing field is an error.
    #[serde(deserialize_with = "Option::deserialize")]
    pub vector: Option<SoundVector>,
}

/// The figures of a track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Analysis {
    /// Seconds of audio that could be decoded. Clearly less than the
    /// library says: the input was cut off or broken.
    pub duration_secs: f64,
    /// Integrated loudness by EBU R128; `None` for silence.
    pub loudness_lufs: Option<f64>,
    /// `None` when no piece had a beat.
    pub tempo: Option<Tempo>,
    /// `None` when no piece had a key.
    pub key: Option<Key>,
    /// `None` for tracks shorter than [`MIN_PIECE_SECS`].
    pub features: Option<Features>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Not audio, a format without a decoder, or too broken. Trying the same
    /// input again gives the same answer.
    #[error("unreadable audio: {0}")]
    Unreadable(String),
    /// An MP4 file that keeps its index or a second track, such as chapters,
    /// out of reach of a stream. It may work from an input that can seek.
    #[error("this file needs an input that can seek")]
    NeedsSeeking,
    /// The input itself failed, not what was in it.
    #[error("reading the input: {0}")]
    Read(#[source] std::io::Error),
    #[error("measuring: {0}")]
    Measure(String),
}

impl From<ebur128::Error> for Error {
    fn from(error: ebur128::Error) -> Self {
        Self::Measure(format!("loudness: {error}"))
    }
}

/// Measure one encoded track: FLAC, MP3, AAC or ALAC in MP4, Ogg Vorbis, WAV.
///
/// Wrap a plain reader in [`ReadOnlySource`]. Some MP4 files, such as
/// those with their index at the end, can only be read from a source that seeks, such as a
/// [`std::fs::File`]; from a stream they are [`Error::NeedsSeeking`].
pub fn analyse(source: impl MediaSource + 'static) -> Result<Sound, Error> {
    let mut decoder = Decoder::open(source)?;
    let mut samples = Vec::new();
    let mut mono = Vec::new();
    let mut frames = 0;
    let mut track: Option<Track> = None;

    while let Some(spec) = decoder.next(&mut samples)? {
        let track = match &mut track {
            Some(track) => track,
            None => track.insert(Track::new(spec)?),
        };
        track.loudness.add_frames_f32(&samples)?;
        mono.clear();
        // (L + R) / √2, not the mean: that is how the features were defined,
        // and it keeps the loudness of what both sides play. Surround is mixed
        // the same way, without the weights a player would use.
        #[allow(clippy::cast_precision_loss)] // channels: at most 8
        let gain = (spec.channels as f32).sqrt().recip();
        mono.extend(
            samples
                .chunks_exact(spec.channels)
                .map(|frame| frame.iter().sum::<f32>() * gain),
        );
        frames += mono.len();
        track.tonal.push(&mono)?;
        track.features.push(&mono)?;
        // The mean of the channels, as the model was trained: a mono file and
        // the same with two equal sides sound the same to it.
        for sample in &mut mono {
            *sample *= gain;
        }
        track.excerpts.push(&mono)?;
    }
    drop(decoder);

    let Some(track) = track else {
        return Err(Error::Unreadable("no audio in it".to_owned()));
    };
    let (tempo, key) = track.tonal.finish()?.result();
    #[allow(clippy::cast_precision_loss)]
    let duration_secs = frames as f64 / f64::from(track.rate);
    let analysis = Analysis {
        duration_secs,
        loudness_lufs: Some(track.loudness.loudness_global()?).filter(|l| l.is_finite()),
        tempo,
        key,
        features: track.features.finish()?.result()?,
    };
    // Last, when the memory of everything else is free again.
    let vector = musicnn::listen(&track.excerpts.finish(musicnn::SHORTEST)?)?;
    Ok(Sound { analysis, vector })
}

/// A loudness meter that keeps a histogram instead of every block, so it
/// stays the same size for any length.
fn loudness_meter(channels: u32, rate: u32) -> Result<EbuR128, ebur128::Error> {
    EbuR128::new(channels, rate, Mode::I | Mode::HISTOGRAM)
}

struct Track {
    rate: u32,
    loudness: EbuR128,
    tonal: Pieces<tonal::Votes>,
    features: Pieces<features::Means>,
    excerpts: Excerpts,
}

impl Track {
    fn new(spec: decode::Spec) -> Result<Self, Error> {
        #[allow(clippy::cast_possible_truncation)] // channels: at most 8
        let loudness = loudness_meter(spec.channels as u32, spec.rate)?;
        Ok(Self {
            rate: spec.rate,
            loudness,
            tonal: Pieces::new(spec.rate, tonal::RATE, tonal::Votes::default())?,
            features: Pieces::new(spec.rate, features::RATE, features::Means::new()?)?,
            excerpts: Excerpts::new(spec.rate)?,
        })
    }
}

/// Something that measures a track piece by piece.
trait Measure {
    /// Everything that comes in, before it is cut into pieces.
    fn hear(&mut self, _samples: &[f32]) -> Result<(), Error> {
        Ok(())
    }
    /// One piece, [`MIN_PIECE_SECS`] to [`PIECE_SECS`] long.
    fn piece(&mut self, samples: &[f32]) -> Result<(), Error>;
}

/// Brings mono audio to the rate `M` works at and hands it over in pieces.
struct Pieces<M> {
    resampler: Resampler,
    rate: u32,
    waiting: Vec<f32>,
    measure: M,
}

impl<M: Measure> Pieces<M> {
    fn new(from: u32, rate: u32, measure: M) -> Result<Self, Error> {
        Ok(Self {
            resampler: Resampler::new(from, rate)?,
            rate,
            waiting: Vec::new(),
            measure,
        })
    }

    fn push(&mut self, mono: &[f32]) -> Result<(), Error> {
        let heard = self.waiting.len();
        self.resampler.push(mono, &mut self.waiting)?;
        self.measure.hear(&self.waiting[heard..])?;
        self.measure_full()
    }

    fn measure_full(&mut self) -> Result<(), Error> {
        let size = (self.rate * PIECE_SECS) as usize;
        while self.waiting.len() >= size {
            self.measure.piece(&self.waiting[..size])?;
            self.waiting.drain(..size);
        }
        Ok(())
    }

    fn finish(mut self) -> Result<M, Error> {
        let heard = self.waiting.len();
        self.resampler.finish(&mut self.waiting)?;
        self.measure.hear(&self.waiting[heard..])?;
        self.measure_full()?;
        if self.waiting.len() >= (self.rate * MIN_PIECE_SECS) as usize {
            self.measure.piece(&self.waiting)?;
        }
        Ok(self.measure)
    }
}
