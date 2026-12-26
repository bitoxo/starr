//! The sound model's answer for a track, as it is passed on and stored.

use serde::{Deserialize, Serialize};
use tract_onnx::prelude::f16;

/// Values of the parts, in the order of [`SoundVector`].
pub(crate) const SIZES: [usize; 4] = [200, 50, 50, 1506];

/// How a track sounds to the model ([`crate::MODEL`]): means over all it
/// heard of the track, as 16-bit floats (IEEE 754 binary16), here by their
/// bits. Always complete and finite, also when read from JSON.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Parts")]
pub struct SoundVector {
    /// The layer before the tags: 200 values, for genre and occasions,
    /// and for the order of mixes.
    vector: Vec<u16>,
    /// One value per tag of `MSD_LABELS` in the model's `configuration.py`,
    /// before the sigmoid.
    logits: Vec<u16>,
    /// The same tags after it, 0 to 1. The mean of these does not follow from
    /// the mean of the others.
    probabilities: Vec<u16>,
    /// All channels over time, 753 maxima and 753 means, for the same artist.
    pooled: Vec<u16>,
}

/// As a process claims it to be.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Parts {
    vector: Vec<u16>,
    logits: Vec<u16>,
    probabilities: Vec<u16>,
    pooled: Vec<u16>,
}

impl TryFrom<Parts> for SoundVector {
    type Error = &'static str;

    fn try_from(parts: Parts) -> Result<Self, Self::Error> {
        let parts = [
            parts.vector,
            parts.logits,
            parts.probabilities,
            parts.pooled,
        ];
        Self::new(parts).ok_or("not a sound vector")
    }
}

impl SoundVector {
    fn new(parts: [Vec<u16>; 4]) -> Option<Self> {
        let complete = parts.iter().map(Vec::len).eq(SIZES);
        let finite = |bits: &u16| f16::from_bits(*bits).is_finite();
        if !complete || !parts.iter().flatten().all(finite) {
            return None;
        }
        let [vector, logits, probabilities, pooled] = parts;
        Some(Self {
            vector,
            logits,
            probabilities,
            pooled,
        })
    }

    /// From values in the order of [`SIZES`]; `None` if one of them does not
    /// fit into 16 bits.
    pub(crate) fn from_values(parts: [Vec<f64>; 4]) -> Option<Self> {
        let halves = |values: Vec<f64>| -> Vec<u16> {
            let bits = values.into_iter().map(|v| f16::from_f64(v).to_bits());
            bits.collect()
        };
        Self::new(parts.map(halves))
    }

    /// To be stored: two bytes per value, the lower one first.
    #[must_use]
    pub fn vector(&self) -> Vec<u8> {
        bytes(&self.vector)
    }

    #[must_use]
    pub fn logits(&self) -> Vec<u8> {
        bytes(&self.logits)
    }

    #[must_use]
    pub fn probabilities(&self) -> Vec<u8> {
        bytes(&self.probabilities)
    }

    #[must_use]
    pub fn pooled(&self) -> Vec<u8> {
        bytes(&self.pooled)
    }
}

/// Not 1,806 numbers.
impl std::fmt::Debug for SoundVector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SoundVector(..)")
    }
}

/// The values [`SoundVector::vector`] stored; `None` if these are not the
/// bytes of a complete and finite one.
#[must_use]
pub fn read_vector(stored: &[u8]) -> Option<Vec<f32>> {
    read(stored, SIZES[0])
}

/// The same for [`SoundVector::probabilities`], each from 0 to 1.
pub(crate) fn read_probabilities(stored: &[u8]) -> Option<Vec<f32>> {
    let values = read(stored, SIZES[2])?;
    let possible = values.iter().all(|value| (0.0..=1.0).contains(value));
    possible.then_some(values)
}

fn read(stored: &[u8], size: usize) -> Option<Vec<f32>> {
    let (values, rest) = stored.as_chunks::<2>();
    let values: Vec<f32> = values
        .iter()
        .map(|bits| f16::from_le_bytes(*bits).to_f32())
        .collect();
    let complete = values.len() == size && rest.is_empty();
    (complete && values.iter().all(|v| v.is_finite())).then_some(values)
}

fn bytes(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|bits| bits.to_le_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn halves(bytes: &[u8]) -> Vec<f32> {
        let (pairs, _) = bytes.as_chunks::<2>();
        pairs
            .iter()
            .map(|b| f16::from_le_bytes(*b).to_f32())
            .collect()
    }

    fn values() -> [Vec<f64>; 4] {
        SIZES.map(|size| {
            let numbers = (0_u32..).map(|i| f64::from(i).sin() * 7.0);
            numbers.take(size).collect()
        })
    }

    #[test]
    fn bytes_are_little_endian_halves() {
        let mut parts = values();
        parts[1] = vec![1.0; 50];
        let found = SoundVector::from_values(parts.clone()).unwrap();
        assert_eq!(found.logits()[..4], [0x00, 0x3c, 0x00, 0x3c]);
        for (bytes, values) in [
            (found.vector(), &parts[0]),
            (found.probabilities(), &parts[2]),
            (found.pooled(), &parts[3]),
        ] {
            assert_eq!(bytes.len(), values.len() * 2);
            for (half, value) in halves(&bytes).into_iter().zip(values) {
                assert!((f64::from(half) - value).abs() <= value.abs() / 2048.0);
            }
        }
    }

    #[test]
    fn a_stored_vector_can_be_read_unless_it_is_damaged() {
        let parts = values();
        let mut stored = SoundVector::from_values(parts.clone()).unwrap().vector();
        let read = read_vector(&stored).unwrap();
        assert_eq!(read.len(), parts[0].len());
        for (read, value) in read.into_iter().zip(&parts[0]) {
            assert!((f64::from(read) - value).abs() <= value.abs() / 2048.0);
        }
        assert_eq!(read_vector(&[]), None);
        assert_eq!(read_vector(&stored[..398]), None);
        assert_eq!(read_vector(&stored[..399]), None);
        // Not a number.
        stored[8..10].copy_from_slice(&[0x00, 0x7e]);
        assert_eq!(read_vector(&stored), None);
    }

    #[test]
    fn what_does_not_fit_is_no_vector() {
        for spoilt in [f64::NAN, f64::INFINITY, 70_000.0] {
            let mut parts = values();
            parts[3][1505] = spoilt;
            assert_eq!(SoundVector::from_values(parts), None, "{spoilt}");
        }
    }

    /// The parent believes nothing the child says.
    #[test]
    fn only_a_complete_and_finite_vector_can_be_read() {
        let good = SoundVector::from_values(values()).unwrap();
        let json = serde_json::to_value(&good).unwrap();
        let read = |json: &serde_json::Value| serde_json::from_value::<SoundVector>(json.clone());
        assert_eq!(read(&json).unwrap(), good);
        let spoil = |how: &dyn Fn(&mut serde_json::Value)| {
            let mut json = json.clone();
            how(&mut json);
            assert!(read(&json).is_err(), "{json}");
        };
        // Not a number, by its bits.
        spoil(&|json| json["vector"][7] = 0x7e00.into());
        spoil(&|json| json["vector"][7] = 65_536.into());
        spoil(&|json| json["vector"][7] = (-1).into());
        spoil(&|json| json["vector"][7] = 0.5.into());
        spoil(&|json| json["logits"].as_array_mut().unwrap().push(0.into()));
        spoil(&|json| drop(json["pooled"].as_array_mut().unwrap().pop()));
        spoil(&|json| json["more"] = 1.into());
        spoil(&|json| drop(json.as_object_mut().unwrap().remove("probabilities")));
    }

    /// Even the longest numbers leave room below what the parent reads.
    #[test]
    fn the_json_is_small() {
        // The largest finite one but for its sign.
        let longest = SoundVector::new(SIZES.map(|size| vec![0xfbff; size])).unwrap();
        assert!(serde_json::to_string(&longest).unwrap().len() < 11_000);
    }
}
