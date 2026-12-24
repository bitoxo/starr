//! Encoded audio in, packets of samples out.

use std::sync::Arc;

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as Symphonia;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;

use crate::Error;
use crate::source::{Watch, Watched};

/// What a file may claim. The resamplers' buffers grow with the rate.
const RATES: std::ops::RangeInclusive<u32> = 8_000..=384_000;
const MAX_CHANNELS: usize = 8;
/// Louder than any real recording. Float files can hold anything, and one
/// infinity would spoil every sum after it.
const MAX_SAMPLE: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Spec {
    pub rate: u32,
    pub channels: usize,
}

pub(crate) struct Decoder {
    seekable: bool,
    watch: Arc<Watch>,
    format: Box<dyn FormatReader>,
    codec: Box<dyn AudioDecoder>,
    track: u32,
    /// Fixed by the first packet that decodes.
    spec: Option<Spec>,
    decoded: u64,
    broken: u64,
}

impl Decoder {
    pub fn open(source: impl MediaSource + 'static) -> Result<Self, Error> {
        let seekable = source.is_seekable();
        let (source, watch) = Watched::new(source);
        let stream = MediaSourceStream::new(Box::new(source), MediaSourceStreamOptions::default());
        let mut format = symphonia::default::get_probe()
            .probe(
                &Hint::new(),
                stream,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|error| match (watch.failure(), error) {
                (Some(failure), _) => Error::Read(failure),
                // Symphonia found audio before the index, and cannot go back.
                (None, Symphonia::Unsupported("isomp4: missing moov atom")) if !seekable => {
                    Error::NeedsSeeking
                }
                (None, error) => Error::Unreadable(error.to_string()),
            })?;
        forget_tags(format.as_mut());
        let (track, codec) = codec(format.as_ref())?;
        Ok(Self {
            seekable,
            watch,
            format,
            codec,
            track,
            spec: None,
            decoded: 0,
            broken: 0,
        })
    }

    /// The next packet's samples, interleaved; `None` at the end. Broken
    /// packets are skipped. An input that stops in the middle ends there.
    pub fn next(&mut self, samples: &mut Vec<f32>) -> Result<Option<Spec>, Error> {
        loop {
            self.watch.next_step();
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                // An Ogg file made of several: the next one starts.
                Err(Symphonia::ResetRequired) => {
                    forget_tags(self.format.as_mut());
                    (self.track, self.codec) = codec(self.format.as_ref())?;
                    continue;
                }
                // MP4 keeps chapters and other tracks where it likes; the
                // next sample may lie behind what a stream still has.
                Err(Symphonia::DecodeError(
                    "isomp4: out-of-bounds seek for a non-seekable stream",
                )) => return Err(Error::NeedsSeeking),
                // The other errors leave no way to find the next packet.
                Ok(None) | Err(_) => return self.end(),
            };
            if packet.track_id != self.track {
                continue;
            }
            let Ok(buffer) = self.codec.decode(&packet) else {
                self.broken += 1;
                continue;
            };
            if buffer.frames() == 0 {
                continue;
            }
            let spec = Spec {
                rate: buffer.spec().rate(),
                channels: buffer.spec().channels().count(),
            };
            if !RATES.contains(&spec.rate) || !(1..=MAX_CHANNELS).contains(&spec.channels) {
                return Err(Error::Unreadable(format!(
                    "{} Hz with {} channels",
                    spec.rate, spec.channels
                )));
            }
            if *self.spec.get_or_insert(spec) != spec {
                self.broken += 1;
                continue;
            }
            self.decoded += 1;
            buffer.copy_to_vec_interleaved(samples);
            for sample in samples.iter_mut() {
                *sample = if sample.is_nan() {
                    0.0
                } else {
                    sample.clamp(-MAX_SAMPLE, MAX_SAMPLE)
                };
            }
            return Ok(Some(spec));
        }
    }

    fn end(&self) -> Result<Option<Spec>, Error> {
        if let Some(failure) = self.watch.failure() {
            return Err(Error::Read(failure));
        }
        if self.watch.too_much() && !self.seekable {
            // Perhaps only skipped to get to the next packet.
            return Err(Error::NeedsSeeking);
        }
        if self.watch.too_much() {
            return Err(Error::Unreadable("a packet is too large".to_owned()));
        }
        if self.broken > self.decoded {
            return Err(Error::Unreadable(format!(
                "{} of {} packets are broken",
                self.broken,
                self.broken + self.decoded
            )));
        }
        Ok(None)
    }
}

/// Drops all tags and cover art but the latest: every part of a chained Ogg
/// file adds its own.
fn forget_tags(format: &mut dyn FormatReader) {
    format.metadata().skip_to_latest();
}

/// The audio track of a file and its decoder.
fn codec(format: &dyn FormatReader) -> Result<(u32, Box<dyn AudioDecoder>), Error> {
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| Error::Unreadable("no audio track".to_owned()))?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or_else(|| Error::Unreadable("unknown codec".to_owned()))?;
    let codec = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|error| Error::Unreadable(error.to_string()))?;
    Ok((track.id, codec))
}
