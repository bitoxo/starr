//! The parts of a track the sound model hears: three of ten seconds, around
//! 1/6, 3/6 and 5/6 of it.
//!
//! Three such excerpts are what the model was compared with; more hardly
//! changed the results. Where they lie is only clear at the end of the
//! stream, so candidates are kept on the way: one every five seconds, and
//! whenever that becomes more than [`MOST`], only every second one from then
//! on. From 40 seconds on, an excerpt is therefore at most 2.5 seconds away from
//! its place in a track of up to four minutes, and at most a 48th of the length
//! in a longer one. In a shorter track the last one can be further off, for it
//! has to fit, and there may be fewer than three.

use crate::Error;
use crate::resample::Resampler;

/// Samples of an excerpt.
const LENGTH: usize = 10 * crate::musicnn::RATE as usize;
/// Samples from one possible beginning to the next.
const STEP: usize = LENGTH / 2;
/// Candidates in memory: 31 MB.
const MOST: usize = 48;
/// Mean square of what counts as silence, -70 dB: where EBU R128 draws the
/// line.
const SILENCE: f64 = 1e-7;

pub(crate) struct Excerpts {
    resampler: Resampler,
    /// Everything from the beginning of candidate number `next`.
    waiting: Vec<f32>,
    next: usize,
    /// Only numbers divisible by this are kept.
    every: usize,
    /// The number of each and its samples.
    kept: Vec<(usize, Vec<f32>)>,
}

impl Excerpts {
    /// For mono audio at the rate `from`.
    pub fn new(from: u32) -> Result<Self, Error> {
        Ok(Self {
            resampler: Resampler::new(from, crate::musicnn::RATE)?,
            waiting: Vec::new(),
            next: 0,
            every: 1,
            kept: Vec::new(),
        })
    }

    pub fn push(&mut self, mono: &[f32]) -> Result<(), Error> {
        self.resampler.push(mono, &mut self.waiting)?;
        self.keep_full();
        Ok(())
    }

    fn keep_full(&mut self) {
        while self.waiting.len() >= LENGTH {
            let candidate = &self.waiting[..LENGTH];
            if self.next.is_multiple_of(self.every) && audible(candidate) {
                self.kept.push((self.next, candidate.to_vec()));
            }
            while self.kept.len() > MOST {
                self.every *= 2;
                let every = self.every;
                self.kept.retain(|(number, _)| number.is_multiple_of(every));
            }
            self.waiting.drain(..STEP);
            self.next += 1;
        }
    }

    /// The excerpts in the order of the track, none twice and none silent. A
    /// track of less than ten seconds is one excerpt of its own length, or
    /// none if it is shorter than `shortest` samples.
    pub fn finish(mut self, shortest: usize) -> Result<Vec<Vec<f32>>, Error> {
        self.resampler.finish(&mut self.waiting)?;
        self.keep_full();
        if self.kept.is_empty() {
            let rest = self.waiting;
            let usable = rest.len() >= shortest && audible(&rest);
            return Ok(if usable { vec![rest] } else { Vec::new() });
        }
        let length = self.next * STEP + self.waiting.len();
        let mut chosen: Vec<usize> = [1, 3, 5]
            .into_iter()
            .filter_map(|sixths| {
                let place = (length * sixths / 6).saturating_sub(LENGTH / 2);
                let distance = |at: &usize| (self.kept[*at].0 * STEP).abs_diff(place);
                (0..self.kept.len()).min_by_key(distance)
            })
            .collect();
        chosen.dedup();
        let excerpt = |at: usize| std::mem::take(&mut self.kept[at].1);
        Ok(chosen.into_iter().map(excerpt).collect())
    }
}

fn audible(samples: &[f32]) -> bool {
    let energy: f64 = samples.iter().map(|v| f64::from(*v).powi(2)).sum();
    #[allow(clippy::cast_precision_loss)] // at most 160,000
    let samples = samples.len() as f64;
    energy >= SILENCE * samples
}

#[cfg(test)]
// Seconds of test tracks, small whole numbers.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
mod tests {
    use super::*;

    const RATE: usize = crate::musicnn::RATE as usize;

    /// Where the excerpts of a track begin, in seconds, and how long they
    /// are. The track says in every sample which second it is; `silent` ones
    /// are zero.
    fn excerpts(seconds: f64, silent: impl Fn(usize) -> bool) -> Vec<(usize, f64)> {
        let mut excerpts = Excerpts::new(crate::musicnn::RATE).unwrap();
        let samples = (seconds * RATE as f64) as usize;
        let mut sent = 0;
        while sent < samples {
            // As uneven as packets are.
            let end = (sent + 4_321).min(samples);
            let packet: Vec<f32> = (sent..end)
                .map(|i| i / RATE)
                .map(|second| {
                    if silent(second) {
                        0.0
                    } else {
                        1.0 + second as f32
                    }
                })
                .collect();
            excerpts.push(&packet).unwrap();
            assert!(excerpts.kept.len() <= MOST);
            assert!(excerpts.waiting.len() < LENGTH);
            sent = end;
        }
        let found = excerpts.finish(3 * RATE).unwrap();
        let found = found.iter().map(|samples| {
            let first = samples.iter().position(|v| *v != 0.0).unwrap();
            let start = samples[first] as usize - 1 - first / RATE;
            (start, samples.len() as f64 / RATE as f64)
        });
        found.collect()
    }

    fn starts(seconds: f64, silent: impl Fn(usize) -> bool) -> Vec<usize> {
        let found = excerpts(seconds, silent).into_iter();
        found.map(|(start, _)| start).collect()
    }

    #[test]
    fn three_lie_around_a_sixth_a_half_and_five_sixths() {
        // The exact places: 35, 115, 195.
        assert_eq!(starts(240.0, |_| false), [35, 115, 195]);
        // 28, 94, 161.
        assert_eq!(starts(200.0, |_| false), [30, 95, 160]);
        for seconds in [40.0, 77.0, 245.0, 260.0, 600.0, 2_700.0, 28_800.0] {
            let found = excerpts(seconds, |_| false);
            assert_eq!(found.len(), 3, "{seconds}: {found:?}");
            for ((start, length), sixths) in found.into_iter().zip([1.0, 3.0, 5.0]) {
                let place = seconds * sixths / 6.0 - 5.0;
                let away = (start as f64 - place).abs();
                assert!(away <= f64::max(2.5, seconds / 48.0), "{seconds}: {start}");
                assert!((length - 10.0).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn a_short_track_has_fewer_and_a_very_short_one_none() {
        // The exact places: 1.6, 14.9, 28.1.
        assert_eq!(starts(39.7, |_| false), [0, 15, 25]);
        assert_eq!(starts(15.0, |_| false), [0, 5]);
        assert_eq!(excerpts(10.0, |_| false), [(0, 10.0)]);
        assert_eq!(excerpts(9.0, |_| false), [(0, 9.0)]);
        assert_eq!(excerpts(3.0, |_| false), [(0, 3.0)]);
        assert_eq!(excerpts(2.9, |_| false), [] as [(usize, f64); 0]);
        assert_eq!(excerpts(0.0, |_| false), [] as [(usize, f64); 0]);
    }

    /// Four minutes, ten of nothing, and a hidden track of two.
    #[test]
    fn silence_is_passed_over() {
        assert_eq!(starts(120.0, |_| true), [] as [usize; 0]);
        assert_eq!(starts(5.0, |_| true), [] as [usize; 0]);
        let hidden = starts(960.0, |second| (240..840).contains(&second));
        // The exact places are 155, 475 and 795.
        assert_eq!(hidden, [150, 230, 840]);
        // Sound at the very end only.
        assert_eq!(excerpts(14.0, |second| second < 10), [(5, 9.0)]);
    }
}
