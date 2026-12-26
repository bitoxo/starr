//! What `MusiCNN` hears in a track: a neural network trained to tag music
//! (`MSD_musicnn` by Jordi Pons, Music Technology Group, Universitat Pompeu
//! Fabra). `../model/README.md` says where the file comes from.
//!
//! The network looks at patches of three seconds. A track's values are the
//! means over the patches of its excerpts.

use std::sync::{Arc, OnceLock};

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use tract_onnx::prelude::*;

use crate::Error;
use crate::mel::{Band, bands, hann};
use crate::sound_vector::{SIZES, SoundVector};

pub(crate) const RATE: u32 = 16_000;
const WINDOW: usize = 512;
const HOP: usize = 256;
const BANDS: usize = 96;
/// Frames of a patch.
const FRAMES: usize = 187;
/// The shortest input with one patch: frames are centred on every 256th
/// sample, the first one included.
pub(crate) const SHORTEST: usize = (FRAMES - 1) * HOP;

pub(crate) const FILE: &[u8] = include_bytes!("../model/msd_musicnn.onnx");

type Network = Arc<TypedRunnableModel>;

/// Made once per process, when the first track needs it.
fn network() -> Result<&'static Network, Error> {
    static NETWORK: OnceLock<Result<Network, String>> = OnceLock::new();
    let load = || {
        tract_onnx::onnx()
            .model_for_read(&mut &*FILE)?
            .into_optimized()?
            .into_runnable()
    };
    NETWORK
        .get_or_init(|| load().map_err(|error| format!("{error:#}")))
        .as_ref()
        .map_err(|error| failed(&error))
}

pub(crate) fn failed(error: &impl std::fmt::Display) -> Error {
    Error::Measure(format!("sound model: {error}"))
}

/// The means over all patches of the excerpts; `None` if there is no patch.
pub(crate) fn listen(excerpts: &[Vec<f32>]) -> Result<Option<SoundVector>, Error> {
    let front = FrontEnd::new();
    let mut sums = SIZES.map(|size| vec![0.0; size]);
    let mut patches = 0.0;
    for excerpt in excerpts {
        for patch in front.patches(excerpt)? {
            let [vector, logits, pooled] = run(&patch)?;
            let probabilities = logits.iter().map(|v| 1.0 / (1.0 + (-v).exp())).collect();
            let values = [vector, logits, probabilities, pooled];
            for (sum, value) in sums.iter_mut().flatten().zip(values.iter().flatten()) {
                *sum += f64::from(*value);
            }
            patches += 1.0;
        }
    }
    if patches == 0.0 {
        return Ok(None);
    }
    for sum in sums.iter_mut().flatten() {
        *sum /= patches;
    }
    in_16_bits(sums).map(Some)
}

fn in_16_bits(values: [Vec<f64>; 4]) -> Result<SoundVector, Error> {
    SoundVector::from_values(values).ok_or_else(|| failed(&"an answer that is no number"))
}

/// The 200 values, the 50 tags and the pooled layer of one patch.
fn run(patch: &[f32]) -> Result<[Vec<f32>; 3], Error> {
    let network = network()?;
    let outputs = || {
        let input = Tensor::from_shape(&[1, FRAMES, BANDS], patch)?;
        let outputs = network.run(tvec!(input.into()))?;
        let values = |output: &TValue| -> TractResult<Vec<f32>> {
            Ok(output.try_as_plain_ram()?.as_slice()?.to_vec())
        };
        outputs.iter().map(values).collect::<TractResult<Vec<_>>>()
    };
    let outputs = outputs().map_err(|error| failed(&format!("{error:#}")))?;
    let sizes = [SIZES[0], SIZES[1], SIZES[3]];
    match <[Vec<f32>; 3]>::try_from(outputs) {
        Ok(outputs) if outputs.iter().map(Vec::len).eq(sizes) => Ok(outputs),
        _ => Err(failed(&"unexpected outputs")),
    }
}

/// Logarithms of 96 mel bands, 62.5 frames a second.
struct FrontEnd {
    window: Vec<f32>,
    mel: Vec<Band>,
    fft: Arc<dyn RealToComplex<f32>>,
}

impl FrontEnd {
    fn new() -> Self {
        Self {
            window: hann(WINDOW),
            mel: bands(RATE, WINDOW, BANDS),
            fft: RealFftPlanner::new().plan_fft_forward(WINDOW),
        }
    }

    /// Whole patches one after the other, frame by frame; what is left at the
    /// end is not heard.
    fn patches(&self, samples: &[f32]) -> Result<Vec<Vec<f32>>, Error> {
        let frames = 1 + samples.len() / HOP;
        (0..frames / FRAMES)
            .map(|patch| self.patch(samples, patch * FRAMES))
            .collect()
    }

    fn patch(&self, samples: &[f32], first: usize) -> Result<Vec<f32>, Error> {
        let mut input = self.fft.make_input_vec();
        let mut bins = self.fft.make_output_vec();
        let mut scratch = self.fft.make_scratch_vec();
        let mut patch = Vec::with_capacity(FRAMES * BANDS);
        for frame in first..first + FRAMES {
            // Centred, with silence around the excerpt.
            for (i, (value, window)) in input.iter_mut().zip(&self.window).enumerate() {
                let sample = (frame * HOP + i)
                    .checked_sub(WINDOW / 2)
                    .and_then(|at| samples.get(at));
                *value = sample.copied().unwrap_or(0.0) * window;
            }
            self.fft
                .process_with_scratch(&mut input, &mut bins, &mut scratch)
                .map_err(|error| failed(&error))?;
            let power: Vec<f32> = bins.iter().map(Complex::norm_sqr).collect();
            let level = |band: &Band| (10_000.0 * band.power(&power) + 1.0).log10();
            patch.extend(self.mel.iter().map(level));
        }
        Ok(patch)
    }
}

#[cfg(test)]
// Generated signals: the numbers are small.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;

    // From the original code and checkpoint: ../model/reference.py, which
    // also defines the signals and patches below.
    const FRONT: &[u8] = include_bytes!("../tests/fixtures/musicnn/front.f32");
    const MODEL: &[u8] = include_bytes!("../tests/fixtures/musicnn/model.f32");
    const WHOLE: &[u8] = include_bytes!("../tests/fixtures/musicnn/whole.f32");

    /// The values of each of the three signals or patches.
    fn reference(bytes: &[u8]) -> Vec<Vec<f32>> {
        let (values, _) = bytes.as_chunks::<4>();
        let values: Vec<f32> = values.iter().map(|b| f32::from_le_bytes(*b)).collect();
        values
            .chunks(values.len() / 3)
            .map(<[f32]>::to_vec)
            .collect()
    }

    /// Lehmer's generator, -1 to 1.
    fn noise(count: usize) -> Vec<f64> {
        let mut state = 1_u64;
        (0..count)
            .map(|_| {
                state = state * 48_271 % 2_147_483_647;
                state as f64 / 2_147_483_647.0 * 2.0 - 1.0
            })
            .collect()
    }

    /// A chord with a click twice a second, swelling noise and a quiet
    /// rising tone, three seconds each.
    fn signals() -> [Vec<f32>; 3] {
        let noise = noise(48_000);
        let signal = |of: &dyn Fn(usize, f64) -> f64| -> Vec<f32> {
            let samples = (0..48_000).map(|i| of(i, i as f64 / 16_000.0) as f32);
            samples.collect()
        };
        [
            signal(&|i, t| {
                let beat = (i % 8_000) as f64 / 16_000.0;
                let chord: f64 = [220.0, 277.18, 329.63]
                    .iter()
                    .map(|hz| (TAU * hz * t).sin())
                    .sum();
                0.15 * chord + 0.5 * (-beat * 160.0).exp() * (TAU * 1000.0 * beat).sin()
            }),
            signal(&|i, t| 0.4 * noise[i] * (0.5 + 0.5 * (TAU * 2.0 * t).sin())),
            signal(&|_, t| 0.02 * (TAU * (50.0 * t + 7800.0 / 6.0 * t * t)).sin()),
        ]
    }

    /// In the range of a real one, 0 to 5, and different for each number.
    fn patch(number: usize) -> Vec<f32> {
        let noise = noise(FRAMES * BANDS);
        let value = |i: usize| {
            let (frame, band) = ((i / BANDS) as f64, (i % BANDS) as f64);
            let wave = (TAU * frame / (12 + 9 * number) as f64).sin()
                * (TAU * band / (17 + 16 * number) as f64).cos();
            let fall = 3.0 - 2.0 * band / BANDS as f64;
            (fall + wave + 0.6 * noise[i]).max(0.0) as f32
        };
        (0..FRAMES * BANDS).map(value).collect()
    }

    /// The largest difference.
    fn furthest(found: &[f32], expected: &[f32]) -> f32 {
        assert_eq!(found.len(), expected.len());
        let pairs = found.iter().zip(expected);
        pairs.fold(0.0, |most, (a, b)| f32::max(most, (a - b).abs()))
    }

    /// The original keeps the power of a band in 16 bits before it takes the
    /// logarithm, which moves it by up to 0.0002; this one does not.
    #[test]
    fn the_front_end_hears_what_the_original_does() {
        for (signal, expected) in signals().iter().zip(reference(FRONT)) {
            let patches = FrontEnd::new().patches(signal).unwrap();
            assert_eq!(patches.len(), 1);
            let frames = patches[0].chunks(BANDS).step_by(11);
            let found: Vec<f32> = frames.flatten().copied().collect();
            let away = furthest(&found, &expected);
            assert!(away < 4e-4, "{away}");
        }
    }

    /// The network alone, on the same input as the original: only rounding
    /// differs, by some units in the last of 24 bits per layer.
    #[test]
    fn the_network_says_what_the_original_does() {
        for (number, expected) in reference(MODEL).iter().enumerate() {
            let found = run(&patch(number)).unwrap();
            let parts = [&expected[..200], &expected[200..250], &expected[250..]];
            for (found, expected) in found.iter().zip(parts) {
                let away = furthest(found, expected);
                assert!(away < 5e-4, "{away}");
            }
        }
    }

    /// Both together: the 16 bits of the original's front end go through the
    /// network. With them the same input is within 0.0002 everywhere, so the
    /// tolerances are about three times what they alone make: 0.0003 in the
    /// vector and the tags, 0.011 in the pooled layer with values up to 65.
    #[test]
    fn a_signal_sounds_like_it_does_to_the_original() {
        for (signal, expected) in signals().iter().zip(reference(WHOLE)) {
            let found = run(&FrontEnd::new().patches(signal).unwrap()[0]).unwrap();
            let (tags, pooled) = expected.split_at(250);
            let away = furthest(&found[..2].concat(), tags);
            assert!(away < 1e-3, "{away}");
            let away = furthest(&found[2], pooled);
            assert!(away < 0.03, "{away}");
        }
    }

    /// Two excerpts of three patches and one of a single patch count by
    /// patches.
    #[test]
    fn a_track_is_the_mean_of_its_patches() {
        let [chord, noise, _] = signals();
        let nine = chord.repeat(3);
        assert!(listen(&[]).unwrap().is_none());
        assert!(listen(&[chord[..SHORTEST - 1].to_vec()]).unwrap().is_none());
        let found = listen(&[nine.clone(), noise.clone()]).unwrap().unwrap();
        let front = FrontEnd::new();
        let mut patches = front.patches(&nine).unwrap();
        assert_eq!(patches.len(), 3);
        patches.extend(front.patches(&noise).unwrap());
        let heard: Vec<_> = patches.iter().map(|patch| run(patch).unwrap()).collect();
        let sigmoid = |v: f64| 1.0 / (1.0 + (-v).exp());
        let mean = |part: usize, of: &dyn Fn(f64) -> f64| -> Vec<f32> {
            let value = |i| heard.iter().map(|p| of(f64::from(p[part][i]))).sum::<f64>() / 4.0;
            (0..heard[0][part].len()).map(|i| value(i) as f32).collect()
        };
        let same = |v: f64| v;
        for (found, expected) in [
            (found.vector(), mean(0, &same)),
            (found.logits(), mean(1, &same)),
            (found.probabilities(), mean(1, &sigmoid)),
            (found.pooled(), mean(2, &same)),
        ] {
            let (pairs, _) = found.as_chunks::<2>();
            assert_eq!(pairs.len(), expected.len());
            for (bits, expected) in pairs.iter().zip(expected) {
                // 16 bits keep eleven of a number.
                let away = (f16::from_le_bytes(*bits).to_f32() - expected).abs();
                assert!(
                    away <= expected.abs() / 1024.0 + 1e-6,
                    "{away} of {expected}"
                );
            }
        }
    }

    /// Never "nothing to hear": that would be final.
    #[test]
    fn an_answer_that_is_no_number_is_an_error() {
        let answer = |value| SIZES.map(|size| vec![value; size]);
        assert!(in_16_bits(answer(1.0)).is_ok());
        for value in [f64::NAN, f64::INFINITY, 1e6] {
            assert!(matches!(in_16_bits(answer(value)), Err(Error::Measure(_))));
        }
    }
}
