//! "Open in" links into the member's own apps: only what the household and
//! the member's account allow, and a member's user id on a server reaches
//! that member alone.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::StatusCode;
use common::media::{MOVIE, Member, Setup, member, put, setup};
use common::services::patch;
use common::{get, post};
use serde_json::{Value, json};

const MIA_THERE: &str = "mia-user-id-there";

/// Discover works for movies; a Jellyfin or Emby with a public URL is
/// watched in by the category and has the movie.
async fn with_server(s: &Setup, adapter_type: &str) -> i64 {
    let res = s
        .admin(post(
            "/api/v1/services",
            json!({ "adapterType": adapter_type, "name": adapter_type,
                    "baseUrl": format!("http://{adapter_type}.internal:8096"), "apiKey": "k" }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    let id = res.body["service"]["id"].as_i64().unwrap();
    let res = s
        .admin(post(
            "/api/v1/categories/movies/roles",
            json!({ "kind": "consume", "serviceId": id }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    sqlx::query(
        "INSERT INTO inventory (service_instance_id, natural_key, kind, tmdb_id, remote_id,
             server_id, title, present_since, last_seen)
         VALUES (?, 'movie:imdb:tt1375666', 'movie', ?, 'abc', 'srv1', 'Inception',
             '2026-11-01T00:00:00.000Z', '2026-11-01T00:00:00.000Z')",
    )
    .bind(id)
    .bind(i64::try_from(MOVIE).unwrap())
    .execute(s.env.app.state.db.pool())
    .await
    .unwrap();
    id
}

async fn publish(s: &Setup, service: i64) {
    let res = s
        .admin(patch(
            &format!("/api/v1/services/{service}"),
            json!({ "publicUrl": "https://watch.example.com" }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
}

async fn discover_ready(s: &Setup) {
    let categories = s.admin(get("/api/v1/categories")).await;
    let catalog = categories
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category"] == "movies" || c["category"]["name"] == "movies");
    let id = catalog.unwrap()["catalogs"][0]["id"].as_i64().unwrap();
    let res = s
        .admin(put(
            &format!("/api/v1/categories/movies/roles/{id}/relevance"),
            json!({}),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
}

/// A linked account of `who` in `service`.
async fn link_account(s: &Setup, who: &Member, service: i64, decision: &str, remote_id: &str) {
    sqlx::query(
        "INSERT INTO service_account (member_id, service_instance_id, decision, origin, remote_id,
             decided_at)
         VALUES (?, ?, ?, 'adopted', ?, '2026-11-01T00:00:00.000Z')",
    )
    .bind(who.id)
    .bind(service)
    .bind(decision)
    .bind(remote_id)
    .execute(s.env.app.state.db.pool())
    .await
    .unwrap();
}

async fn offered(s: &Setup, who: &Member) -> Value {
    let res = s.as_member(who, get("/api/v1/me/apps")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    res.body["apps"].clone()
}

#[tokio::test]
async fn a_members_user_id_reaches_only_that_member() {
    let s = setup().await;
    discover_ready(&s).await;
    let jellyfin = with_server(&s, "jellyfin").await;
    link_account(&s, &s.mia, jellyfin, "linked", MIA_THERE).await;

    // Without a public URL there are no links, so no app is offered.
    assert_eq!(offered(&s, &s.mia).await, json!([]));
    publish(&s, jellyfin).await;

    let path = format!("/api/v1/titles/movie/{MOVIE}");
    let fallback = "S.browser_fallback_url=https%3A%2F%2Fwatch.example.com%2Fweb%2F%23%2Fdetails%3Fid%3Dabc%26serverId%3Dsrv1;end";
    let shared = [
        json!({ "app": "infuse", "url": format!("infuse://movie/{MOVIE}") }),
        json!({ "app": "moonfin", "url": "moonfin://item?id=abc",
                "androidUrl": format!("intent://item?id=abc#Intent;scheme=moonfin;{fallback}") }),
        json!({ "app": "fladder", "url": "fladder://details?id=abc",
                "androidUrl": format!("intent://details?id=abc#Intent;scheme=fladder;{fallback}") }),
    ];
    let mia = s.as_member(&s.mia, get(&path)).await;
    let mut hers = shared.to_vec();
    hers.push(json!({ "app": "swiftfin", "url": format!("swiftfin://srv1/{MIA_THERE}/item/abc") }));
    assert_eq!(mia.body["openIn"][0]["apps"], json!(hers), "{}", mia.raw);
    assert_eq!(
        offered(&s, &s.mia).await,
        json!(["infuse", "moonfin", "fladder", "swiftfin"])
    );

    let his = s.as_member(&s.noah, get(&path)).await;
    assert_eq!(his.body["openIn"][0]["apps"], json!(shared), "{}", his.raw);
    assert!(!his.raw.contains(MIA_THERE), "{}", his.raw);
    assert_eq!(
        offered(&s, &s.noah).await,
        json!(["infuse", "moonfin", "fladder"])
    );

    // An account that is none of theirs any more names nobody.
    link_account(&s, &s.noah, jellyfin, "none", "old-id").await;
    let his = s.as_member(&s.noah, get(&path)).await;
    assert_eq!(his.body["openIn"][0]["apps"], json!(shared), "{}", his.raw);

    // The admin has no "open in"; nobody signed in has nothing.
    let res = s.admin(get("/api/v1/me/apps")).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);
    let res = get("/api/v1/me/apps").send(&s.env.app).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{}", res.raw);
}

/// The member's own requests carry the same links as the title.
#[tokio::test]
async fn requests_carry_the_members_app_links() {
    let s = setup().await;
    discover_ready(&s).await;
    let res = s.request_movie(&s.noah).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let jellyfin = with_server(&s, "jellyfin").await;
    publish(&s, jellyfin).await;
    link_account(&s, &s.noah, jellyfin, "create", "noah-there").await;
    let done = sqlx::query("UPDATE acquisition SET state = 'available'")
        .execute(s.env.app.state.db.pool())
        .await
        .unwrap();
    assert_eq!(done.rows_affected(), 1);

    let title = s
        .as_member(&s.noah, get(&format!("/api/v1/titles/movie/{MOVIE}")))
        .await;
    let mine = s.as_member(&s.noah, get("/api/v1/requests")).await;
    assert_eq!(mine.body[0]["openIn"], title.body["openIn"], "{}", mine.raw);
    assert_eq!(
        mine.body[0]["openIn"][0]["apps"][3]["url"], "swiftfin://srv1/noah-there/item/abc",
        "{}",
        mine.raw
    );
}

#[tokio::test]
async fn only_apps_for_the_households_servers_are_offered() {
    let s = setup().await;
    assert_eq!(offered(&s, &s.mia).await, json!([]));
    let emby = with_server(&s, "emby").await;
    publish(&s, emby).await;
    assert_eq!(
        offered(&s, &s.mia).await,
        json!(["infuse", "emby_ios", "emby_android"])
    );
    // Not for a member who may not watch there.
    let lena = member(
        &s.env,
        "lena",
        json!([{ "category": "series", "enabled": true, "requestMode": "auto" }]),
    )
    .await;
    assert_eq!(offered(&s, &lena).await, json!([]));
    let otto = member(
        &s.env,
        "otto",
        json!([{ "category": "movies", "enabled": false, "requestMode": "auto" }]),
    )
    .await;
    assert_eq!(offered(&s, &otto).await, json!([]));
    // Nor in a category the admin switched off.
    sqlx::query("UPDATE category SET enabled = 0 WHERE name = 'movies'")
        .execute(s.env.app.state.db.pool())
        .await
        .unwrap();
    assert_eq!(offered(&s, &s.mia).await, json!([]));
}
