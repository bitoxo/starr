//! The admins' switch of the sound analysis. What it measures is the
//! worker's (its own tests).
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::{Req, TestApp, TestResponse, get, setup_admin, t0, test_app};
use serde_json::{Value, json};
use starr_core::adapters::SecretClass;
use starr_core::members::Category;
use starr_core::plays::Song;
use starr_core::tracks::Track;
use starr_db::services::{NewServiceInstance, StoredCredential};
use starr_db::tracks::TrackWrite;

const PATH: &str = "/api/v1/audio-analysis";

struct World {
    app: TestApp,
    admin: String,
}

async fn world(adapter_type: &str) -> World {
    let app = test_app().await;
    let admin = setup_admin(&app).await;
    let db = &app.state.db;
    db.set_category_enabled(Category::Music, true, t0())
        .await
        .unwrap();
    let new = NewServiceInstance {
        adapter_type,
        name: "Music",
        base_url: "http://music:4533",
        public_url: None,
        credential: &StoredCredential {
            ciphertext: b"sealed".to_vec(),
            recipient: "age1test".to_owned(),
            class: SecretClass::ServiceCredential,
        },
    };
    let service = db.create_service(&new, t0()).await.unwrap().id;
    sqlx::query(
        "INSERT INTO service_role (category, kind, service_instance_id, created_at, updated_at)
         VALUES ('music', 'consume', ?1, '2026-11-01T00:00:00.000Z', '2026-11-01T00:00:00.000Z')",
    )
    .bind(service)
    .execute(db.pool())
    .await
    .unwrap();
    let track = Track {
        remote_id: "secret-id".into(),
        library_id: "1".into(),
        path: "Secret/1.flac".into(),
        song: Song {
            artist: "Secret Artist".into(),
            title: "Secret Song".into(),
            album: None,
            track_number: None,
            duration_ms: Some(200_000),
            recording_mbid: None,
            release_mbid: None,
            release_group_mbid: None,
            artist_names: Vec::new(),
            artist_mbids: Vec::new(),
        },
        disc_number: None,
        album_artist: None,
        year: None,
        genres: Vec::new(),
        compilation: false,
        file: Some("1 2026".into()),
    };
    let track = [TrackWrite {
        id: None,
        track: &track,
    }];
    db.store_tracks(service, &track).await.unwrap();
    World { app, admin }
}

fn body(on: bool, start: &str, end: &str) -> Value {
    json!({ "on": on, "start": start, "end": end, "timeZone": "Europe/Vienna" })
}

impl World {
    async fn get(&self) -> TestResponse {
        let res = get(PATH).cookie(&self.admin).send(&self.app).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res
    }

    async fn put(&self, body: Value) -> TestResponse {
        let req = Req::new(Method::PUT, PATH, Some(body));
        req.cookie(&self.admin).send(&self.app).await
    }

    async fn queued(&self, kind: &str) -> bool {
        let key = format!("kind:{kind}");
        self.app.state.db.job_queued(&key).await.unwrap()
    }
}

/// t0 is noon on November 1, 2026 (UTC).
#[tokio::test]
async fn off_by_default_and_on_it_waits_for_the_night() {
    let world = world("navidrome").await;
    let off = world.get().await.body;
    assert_eq!(
        off,
        json!({
            "on": false, "start": "01:00", "end": "06:00", "timeZone": null,
            "state": "off", "opensAt": null, "closesAt": null, "problem": null,
            "tracks": { "total": 1, "measured": 0, "waiting": 1, "unreadable": 0, "tooLong": 0 },
            "nightsLeft": null,
        })
    );
    let res = world.put(body(true, "01:00", "06:00")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["state"], "waiting");
    assert_eq!(res.body["timeZone"], "Europe/Vienna");
    assert_eq!(res.body["opensAt"], "2026-11-02T00:00:00Z");
    assert_eq!(res.body["closesAt"], "2026-11-02T05:00:00Z");
    assert!(!res.raw.contains("ecret"), "{}", res.raw);
    // The tracks may have to be listed first; measured is at night only.
    assert!(world.queued("tracks.sync").await);
    assert!(!world.queued("audio.analyse").await);

    let res = world.put(body(true, "22:30", "14:00")).await;
    assert_eq!(res.body["opensAt"], "2026-10-31T21:30:00Z");
    assert!(world.queued("audio.analyse").await, "it is time already");

    let off = world.put(body(false, "22:30", "14:00")).await.body;
    assert_eq!(
        (&off["state"], &off["start"]),
        (&json!("off"), &json!("22:30"))
    );
}

#[tokio::test]
async fn changes_are_in_the_audit_log_and_repeats_are_not() {
    let world = world("navidrome").await;
    for change in [
        body(true, "01:00", "06:00"),
        body(true, "01:00", "06:00"),
        body(true, "02:00", "06:00"),
        body(false, "02:00", "06:00"),
    ] {
        assert_eq!(world.put(change).await.status, StatusCode::OK);
    }
    let audit = world.app.state.db.recent_audit(20).await.unwrap();
    let mut entries: Vec<(&str, &str)> = audit
        .iter()
        .filter(|entry| entry.action.starts_with("audio_analysis."))
        .map(|entry| (&*entry.action, entry.details.as_deref().unwrap()))
        .collect();
    entries.sort_unstable();
    let details =
        |start| format!(r#"{{"end":"06:00","start":"{start}:00","timeZone":"Europe/Vienna"}}"#);
    let (one, two) = (details("01"), details("02"));
    assert_eq!(
        entries,
        [
            ("audio_analysis.change", &*two),
            ("audio_analysis.off", &*two),
            ("audio_analysis.on", &*one),
        ]
    );
}

#[tokio::test]
async fn what_makes_no_window_is_refused() {
    let world = world("navidrome").await;
    for (start, end) in [("01:00", "01:00"), ("1:00", "06:00"), ("01:00", "24:00")] {
        let res = world.put(body(true, start, end)).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(res.code(), "validation.time_of_day", "{start} {end}");
    }
    let mut nowhere = body(true, "01:00", "06:00");
    nowhere["timeZone"] = json!("Nowhere/At_All");
    let res = world.put(nowhere).await;
    assert_eq!(res.code(), "validation.time_zone");
    assert_eq!(world.get().await.body["on"], false);
}

#[tokio::test]
async fn it_cannot_be_turned_on_without_a_server_that_hands_out_its_files() {
    let world = world("jellyfin").await;
    let res = world.put(body(true, "01:00", "06:00")).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.code(), "audio_analysis.unavailable");
}

#[tokio::test]
async fn paused_writes_do_not_keep_it_from_reading() {
    let world = world("navidrome").await;
    sqlx::query("UPDATE service_instance SET writes_paused_at = '2026-11-01T00:00:00.000Z'")
        .execute(world.app.state.db.pool())
        .await
        .unwrap();
    let res = world.put(body(true, "01:00", "06:00")).await;
    assert_eq!(res.body["state"], "waiting", "{}", res.raw);
}

impl World {
    /// Whether the Inbox tells that it exists; that never counts.
    async fn hinted(&self) -> bool {
        let res = get("/api/v1/admin/attention").cookie(&self.admin);
        let body = res.send(&self.app).await.body;
        assert_eq!(body["total"], body["items"].as_array().unwrap().len());
        body["soundAnalysisHint"].as_bool().unwrap()
    }

    async fn sql(&self, sql: &'static str) {
        sqlx::query(sql)
            .execute(self.app.state.db.pool())
            .await
            .unwrap();
    }

    async fn checked(&self) {
        self.sql("UPDATE service_instance SET last_check_at = '2026-11-01T11:55:00.000Z'")
            .await;
    }

    async fn dismiss(&self, cookie: &str) -> StatusCode {
        let req = Req::new(Method::DELETE, "/api/v1/audio-analysis/hint", None);
        req.cookie(cookie).send(&self.app).await.status
    }
}

#[tokio::test]
async fn the_inbox_tells_of_it_once_it_could_be_turned_on() {
    let world = world("navidrome").await;
    assert!(!world.hinted().await, "the server was never checked");
    world.checked().await;
    assert!(world.hinted().await);

    world
        .sql("UPDATE service_instance SET last_error = 'transient'")
        .await;
    assert!(!world.hinted().await, "it does not answer");
    world.checked().await;
    world
        .sql("UPDATE service_instance SET last_error = NULL")
        .await;
    let music = async |on| {
        let db = &world.app.state.db;
        let set = db.set_category_enabled(Category::Music, on, t0());
        set.await.unwrap();
    };
    music(false).await;
    assert!(!world.hinted().await, "music is off");
    music(true).await;
    assert!(world.hinted().await);

    // Whoever turned it on once knows it.
    world.put(body(true, "01:00", "06:00")).await;
    assert!(!world.hinted().await);
    world.put(body(false, "01:00", "06:00")).await;
    assert!(!world.hinted().await);
}

/// Whoever set the hours was there, turned on or not.
#[tokio::test]
async fn there_is_no_hint_once_the_hours_were_set() {
    let world = world("navidrome").await;
    world.checked().await;
    assert!(world.hinted().await);
    world.put(body(false, "02:00", "05:00")).await;
    assert!(!world.hinted().await);
}

#[tokio::test]
async fn the_hint_never_returns_once_an_admin_dismissed_it() {
    let world = world("navidrome").await;
    world.checked().await;
    assert!(world.hinted().await);
    for _ in 0..2 {
        assert_eq!(world.dismiss(&world.admin).await, StatusCode::NO_CONTENT);
        assert!(!world.hinted().await);
    }
}

#[tokio::test]
async fn there_is_no_hint_without_a_server_that_hands_out_its_files() {
    let world = world("jellyfin").await;
    world.checked().await;
    assert!(!world.hinted().await);
}

#[tokio::test]
async fn members_get_nowhere_near_it() {
    let world = world("navidrome").await;
    let member = json!({ "username": "mia", "email": "mia@example.org", "entitlements": [] });
    let res = common::post("/api/v1/members", member).cookie(&world.admin);
    let res = res.send(&world.app).await;
    let link = res.body["setPasswordLink"]["url"].as_str().unwrap();
    let token = link.rsplit('/').next().unwrap();
    let password = json!({ "password": "member password 1" });
    let path = format!("/api/v1/password-tokens/{token}");
    let res = common::post(&path, password).send(&world.app).await;
    let mia = res.session_cookie().unwrap();
    for (method, body) in [
        (Method::GET, None),
        (Method::PUT, Some(body(true, "01:00", "06:00"))),
    ] {
        let res = Req::new(method, PATH, body).cookie(&mia).send(&world.app);
        assert_eq!(res.await.status, StatusCode::FORBIDDEN);
    }
    assert_eq!(world.dismiss(&mia).await, StatusCode::FORBIDDEN);
}
