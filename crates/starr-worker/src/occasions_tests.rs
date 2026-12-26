//! From the stored sounds of a household to the songs that go with an
//! occasion.
#![allow(clippy::unwrap_used)]

use std::time::Instant;

use starr_audio::OccasionScorer;
use starr_db::Database;
use starr_db::track_sound::HeardTrack;
use starr_mix::{Library, Measured, Occasion, Occasions, TooLittleMeasured};

use crate::audio_analysis::ANALYSER;
use crate::playlists_tests::{World, song, track, world};
use crate::services_tests::TempDir;

/// A household of so many songs, each with an invented sound and tempo.
async fn household(db: Database, songs: u32) -> World {
    let w = world(db).await;
    let tracks: Vec<_> = (0..songs)
        .map(|n| {
            let artist = format!("Placeholder Artist {}", n % 3_000);
            let song = song(&artist, &format!("Placeholder Title {n}"));
            track(&n.to_string(), song)
        })
        .collect();
    for batch in tracks.chunks(5_000) {
        w.store(batch).await;
    }

    // 16-bit floats that are numbers, of both signs; the tags from 0 to 1.
    let mut state = 1_u64;
    let mut halves = |count: usize, below: u16, sign: u16| -> Vec<u8> {
        let mut half = || {
            state = state * 48_271 % 2_147_483_647;
            let bits = u16::try_from(state >> 15).unwrap();
            ((bits % below) | (bits.rotate_left(3) & sign)).to_le_bytes()
        };
        (0..count).flat_map(|_| half()).collect()
    };
    let tracks = w.db.track_ids(w.service).await.unwrap();
    let mut tx = w.db.pool().begin().await.unwrap();
    for (n, (track, _)) in (0..).zip(tracks) {
        let analysis = format!(r#"{{"tempo":{{"bpm":{},"confidence":0.5}}}}"#, 60 + n % 140);
        sqlx::query(
            "INSERT INTO track_sound (track_id, analysis, analysis_version, version, state,
                 failures, tried_at) VALUES (?, ?, 1, 1, 'measured', 0, '2026-12-18T01:00:00Z')",
        )
        .bind(track)
        .bind(analysis)
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO track_vector (track_id, model, model_version, vector, tag_logits,
                 tag_probabilities, pooled) VALUES (?, ?, ?, ?, zeroblob(100), ?, zeroblob(3012))",
        )
        .bind(track)
        .bind(ANALYSER.model)
        .bind(ANALYSER.model_version)
        .bind(halves(200, 0x4400, 0x8000))
        .bind(halves(50, 0x3c00, 0))
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    w
}

async fn measured(w: &World) -> Vec<Measured> {
    let scorer = OccasionScorer::new().unwrap();
    let reduce = |heard: HeardTrack| {
        let found = scorer.scores(&heard.vector, &heard.tag_probabilities)?;
        Some(Measured {
            track: heard.track,
            wind_down: found.wind_down,
            party: found.party,
            sport: found.sport,
            bpm: heard.bpm,
        })
    };
    let measured = w.db.reduce_sounds(w.service, ANALYSER, reduce).await;
    measured.unwrap()
}

async fn library(w: &World) -> Library {
    let tracks = w.db.mix_tracks(w.service).await.unwrap();
    Library::new(tracks.iter().map(|track| (track.id, &track.song)))
}

#[tokio::test]
async fn the_stored_sounds_tell_what_goes_with_an_occasion() {
    let w = household(Database::open_in_memory().await.unwrap(), 400).await;
    let library = library(&w).await;
    let mut measured = measured(&w).await;
    assert_eq!(measured.len(), 400);
    let found = Occasions::of(&library, measured.iter().copied()).unwrap();
    let fitting = |occasion| -> Vec<i64> {
        let fits = found.fitting(occasion).iter();
        fits.map(|fit| fit.track).collect()
    };
    measured.sort_by(|a, b| b.wind_down.total_cmp(&a.wind_down));
    let calmest: Vec<i64> = measured[..60].iter().map(|sound| sound.track).collect();
    assert_eq!(fitting(Occasion::WindDown), calmest);
    assert_ne!(fitting(Occasion::Party), [] as [i64; 0]);
    assert_ne!(fitting(Occasion::Sport), [] as [i64; 0]);

    // Damaged ones are not measured.
    sqlx::query("UPDATE track_vector SET vector = x'00' WHERE track_id % 3 > 0")
        .execute(w.db.pool())
        .await
        .unwrap();
    let left = self::measured(&w).await;
    let expected = TooLittleMeasured {
        measured: left.len(),
        songs: 400,
    };
    assert!((133..=134).contains(&left.len()), "{}", left.len());
    assert_eq!(Occasions::of(&library, left), Err(expected));
}

/// `cargo test --release -p starr-worker --lib occasions_speed -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, needs a release build"]
async fn occasions_speed() {
    const SONGS: u32 = 100_000;
    let dir = TempDir::new("occasions-speed");
    let db = Database::open(&dir.0.join("starr.db"), &dir.0.join("backups"))
        .await
        .unwrap();
    let w = household(db, SONGS).await;
    let library = library(&w).await;
    for _ in 0..3 {
        let start = Instant::now();
        let measured = measured(&w).await;
        let read = start.elapsed();
        assert_eq!(measured.len(), SONGS as usize);
        let start = Instant::now();
        let found = Occasions::of(&library, measured).unwrap();
        println!(
            "{SONGS} songs: read and scored in {read:?}, {found:?} found in {:?}",
            start.elapsed()
        );
    }
}
