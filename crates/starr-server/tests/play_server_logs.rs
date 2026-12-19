//! Importing plays from a music server: neither password, user name and
//! session nor what was played shows up in a log, whatever the level, in an
//! answer, the audit log or a run report. One test binary of its own,
//! because the capture is global.
#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use chrono::Utc;
use common::{Req, TestApp, get, post, setup_admin, test_app};
use serde_json::json;
use starr_adapter_kit::contract::navidrome_plays::NavidromePlaysFake;
use starr_core::adapters::SecretClass;
use starr_core::jobs::JobKind;
use starr_db::services::{NewServiceInstance, StoredCredential};
use starr_worker::secrets::{CredentialKey, CredentialSealer};
use starr_worker::{JobContext, JobHandler, SystemJobs};

const USER: &str = "umbrella-quokka";
const PASSWORD: &str = "marmalade-zeppelin";
/// What the fake calls the session of [`USER`] starts like this.
const SESSION: &str = "session-of-";
const PLAYED: [&str; 4] = ["Placeholders", "Blank One", "Lorem", "Sample Trio"];

#[derive(Clone)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A member with music, and the server that plays it.
async fn member(app: &TestApp, fake: &NavidromePlaysFake, dir: &Path) -> (String, i64) {
    let admin = setup_admin(app).await;
    let key = CredentialKey::init(&app.state.db, &dir.join("secret.key"))
        .await
        .unwrap();
    let sealer = CredentialSealer::parse(key.recipient()).unwrap();
    let (recipient, ciphertext) = sealer
        .seal(&"not used".to_owned().into())
        .unwrap()
        .into_parts();
    let credential = StoredCredential {
        ciphertext,
        recipient,
        class: SecretClass::ServiceCredential,
    };
    let new = NewServiceInstance {
        adapter_type: "navidrome",
        name: "Our music",
        base_url: &fake.server.uri(),
        public_url: None,
        credential: &credential,
    };
    let service = app.state.db.create_service(&new, Utc::now()).await.unwrap();
    let enable = Req::new(
        Method::PATCH,
        "/api/v1/categories/music",
        Some(json!({ "enabled": true })),
    );
    enable.cookie(&admin).send(app).await;
    let role = json!({ "kind": "consume", "serviceId": service.id });
    let res = post("/api/v1/categories/music/roles", role)
        .cookie(&admin)
        .send(app)
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let body = json!({ "username": "mia", "email": "mia@example.org",
        "entitlements": [{ "category": "music", "enabled": true, "requestMode": "approval" }] });
    let res = post("/api/v1/members", body).cookie(&admin).send(app).await;
    let link = res.body["setPasswordLink"]["url"].as_str().unwrap();
    let token = link.rsplit('/').next().unwrap();
    let res = post(
        &format!("/api/v1/password-tokens/{token}"),
        json!({ "password": "member password 1" }),
    )
    .send(app)
    .await;
    (res.session_cookie().unwrap(), service.id)
}

#[tokio::test]
async fn the_login_and_what_was_played_stay_out_of_logs_answers_and_reports() {
    let capture = Capture(Arc::default());
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // Global, not for this thread only: SQLite works on threads of its own.
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let dir = std::env::temp_dir().join(format!("starr-server-logs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let app = test_app().await;
    let fake = NavidromePlaysFake::start(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../adapters/navidrome/fixtures/0.65.0/recorded"
    ))
    .await;
    USER.clone_into(&mut fake.state().account("mia").name);
    let (mia, service) = member(&app, &fake, &dir).await;
    // The worker goes by the real clock.
    let jobs = SystemJobs::new(CredentialKey::load(&dir.join("secret.key")).unwrap());

    let mut said = String::new();
    // Refused, then accepted.
    for (password, state) in [("marmalade-zeppelin-2", "failed"), (PASSWORD, "done")] {
        PASSWORD.clone_into(&mut fake.state().account(USER).password);
        let body = json!({ "serviceId": service, "username": USER, "password": password });
        let res = post("/api/v1/me/plays/import/servers", body)
            .cookie(&mia)
            .send(&app)
            .await;
        assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
        said.push_str(&res.raw);
        sqlx::query("UPDATE play_import_login SET expires_at = '9999-12-31T00:00:00.000Z'")
            .execute(app.state.db.pool())
            .await
            .unwrap();
        let ctx = JobContext {
            db: app.state.db.clone(),
            payload: json!({}),
            cancel: tokio_util::sync::CancellationToken::new(),
        };
        let report = jobs.run(JobKind::ListeningImport, ctx).await.unwrap();
        said.push_str(&serde_json::to_string(&report).unwrap());
        let res = get("/api/v1/me/plays/import").cookie(&mia).send(&app).await;
        assert_eq!(res.body["import"]["state"], state, "{}", res.raw);
        said.push_str(&res.raw);
    }
    // Answers to bodies that do not parse quote nothing either.
    for body in [
        json!({ "serviceId": PASSWORD, "username": USER, "password": PASSWORD }),
        json!({ "serviceId": service, "username": USER, "password": [PASSWORD] }),
        json!({ "serviceId": service, "username": USER, PASSWORD: PASSWORD }),
    ] {
        let res = post("/api/v1/me/plays/import/servers", body)
            .cookie(&mia)
            .send(&app)
            .await;
        assert!(res.status.is_client_error(), "{}", res.raw);
        said.push_str(&res.raw);
    }
    let audit: Vec<(String,)> =
        sqlx::query_as("SELECT json_array(action, actor_name, target, details) FROM audit_log")
            .fetch_all(app.state.db.pool())
            .await
            .unwrap();
    said.extend(audit.into_iter().map(|(entry,)| entry));
    assert!(said.contains("plays.import_from_server"));
    let _ = std::fs::remove_dir_all(&dir);

    let logs = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("logging in for a play history failed"));
    // `wiremock` logs the requests it serves; what Starr says is the rest.
    let logs: Vec<&str> = logs.lines().filter(|l| !l.contains("wiremock")).collect();
    for secret in [USER, PASSWORD, SESSION].iter().chain(&PLAYED) {
        assert!(!said.contains(secret), "{secret} in an answer or report");
        let line = logs.iter().find(|line| line.contains(secret));
        assert_eq!(line, None, "{secret} in a log");
    }
}
