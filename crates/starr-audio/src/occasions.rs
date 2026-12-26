//! How well a track goes with an occasion, by what the sound model hears in it.
//!
//! Wind down and party are directions in the space of [`SoundVector::vector`]:
//! the model's last layer has one row of 200 weights per tag, and a vector
//! that points the way of a row is one the model would tag so. Sport is read
//! from the tags' probabilities. Which tags and which form was chosen by how
//! well each finds music people tagged so.
//!
//! [`SoundVector::vector`]: crate::SoundVector::vector

use tract_onnx::prelude::Framework;

use crate::Error;
use crate::musicnn::{FILE, failed};
use crate::sound_vector::{SIZES, read_probabilities, read_vector};

/// The model's tags in its order: `MSD_LABELS` in `musicnn/configuration.py`
/// of the original, at the commit `../model/README.md` names.
#[rustfmt::skip]
const TAGS: [&str; SIZES[1]] = [
    "rock", "pop", "alternative", "indie", "electronic",
    "female vocalists", "dance", "00s", "alternative rock", "jazz",
    "beautiful", "metal", "chillout", "male vocalists", "classic rock",
    "soul", "indie rock", "Mellow", "electronica", "80s",
    "folk", "90s", "chill", "instrumental", "punk",
    "oldies", "blues", "hard rock", "ambient", "acoustic",
    "experimental", "female vocalist", "guitar", "Hip-Hop", "70s",
    "party", "country", "easy listening", "sexy", "catchy",
    "funk", "electro", "heavy metal", "Progressive rock", "60s",
    "rnb", "indie pop", "sad", "House", "happy",
];

/// What speaks for an occasion and what against it, all of [`TAGS`].
struct Tags {
    plus: &'static [&'static str],
    minus: &'static [&'static str],
}

impl Tags {
    /// The mean of the tags for it, by their number, less that of those
    /// against it.
    fn weigh(&self, value: impl Fn(usize) -> f64) -> f64 {
        let mean = |names: &[&str]| {
            let numbers = (0..TAGS.len()).filter(|tag| names.contains(&TAGS[*tag]));
            #[allow(clippy::cast_precision_loss)] // a few names
            let count = names.len() as f64;
            numbers.map(&value).sum::<f64>() / count
        };
        mean(self.plus) - mean(self.minus)
    }
}

const WIND_DOWN: Tags = Tags {
    plus: &[
        "Mellow",
        "chillout",
        "chill",
        "ambient",
        "acoustic",
        "easy listening",
        "beautiful",
    ],
    minus: &["dance", "party", "metal", "hard rock", "punk", "electro"],
};

const PARTY: Tags = Tags {
    plus: &["party", "dance", "House", "funk", "catchy", "happy"],
    minus: &["ambient", "acoustic", "Mellow", "sad", "experimental"],
};

const SPORT: Tags = Tags {
    plus: &[
        "electro",
        "dance",
        "hard rock",
        "metal",
        "punk",
        "alternative rock",
    ],
    minus: &[
        "Mellow",
        "chillout",
        "ambient",
        "acoustic",
        "sad",
        "easy listening",
    ],
};

/// The last layer's weights in the model's file: a row per tag.
const WEIGHTS: &str = "denses.1.weight";

/// How well a track goes with each occasion. Finite; comparable only between
/// tracks, for one occasion and one [`crate::MODEL`] and
/// [`crate::MODEL_VERSION`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OccasionScores {
    pub wind_down: f32,
    pub party: f32,
    pub sport: f32,
}

/// Scores tracks. Made once for many: that reads the model's file.
#[derive(Clone)]
pub struct OccasionScorer {
    wind_down: Vec<f64>,
    party: Vec<f64>,
}

/// Not 400 numbers.
impl std::fmt::Debug for OccasionScorer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OccasionScorer(..)")
    }
}

impl OccasionScorer {
    pub fn new() -> Result<Self, Error> {
        Self::from_weights(&weights()?)
    }

    fn from_weights(rows: &[Vec<f64>]) -> Result<Self, Error> {
        let rows: Option<Vec<Vec<f64>>> = rows.iter().map(|row| unit(row)).collect();
        let rows = rows.ok_or_else(|| failed(&"a tag without weights"))?;
        // u · mean(plus) - u · mean(minus) is one product with the difference.
        let direction = |tags: &Tags| -> Vec<f64> {
            let along = |axis: usize| tags.weigh(|tag| rows[tag][axis]);
            (0..SIZES[0]).map(along).collect()
        };
        Ok(Self {
            wind_down: direction(&WIND_DOWN),
            party: direction(&PARTY),
        })
    }

    /// From the stored bytes of a track's [`SoundVector::vector`] and
    /// [`SoundVector::probabilities`]; `None` if they are damaged, or the
    /// vector has no direction.
    ///
    /// [`SoundVector::vector`]: crate::SoundVector::vector
    /// [`SoundVector::probabilities`]: crate::SoundVector::probabilities
    #[must_use]
    pub fn scores(&self, vector: &[u8], probabilities: &[u8]) -> Option<OccasionScores> {
        let vector: Vec<f64> = read_vector(vector)?.into_iter().map(f64::from).collect();
        let vector = unit(&vector)?;
        let probabilities = read_probabilities(probabilities)?;
        // Scores are between -2 and 2; what was measured has fewer digits.
        #[allow(clippy::cast_possible_truncation)]
        let score = |score: f64| score as f32;
        Some(OccasionScores {
            wind_down: score(dot(&vector, &self.wind_down)),
            party: score(dot(&vector, &self.party)),
            sport: score(SPORT.weigh(|tag| f64::from(probabilities[tag]))),
        })
    }
}

/// A row of weights per tag, from the model's file.
fn weights() -> Result<Vec<Vec<f64>>, Error> {
    let model = tract_onnx::onnx()
        .proto_model_for_read(&mut &*FILE)
        .map_err(|error| failed(&format!("{error:#}")))?;
    let tensors = model.graph.into_iter().flat_map(|graph| graph.initializer);
    let weights = tensors.into_iter().find(|tensor| tensor.name == WEIGHTS);
    let weights = weights.ok_or_else(|| failed(&"no weights of the tags"))?;
    let (values, rest) = weights.raw_data.as_chunks::<4>();
    // Rows of tags, and not the other way round.
    let shape = weights.dims.iter().map(|size| usize::try_from(*size).ok());
    if !shape.eq([Some(SIZES[1]), Some(SIZES[0])])
        || values.len() != SIZES[1] * SIZES[0]
        || !rest.is_empty()
    {
        return Err(failed(&"weights of the tags in another shape"));
    }
    let values: Vec<f64> = values
        .iter()
        .map(|bits| f64::from(f32::from_le_bytes(*bits)))
        .collect();
    Ok(values.chunks(SIZES[0]).map(<[f64]>::to_vec).collect())
}

/// Scaled to length 1; `None` if it has no direction.
fn unit(values: &[f64]) -> Option<Vec<f64>> {
    let length = dot(values, values).sqrt();
    (length > 0.0).then(|| values.iter().map(|v| v / length).collect())
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SoundVector;

    /// What the original answers to three patches: vector, logits, pooled.
    const MODEL: &[u8] = include_bytes!("../tests/fixtures/musicnn/model.f32");

    fn answers() -> Vec<Vec<f64>> {
        let (values, _) = MODEL.as_chunks::<4>();
        let values: Vec<f64> = values
            .iter()
            .map(|b| f64::from(f32::from_le_bytes(*b)))
            .collect();
        values
            .chunks(values.len() / 3)
            .map(<[f64]>::to_vec)
            .collect()
    }

    fn stored(vector: Vec<f64>, probabilities: Vec<f64>) -> SoundVector {
        let parts = [vector, vec![0.0; 50], probabilities, vec![0.0; 1506]];
        SoundVector::from_values(parts).unwrap()
    }

    fn score(scorer: &OccasionScorer, sound: &SoundVector) -> Option<OccasionScores> {
        scorer.scores(&sound.vector(), &sound.probabilities())
    }

    fn assert_near(found: OccasionScores, [wind_down, party, sport]: [f64; 3]) {
        for (found, expected) in [
            (found.wind_down, wind_down),
            (found.party, party),
            (found.sport, sport),
        ] {
            let away = (f64::from(found) - expected).abs();
            assert!(away < 2e-4, "{found} is not {expected}");
        }
    }

    fn tag(name: &str) -> usize {
        TAGS.iter().position(|tag| *tag == name).unwrap()
    }

    /// Each tag's row points along an axis of its own and is as long as its
    /// number: only the direction may count.
    fn simple() -> OccasionScorer {
        let row = |tag: u32| {
            let mut row = vec![0.0; 200];
            row[tag as usize] = f64::from(tag + 1);
            row
        };
        OccasionScorer::from_weights(&(0..50).map(row).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn a_score_is_the_mean_of_the_tags_for_it_less_that_of_those_against() {
        // Three parts "Mellow" and four "dance": length five.
        let mut vector = vec![0.0; 200];
        vector[tag("Mellow")] = 3.0;
        vector[tag("dance")] = 4.0;
        let mut probabilities = vec![0.0; 50];
        probabilities[tag("dance")] = 0.75;
        probabilities[tag("punk")] = 0.25;
        probabilities[tag("sad")] = 0.5;
        // Neither for nor against.
        probabilities[tag("rock")] = 1.0;
        let expected = [
            0.6 / 7.0 - 0.8 / 6.0,
            0.8 / 6.0 - 0.6 / 5.0,
            1.0 / 6.0 - 0.5 / 6.0,
        ];
        let scorer = simple();
        let found = score(&scorer, &stored(vector.clone(), probabilities.clone()));
        assert_near(found.unwrap(), expected);
        // As loud as it may be.
        let louder = vector.iter().map(|v| v * 100.0).collect();
        let found = score(&scorer, &stored(louder, probabilities));
        assert_near(found.unwrap(), expected);
    }

    #[test]
    fn what_is_damaged_or_has_no_direction_has_no_score() {
        let scorer = simple();
        let good = stored(vec![1.0; 200], vec![0.5; 50]);
        assert!(score(&scorer, &good).is_some());
        let (vector, tags) = (good.vector(), good.probabilities());
        assert_eq!(scorer.scores(&[], &tags), None);
        assert_eq!(scorer.scores(&vector[..398], &tags), None);
        assert_eq!(scorer.scores(&vector, &[]), None);
        assert_eq!(scorer.scores(&vector, &tags[..99]), None);
        // Not a number, 2 and -1.
        for half in [0x7e00_u16, 0x4000, 0xbc00] {
            let mut damaged = tags.clone();
            damaged[..2].copy_from_slice(&half.to_le_bytes());
            assert_eq!(scorer.scores(&vector, &damaged), None);
        }
        assert_eq!(score(&scorer, &stored(vec![0.0; 200], vec![0.5; 50])), None);
    }

    /// Other weights would give scores as well, only wrong ones: with these,
    /// a row per tag, the original's vectors give the original's tags.
    #[test]
    fn the_weights_make_the_tags_of_the_vector() {
        let model = tract_onnx::onnx().proto_model_for_read(&mut &*FILE);
        let graph = model.unwrap().graph.unwrap();
        let bias = graph.initializer.iter().find(|t| t.name == "denses.1.bias");
        let (bias, _) = bias.unwrap().raw_data.as_chunks::<4>();
        let weights = weights().unwrap();
        assert_eq!((weights.len(), bias.len()), (50, 50));
        for answer in answers() {
            let (vector, logits) = answer[..250].split_at(200);
            for ((row, bias), expected) in weights.iter().zip(bias).zip(logits) {
                let found = dot(row, vector) + f64::from(f32::from_le_bytes(*bias));
                assert!((found - expected).abs() < 1e-4, "{found} is not {expected}");
            }
        }
    }

    /// A misspelt one would count as zero.
    #[test]
    fn all_tags_are_known() {
        for tags in [WIND_DOWN, PARTY, SPORT] {
            for name in tags.plus.iter().chain(tags.minus) {
                assert!(TAGS.contains(name), "{name}");
            }
        }
    }

    /// The file does not name the tags. In another order the rows of words
    /// that mean the same would not point the same way.
    #[test]
    fn the_tags_are_in_the_order_of_the_model() {
        let weights = weights().unwrap();
        let rows: Vec<Vec<f64>> = weights.iter().map(|row| unit(row).unwrap()).collect();
        let nearest = |name: &str| {
            let row = &rows[tag(name)];
            let others = (0..TAGS.len()).filter(|other| *other != tag(name));
            let nearest = others.max_by(|a, b| dot(&rows[*a], row).total_cmp(&dot(&rows[*b], row)));
            TAGS[nearest.unwrap()]
        };
        for (name, expected) in [
            ("female vocalist", "female vocalists"),
            ("metal", "heavy metal"),
            ("oldies", "60s"),
            ("80s", "70s"),
            ("chillout", "chill"),
            ("chill", "chillout"),
            ("dance", "House"),
            ("party", "dance"),
            ("House", "dance"),
            ("electro", "electronic"),
            ("alternative rock", "alternative"),
            ("folk", "acoustic"),
            ("acoustic", "folk"),
            ("happy", "catchy"),
            ("soul", "rnb"),
        ] {
            assert_eq!(nearest(name), expected, "{name}");
        }
    }

    /// Calculated apart from this code, by the script the tags were chosen
    /// with: `numpy`, from the same weights and the same three answers.
    #[test]
    fn the_scores_are_those_the_tags_were_chosen_by() {
        let scorer = OccasionScorer::new().unwrap();
        for (answer, expected) in answers().into_iter().zip([
            [-0.075_410, -0.058_901, 0.038_547],
            [-0.188_590, -0.034_596, 0.021_272],
            [-0.070_610, -0.057_712, 0.063_277],
        ]) {
            let probabilities = answer[200..250].iter().map(|v| 1.0 / (1.0 + (-v).exp()));
            let sound = stored(answer[..200].to_vec(), probabilities.collect());
            assert_near(score(&scorer, &sound).unwrap(), expected);
        }
    }
}
