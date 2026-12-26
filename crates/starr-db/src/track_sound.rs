//! How the tracks of the music servers sound, and which one is measured next
//! (`audio.analyse`).
//!
//! One run at a time writes here, one short statement per track, so what it
//! read about a track stays true until it writes. Whoever lists the tracks
//! may meanwhile change or delete them. Errors and logs never carry a track.

use chrono::{DateTime, TimeDelta, Utc};

use starr_core::jobs::JobKind;

use crate::{Database, DbError, ts};

/// After so many failures of its own a track is left alone until its file
/// changes.
pub const MAX_FAILURES: u32 = 3;

/// Longer ones come last: a night with one of them measures little else.
const LONG_MS: u32 = 20 * 60 * 1000;

/// A track that was stopped by the end of a window begins again only with at
/// least a quarter more time than it had, or a window that is too short for it
/// would be wasted on it every night.
macro_rules! needed_secs {
    () => {
        "coalesce(s.stopped_after, 0) * 5 / 4"
    };
}

/// Tracks `t` that are there, with what is known about their present file
/// and the analyser `?2`, `?3`, `?4` as `s`.
macro_rules! tracks_with_sound {
    () => {
        "FROM track t LEFT JOIN track_sound s
             ON s.track_id = t.id AND s.file IS t.file
                 AND s.version = ?2 AND s.model = ?3 AND s.model_version = ?4
         WHERE t.service_instance_id = ?1 AND t.gone_since IS NULL AND t.missing_runs = 0"
    };
}

/// Stopped ones first, at the beginning of a window; then those never tried
/// before those that failed or could not be fetched; the played ones before
/// the rest, for they are what mixes are made of.
const NEXT: &str = concat!(
    "SELECT t.id, t.remote_id, t.duration_ms, t.file, coalesce(s.failures, 0) AS failures ",
    tracks_with_sound!(),
    " AND t.file IS NOT NULL
      AND (s.track_id IS NULL
           OR (s.state = 'waiting' AND s.tried_at < ?5 AND ",
    needed_secs!(),
    " <= ?6))
     ORDER BY s.reason IS NOT 'window', s.track_id IS NOT NULL,
         iif(t.duration_ms > ?7, t.duration_ms, 0),
         NOT EXISTS (SELECT 1 FROM song_track m WHERE m.track_id = t.id), t.id
     LIMIT 1"
);

const COUNTS: &str = concat!(
    "SELECT COUNT(*), COUNT(*) FILTER (WHERE s.state = 'measured'),
         COUNT(*) FILTER (WHERE s.state = 'unreadable'),
         COUNT(*) FILTER (WHERE s.state = 'waiting' AND ",
    needed_secs!(),
    " > ?5),
         coalesce(sum(t.duration_ms) FILTER (WHERE s.track_id IS NULL
             OR (s.state = 'waiting' AND ",
    needed_secs!(),
    " <= ?5)), 0) ",
    tracks_with_sound!()
);

/// Seconds the latest runs took that measured something, and the
/// milliseconds of music measured in them. They reach back until they make up
/// ten hours, so a change of the machine or the analyser shows within a few
/// nights, and the minutes a night takes once all is measured do not push out
/// the long runs before.
const PACE: &str = "WITH measuring AS (
         SELECT started_at, finished_at,
             coalesce(sum(unixepoch(finished_at) - unixepoch(started_at)) OVER (
                 ORDER BY id DESC ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING), 0) AS later
         FROM run
         WHERE kind = ?1 AND state = 'succeeded'
             AND json_extract(report, '$.counters.measured') > 0),
     recent AS MATERIALIZED (
         SELECT started_at, finished_at FROM measuring WHERE later < 10 * 3600)
     SELECT (SELECT coalesce(sum(unixepoch(finished_at) - unixepoch(started_at)), 0) FROM recent),
         (SELECT coalesce(sum(t.duration_ms), 0)
          FROM track_sound s JOIN track t ON t.id = s.track_id
          WHERE s.state = 'measured' AND s.tried_at >= (SELECT min(started_at) FROM recent)
              AND EXISTS (SELECT 1 FROM recent
                  WHERE s.tried_at BETWEEN started_at AND finished_at))";

/// `WHERE`: the track may be gone by now.
const STORE: &str =
    "INSERT INTO track_sound (track_id, analysis, analysis_version, file, version, state,
         failures, reason, stopped_after, tried_at, model, model_version)
     SELECT id, ?2, iif(?2 IS NULL, NULL, ?4), ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11
     FROM track WHERE id = ?1
     ON CONFLICT (track_id) DO UPDATE SET
         analysis = coalesce(excluded.analysis, analysis),
         analysis_version = coalesce(excluded.analysis_version, analysis_version),
         file = excluded.file, version = excluded.version, state = excluded.state,
         failures = excluded.failures, reason = excluded.reason,
         stopped_after = iif(file IS excluded.file AND version = excluded.version
                 AND model IS excluded.model AND model_version IS excluded.model_version,
             nullif(max(coalesce(stopped_after, 0), coalesce(excluded.stopped_after, 0)), 0),
             excluded.stopped_after),
         tried_at = excluded.tried_at,
         model = excluded.model, model_version = excluded.model_version";

const STORE_VECTOR: &str =
    "INSERT INTO track_vector (track_id, model, model_version, vector, tag_logits,
         tag_probabilities, pooled) VALUES (?, ?, ?, ?, ?, ?, ?)";

/// So many rows are read at once: 600 KB, and other work gets its turn.
const SOUNDS_AT_ONCE: u32 = 1_000;

/// `+`: by row ID, not through the index on the service, which would have to
/// sort. The tempo is where `starr_audio::Analysis` has it.
const SOUNDS: &str = "SELECT t.id, v.vector, v.tag_probabilities,
         CAST(json_extract(s.analysis, '$.tempo.bpm') AS REAL) AS bpm
     FROM track t
     JOIN track_vector v ON v.track_id = t.id AND v.model = ?2 AND v.model_version = ?3
     LEFT JOIN track_sound s ON s.track_id = t.id
     WHERE t.id > ?4 AND +t.service_instance_id = ?1
         AND t.gone_since IS NULL AND t.missing_runs = 0
     ORDER BY t.id LIMIT ?5";

/// What measures the tracks. Results of another one are out of date, but
/// stay in use until the track is measured again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Analyser {
    pub version: u32,
    /// The sound model it asks.
    pub model: &'static str,
    pub model_version: u32,
}

/// A track to measure.
#[derive(Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct TrackToMeasure {
    id: i64,
    /// The server's ID.
    pub remote_id: String,
    /// What the server says.
    pub duration_ms: Option<u32>,
    file: Option<String>,
    failures: u32,
}

/// Says nothing about what a household owns.
impl std::fmt::Debug for TrackToMeasure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TrackToMeasure(..)")
    }
}

/// How a model hears a track, as it is stored: 16-bit floats.
#[derive(Clone, PartialEq, Eq)]
pub struct Vector {
    pub vector: Vec<u8>,
    pub tag_logits: Vec<u8>,
    pub tag_probabilities: Vec<u8>,
    pub pooled: Vec<u8>,
}

/// Not thousands of bytes.
impl std::fmt::Debug for Vector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Vector(..)")
    }
}

/// What is stored of a track's sound that tells the occasions it is for.
#[derive(Clone, PartialEq, sqlx::FromRow)]
pub struct HeardTrack {
    #[sqlx(rename = "id")]
    pub track: i64,
    /// The bytes of [`Vector::vector`].
    pub vector: Vec<u8>,
    /// The bytes of [`Vector::tag_probabilities`].
    pub tag_probabilities: Vec<u8>,
    /// Beats per minute, if it has a beat.
    pub bpm: Option<f32>,
}

/// Says nothing about what a household owns.
impl std::fmt::Debug for HeardTrack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HeardTrack(..)")
    }
}

/// What came of measuring a track. A reason is a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound<'a> {
    /// The figures as JSON, and how the model hears it unless there is too
    /// little to hear.
    Measured(&'a str, Option<&'a Vector>),
    /// The same file gives the same answer.
    Unreadable(&'a str),
    /// It may work another time, a few times.
    Failed(&'a str),
    /// Not the track's fault: another time, however often.
    PassedOver(&'a str),
    /// The window closed after it had been measured for so long.
    Stopped(TimeDelta),
}

/// The time there is for the next track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn {
    pub analyser: Analyser,
    /// Since when the window is open: no track is tried twice in one.
    pub since: DateTime<Utc>,
    /// Until it closes.
    pub left: TimeDelta,
}

/// How far the tracks of a service are measured.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SoundCounts {
    pub total: u64,
    /// By this analyser and its model, as the file is now.
    pub measured: u64,
    /// Left alone until the file changes.
    pub unreadable: u64,
    /// The window is too short for them.
    pub too_long: u64,
    /// The length of the music that waits; a track whose length the server
    /// does not name counts nothing.
    pub music_left: TimeDelta,
}

impl SoundCounts {
    #[must_use]
    pub const fn waiting(&self) -> u64 {
        self.total - self.measured - self.unreadable - self.too_long
    }
}

/// What the latest runs achieved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pace {
    /// How long they took.
    pub running: TimeDelta,
    /// The length of the music they measured.
    pub music: TimeDelta,
}

impl std::ops::AddAssign for SoundCounts {
    fn add_assign(&mut self, other: Self) {
        self.total += other.total;
        self.measured += other.measured;
        self.unreadable += other.unreadable;
        self.too_long += other.too_long;
        self.music_left += other.music_left;
    }
}

impl Database {
    /// The track of a service whose turn it is; `None` if there is none left
    /// for this window.
    pub async fn next_track_to_measure(
        &self,
        service_id: i64,
        turn: Turn,
    ) -> Result<Option<TrackToMeasure>, DbError> {
        Ok(sqlx::query_as(NEXT)
            .bind(service_id)
            .bind(turn.analyser.version)
            .bind(turn.analyser.model)
            .bind(turn.analyser.model_version)
            .bind(ts(turn.since))
            .bind(turn.left.num_seconds())
            .bind(LONG_MS)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Store what came of measuring `track`, figures and vector together.
    /// False, and nothing stored, if it was deleted meanwhile.
    pub async fn store_sound(
        &self,
        track: &TrackToMeasure,
        analyser: Analyser,
        sound: Sound<'_>,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let (analysis, reason, stopped_after) = match sound {
            Sound::Measured(analysis, _) => (Some(analysis), None, None),
            Sound::Unreadable(reason) | Sound::Failed(reason) | Sound::PassedOver(reason) => {
                (None, Some(reason), None)
            }
            Sound::Stopped(after) => (None, Some("window"), Some(after.num_seconds())),
        };
        let failures = match sound {
            Sound::Failed(_) => track.failures + 1,
            _ => track.failures,
        };
        let state = match sound {
            Sound::Measured(..) => "measured",
            Sound::Unreadable(_) => "unreadable",
            Sound::Failed(_) if failures >= MAX_FAILURES => "unreadable",
            Sound::Failed(_) | Sound::PassedOver(_) | Sound::Stopped(_) => "waiting",
        };
        let mut tx = self.begin_write().await?;
        let stored = sqlx::query(STORE)
            .bind(track.id)
            .bind(analysis)
            .bind(&track.file)
            .bind(analyser.version)
            .bind(state)
            .bind(failures)
            .bind(reason)
            .bind(stopped_after)
            .bind(ts(now))
            .bind(analyser.model)
            .bind(analyser.model_version)
            .execute(&mut *tx)
            .await?;
        let stored = stored.rows_affected() == 1;
        if let Sound::Measured(_, vector) = sound
            && stored
        {
            sqlx::query("DELETE FROM track_vector WHERE track_id = ? AND model = ?")
                .bind(track.id)
                .bind(analyser.model)
                .execute(&mut *tx)
                .await?;
            if let Some(vector) = vector {
                sqlx::query(STORE_VECTOR)
                    .bind(track.id)
                    .bind(analyser.model)
                    .bind(analyser.model_version)
                    .bind(&vector.vector)
                    .bind(&vector.tag_logits)
                    .bind(&vector.tag_probabilities)
                    .bind(&vector.pooled)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        tx.commit().await?;
        Ok(stored)
    }

    /// How the `analyser`'s model hears these tracks, by row: the bytes of
    /// [`Vector::vector`]. Those it has not heard are left out; one whose file
    /// changed since counts until it is measured again.
    pub async fn sound_vectors(
        &self,
        tracks: &[i64],
        analyser: Analyser,
    ) -> Result<Vec<(i64, Vec<u8>)>, DbError> {
        Ok(sqlx::query_as(
            "SELECT track_id, vector FROM track_vector
             WHERE track_id IN (SELECT value FROM json_each(?)) AND model = ?
                 AND model_version = ?",
        )
        .bind(serde_json::to_string(tracks)?)
        .bind(analyser.model)
        .bind(analyser.model_version)
        .fetch_all(&self.pool)
        .await?)
    }

    /// How the `analyser`'s model hears the present tracks of a service, each
    /// put through `reduce` as it is read: together the stored sounds of a
    /// large library are 60 MB. As [`Database::sound_vectors`], one whose file
    /// changed since counts until it is measured again.
    pub async fn reduce_sounds<T>(
        &self,
        service_id: i64,
        analyser: Analyser,
        mut reduce: impl FnMut(HeardTrack) -> Option<T>,
    ) -> Result<Vec<T>, DbError> {
        let mut reduced = Vec::new();
        let mut after = 0;
        loop {
            let heard: Vec<HeardTrack> = sqlx::query_as(SOUNDS)
                .bind(service_id)
                .bind(analyser.model)
                .bind(analyser.model_version)
                .bind(after)
                .bind(SOUNDS_AT_ONCE)
                .fetch_all(&self.pool)
                .await?;
            let Some(last) = heard.last() else {
                return Ok(reduced);
            };
            after = last.track;
            reduced.extend(heard.into_iter().filter_map(&mut reduce));
        }
    }

    /// The server's IDs and the lengths of three tracks that were measured,
    /// other than `track`: if all is in order, they can be measured again.
    /// Those that take the least time, but not less than a minute of sound.
    pub async fn proven_tracks(
        &self,
        service_id: i64,
        track: &TrackToMeasure,
    ) -> Result<Vec<(String, Option<u32>)>, DbError> {
        Ok(sqlx::query_as(
            "SELECT t.remote_id, t.duration_ms FROM track_sound s JOIN track t ON t.id = s.track_id
             WHERE t.service_instance_id = ? AND t.id <> ? AND s.state = 'measured'
                 AND t.gone_since IS NULL AND t.missing_runs = 0
             ORDER BY coalesce(t.duration_ms, 0) < 60000, t.duration_ms, t.id LIMIT 3",
        )
        .bind(service_id)
        .bind(track.id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// How far the tracks of a service are with this `analyser`, in windows of
    /// this `length`.
    pub async fn sound_counts(
        &self,
        service_id: i64,
        analyser: Analyser,
        length: TimeDelta,
    ) -> Result<SoundCounts, DbError> {
        type Row = (u32, u32, u32, u32, i64);
        let (total, measured, unreadable, too_long, left): Row = sqlx::query_as(COUNTS)
            .bind(service_id)
            .bind(analyser.version)
            .bind(analyser.model)
            .bind(analyser.model_version)
            .bind(length.num_seconds())
            .fetch_one(&self.pool)
            .await?;
        Ok(SoundCounts {
            total: total.into(),
            measured: measured.into(),
            unreadable: unreadable.into(),
            too_long: too_long.into(),
            music_left: TimeDelta::milliseconds(left),
        })
    }

    /// How fast tracks were measured lately, on all music servers.
    pub async fn sound_pace(&self) -> Result<Pace, DbError> {
        let (running, music): (i64, i64) = sqlx::query_as(PACE)
            .bind(JobKind::AudioAnalyse.name())
            .fetch_one(&self.pool)
            .await?;
        Ok(Pace {
            running: TimeDelta::seconds(running),
            music: TimeDelta::milliseconds(music),
        })
    }

    /// Whether the tracks of a service were last listed by a release that did
    /// not ask for their files' marks yet.
    pub async fn tracks_lack_files(&self, service_id: i64) -> Result<bool, DbError> {
        let (found,): (bool,) = sqlx::query_as(
            "SELECT COUNT(*) > 0 AND COUNT(file) = 0 FROM track WHERE service_instance_id = ?
                 AND gone_since IS NULL AND missing_runs = 0",
        )
        .bind(service_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(found)
    }
}

#[cfg(test)]
#[path = "track_sound_tests.rs"]
mod tests;
