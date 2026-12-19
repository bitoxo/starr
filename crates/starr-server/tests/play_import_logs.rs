//! No listening data in logs, in its own test binary (the capture is
//! process-wide): uploading a file of past plays, refused files, the import
//! and a failing database never put a song, an artist or a personal field of
//! the file into the logs (even at TRACE), an answer, the run report or the
//! run's error.
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode};
use common::{PEER, PUBLIC_URL, Req, TestApp, post, setup_admin, test_app};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use starr_core::jobs::{JobKind, Report};
use starr_worker::play_uploads::PlayUploads;
use starr_worker::secrets::CredentialKey;
use starr_worker::{JobContext, JobError, JobHandler, SystemJobs};
use tower::ServiceExt;

const ARTIST: &str = "Secretartist";
const TITLE: &str = "Secretsong";
const ALBUM: &str = "Secretalbum";
/// What else the file says about the member.
const PERSONAL: [&str; 4] = ["192.0.2.77", "Secretland", "Secretdevice", "secretuser"];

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

fn entry(title: &str) -> Value {
    json!({ "ts": "2020-05-01T10:00:00Z", "ms_played": 60_000,
        "ip_addr": PERSONAL[0], "conn_country": PERSONAL[1],
        "platform": PERSONAL[2], "username": PERSONAL[3],
        "master_metadata_track_name": title, "master_metadata_album_artist_name": ARTIST,
        "master_metadata_album_album_name": ALBUM })
}

async fn member(app: &TestApp) -> String {
    let admin = setup_admin(app).await;
    let res = post(
        "/api/v1/members",
        json!({ "username": "mia", "email": "mia@example.org" }),
    )
    .cookie(&admin)
    .send(app)
    .await;
    let link = res.body["setPasswordLink"]["url"].as_str().unwrap();
    let path = format!(
        "/api/v1/password-tokens/{}",
        link.rsplit('/').next().unwrap()
    );
    let res = post(&path, json!({ "password": "member password 1" }))
        .send(app)
        .await;
    res.session_cookie().unwrap()
}

/// Upload `content` and return the answer's status and text.
async fn upload(app: &TestApp, cookie: &str, content: String) -> (StatusCode, String) {
    let mut req = Request::post("/api/v1/me/plays/import")
        .header("origin", PUBLIC_URL)
        .header("cookie", cookie)
        .body(Body::from(content))
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo::<std::net::SocketAddr>(PEER.parse().unwrap()));
    let res = app.router.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

/// Upload two plays, confirm them and run the job. Adds all answers to
/// `said`.
async fn import(
    app: &TestApp,
    cookie: &str,
    dir: &Path,
    said: &mut String,
) -> Result<Report, JobError> {
    let file = json!([entry(TITLE), entry(&format!("{TITLE} two"))]);
    let (status, body) = upload(app, cookie, file.to_string()).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = serde_json::from_str::<Value>(&body).unwrap()["id"].clone();
    let res = post("/api/v1/me/plays/import/confirm", json!({ "id": id }))
        .cookie(cookie)
        .send(app)
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    said.push_str(&(body + &res.raw));
    let ctx = JobContext {
        db: app.state.db.clone(),
        payload: json!({}),
        cancel: tokio_util::sync::CancellationToken::new(),
    };
    SystemJobs::new(CredentialKey::load(&dir.join("secret.key")).unwrap())
        .with_play_uploads(PlayUploads::new(dir.join("imports")))
        .run(JobKind::ListeningImport, ctx)
        .await
}

#[tokio::test]
async fn what_a_file_says_stays_out_of_logs_answers_and_reports() {
    let capture = Capture(Arc::default());
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // Global, not for this thread only: SQLite works on threads of its own.
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let dir = std::env::temp_dir().join(format!("starr-import-logs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = test_app().await;
    app.state = app
        .state
        .with_play_uploads(PlayUploads::new(dir.join("imports")));
    app.router = starr_server::app(app.state.clone());
    let mia = member(&app).await;
    let db = app.state.db.pool();

    let mut said = String::new();
    let odd = json!([entry(&TITLE.repeat(51)), { "ts": TITLE, "ms_played": ARTIST }]);
    let broken = json!([entry(TITLE)]).to_string().replace("60000", TITLE);
    for refused in [odd.to_string(), broken, format!("{TITLE}{ARTIST}")] {
        let (status, body) = upload(&app, &mia, refused).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        said.push_str(&body);
    }
    let report = import(&app, &mia, &dir, &mut said).await.unwrap();
    assert_eq!(report.counter("plays_added"), Some(2));
    said.push_str(&serde_json::to_string(&report).unwrap());
    let stored: Vec<(String,)> =
        sqlx::query_as("SELECT artist || title || coalesce(album, '') FROM song")
            .fetch_all(db)
            .await
            .unwrap();
    assert_eq!(stored.len(), 2);
    for personal in PERSONAL {
        assert!(!stored.iter().any(|(row,)| row.contains(personal)));
    }

    let res = Req::new(Method::DELETE, "/api/v1/me/plays", None)
        .cookie(&mia)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    // The database refuses the next play.
    sqlx::query(
        "CREATE TRIGGER broken BEFORE INSERT ON play BEGIN SELECT RAISE(ABORT, 'broken'); END",
    )
    .execute(db)
    .await
    .unwrap();
    let error = import(&app, &mia, &dir, &mut said).await.unwrap_err();
    assert!(error.to_string().contains("broken"), "{error}");
    said.push_str(&error.to_string());

    let logs = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("INSERT INTO play"), "the capture must work");
    for secret in [ARTIST, TITLE, ALBUM].iter().chain(&PERSONAL) {
        assert!(!logs.contains(secret), "`{secret}` reached the logs");
        assert!(!said.contains(secret), "`{secret}` in {said}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
