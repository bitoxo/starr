//! Whether trailers play in the detail view: off until an admin turns it on;
//! the title answer, the member's profile and the Content-Security-Policy
//! follow at once.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::StatusCode;
use common::get;
use common::media::{MOVIE, SERIES, Setup, make_ready, put, setup};
use serde_json::{Value, json};

const PATH: &str = "/api/v1/catalog/trailer-player";
const FRAME: &str = "; frame-src https://www.youtube-nocookie.com";
/// The policy as it is without trailers.
const POLICY: &str = "default-src 'self'; script-src 'self'; \
style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; \
connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; \
frame-ancestors 'none'";

async fn turn(s: &Setup, on: bool) {
    let res = s.admin(put(PATH, json!({ "on": on }))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body, json!({ "on": on }));
}

/// The policy of the UI, an API answer and an error, the same on each.
async fn policy(s: &Setup) -> String {
    let mut seen = Vec::new();
    for path in ["/", "/api/v1/health", "/api/v1/services", "/nope.js"] {
        let res = get(path).send(&s.env.app).await;
        assert_eq!(res.headers["referrer-policy"], "same-origin", "{path}");
        assert_eq!(res.headers["x-frame-options"], "DENY", "{path}");
        let value = res.headers["content-security-policy"].to_str().unwrap();
        seen.push(value.to_owned());
    }
    seen.dedup();
    assert_eq!(seen.len(), 1, "{seen:?}");
    seen.remove(0)
}

/// What a member's title answers and profile say about it.
async fn plays_here(s: &Setup) -> bool {
    let mut seen: Vec<Value> = Vec::new();
    for path in [
        format!("/api/v1/titles/movie/{MOVIE}"),
        format!("/api/v1/titles/series/{SERIES}"),
    ] {
        let res = s.as_member(&s.mia, get(&path)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        // The link stays either way.
        let url = res.body["trailer"]["url"].as_str().unwrap();
        let key = res.body["trailer"]["key"].as_str().unwrap();
        assert_eq!(url, format!("https://www.youtube.com/watch?v={key}"));
        seen.push(res.body["trailer"]["playsHere"].clone());
    }
    let res = s.as_member(&s.mia, get("/api/v1/me")).await;
    seen.push(res.body["trailersPlayHere"].clone());
    seen.dedup();
    assert_eq!(seen.len(), 1, "{seen:?}");
    seen[0].as_bool().unwrap()
}

#[tokio::test]
async fn trailers_play_here_only_while_an_admin_has_it_on() {
    let s = setup().await;
    make_ready(&s).await;
    assert_eq!(s.admin(get(PATH)).await.body, json!({ "on": false }));
    assert_eq!(policy(&s).await, POLICY);
    assert!(!plays_here(&s).await);

    turn(&s, true).await;
    assert_eq!(s.admin(get(PATH)).await.body, json!({ "on": true }));
    assert_eq!(policy(&s).await, format!("{POLICY}{FRAME}"));
    assert!(plays_here(&s).await);

    turn(&s, false).await;
    assert_eq!(policy(&s).await, POLICY);
    assert!(!plays_here(&s).await);

    let audited: Vec<(String,)> =
        sqlx::query_as("SELECT details FROM audit_log WHERE action = 'catalog.trailer_player'")
            .fetch_all(s.env.app.state.db.pool())
            .await
            .unwrap();
    assert_eq!(
        audited,
        [(r#"{"on":true}"#.into(),), (r#"{"on":false}"#.into(),)]
    );
}

#[tokio::test]
async fn the_choice_outlives_a_restart() {
    let s = setup().await;
    turn(&s, true).await;
    let settings = starr_server::HttpSettings::default();
    let state = starr_server::AppState::new(s.env.app.state.db.clone(), settings);
    let restarted = starr_server::app(state);
    let request = axum::http::Request::get("/")
        .body(axum::body::Body::empty())
        .unwrap();
    let res = tower::ServiceExt::oneshot(restarted, request)
        .await
        .unwrap();
    let policy = res.headers()["content-security-policy"].to_str().unwrap();
    assert_eq!(policy, format!("{POLICY}{FRAME}"));
}

#[tokio::test]
async fn only_an_admin_reads_and_changes_it() {
    let s = setup().await;
    let member = [
        s.as_member(&s.mia, get(PATH)).await,
        s.as_member(&s.mia, put(PATH, json!({ "on": true }))).await,
    ];
    for res in member {
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);
    }
    let res = put(PATH, json!({ "on": true })).send(&s.env.app).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{}", res.raw);
    for bad in [json!({}), json!({ "on": true, "key": "x" })] {
        let res = s.admin(put(PATH, bad)).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
    }
    assert_eq!(policy(&s).await, POLICY);
}
