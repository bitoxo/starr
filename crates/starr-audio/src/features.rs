//! Seven cheap numbers that tell calm from energetic music better than tempo
//! and loudness alone.
//!
//! They are defined by the Python experiment that showed this, which used
//! librosa 0.11 and pyloudnorm. The code below follows librosa's defaults
//! step by step, so the numbers mean the same; the tests hold it to values
//! computed there.

// Counts and indexes of one piece, far below where a float loses whole numbers.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::sync::Arc;

use ebur128::EbuR128;
use realfft::num_complex::Complex;
use realfft::{ComplexToReal, FftError, RealFftPlanner, RealToComplex};
use serde::{Deserialize, Serialize};

use crate::{Error, Measure, loudness_meter};

/// librosa's default rate.
pub(crate) const RATE: u32 = 22_050;
const WINDOW: usize = 2048;
const HOP: usize = 512;
const BINS: usize = WINDOW / 2 + 1;
const MELS: usize = 128;
/// Smallest power librosa takes a logarithm of.
const TINY: f32 = 1e-10;
/// Frames in the 8 seconds the beat is searched in.
const TEMPO_WINDOW: usize = 8 * RATE as usize / HOP;
const SILENCE_LUFS: f64 = -70.0;

/// Measured on the mono mix. All but `lufs` and `bpm` are means over the
/// pieces of the track.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Features {
    /// Loudness of the mono mix, at least -70. Below the loudness of the
    /// track where left and right differ, and silent where they cancel out.
    pub lufs: f64,
    /// Median over the pieces, in the coarse steps of librosa's estimate. Use
    /// the track's tempo to match beats, and this one only together with the
    /// other features: it is a number even when there is no beat.
    pub bpm: f64,
    /// How much louder the spectrum gets from frame to frame.
    pub onset_strength: f64,
    /// Note onsets per second.
    pub onset_rate: f64,
    /// Centre of the spectrum in Hz: how bright it sounds.
    pub centroid: f64,
    /// 0 for a tone, 1 for noise.
    pub flatness: f64,
    /// How much the level changes: deviation of its logarithm.
    pub rms_std: f64,
}

/// Running sums over the pieces, weighted by their length. Of fixed size,
/// whatever the length of the track.
pub(crate) struct Means {
    spectrum: Spectrum,
    loudness: EbuR128,
    seconds: f64,
    /// Seconds per beat length in frames; librosa knows no tempo in between.
    beats: [f64; TEMPO_WINDOW],
    /// The last five features.
    sums: [f64; 5],
}

impl Means {
    pub fn new() -> Result<Self, Error> {
        Ok(Self {
            spectrum: Spectrum::new(),
            loudness: loudness_meter(1, RATE)?,
            seconds: 0.0,
            beats: [0.0; TEMPO_WINDOW],
            sums: [0.0; 5],
        })
    }

    pub fn result(&self) -> Result<Option<Features>, Error> {
        if self.seconds == 0.0 {
            return Ok(None);
        }
        let [onset_strength, onset_rate, centroid, flatness, rms_std] =
            self.sums.map(|sum| sum / self.seconds);
        Ok(Some(Features {
            lufs: self.loudness.loudness_global()?.max(SILENCE_LUFS),
            bpm: self.median_bpm(),
            onset_strength,
            onset_rate,
            centroid,
            flatness,
            rms_std,
        }))
    }

    fn median_bpm(&self) -> f64 {
        let mut seen = 0.0;
        let median = self.beats.iter().position(|seconds| {
            seen += seconds;
            seen >= self.seconds / 2.0
        });
        bpm_of(median.unwrap_or(TEMPO_WINDOW - 1))
    }
}

impl Measure for Means {
    fn hear(&mut self, samples: &[f32]) -> Result<(), Error> {
        Ok(self.loudness.add_frames_f32(samples)?)
    }

    fn piece(&mut self, samples: &[f32]) -> Result<(), Error> {
        let seconds = samples.len() as f64 / f64::from(RATE);
        let piece = self
            .spectrum
            .measure(samples)
            .map_err(|error| Error::Measure(format!("spectrum: {error}")))?;
        self.seconds += seconds;
        self.beats[piece.beat] += seconds;
        for (sum, value) in self.sums.iter_mut().zip(piece.values) {
            *sum += value * seconds;
        }
        Ok(())
    }
}

struct Piece {
    /// Frames from beat to beat.
    beat: usize,
    values: [f64; 5],
}

struct Spectrum {
    window: Vec<f32>,
    mel: Vec<MelBand>,
    fft: Arc<dyn RealToComplex<f32>>,
    tempo: TempoSearch,
}

impl Spectrum {
    fn new() -> Self {
        let mut planner = RealFftPlanner::new();
        Self {
            window: hann(WINDOW),
            mel: mel_bands(),
            fft: planner.plan_fft_forward(WINDOW),
            tempo: TempoSearch::new(&mut planner),
        }
    }

    fn measure(&self, samples: &[f32]) -> Result<Piece, FftError> {
        // Frames are centred on every 512th sample, with silence around the
        // piece.
        let frames = 1 + samples.len() / HOP;
        let mut input = self.fft.make_input_vec();
        let mut bins = self.fft.make_output_vec();
        let mut scratch = self.fft.make_scratch_vec();
        let mut mel = Vec::with_capacity(frames * MELS);
        let mut levels = Vec::with_capacity(frames);
        let (mut centroid, mut flatness) = (0.0, 0.0);
        for frame in 0..frames {
            let start = frame * HOP;
            for (i, (value, window)) in input.iter_mut().zip(&self.window).enumerate() {
                let sample = (start + i)
                    .checked_sub(WINDOW / 2)
                    .and_then(|at| samples.get(at));
                *value = sample.copied().unwrap_or(0.0) * window;
            }
            self.fft
                .process_with_scratch(&mut input, &mut bins, &mut scratch)?;
            let power: Vec<f32> = bins.iter().map(Complex::norm_sqr).collect();
            centroid += frame_centroid(&bins);
            flatness += frame_flatness(&power);
            levels.push(frame_level(&power));
            mel.extend(self.mel.iter().map(|band| band.decibels(&power)));
        }
        let onsets = onset_strength(&mel);
        let frames = frames as f64;
        let seconds = samples.len() as f64 / f64::from(RATE);
        Ok(Piece {
            beat: self.tempo.beat(&onsets)?,
            values: [
                onsets.iter().sum::<f64>() / frames,
                count_onsets(&onsets) as f64 / seconds,
                centroid / frames,
                flatness / frames,
                deviation(&levels),
            ],
        })
    }
}

fn hann(size: usize) -> Vec<f32> {
    (0..size)
        .map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / size as f64).cos()) as f32)
        .collect()
}

fn bin_hz(bin: usize) -> f64 {
    bin as f64 * f64::from(RATE) / WINDOW as f64
}

/// From the magnitudes, not the power: the square of a fade's last samples
/// is too small for a float, and the frame would count as silent.
fn frame_centroid(bins: &[Complex<f32>]) -> f64 {
    let (mut sum, mut weighted) = (0.0, 0.0);
    for (bin, value) in bins.iter().enumerate() {
        let magnitude = f64::from(value.re.hypot(value.im));
        sum += magnitude;
        weighted += magnitude * bin_hz(bin);
    }
    if sum < f64::from(f32::MIN_POSITIVE) {
        0.0
    } else {
        weighted / sum
    }
}

/// Geometric over arithmetic mean.
fn frame_flatness(power: &[f32]) -> f64 {
    let (mut logs, mut sum) = (0.0, 0.0);
    for power in power {
        let power = f64::from(power.max(TINY));
        logs += power.ln();
        sum += power;
    }
    let bins = power.len() as f64;
    (logs / bins).exp() / (sum / bins)
}

/// Logarithm of the root mean square, from the spectrum.
fn frame_level(power: &[f32]) -> f64 {
    let whole: f64 = power.iter().copied().map(f64::from).sum();
    let edges = f64::from(power[0]) + f64::from(power[BINS - 1]);
    let mean = 2.0 * (whole - edges / 2.0) / (WINDOW * WINDOW) as f64;
    (mean.max(0.0).sqrt() + 1e-6).log10()
}

fn deviation(values: &[f64]) -> f64 {
    let count = values.len() as f64;
    let mean = values.iter().sum::<f64>() / count;
    (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / count).sqrt()
}

/// One triangle of Slaney's mel scale; the weights start at bin `first`.
struct MelBand {
    first: usize,
    weights: Vec<f32>,
}

impl MelBand {
    fn decibels(&self, power: &[f32]) -> f32 {
        let sum: f32 = self
            .weights
            .iter()
            .zip(&power[self.first..])
            .map(|(weight, power)| weight * power)
            .sum();
        10.0 * sum.max(TINY).log10()
    }
}

fn mel_bands() -> Vec<MelBand> {
    // Even steps up to 1000 Hz, then even ratios.
    const HZ_PER_MEL: f64 = 200.0 / 3.0;
    const LOG_FROM: f64 = 1000.0 / HZ_PER_MEL;
    let log_step = 6.4_f64.ln() / 27.0;
    let highest = LOG_FROM + (f64::from(RATE) / 2.0 / 1000.0).ln() / log_step;
    let edge = |i: usize| {
        let mel = highest * i as f64 / (MELS + 1) as f64;
        if mel < LOG_FROM {
            mel * HZ_PER_MEL
        } else {
            1000.0 * (log_step * (mel - LOG_FROM)).exp()
        }
    };
    (0..MELS)
        .map(|band| {
            let (low, centre, high) = (edge(band), edge(band + 1), edge(band + 2));
            let weight = |bin: usize| {
                let hz = bin_hz(bin);
                let slope = ((hz - low) / (centre - low)).min((high - hz) / (high - centre));
                (slope.max(0.0) * 2.0 / (high - low)) as f32
            };
            let first = (0..BINS).find(|&bin| bin_hz(bin) > low).unwrap_or(BINS);
            MelBand {
                first,
                weights: (first..BINS)
                    .take_while(|&bin| bin_hz(bin) < high)
                    .map(weight)
                    .collect(),
            }
        })
        .collect()
}

/// Per frame: the mean rise in decibels over all mel bands.
fn onset_strength(mel: &[f32]) -> Vec<f64> {
    // Nothing counts that is more than 80 dB below the loudest.
    let floor = mel.iter().copied().fold(f32::NEG_INFINITY, f32::max) - 80.0;
    let (bands, _) = mel.as_chunks::<MELS>();
    // The first difference belongs to frame 1; two more frames make up for
    // the centring.
    let delay = 1 + WINDOW / (2 * HOP);
    let rises = bands.iter().zip(bands.iter().skip(1));
    let rises = rises.map(|(before, after)| {
        let rise: f64 = before
            .iter()
            .zip(after)
            .map(|(before, after)| f64::from((after.max(floor) - before.max(floor)).max(0.0)))
            .sum();
        rise / MELS as f64
    });
    std::iter::repeat_n(0.0, delay)
        .chain(rises)
        .take(bands.len())
        .collect()
}

/// Frames that are the highest of their neighbours and clearly above the
/// mean around them. The neighbourhood is librosa's, in frames.
fn count_onsets(strength: &[f64]) -> usize {
    const DELTA: f64 = 0.07;
    let low = strength.iter().copied().fold(f64::INFINITY, f64::min);
    let high = strength.iter().copied().fold(0.0, f64::max) - low;
    if high <= 0.0 {
        return 0;
    }
    let scaled: Vec<f64> = strength.iter().map(|v| (v - low) / high).collect();
    let mut count = 0;
    let mut at = 0;
    while let Some(&value) = scaled.get(at) {
        let around = &scaled[at.saturating_sub(4)..(at + 5).min(scaled.len())];
        let mean = around.iter().sum::<f64>() / around.len() as f64;
        let before = at.checked_sub(1).map_or(value, |before| scaled[before]);
        if value >= before && value >= mean + DELTA {
            count += 1;
            at += 1;
        }
        at += 1;
    }
    count
}

fn bpm_of(beat: usize) -> f64 {
    60.0 * f64::from(RATE) / (HOP * beat) as f64
}

/// Finds the beat length at which the onsets repeat best, with a preference
/// for tempos around 120.
struct TempoSearch {
    window: Vec<f32>,
    forward: Arc<dyn RealToComplex<f32>>,
    back: Arc<dyn ComplexToReal<f32>>,
}

impl TempoSearch {
    fn new(planner: &mut RealFftPlanner<f32>) -> Self {
        // Room for every shift without wrapping around.
        let size = (2 * TEMPO_WINDOW).next_power_of_two();
        Self {
            window: hann(TEMPO_WINDOW),
            forward: planner.plan_fft_forward(size),
            back: planner.plan_fft_inverse(size),
        }
    }

    fn beat(&self, onsets: &[f64]) -> Result<usize, FftError> {
        const HALF: usize = TEMPO_WINDOW / 2;
        let (first, last) = (onsets[0], onsets[onsets.len() - 1]);
        // Fades in and out over half a window on both sides.
        let ramp = |i: usize| i as f64 / HALF as f64;
        let padded: Vec<f32> = (0..HALF)
            .map(|i| first * ramp(i))
            .chain(onsets.iter().copied())
            .chain((0..HALF).rev().map(|i| last * ramp(i)))
            .map(|v| v as f32)
            .collect();

        let mut input = self.forward.make_input_vec();
        let mut bins = self.forward.make_output_vec();
        let mut output = self.back.make_output_vec();
        let mut scratch = self.forward.make_scratch_vec();
        let mut scratch_back = self.back.make_scratch_vec();
        let mut sums = [0.0_f64; TEMPO_WINDOW];
        for frame in padded.windows(TEMPO_WINDOW).take(onsets.len()) {
            input.fill(0.0);
            for ((value, sample), window) in input.iter_mut().zip(frame).zip(&self.window) {
                *value = sample * window;
            }
            self.forward
                .process_with_scratch(&mut input, &mut bins, &mut scratch)?;
            for bin in &mut bins {
                *bin = Complex::new(bin.norm_sqr(), 0.0);
            }
            self.back
                .process_with_scratch(&mut bins, &mut output, &mut scratch_back)?;
            let shifts = &output[..TEMPO_WINDOW];
            let highest = shifts.iter().fold(0.0_f32, |max, v| max.max(v.abs()));
            if highest >= f32::MIN_POSITIVE {
                for (sum, value) in sums.iter_mut().zip(shifts) {
                    *sum += f64::from(value / highest);
                }
            }
        }

        let score = |beat: usize| {
            let octaves = (bpm_of(beat) / 120.0).log2();
            (1e6 * (sums[beat] / onsets.len() as f64).max(0.0)).ln_1p() - octaves * octaves / 2.0
        };
        Ok((1..TEMPO_WINDOW)
            .filter(|&beat| bpm_of(beat) < 320.0)
            // The first of equals, as librosa does.
            .rev()
            .max_by(|&a, &b| score(a).total_cmp(&score(b)))
            .unwrap_or(TEMPO_WINDOW - 1))
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;

    const SECONDS: usize = 10;

    fn signal(of: impl Fn(usize, f64) -> f64) -> Vec<f32> {
        (0..RATE as usize * SECONDS)
            .map(|i| of(i, i as f64 / f64::from(RATE)) as f32)
            .collect()
    }

    /// The same noise everywhere: Lehmer's generator, -1 to 1.
    fn noise() -> Vec<f64> {
        let mut state = 1_u64;
        (0..RATE as usize * SECONDS)
            .map(|_| {
                state = state * 48_271 % 2_147_483_647;
                state as f64 / 2_147_483_647.0 * 2.0 - 1.0
            })
            .collect()
    }

    fn measured(samples: &[f32]) -> [f64; 7] {
        let mut means = Means::new().unwrap();
        means.hear(samples).unwrap();
        means.piece(samples).unwrap();
        let f = means.result().unwrap().unwrap();
        [
            f.lufs,
            f.bpm,
            f.onset_strength,
            f.onset_rate,
            f.centroid,
            f.flatness,
            f.rms_std,
        ]
    }

    /// Expected: librosa 0.11.0 and pyloudnorm 0.1.1 on the same samples.
    #[test]
    fn matches_librosa() {
        let noise = noise();
        let half_second = RATE as usize / 2;
        let cases = [
            (
                "sine",
                signal(|_, t| 0.5 * (TAU * 440.0 * t).sin()),
                [
                    -9.75753,
                    112.347,
                    0.000_567_473,
                    0.1,
                    441.221,
                    2.765_06e-7,
                    0.007_387_11,
                ],
            ),
            (
                "rising tone",
                signal(|_, t| 0.5 * (TAU * (50.0 * t + 9950.0 / 20.0 * t * t)).sin()),
                [
                    -6.18864,
                    129.199,
                    0.167_452,
                    2.7,
                    5017.1,
                    3.341_91e-7,
                    0.007_417_36,
                ],
            ),
            (
                "swelling noise",
                signal(|i, t| 0.4 * noise[i] * (0.5 + 0.5 * (TAU * 2.0 * t).sin())),
                [
                    -14.1591, 117.454, 1.98746, 2.1, 5518.07, 0.562_916, 0.536_573,
                ],
            ),
            (
                "120 clicks a minute",
                signal(|i, _| {
                    let since = (i % half_second) as f64;
                    0.9 * (-since / 138.0).exp() * (TAU * 180.0 * since / f64::from(RATE)).sin()
                }),
                [-26.4853, 117.454, 1.36891, 1.9, 213.541, 0.694_647, 1.80564],
            ),
            (
                "silence",
                signal(|_, _| 0.0),
                [-70.0, 117.454, 0.0, 0.0, 0.0, 1.0, 0.0],
            ),
            (
                "clipping",
                signal(|_, t| (1.4 * (TAU * 97.0 * t).sin()).clamp(-1.0, 1.0)),
                [
                    -3.59751,
                    117.454,
                    0.004_899_71,
                    0.1,
                    219.509,
                    5.675_43e-8,
                    0.007_385_43,
                ],
            ),
        ];
        // Loudness within 0.15 LU: the histogram has steps of 0.1, and
        // pyloudnorm's filter differs a little. The others within half a
        // percent, or this much where the value itself is about zero.
        let near_zero = [0.15, 0.001, 0.0005, 0.001, 0.01, 1e-5, 1e-4];
        for (name, samples, expected) in cases {
            let measured = measured(&samples);
            for (i, (got, want)) in measured.iter().zip(expected).enumerate() {
                assert!(
                    (got - want).abs()
                        <= if i == 0 {
                            0.15
                        } else {
                            (want.abs() * 0.005).max(near_zero[i])
                        },
                    "{name}, feature {i}: {got}, expected {want}\n{measured:?}"
                );
            }
        }
    }

    /// Pieces weigh by length, and the tempo is a median, not a mean.
    #[test]
    fn puts_pieces_together() {
        let tone = signal(|_, t| 0.5 * (TAU * 440.0 * t).sin());
        let silence = signal(|_, _| 0.0);
        let mut means = Means::new().unwrap();
        means.piece(&tone).unwrap();
        means.piece(&silence[..silence.len() / 2]).unwrap();
        let f = means.result().unwrap().unwrap();
        assert!((f.centroid - 441.221 * 2.0 / 3.0).abs() < 1.0, "{f:?}");
        assert!((f.bpm - 112.347).abs() < 0.01, "{f:?}");
    }
}
