//! From the stored sounds of a service's tracks to what the mixes for an
//! occasion go by.

use starr_audio::OccasionScorer;
use starr_db::Database;
use starr_db::track_sound::HeardTrack;
use starr_mix::Measured;

use crate::JobError;
use crate::audio_analysis::ANALYSER;

/// How the service's tracks sound, as far as they are measured. About half a
/// second for a hundred thousand of them.
pub(crate) async fn measured(db: &Database, service_id: i64) -> Result<Vec<Measured>, JobError> {
    let scorer = OccasionScorer::new()
        .map_err(|err| JobError::Failed(format!("the sounds cannot be scored: {err}")))?;
    // A damaged one is as good as none.
    let score = |heard: HeardTrack| {
        let found = scorer.scores(&heard.vector, &heard.tag_probabilities)?;
        Some(Measured {
            track: heard.track,
            wind_down: found.wind_down,
            party: found.party,
            sport: found.sport,
            bpm: heard.bpm,
        })
    };
    Ok(db.reduce_sounds(service_id, ANALYSER, score).await?)
}
