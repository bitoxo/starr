//! `tracks.sync` from the request to the rows: against a fake Navidrome
//! seeded with recorded answers.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};
use std::time::Instant;

use chrono::{DateTime, TimeDelta, Utc};
use secrecy::SecretString;
use serde_json::{Value, json};
use starr_adapter_kit::LoginCredential;
use starr_adapter_kit::contract::navidrome_plays::NavidromePlaysFake;
use starr_core::adapters::{AdapterError, SecretClass};
use starr_core::jobs::{Expectation, JobKind, Report};
use starr_core::tracks::{Track, TrackInventory, TrackPage};
use starr_db::Database;
use starr_db::members::NewMember;
use starr_db::plays::{Play, Song};
use starr_db::services::{NewServiceInstance, StoredCredential};
use tokio_util::sync::CancellationToken;
use tracing::field::{Field, Visit};
use tracing::span;

use crate::secrets::{CredentialKey, CredentialSealer};
use crate::services_tests::TempDir;
use crate::{JobContext, JobError, JobHandler, SystemJobs};

const RECORDED: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../adapters/navidrome/fixtures/0.65.0/recorded"
);
const TOKEN: [u8; 32] = [7; 32];

struct World {
    _dir: TempDir,
    db: Database,
    jobs: SystemJobs,
    fake: NavidromePlaysFake,
    mia: i64,
}

async fn database(name: &str) -> (TempDir, Database, i64) {
    let dir = TempDir::new(&format!("tracks-{name}"));
    let db = Database::open(&dir.0.join("starr.db"), &dir.0.join("backups"))
        .await
        .unwrap();
    let member = NewMember {
        username: "mia",
        email: "mia@example.org",
        display_name: "mia",
        password_hash: None,
    };
    let mia = db.create_member(&member, &[], Utc::now()).await.unwrap();
    db.set_play_token(mia, &TOKEN, Utc::now()).await.unwrap();
    (dir, db, mia)
}

async fn add_service(db: &Database, key: &CredentialKey, url: &str) -> i64 {
    let login = LoginCredential::encode("mia", &SecretString::from("throwaway-1".to_owned()));
    let sealer = CredentialSealer::parse(key.recipient()).unwrap();
    let (recipient, ciphertext) = sealer.seal(&login).unwrap().into_parts();
    let credential = StoredCredential {
        ciphertext,
        recipient,
        class: SecretClass::ServiceCredential,
    };
    let new = NewServiceInstance {
        adapter_type: "navidrome",
        name: "Music",
        base_url: url,
        public_url: None,
        credential: &credential,
    };
    db.create_service(&new, Utc::now()).await.unwrap().id
}

/// The recorded library, watched by the music category, and nothing heard.
async fn world(name: &str) -> World {
    let (dir, db, mia) = database(name).await;
    let fake = NavidromePlaysFake::start(RECORDED).await;
    let songs = std::fs::read_to_string(format!("{RECORDED}/song_list.json")).unwrap();
    fake.state().songs = serde_json::from_str(&songs).unwrap();
    fake.state().admins = vec!["mia".into()];
    let key = CredentialKey::ephemeral();
    let service = add_service(&db, &key, &fake.server.uri()).await;
    sqlx::query(
        "INSERT INTO service_role (category, kind, service_instance_id, created_at, updated_at)
         VALUES ('music', 'consume', ?1, '2026-11-01T00:00:00.000Z', '2026-11-01T00:00:00.000Z')",
    )
    .bind(service)
    .execute(db.pool())
    .await
    .unwrap();
    World {
        _dir: dir,
        db,
        jobs: SystemJobs::new(key),
        fake,
        mia,
    }
}

fn song(artist: &str, title: &str) -> Song {
    Song {
        artist: artist.into(),
        title: title.into(),
        album: None,
        track_number: None,
        duration_ms: None,
        recording_mbid: None,
        release_mbid: None,
        release_group_mbid: None,
        artist_names: Vec::new(),
        artist_mbids: Vec::new(),
    }
}

impl World {
    async fn hear(&self, songs: &[Song]) {
        let plays: Vec<Play> = (1_700_000_000..)
            .zip(songs)
            .map(|(at, song)| Play {
                played_at: DateTime::from_timestamp(at, 0).unwrap(),
                song: song.clone(),
            })
            .collect();
        self.db.record_plays(&TOKEN, &plays).await.unwrap();
    }

    async fn try_run(&self) -> Result<Report, JobError> {
        let ctx = JobContext {
            db: self.db.clone(),
            payload: json!({}),
            cancel: CancellationToken::new(),
        };
        self.jobs.run(JobKind::TracksSync, ctx).await
    }

    async fn run(&self) -> Report {
        self.try_run().await.unwrap()
    }

    /// As if `hours` had passed.
    async fn later(&self, hours: i64) {
        for (table, column) in [("track_listing", "listed_at"), ("track", "missing_since")] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE {table} SET {column} =
                     strftime('%Y-%m-%dT%H:%M:%fZ', {column}, '-{hours} hours')
                 WHERE {column} IS NOT NULL"
            )))
            .execute(self.db.pool())
            .await
            .unwrap();
        }
    }

    /// List again: half a day later.
    async fn run_again(&self) -> Report {
        self.later(13).await;
        self.run().await
    }

    async fn one(&self, sql: &'static str) -> i64 {
        let (n,): (i64,) = sqlx::query_as(sql).fetch_one(self.db.pool()).await.unwrap();
        n
    }

    /// Path, row and method of the track each song is.
    async fn matches(&self) -> Vec<(String, String, i64, i64)> {
        sqlx::query_as(
            "SELECT s.title, t.path, t.id, m.method FROM song_track m
             JOIN song s ON s.id = m.song_id JOIN track t ON t.id = m.track_id ORDER BY s.id",
        )
        .fetch_all(self.db.pool())
        .await
        .unwrap()
    }
}

fn counter(report: &Report, name: &str) -> u64 {
    report.counter(name).unwrap_or_default()
}

#[tokio::test]
async fn heard_songs_find_their_track() {
    let w = world("match").await;
    assert!(!w.jobs.has_work(JobKind::TracksSync, &w.db).await.unwrap());
    let by_id = Song {
        recording_mbid: Some("00000000-0000-4000-8000-000000000011".into()),
        album: Some("Lorem".into()),
        ..song("Somebody", "Otherwise")
    };
    w.hear(&[
        by_id,
        song("the placeholders", "BLANK TWO"),
        song("The Placeholders", "Blank One (Remix)"),
        // Its file is gone.
        song("Dummy & Co", "Blank Gone"),
    ])
    .await;
    assert!(w.jobs.has_work(JobKind::TracksSync, &w.db).await.unwrap());
    let report = w.run().await;
    let found: Vec<_> = w
        .matches()
        .await
        .into_iter()
        .map(|(title, path, _, method)| (title, path, method))
        .collect();
    assert_eq!(
        found,
        [
            ("Otherwise".into(), "Lorem/1-01.flac".into(), 1),
            ("BLANK TWO".into(), "Lorem/1-02.flac".into(), 4),
        ]
    );
    for (name, value) in [
        ("tracks", 5),
        ("tracks_new", 5),
        ("songs_by_recording_id", 1),
        ("plays_by_names", 1),
        ("songs_not_found", 2),
        ("plays_not_found", 2),
    ] {
        assert_eq!(counter(&report, name), value, "{name}");
    }
    assert!(matches!(report.expectation(), Expectation::Met(_)));
}

/// The sound analysis needs the tracks before anybody listened, and to know
/// when a file changes, which an earlier release did not store.
#[tokio::test]
async fn the_sound_analysis_gets_its_list_of_tracks_at_once() {
    let w = world("analysis").await;
    let on = starr_core::audio::AnalysisSetting {
        on: true,
        time_zone: Some("Europe/Vienna".into()),
        ..Default::default()
    };
    w.db.set_analysis_setting(&on).await.unwrap();
    assert!(w.jobs.has_work(JobKind::TracksSync, &w.db).await.unwrap());
    w.run().await;
    assert_eq!(w.run().await.counter("tracks"), None, "listed lately");

    sqlx::query("UPDATE track SET file = NULL")
        .execute(w.db.pool())
        .await
        .unwrap();
    let report = w.run().await;
    assert_eq!(counter(&report, "tracks_changed"), 5);
    assert_eq!(w.one("SELECT COUNT(file) FROM track").await, 5);

    // One the server no longer lists is no reason to read all of them again.
    sqlx::query("UPDATE track SET file = NULL WHERE id = 1")
        .execute(w.db.pool())
        .await
        .unwrap();
    assert_eq!(w.run().await.counter("tracks"), None);
}

#[tokio::test]
async fn between_listings_only_new_songs_are_matched() {
    let w = world("new-songs").await;
    w.hear(&[song("The Placeholders", "Blank Two")]).await;
    w.run().await;
    assert_eq!(w.fake.state().track_pages, 1);
    w.hear(&[
        song("The Placeholders", "Blank Two"),
        song("The Placeholders", "Blank One"),
    ])
    .await;
    let report = w.run().await;
    assert_eq!(w.fake.state().track_pages, 1);
    assert_eq!(w.matches().await.len(), 2);
    assert_eq!(counter(&report, "songs_by_names"), 2);
    assert_eq!(report.counter("tracks"), None);
}

#[tokio::test]
async fn new_ids_and_moved_files_keep_the_row_and_the_match() {
    let w = world("new-ids").await;
    w.hear(&[song("The Placeholders", "Blank Two")]).await;
    w.run().await;
    let before = w.matches().await;
    // Every ID is new, and one file was moved.
    for (i, song) in w.fake.state().songs.iter_mut().enumerate() {
        song["id"] = json!(format!("new-{}", 9 - i));
        if song["title"] == "Blank Two" {
            song["path"] = json!("Moved/02.flac");
        }
    }
    let report = w.run_again().await;
    assert_eq!(counter(&report, "tracks_found_again"), 5);
    assert_eq!(counter(&report, "tracks_new"), 0);
    let after = w.matches().await;
    assert_eq!((after[0].2, &*after[0].1), (before[0].2, "Moved/02.flac"));
    assert_eq!(w.one("SELECT COUNT(*) FROM track").await, 5);
    assert_eq!(
        w.one("SELECT COUNT(*) FROM track WHERE remote_id LIKE 'new-%'")
            .await,
        5
    );
}

#[tokio::test]
async fn a_track_is_gone_after_two_complete_listings_and_returns() {
    let w = world("gone").await;
    w.hear(&[song("The Placeholders", "Blank Two")]).await;
    w.run().await;
    let is_two = |song: &Value| song["title"] == "Blank Two";
    let i = w.fake.state().songs.iter().position(is_two).unwrap();
    let removed = w.fake.state().songs.remove(i);
    let report = w.run_again().await;
    assert_eq!(counter(&report, "tracks_missing"), 1);
    assert_eq!(w.matches().await.len(), 1, "once is not enough");
    let report = w.run_again().await;
    assert_eq!(counter(&report, "tracks_gone"), 1);
    assert_eq!(w.matches().await, []);
    assert_eq!(counter(&w.run_again().await, "tracks_gone"), 0);

    w.fake.state().songs.push(removed);
    let report = w.run_again().await;
    assert_eq!(counter(&report, "tracks_new"), 0);
    assert_eq!(w.matches().await.len(), 1);
}

#[tokio::test]
async fn an_incomplete_listing_drops_nothing() {
    let w = world("incomplete").await;
    w.hear(&[song("The Placeholders", "Blank Two")]).await;
    w.run().await;
    w.fake.state().songs.clear();
    w.fake.state().no_track_total = true;
    for _ in 0..3 {
        let report = w.run_again().await;
        assert!(matches!(report.expectation(), Expectation::Unmet(_)));
    }
    assert_eq!(w.matches().await.len(), 1);
    assert_eq!(
        w.one("SELECT COUNT(*) FROM track WHERE missing_runs > 0")
            .await,
        0
    );
}

#[tokio::test]
async fn an_empty_listing_drops_nothing_at_once() {
    let w = world("empty").await;
    w.hear(&[song("The Placeholders", "Blank Two")]).await;
    w.run().await;
    w.fake.state().songs.clear();
    w.run_again().await;
    assert_eq!(w.matches().await.len(), 1);
}

/// 1,200 tracks on three pages.
fn many() -> Vec<Value> {
    (0..1_200)
        .map(|i| {
            json!({ "id": format!("{i:05}"), "libraryId": 1, "path": format!("{i}.flac"),
                "title": format!("Blank {i}"), "artist": "The Placeholders", "album": "Lorem",
                "duration": 60.0, "trackNumber": 1 })
        })
        .collect()
}

#[tokio::test]
async fn a_failing_run_keeps_what_there_is_and_the_next_one_finishes() {
    let w = world("failing").await;
    w.hear(&[song("The Placeholders", "Blank 1100")]).await;
    w.fake.state().songs = many();
    w.fake.state().track_page_fails = Some(2);
    let report = w.run().await;
    assert!(matches!(report.expectation(), Expectation::Unmet(_)));
    assert_eq!(report.failed(), 1);
    assert_eq!(w.one("SELECT COUNT(*) FROM track").await, 500);
    assert_eq!(
        w.one("SELECT COUNT(*) FROM song_track").await,
        0,
        "not matched against half a library"
    );
    // Due again at once.
    let report = w.run().await;
    assert_eq!(counter(&report, "tracks"), 1_200);
    assert_eq!(counter(&report, "tracks_new"), 700);
    assert_eq!(w.matches().await.len(), 1);

    // With a whole listing behind it, a failing one changes no match.
    let next = w.fake.state().track_pages + 2;
    w.fake.state().track_page_fails = Some(next);
    w.hear(&[song("The Placeholders", "Blank 1101")]).await;
    let report = w.run_again().await;
    assert_eq!(report.failed(), 1);
    assert_eq!(w.matches().await.len(), 2);
    assert_eq!(
        w.one("SELECT COUNT(*) FROM track WHERE missing_runs > 0")
            .await,
        0
    );
}

#[tokio::test]
async fn a_list_that_moves_while_it_is_read_is_incomplete() {
    let w = world("moving").await;
    w.hear(&[song("The Placeholders", "Blank 1")]).await;
    w.fake.state().songs = many();
    let mut found = many().remove(0);
    found["id"] = json!("00000a");
    found["path"] = json!("found.flac");
    w.fake.state().found_while_listing = vec![found];
    let report = w.run().await;
    let Expectation::Unmet(why) = report.expectation() else {
        panic!("{:?}", report.expectation());
    };
    assert!(why.contains("incomplete"), "{why}");
    assert_eq!(w.matches().await, [], "never read whole");
    // Due again at once.
    assert_eq!(counter(&w.run().await, "tracks"), 1_201);
    assert_eq!(w.matches().await.len(), 1);

    // Again, and the track that comes twice is not known yet.
    let mut songs = many();
    songs[499]["id"] = json!("00499a");
    songs[499]["path"] = json!("other.flac");
    songs[499]["title"] = json!("Blank other");
    let mut found = many().remove(0);
    found["id"] = json!("00000b");
    found["path"] = json!("found too.flac");
    w.fake.state().songs = songs;
    w.fake.state().found_while_listing = vec![found];
    let report = w.run_again().await;
    assert_eq!(report.failed(), 0);
    assert!(matches!(report.expectation(), Expectation::Unmet(_)));
    assert_eq!(
        w.one("SELECT COUNT(*) FROM track WHERE remote_id = '00499a'")
            .await,
        1
    );
}

#[tokio::test]
async fn a_cancelled_run_stops_and_leaves_the_state() {
    let w = world("cancelled").await;
    w.hear(&[song("The Placeholders", "Blank Two")]).await;
    w.run().await;
    w.later(13).await;
    let cancel = CancellationToken::new();
    cancel.cancel();
    let ctx = JobContext {
        db: w.db.clone(),
        payload: json!({}),
        cancel,
    };
    let stopped = w.jobs.run(JobKind::TracksSync, ctx).await;
    assert!(matches!(stopped, Err(JobError::Cancelled)), "{stopped:?}");
    assert_eq!(w.matches().await.len(), 1);
}

#[tokio::test]
async fn a_server_music_is_not_heard_on_is_left_alone() {
    let w = world("unwatched").await;
    w.hear(&[song("The Placeholders", "Blank Two")]).await;
    sqlx::query("DELETE FROM service_role")
        .execute(w.db.pool())
        .await
        .unwrap();
    assert!(!w.jobs.has_work(JobKind::TracksSync, &w.db).await.unwrap());
    let report = w.run().await;
    assert!(matches!(report.expectation(), Expectation::NotApplicable));
    assert_eq!(w.fake.state().track_pages, 0);
}

#[tokio::test]
async fn a_member_takes_the_matches_along() {
    let w = world("member").await;
    w.hear(&[song("The Placeholders", "Blank Two")]).await;
    w.run().await;
    w.db.delete_plays(w.mia).await.unwrap();
    assert_eq!(w.one("SELECT COUNT(*) FROM song_track").await, 0);
    let report = w.run().await;
    assert_eq!(counter(&report, "songs_by_names"), 0);
}

/// Everything logged, at every level.
struct Log(Arc<Mutex<String>>);

struct Fields<'a>(&'a mut String);

impl Visit for Fields<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        use std::fmt::Write;
        let _ = writeln!(self.0, "{field}={value:?}");
    }
}

impl tracing::Subscriber for Log {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, span: &span::Attributes<'_>) -> span::Id {
        span.record(&mut Fields(&mut self.0.lock().unwrap()));
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, values: &span::Record<'_>) {
        values.record(&mut Fields(&mut self.0.lock().unwrap()));
    }
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        event.record(&mut Fields(&mut self.0.lock().unwrap()));
    }
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

#[tokio::test]
async fn neither_logs_nor_reports_name_a_track_or_a_member() {
    let w = world("logs").await;
    w.hear(&[
        song("The Placeholders", "Blank Two"),
        song("Dummy & Co", "Unheard Of"),
    ])
    .await;
    let log = Arc::new(Mutex::new(String::new()));
    let _guard = tracing::subscriber::set_default(Log(log.clone()));
    let mut reports = vec![w.run().await];
    // Another test may have met a log line first, when nobody listened.
    tracing::callsite::rebuild_interest_cache();
    w.fake.state().songs[1]["title"] = json!("Blank Renamed");
    reports.push(w.run_again().await);
    // An answer that does not parse is not quoted either.
    w.fake.state().songs[1]["title"] = json!(["Blank Wrong"]);
    reports.push(w.run_again().await);
    assert_eq!(reports[2].failed(), 1);
    let logged = log.lock().unwrap().clone();
    assert!(logged.contains("tracks listed"), "{logged}");
    let report = format!("{reports:?}");
    for name in [
        "Blank",
        "Placeholder",
        "Dummy",
        "Unheard",
        "Lorem",
        "flac",
        "mia",
    ] {
        // The login names the account, which is the service's own.
        assert!(name == "mia" || !logged.contains(name), "{name}: {logged}");
        assert!(!report.contains(name), "{name}: {report}");
    }
    let (audited,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM audit_log WHERE details LIKE '%Blank%' OR details LIKE '%Placeh%'",
    )
    .fetch_one(w.db.pool())
    .await
    .unwrap();
    assert_eq!(audited, 0);
}

/// A generated library, made page by page.
struct Generated {
    tracks: u64,
    /// Every ID is another one than before.
    renumbered: bool,
}

impl TrackInventory for Generated {
    fn tracks(&self, from: u64) -> impl Future<Output = Result<TrackPage, AdapterError>> + Send {
        let end = (from + 500).min(self.tracks);
        let tracks: Vec<Track> = (from..end).map(|i| self.track(i)).collect();
        std::future::ready(Ok(TrackPage {
            listed: tracks.iter().map(|t| t.remote_id.clone()).collect(),
            tracks,
            total: Some(self.tracks),
            next: (end < self.tracks).then_some(end),
        }))
    }
}

impl Generated {
    fn track(&self, i: u64) -> Track {
        let (artist, album) = (i / 60, i / 12);
        let id = |kind: u64, n: u64| Some(format!("{kind:08}-0000-4000-8000-{n:012}"));
        let with_ids = !i.is_multiple_of(3);
        let mark = if self.renumbered { "b" } else { "a" };
        Track {
            remote_id: format!("{mark}{i:021}"),
            library_id: "1".into(),
            path: format!("Placeholder Artist {artist}/Placeholder Album {album}/{i}.flac"),
            song: Song {
                artist: format!("Placeholder Artist {artist}"),
                // Titles repeat across artists, as they do.
                title: format!("Placeholder Title {}", i % 40_000),
                album: Some(format!("Placeholder Album {album}")),
                track_number: u32::try_from(i % 12 + 1).ok(),
                duration_ms: u32::try_from(180_000 + i % 90_000).ok(),
                recording_mbid: id(1, i).filter(|_| with_ids),
                release_mbid: id(2, album).filter(|_| with_ids),
                release_group_mbid: id(3, album).filter(|_| with_ids),
                artist_names: vec![Some(format!("Placeholder Artist {artist}"))],
                artist_mbids: Vec::new(),
            },
            disc_number: Some(1),
            album_artist: Some(format!("Placeholder Artist {artist}")),
            year: Some(2000),
            genres: vec!["Ambient".into(), "Drone".into()],
            compilation: false,
            file: Some(format!("{i} 2026")),
        }
    }
}

/// Not a check but a measurement: `cargo test --release -p starr-worker
/// track_sync_speed -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "measures on a generated library, needs a release build"]
async fn track_sync_speed() {
    let (_dir, db, mia) = database("speed").await;
    let service = add_service(&db, &CredentialKey::ephemeral(), "http://music.invalid").await;
    // A third of the songs comes with IDs, the others with names only (as from
    // Spotify); one in four of those is not in the library.
    let library = Generated {
        tracks: 100_000,
        renumbered: false,
    };
    let mut tx = db.pool().begin().await.unwrap();
    for i in 0..25_000_u64 {
        let mut song = library.track(i * 4).song;
        if i % 4 == 0 {
            song.title.push_str(" (Remix)");
        }
        if i % 3 != 1 {
            song.recording_mbid = None;
            song.release_mbid = None;
            song.release_group_mbid = None;
        }
        sqlx::query(
            "INSERT INTO song (artist, title, album, track_number, duration_ms, recording_mbid,
                 release_mbid, release_group_mbid) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(song.artist)
        .bind(song.title)
        .bind(song.album)
        .bind(song.track_number)
        .bind(song.duration_ms)
        .bind(song.recording_mbid)
        .bind(song.release_mbid)
        .bind(song.release_group_mbid)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 300000)
         INSERT INTO play (member_id, played_at, song_id, source)
         SELECT ?, 1420070400 + i * 1000, 1 + i % 25000, 1 FROM n",
    )
    .bind(mia)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let cancel = CancellationToken::new();
    let mut now = Utc::now();
    let renumbered = Generated {
        tracks: 100_000,
        renumbered: true,
    };
    for (what, library) in [
        ("first listing", &library),
        ("nothing changed", &library),
        ("every ID changed", &renumbered),
    ] {
        let start = Instant::now();
        let counts = super::tracks::list(&db, library, service, now, &cancel)
            .await
            .unwrap()
            .unwrap();
        let listed = start.elapsed();
        let start = Instant::now();
        super::tracks::match_songs(&db, service, &cancel)
            .await
            .unwrap();
        let matched = start.elapsed();
        let start = Instant::now();
        let totals = db.match_totals(service).await.unwrap();
        println!(
            "{what}: listed and stored in {listed:?}, matched in {matched:?}, \
             totals in {:?}\n  {counts:?}\n  {totals:?}",
            start.elapsed()
        );
        now += TimeDelta::hours(13);
    }
    let start = Instant::now();
    db.delete_service(service, now).await.unwrap();
    println!("service deleted in {:?}", start.elapsed());
}
