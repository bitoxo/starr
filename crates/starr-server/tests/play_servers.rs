//! Importing the plays a music server recorded for a member's account:
//! which servers are offered, who may do it, and what the member reads.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use chrono::TimeDelta;
use common::services::{Env, env};
use common::{Req, TestResponse, get, post};
use serde_json::{Value, json};
use starr_adapter_kit::contract::navidrome_plays::NavidromePlaysFake;

const IMPORT: &str = "/api/v1/me/plays/import";
const SERVERS: &str = "/api/v1/me/plays/import/servers";
const PASSWORD: &str = "throwaway-1";

struct World {
    env: Env,
    fake: NavidromePlaysFake,
    service: i64,
    mia: String,
}

async fn member(env: &Env, username: &str, category: &str) -> String {
    let res = env
        .send(post(
            "/api/v1/members",
            json!({ "username": username, "email": format!("{username}@example.org"),
                    "entitlements": [{ "category": category, "enabled": true,
                                       "requestMode": "approval" }] }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let link = res.body["setPasswordLink"]["url"].as_str().unwrap();
    let token = link.rsplit('/').next().unwrap();
    post(
        &format!("/api/v1/password-tokens/{token}"),
        json!({ "password": "member password 1" }),
    )
    .send(&env.app)
    .await
    .session_cookie()
    .unwrap()
}

async fn world() -> World {
    let env = env().await;
    let fake = NavidromePlaysFake::start(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../adapters/navidrome/fixtures/0.65.0/recorded"
    ))
    .await;
    let patch = Req::new(
        Method::PATCH,
        "/api/v1/categories/music",
        Some(json!({ "enabled": true })),
    );
    env.send(patch).await;
    let res = env
        .send(post(
            "/api/v1/services",
            json!({ "adapterType": "navidrome", "name": "Our music",
                    "baseUrl": fake.server.uri(), "username": "mia", "password": PASSWORD }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    let service = res.body["service"]["id"].as_i64().unwrap();
    let res = env
        .send(post(
            "/api/v1/categories/music/roles",
            json!({ "kind": "consume", "serviceId": service }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let mia = member(&env, "mia", "music").await;
    // The service's own check.
    env.drain().await;
    World {
        env,
        fake,
        service,
        mia,
    }
}

impl World {
    /// Run the jobs. The worker goes by the real clock, the API by the
    /// test's.
    async fn drain(&self) {
        sqlx::query("UPDATE play_import_login SET expires_at = '9999-12-31T00:00:00.000Z'")
            .execute(self.env.app.state.db.pool())
            .await
            .unwrap();
        self.env.drain().await;
    }

    async fn as_member(&self, cookie: &str, req: Req) -> TestResponse {
        req.cookie(cookie).send(&self.env.app).await
    }

    async fn enter(&self, cookie: &str, password: &str) -> TestResponse {
        let body = json!({ "serviceId": self.service, "username": " mia ", "password": password });
        self.as_member(cookie, post(SERVERS, body)).await
    }

    async fn import(&self, cookie: &str) -> Value {
        let mut res = self.as_member(cookie, get(IMPORT)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body["import"].take()
    }

    async fn servers(&self, cookie: &str) -> Value {
        let mut res = self.as_member(cookie, get(SERVERS)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body["servers"].take()
    }

    async fn version(&self, version: &'static str) {
        sqlx::query("UPDATE service_instance SET detected_version = ?")
            .bind(version)
            .execute(self.env.app.state.db.pool())
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_member_enters_the_password_once_and_reads_the_result() {
    let w = world().await;
    assert_eq!(
        w.servers(&w.mia).await,
        json!([{ "id": w.service, "name": "Our music", "tooOld": false }])
    );
    let res = w.enter(&w.mia, PASSWORD).await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    let id = res.body["id"].clone();
    let waiting = json!({
        "id": id,
        "state": "waiting",
        "source": "musicServer",
        "service": { "id": w.service, "name": "Our music" },
        "failure": null,
        "uploadedAt": "2026-11-01T12:00:00Z",
        "finishedAt": null,
        "plays": 0,
        "shortPlays": 0,
        "firstPlayedAt": null,
        "lastPlayedAt": null,
        "leftOut": { "privateSession": 0, "notMusic": 0, "incomplete": 0, "notHeard": 0 },
        "processed": 0,
        "result": null
    });
    assert_eq!(res.body, waiting);
    assert_eq!(w.import(&w.mia).await, waiting);

    // One at a time, whatever the source.
    let res = w.enter(&w.mia, PASSWORD).await;
    assert_eq!(
        (res.status, res.code()),
        (StatusCode::CONFLICT, "plays.import_under_way")
    );

    w.drain().await;
    let done = w.import(&w.mia).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(
        (&done["plays"], &done["processed"]),
        (&json!(10), &json!(10))
    );
    assert_eq!(done["firstPlayedAt"], "2026-09-21T14:15:00Z");
    assert_eq!(
        done["result"],
        json!({ "added": 10, "alreadyThere": 0, "notStored": 0, "unreadable": 0 })
    );
    let plays = w.as_member(&w.mia, get("/api/v1/me/plays")).await;
    assert_eq!(plays.body["plays"], 10);
    assert_eq!(plays.body["spotifyUntil"], Value::Null);

    let audit = w.env.app.state.db.recent_audit(50).await.unwrap();
    let entries: Vec<_> = audit
        .iter()
        .filter(|e| e.action.starts_with("plays."))
        .collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, "plays.import_from_server");
    assert_eq!(entries[0].actor_name.as_deref(), Some("mia"));
    assert_eq!(
        entries[0].details.as_deref(),
        Some(&*format!("{{\"serviceId\":{}}}", w.service))
    );
}

#[tokio::test]
async fn a_member_ends_an_import_before_the_password_is_used() {
    let w = world().await;
    w.enter(&w.mia, PASSWORD).await;
    let end = Req::new(Method::DELETE, IMPORT, None);
    let res = w.as_member(&w.mia, end).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    assert_eq!(w.import(&w.mia).await, Value::Null);
    let logins = "SELECT COUNT(*) FROM play_import_login";
    let pool = w.env.app.state.db.pool();
    let (left,): (i64,) = sqlx::query_as(logins).fetch_one(pool).await.unwrap();
    assert_eq!(left, 0);
    w.drain().await;
    let plays = w.as_member(&w.mia, get("/api/v1/me/plays")).await;
    assert_eq!(plays.body["plays"], 0);
}

#[tokio::test]
async fn a_failed_import_says_why() {
    let w = world().await;
    w.enter(&w.mia, "wrong").await;
    w.drain().await;
    let failed = w.import(&w.mia).await;
    assert_eq!(
        (&failed["state"], &failed["failure"], &failed["result"]),
        (&json!("failed"), &json!("wrongLogin"), &Value::Null)
    );
    let res = w
        .as_member(&w.mia, Req::new(Method::DELETE, IMPORT, None))
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn only_servers_the_member_may_know_about_are_offered() {
    let w = world().await;
    // No music: the server is not mentioned, and its id is worth nothing.
    let films = member(&w.env, "noah", "movies").await;
    assert_eq!(w.servers(&films).await, json!([]));
    let res = w.enter(&films, PASSWORD).await;
    assert_eq!(
        (res.status, res.code()),
        (StatusCode::NOT_FOUND, "services.not_found")
    );
    // An admin has no listening history.
    for req in [
        get(SERVERS),
        post(
            SERVERS,
            json!({ "serviceId": w.service, "username": "a", "password": "b" }),
        ),
    ] {
        let res = w.env.send(req).await;
        assert_eq!(
            (res.status, res.code()),
            (StatusCode::FORBIDDEN, "auth.forbidden")
        );
    }
    let res = get(SERVERS).send(&w.env.app).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);

    // Another member's import is invisible.
    let kim = member(&w.env, "kim", "music").await;
    w.enter(&w.mia, PASSWORD).await;
    assert_eq!(w.import(&kim).await, Value::Null);

    // An old server takes no password.
    w.version("0.63.2.0").await;
    assert_eq!(w.servers(&kim).await[0]["tooOld"], true);
    let res = w.enter(&kim, PASSWORD).await;
    assert_eq!(
        (res.status, res.code()),
        (StatusCode::CONFLICT, "plays.import_server_too_old")
    );
    w.version("0.64.0.0").await;
    assert_eq!(w.servers(&kim).await[0]["tooOld"], false);
}

#[tokio::test]
async fn a_member_cannot_guess_passwords() {
    let w = world().await;
    let incomplete = json!({ "serviceId": w.service, "username": " ", "password": "x" });
    let res = w.as_member(&w.mia, post(SERVERS, incomplete)).await;
    assert_eq!(
        (res.status, res.code()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "plays.import_login_incomplete"
        )
    );
    let logins = w.fake.state().logins;
    for _ in 0..5 {
        let res = w.enter(&w.mia, "guess").await;
        assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
        // Ended before Starr tries it; it counts all the same.
        w.as_member(&w.mia, Req::new(Method::DELETE, "/api/v1/me/plays", None))
            .await;
    }
    let res = w.enter(&w.mia, "guess").await;
    assert_eq!(
        (res.status, res.code()),
        (
            StatusCode::TOO_MANY_REQUESTS,
            "plays.import_too_many_logins"
        )
    );
    assert_eq!(res.headers["retry-after"], "3600");
    assert_eq!(w.import(&w.mia).await, Value::Null);
    w.drain().await;
    assert_eq!(w.fake.state().logins, logins);

    let kim = member(&w.env, "kim", "music").await;
    assert_eq!(
        w.enter(&kim, PASSWORD).await.status,
        StatusCode::ACCEPTED,
        "per member"
    );
    w.env.app.clock.advance(TimeDelta::hours(1));
    assert_eq!(w.enter(&w.mia, PASSWORD).await.status, StatusCode::ACCEPTED);
}
