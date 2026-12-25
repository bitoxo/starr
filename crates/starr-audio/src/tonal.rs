//! Tempo and key: measured per piece by `stratum-dsp`, then put to the vote.

use serde::{Deserialize, Serialize};
use stratum_dsp::{AnalysisConfig, analyze_audio};

use crate::{Error, Measure};

/// The rate `stratum-dsp` is tuned at.
pub(crate) const RATE: u32 = 44_100;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tempo {
    /// Beats per minute. Half or double the tempo a listener would tap is a
    /// common mistake.
    pub bpm: f32,
    /// 0 to 1: how steady the beat is, and in how much of the track.
    pub confidence: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Key {
    /// Semitones above C: 0 is C, 9 is A.
    pub tonic: u8,
    pub mode: KeyMode,
    /// 0 to 1: how sure the key is, and in how much of the track.
    pub confidence: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyMode {
    Major,
    Minor,
}

/// Above any tempo `stratum-dsp` reports.
const TEMPO_BINS: usize = 400;

/// One vote per piece, weighted by its length and how sure it is. Two tables
/// of fixed size, whatever the length of the track.
pub(crate) struct Votes {
    seconds: f32,
    /// Per whole BPM: weight, and weight times BPM.
    tempo: [(f32, f32); TEMPO_BINS],
    /// Major keys from C, then minor keys from C.
    key: [f32; 24],
}

impl Default for Votes {
    fn default() -> Self {
        Self {
            seconds: 0.0,
            tempo: [(0.0, 0.0); TEMPO_BINS],
            key: [0.0; 24],
        }
    }
}

impl Measure for Votes {
    fn piece(&mut self, samples: &[f32]) -> Result<(), Error> {
        #[allow(clippy::cast_precision_loss)] // a piece is short
        let seconds = samples.len() as f32 / RATE as f32;
        self.seconds += seconds;
        // The samples are finite and the configuration is the default, so an
        // error only means that nothing is left without the silence.
        let Ok(found) = analyze_audio(samples, RATE, &AnalysisConfig::default()) else {
            return Ok(());
        };
        // Not `bpm_confidence`: that is the lead over the next candidate, and
        // zero for a plain 128 BPM click. The grid's stability is zero for
        // noise and held tones and close to one where there is a beat.
        self.vote_tempo(found.bpm, found.grid_stability * seconds);
        if let Some(key) = found.key {
            self.vote_key(key, found.key_confidence * seconds);
        }
        Ok(())
    }
}

impl Votes {
    fn vote_tempo(&mut self, bpm: f32, weight: f32) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let bin = bpm.round().max(0.0) as usize;
        if bin > 0
            && let Some(votes) = self.tempo.get_mut(bin)
        {
            votes.0 += weight;
            votes.1 += weight * bpm;
        }
    }

    fn vote_key(&mut self, key: stratum_dsp::Key, weight: f32) {
        let index = match key {
            stratum_dsp::Key::Major(tonic) => tonic,
            stratum_dsp::Key::Minor(tonic) => tonic + 12,
        };
        if let Some(votes) = self.key.get_mut(index as usize) {
            *votes += weight;
        }
    }

    pub fn result(&self) -> (Option<Tempo>, Option<Key>) {
        // Three bins together, so 119.6 and 120.4 are the same tempo.
        let tempo = self
            .tempo
            .windows(3)
            .map(|near| {
                near.iter()
                    .fold((0.0, 0.0), |sum, bin| (sum.0 + bin.0, sum.1 + bin.1))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .filter(|votes| votes.0 > 0.0)
            .map(|(weight, sum)| Tempo {
                bpm: sum / weight,
                confidence: weight / self.seconds,
            });
        let key = (0_u8..)
            .zip(self.key)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|&(_, weight)| weight > 0.0)
            .map(|(index, weight)| Key {
                tonic: index % 12,
                mode: if index < 12 {
                    KeyMode::Major
                } else {
                    KeyMode::Minor
                },
                confidence: weight / self.seconds,
            });
        (tempo, key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn most_pieces_win_not_the_mean() {
        let mut votes = Votes {
            seconds: 4.0,
            ..Votes::default()
        };
        for bpm in [119.6, 120.4, 60.0, 180.0] {
            votes.vote_tempo(bpm, 0.5);
        }
        votes.vote_key(stratum_dsp::Key::Minor(9), 0.5);
        votes.vote_key(stratum_dsp::Key::Major(0), 0.3);
        votes.vote_key(stratum_dsp::Key::Minor(9), 0.5);
        let (tempo, key) = votes.result();
        let tempo = tempo.unwrap();
        assert!((tempo.bpm - 120.0).abs() < 0.01, "{tempo:?}");
        assert!((tempo.confidence - 0.25).abs() < 1e-6, "{tempo:?}");
        let key = key.unwrap();
        assert_eq!((key.tonic, key.mode), (9, KeyMode::Minor));
        assert!((key.confidence - 0.25).abs() < 1e-6, "{key:?}");
    }

    #[test]
    fn no_vote_is_no_answer() {
        assert_eq!(Votes::default().result(), (None, None));
    }
}
