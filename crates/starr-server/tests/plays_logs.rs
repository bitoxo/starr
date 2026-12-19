//! No listening data in logs, in its own test binary (the capture is
//! process-wide): receiving plays, refused submissions and a failing
//! database never put a song, an artist or the token into the logs, even at
//! TRACE.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use common::{Req, get, post, setup_admin, t0, test_app};
use serde_json::{Value, json};

const ARTIST: &str = "Secretartist";
const TITLE: &str = "Secretsong";
const ALBUM: &str = "Secretalbum";
const SUBMIT: &str = "/listenbrainz/1/submit-listens";

#[derive(Clone)]
struct Capture(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn listen(at: i64) -> Value {
    json!({ "listen_type": "single", "payload": [{
        "listened_at": at,
        "track_metadata": { "artist_name": ARTIST, "track_name": TITLE, "release_name": ALBUM,
            "additional_info": { "artist_names": [ARTIST] } }
    }]})
}

#[tokio::test]
async fn songs_artists_and_tokens_never_reach_the_logs() {
    let capture = Capture(Arc::default());
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // Global, not for this thread only: SQLite works on threads of its own.
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let app = test_app().await;
    let admin = setup_admin(&app).await;
    let res = post(
        "/api/v1/members",
        json!({ "username": "mia", "email": "mia@example.org" }),
    )
    .cookie(&admin)
    .send(&app)
    .await;
    let link = res.body["setPasswordLink"]["url"].as_str().unwrap();
    let path = format!(
        "/api/v1/password-tokens/{}",
        link.rsplit('/').next().unwrap()
    );
    let res = post(&path, json!({ "password": "member password 1" }))
        .send(&app)
        .await;
    let mia = res.session_cookie().unwrap();
    let res = post("/api/v1/me/plays/token", json!({}))
        .cookie(&mia)
        .send(&app)
        .await;
    let token = res.body["token"].as_str().unwrap().to_owned();
    let send = |req: Req| {
        req.origin(None)
            .header("authorization", &format!("Token {token}"))
            .send(&app)
    };

    let at = t0().timestamp();
    assert_eq!(send(post(SUBMIT, listen(at))).await.status, StatusCode::OK);
    assert_eq!(
        send(get("/listenbrainz/1/validate-token")).await.status,
        StatusCode::OK
    );
    for refused in [listen(0), json!(TITLE), json!({ "listen_type": TITLE })] {
        let res = send(post(SUBMIT, refused)).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST, "{}", res.raw);
    }
    let mut too_long = listen(at);
    too_long["payload"][0]["track_metadata"]["track_name"] = json!(TITLE.repeat(51));
    let res = send(post(SUBMIT, too_long)).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "{}", res.raw);
    // The database refuses the next play.
    sqlx::query(
        "CREATE TRIGGER broken BEFORE INSERT ON play BEGIN SELECT RAISE(ABORT, 'broken'); END",
    )
    .execute(app.state.db.pool())
    .await
    .unwrap();
    let res = send(post(SUBMIT, listen(at - 300))).await;
    assert_eq!(res.status, StatusCode::INTERNAL_SERVER_ERROR, "{}", res.raw);
    assert_eq!(res.body["code"], 500, "{}", res.raw);
    // An export, and one that breaks off at an unreadable song.
    let export = || get("/api/v1/me/plays/export").cookie(&mia);
    assert!(export().send(&app).await.raw.contains(TITLE));
    sqlx::query("UPDATE song SET artist_names = ?")
        .bind(format!("{{\"{ARTIST}\":1}}"))
        .execute(app.state.db.pool())
        .await
        .unwrap();
    let broken = tokio::spawn({
        let (router, req) = (app.router.clone(), export());
        async move { common::send_to(&router, req).await }
    });
    assert!(broken.await.is_err(), "the body must fail");
    for path in ["/api/v1/me/plays", "/api/v1/me/plays/token"] {
        let res = Req::new(Method::DELETE, path, None)
            .cookie(&mia)
            .send(&app)
            .await;
        assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    }

    let logs = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("INSERT INTO play"), "the capture must work");
    assert!(logs.contains("broken"), "the failure itself is logged");
    assert!(logs.contains("an export of plays broke off"), "{logs}");
    for secret in [ARTIST, TITLE, ALBUM, &token] {
        assert!(!logs.contains(secret), "`{secret}` reached the logs");
    }
}
