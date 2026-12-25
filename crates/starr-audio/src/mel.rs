//! The mel scale as librosa has it by default: Slaney's, from 0 Hz to half the
//! sample rate, every band with the same area.

// Counts and indexes far below where a float loses whole numbers.
#![allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]

pub(crate) fn hann(size: usize) -> Vec<f32> {
    (0..size)
        .map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / size as f64).cos()) as f32)
        .collect()
}

/// One triangle; the weights start at bin `first`.
pub(crate) struct Band {
    first: usize,
    weights: Vec<f32>,
}

impl Band {
    pub fn power(&self, power: &[f32]) -> f32 {
        self.weights
            .iter()
            .zip(&power[self.first..])
            .map(|(weight, power)| weight * power)
            .sum()
    }
}

/// `count` bands over the spectrum of a `window` of samples at `rate`.
pub(crate) fn bands(rate: u32, window: usize, count: usize) -> Vec<Band> {
    // Even steps up to 1000 Hz, then even ratios.
    const HZ_PER_MEL: f64 = 200.0 / 3.0;
    const LOG_FROM: f64 = 1000.0 / HZ_PER_MEL;
    let bins = window / 2 + 1;
    let bin_hz = |bin: usize| bin as f64 * f64::from(rate) / window as f64;
    let log_step = 6.4_f64.ln() / 27.0;
    let highest = LOG_FROM + (f64::from(rate) / 2.0 / 1000.0).ln() / log_step;
    let edge = |i: usize| {
        let mel = highest * i as f64 / (count + 1) as f64;
        if mel < LOG_FROM {
            mel * HZ_PER_MEL
        } else {
            1000.0 * (log_step * (mel - LOG_FROM)).exp()
        }
    };
    (0..count)
        .map(|band| {
            let (low, centre, high) = (edge(band), edge(band + 1), edge(band + 2));
            let weight = |bin: usize| {
                let hz = bin_hz(bin);
                let slope = ((hz - low) / (centre - low)).min((high - hz) / (high - centre));
                (slope.max(0.0) * 2.0 / (high - low)) as f32
            };
            let first = (0..bins).find(|&bin| bin_hz(bin) > low).unwrap_or(bins);
            Band {
                first,
                weights: (first..bins)
                    .take_while(|&bin| bin_hz(bin) < high)
                    .map(weight)
                    .collect(),
            }
        })
        .collect()
}
