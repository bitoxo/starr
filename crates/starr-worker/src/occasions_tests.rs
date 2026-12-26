//! From the stored sounds of a household to the songs that go with an
//! occasion, and to the mixes made of them.
#![allow(clippy::unwrap_used)]

use std::collections::HashSet;
use std::time::Instant;

use chrono::{DateTime, TimeDelta, Utc};
use starr_db::Database;
use starr_db::mix_statements::StatementKind;
use starr_db::plays::Play;
use starr_mix::{Family, Library, Measured, Occasion, Occasions, Reason, TooLittleMeasured};

use crate::audio_analysis::ANALYSER;
use crate::mixes::{self, Shortage, occasions};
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
    occasions::measured(&w.db, w.service).await.unwrap()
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

/// A Friday.
const NOW: &str = "2026-12-18T17:30:00Z";
const TOKEN: [u8; 32] = [3; 32];
const WIND_DOWN: Family = Family::Occasion(Occasion::WindDown);
const FAMILIES: [Family; 4] = [
    Family::OnRepeat,
    WIND_DOWN,
    Family::Occasion(Occasion::Party),
    Family::Occasion(Occasion::Sport),
];

fn now() -> DateTime<Utc> {
    NOW.parse().unwrap()
}

/// A household of 400 songs, of which Mia played two hundred twice, and
/// forty of those five times more.
async fn listening() -> World {
    listening_to(200).await
}

/// The same, with so many songs she played.
async fn listening_to(songs: i64) -> World {
    let w = household(Database::open_in_memory().await.unwrap(), 400).await;
    let token = w.db.set_play_token(w.mia, &TOKEN, now());
    token.await.unwrap();
    let plays: Vec<Play> = (0..2 * songs)
        .map(|n| n % songs)
        .chain((0..200).map(|n| n % 40))
        .zip(0..)
        .map(|(title, n)| Play {
            played_at: now() - TimeDelta::hours(200) + TimeDelta::minutes(5 * n),
            song: song(
                &format!("Placeholder Artist {title}"),
                &format!("Placeholder Title {title}"),
            ),
        })
        .collect();
    w.db.record_plays(&TOKEN, &plays).await.unwrap();
    w.match_all().await;
    w.on_with(NOW, &FAMILIES).await;
    w
}

impl World {
    async fn shortage(&self, family: Family) -> Option<Shortage> {
        let shortage = self.mix(family).await.shortage?;
        Some(serde_json::from_str(&shortage).unwrap())
    }

    async fn picks(&self, family: Family) -> Vec<(i64, Reason)> {
        let edition = self.mix(family).await.edition.unwrap();
        let picks = mixes::picks(&edition).unwrap().into_iter();
        picks.map(|(id, reason)| (id, reason.unwrap())).collect()
    }

    async fn unmeasure(&self) {
        sqlx::query("DELETE FROM track_vector")
            .execute(self.db.pool())
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn an_occasion_mix_is_made_of_what_fits_by_the_stored_sounds() {
    let w = listening().await;
    w.build_at(NOW).await;
    let found = Occasions::of(&library(&w).await, measured(&w).await).unwrap();
    let fitting = found.fitting(Occasion::WindDown).iter();
    let fitting: HashSet<i64> = fitting.map(|fit| fit.track).collect();
    let picks = w.picks(WIND_DOWN).await;
    assert!(picks.len() >= 20, "{}", picks.len());
    assert!(picks.iter().all(|(id, _)| fitting.contains(id)));
    // Each artist has one song, so none she did not play is by one she plays.
    let played = |reason| matches!(reason, Reason::PlayedLast { .. });
    assert!(picks.iter().all(|(_, reason)| played(*reason)));
}

/// With too few measured the mix says so and the others are built; once there
/// are enough, it comes.
#[tokio::test]
async fn too_little_measured_says_so_and_keeps_no_other_mix() {
    let w = listening().await;
    let sounds = "CREATE TEMP TABLE kept AS SELECT * FROM track_vector";
    let mut conn = w.db.pool().acquire().await.unwrap();
    sqlx::query(sounds).execute(&mut *conn).await.unwrap();
    sqlx::query("DELETE FROM track_vector WHERE track_id % 4 > 0")
        .execute(&mut *conn)
        .await
        .unwrap();
    drop(conn);
    w.build_at(NOW).await;
    for family in &FAMILIES[1..] {
        let short = w.shortage(*family).await.unwrap();
        let (found, needed) = (100, 200);
        assert_eq!(short, Shortage::Measured { found, needed });
        assert!(w.mix(*family).await.edition.is_none());
    }
    assert!(w.mix(Family::OnRepeat).await.edition.is_some());

    let mut conn = w.db.pool().acquire().await.unwrap();
    sqlx::query("INSERT OR IGNORE INTO track_vector SELECT * FROM kept")
        .execute(&mut *conn)
        .await
        .unwrap();
    drop(conn);
    w.build_at("2026-12-18T18:30:00Z").await;
    assert!(w.mix(WIND_DOWN).await.edition.is_some());
    assert_eq!(w.shortage(WIND_DOWN).await, None);
}

/// Another sound model starts from nothing: what is there stays for weeks.
#[tokio::test]
async fn a_mix_outlasts_sounds_that_are_measured_anew() {
    let w = listening().await;
    w.build_at(NOW).await;
    let before = w.picks(WIND_DOWN).await;
    w.unmeasure().await;
    w.build_at("2026-12-28T06:00:00Z").await;
    assert_eq!(w.picks(WIND_DOWN).await, before);
    w.build_at("2027-01-18T06:00:00Z").await;
    assert!(w.mix(WIND_DOWN).await.edition.is_none());
}

impl World {
    /// The member wants none of these tracks' artists.
    async fn unwant(&self, picks: &[(i64, Reason)]) {
        let names = self.db.mix_tracks(self.service).await.unwrap();
        for (id, _) in picks {
            let track = names.iter().find(|track| track.id == *id).unwrap();
            let name = &track.song.artist;
            let key = format!(r#"["{}"]"#, name.to_lowercase());
            let kind = StatementKind::NotArtist;
            let said = self
                .db
                .state_about_artist(self.mia, kind, &key, name, now());
            said.await.unwrap();
        }
    }
}

/// An unwanted artist goes at once and the rest stays; if too little is left,
/// another mix takes its place, made of what fits like the first.
#[tokio::test]
async fn unwanted_artists_leave_an_occasion_mix() {
    let w = listening_to(400).await;
    w.build_at(NOW).await;
    let before = w.picks(WIND_DOWN).await;
    assert_eq!(before.len(), 40);
    w.unwant(&before[..1]).await;
    w.build_at("2026-12-18T17:31:00Z").await;
    assert_eq!(w.picks(WIND_DOWN).await, before[1..]);

    w.unwant(&before[1..37]).await;
    w.build_at("2026-12-18T17:32:00Z").await;
    let after = w.picks(WIND_DOWN).await;
    assert!(after.len() >= 20, "{}", after.len());
    let found = Occasions::of(&library(&w).await, measured(&w).await).unwrap();
    let fitting = found.fitting(Occasion::WindDown);
    let fits = |id: i64| fitting.iter().any(|fit| fit.track == id);
    assert!(after.iter().all(|(id, _)| fits(*id)));
}

/// With nothing left and nothing to take its place, it says what is missing.
#[tokio::test]
async fn an_emptied_occasion_mix_says_what_is_missing() {
    let w = listening().await;
    w.build_at(NOW).await;
    let before = w.picks(WIND_DOWN).await;
    w.unmeasure().await;
    w.unwant(&before).await;
    w.build_at("2026-12-18T17:31:00Z").await;
    assert!(w.mix(WIND_DOWN).await.edition.is_none());
    let short = w.shortage(WIND_DOWN).await.unwrap();
    assert!(
        matches!(short, Shortage::Measured { found: 0, .. }),
        "{short:?}"
    );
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
