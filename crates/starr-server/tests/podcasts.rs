//! Podcasts: the iTunes directory as a catalog without a credential, the
//! podcast category's country, the "Top podcasts" lane, search, the
//! podcast page with "In your library" from Audiobookshelf's inventory
//! (by iTunes id or feed hash), and requests once Audiobookshelf is the
//! podcast source (one unit, shared demand, the existing approval model,
//! held while its writes are paused). Apple is a `wiremock`
//! fake replaying the adapter's recorded fixtures; nothing real is
//! contacted.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;

use axum::http::StatusCode;
use common::media::{Member, member, put};
use common::services::{Env, env, patch};
use common::{TestResponse, get, post};
use serde_json::{Value, json};
use starr_secrets::CatalogTokenKey;
use starr_server::app;
use starr_worker::catalog::CatalogAccess;
use wiremock::matchers::{header, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const THROUGHLINE: &str = "1451109634";
const THROUGHLINE_FEED: &str = "https://feeds.npr.org/510333/podcast.xml";

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../adapters/itunes/fixtures/recorded/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// Apple's directory and charts: only requests with Starr's agent get
/// answers.
async fn fake_apple() -> MockServer {
    let server = MockServer::start().await;
    for (route, param, file) in [
        ("/search", ("term", "history"), "search_history_us.json"),
        (
            "/lookup",
            ("id", THROUGHLINE),
            "lookup_podcast_1451109634.json",
        ),
        ("/lookup", ("id", "1200361736"), "lookup_unknown.json"),
        (
            "/lookup",
            ("id", "125443881"),
            "lookup_artist_125443881.json",
        ),
    ] {
        Mock::given(path(route))
            .and(query_param(param.0, param.1))
            .and(header("user-agent", starr_adapter_kit::USER_AGENT))
            .respond_with(ResponseTemplate::new(200).set_body_string(fixture(file)))
            .mount(&server)
            .await;
    }
    Mock::given(path("/api/v2/us/podcasts/top/100/podcasts.json"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(ResponseTemplate::new(200).set_body_string(fixture("charts_top_us.json")))
        .mount(&server)
        .await;
    server
}

struct Podcasts {
    env: Env,
    mia: Member,
    role: i64,
    apple: MockServer,
}

impl Podcasts {
    async fn admin(&self, req: common::Req) -> TestResponse {
        self.env.send(req).await
    }

    async fn mia(&self, req: common::Req) -> TestResponse {
        req.cookie(&self.mia.cookie).send(&self.env.app).await
    }
}

/// The iTunes directory connected (no key) as the podcasts catalog,
/// podcasts on; Mia is entitled to podcasts only. With `relevance` saved,
/// Discover is ready.
async fn podcasts(relevance: Option<Value>) -> Podcasts {
    let mut env = env().await;
    let apple = fake_apple().await;
    let access = Arc::new(
        CatalogAccess::new(CatalogTokenKey::generate())
            .with_itunes_charts_base(&url::Url::parse(&apple.uri()).unwrap()),
    );
    env.app.state = env.app.state.clone().with_catalog(Arc::clone(&access));
    env.worker_catalog(access);
    env.app.router = app(env.app.state.clone());
    let res = env
        .send(post(
            "/api/v1/services",
            json!({ "adapterType": "itunes", "name": "Apple Podcasts", "baseUrl": apple.uri() }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    let id = res.body["service"]["id"].as_i64().unwrap();
    let res = env
        .send(post(
            "/api/v1/categories/podcasts/roles",
            json!({ "kind": "catalog", "serviceId": id }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let role = res.body["catalogs"][0]["id"].as_i64().unwrap();
    let res = env
        .send(patch(
            "/api/v1/categories/podcasts",
            json!({ "enabled": true }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    if let Some(relevance) = relevance {
        let res = env
            .send(put(
                &format!("/api/v1/categories/podcasts/roles/{role}/relevance"),
                relevance,
            ))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }
    let mia = member(
        &env,
        "mia",
        json!([{ "category": "podcasts", "enabled": true, "requestMode": "approval" }]),
    )
    .await;
    Podcasts {
        env,
        mia,
        role,
        apple,
    }
}

fn titles(res: &TestResponse) -> Vec<&str> {
    res.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn the_directory_takes_no_key_and_exists_once() {
    let p = podcasts(None).await;
    let types = p.admin(get("/api/v1/service-types")).await;
    let itunes = types
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["typeId"] == "itunes")
        .unwrap();
    assert_eq!(itunes["needsCredential"], false);
    assert_eq!(itunes["defaultBaseUrl"], "https://itunes.apple.com");
    assert_eq!(itunes["categories"], json!(["podcasts"]));
    // Its budget is per IP: a second one would double what Starr asks.
    let res = p
        .admin(post(
            "/api/v1/services",
            json!({ "adapterType": "itunes", "name": "Apple 2", "baseUrl": "https://itunes.apple.com" }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "services.itunes_exists");
    // It serves podcasts only.
    let id = p.admin(get("/api/v1/services")).await.body[0]["id"]
        .as_i64()
        .unwrap();
    let res = p
        .admin(post(
            "/api/v1/categories/music/roles",
            json!({ "kind": "catalog", "serviceId": id }),
        ))
        .await;
    assert_eq!(res.code(), "categories.adapter_unsuited");
}

#[tokio::test]
async fn the_country_is_the_podcast_relevance() {
    let p = podcasts(None).await;
    let categories = p.admin(get("/api/v1/categories")).await;
    let podcasts = categories
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category"] == "podcasts")
        .unwrap();
    assert_eq!(podcasts["catalogFlow"], true);
    assert_eq!(podcasts["requestFlow"], true);
    assert_eq!(podcasts["requestsReady"], false);
    assert_eq!(podcasts["discoverReady"], false);
    assert_eq!(podcasts["defaultRelevance"]["country"], "US");
    let url = format!("/api/v1/categories/podcasts/roles/{}/relevance", p.role);
    for (body, code) in [
        (json!({ "country": "XX" }), "validation.relevance_country"),
        (
            json!({ "country": "../us" }),
            "validation.relevance_country",
        ),
        (
            json!({ "country": "DE", "originalLanguages": ["en"] }),
            "validation.relevance_not_offered",
        ),
        (
            json!({ "releaseTypes": ["album"] }),
            "validation.relevance_not_offered",
        ),
    ] {
        let res = p.admin(put(&url, body.clone())).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(res.code(), code, "{body}");
    }
    let res = p.admin(put(&url, json!({ "country": "de" }))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["discoverReady"], true);
    assert_eq!(res.body["catalogs"][0]["relevance"]["country"], "DE");
    // Blank: the default.
    let res = p.admin(put(&url, json!({}))).await;
    assert_eq!(res.body["catalogs"][0]["relevance"]["country"], "US");
    // The country list comes from the directory.
    let id = p.admin(get("/api/v1/services")).await.body[0]["id"]
        .as_i64()
        .unwrap();
    let reference = p
        .admin(get(&format!("/api/v1/services/{id}/catalog/reference")))
        .await;
    assert_eq!(reference.status, StatusCode::OK, "{}", reference.raw);
    let countries = reference.body["countries"].as_array().unwrap();
    assert!(
        countries
            .iter()
            .any(|c| c["code"] == "DE" && c["name"] == "Germany")
    );
    assert_eq!(reference.body["languages"], json!([]));
}

#[tokio::test]
async fn members_discover_top_podcasts_without_a_source() {
    let p = podcasts(Some(json!({ "country": "US" }))).await;
    let discover = p.mia(get("/api/v1/discover")).await;
    assert_eq!(discover.status, StatusCode::OK, "{}", discover.raw);
    let podcasts = &discover.body[0];
    assert_eq!(podcasts["category"], "podcasts");
    assert_eq!(podcasts["kind"], "podcast");
    assert_eq!(podcasts["discoverReady"], true);
    assert_eq!(podcasts["requestable"], false);
    assert_eq!(podcasts["lists"], json!(["popular"]));
    assert_eq!(podcasts["attributions"][0]["data"], "podcast_directory");
    assert_eq!(podcasts["attributions"][0]["source"], "Apple");

    let top = p.mia(get("/api/v1/discover/podcasts/popular")).await;
    assert_eq!(top.status, StatusCode::OK, "{}", top.raw);
    assert_eq!(top.body["items"].as_array().unwrap().len(), 25);
    assert_eq!(top.body["next"], 2);
    let daily = &top.body["items"][0];
    assert_eq!(daily["kind"], "podcast");
    assert_eq!(daily["id"], "1200361736");
    assert_eq!(daily["title"], "The Daily");
    assert_eq!(daily["artist"], "The New York Times");
    assert_eq!(daily["genres"], json!(["News"]));
    assert_eq!(daily["status"], "new");
    assert_eq!(daily["requestedByMe"], false);
    // Charts count no episodes.
    assert_eq!(daily["episodeCount"], Value::Null);
    assert_eq!(daily["explicit"], Value::Null, "absent unless explicit");
    // The artwork reference for the proxy, without its source prefix.
    let poster = daily["poster"].as_str().unwrap();
    assert!(poster.starts_with("is1-ssl~Podcasts"), "{poster}");
    let page2 = p.mia(get("/api/v1/discover/podcasts/popular?page=2")).await;
    assert_eq!(page2.body["items"].as_array().unwrap().len(), 7);
    // Lists the directory has not: unknown.
    let res = p.mia(get("/api/v1/discover/podcasts/trending")).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);

    // Search finds podcasts.
    let found = p.mia(get("/api/v1/search?query=history")).await;
    assert_eq!(found.status, StatusCode::OK, "{}", found.raw);
    assert_eq!(titles(&found)[0], "History That Doesn't Suck");
    // The facts the directory's search has, for the preview card.
    assert_eq!(found.body["items"][0]["episodeCount"], 240);
    assert_eq!(found.body["items"][0]["explicit"], Value::Null);
    assert!(
        found.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["kind"] == "podcast")
    );

    // No source yet: not requestable.
    let res = p
        .mia(post(
            "/api/v1/requests",
            json!({ "kind": "podcast", "titleId": THROUGHLINE }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "requests.category_not_ready");
    // The title routes of other kinds do not serve podcasts.
    let res = p
        .mia(get(&format!("/api/v1/titles/podcast/{THROUGHLINE}")))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
}

/// An Audiobookshelf instance with a public URL, mapped to podcasts with
/// its library `pods`.
async fn audiobookshelf(db: &starr_db::Database) -> i64 {
    let abs: (i64,) = sqlx::query_as(
        "INSERT INTO service_instance (adapter_type, name, base_url, public_url,
             credential_sealed, credential_recipient, credential_class, created_at, updated_at)
         VALUES ('audiobookshelf', 'Shelf', 'http://abs', 'https://listen.example.com', x'00',
             'age1x', 'service', '2026-12-01T00:00:00.000Z', '2026-12-01T00:00:00.000Z')
         RETURNING id",
    )
    .fetch_one(db.pool())
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO service_role (category, kind, service_instance_id, settings, created_at,
             updated_at)
         VALUES ('podcasts', 'consume', ?, '{\"libraries\":[{\"id\":\"pods\",\"grantId\":\"pods\"}]}',
             '2026-12-01T00:00:00.000Z', '2026-12-01T00:00:00.000Z')",
    )
    .bind(abs.0)
    .execute(db.pool())
    .await
    .unwrap();
    abs.0
}

/// Audiobookshelf instance `abs` holds a podcast under `key` in its mapped
/// library `pods`.
async fn shelf_has(db: &starr_db::Database, abs: i64, key: String, remote: &str, title: &str) {
    sqlx::query(
        "INSERT INTO inventory (service_instance_id, natural_key, kind, remote_id, title,
             present_since, last_seen, library_ids)
         VALUES (?, ?, 'podcast', ?, ?, '2026-12-01T00:00:00.000Z',
             '2026-12-01T00:00:00.000Z', '[\"pods\"]')",
    )
    .bind(abs)
    .bind(key)
    .bind(remote)
    .bind(title)
    .execute(db.pool())
    .await
    .unwrap();
}

#[tokio::test]
async fn the_podcast_page_shows_the_directory_facts_and_the_library() {
    let p = podcasts(Some(json!({}))).await;
    let url = format!("/api/v1/podcasts/{THROUGHLINE}");
    let res = p.mia(get(&url)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let body = &res.body;
    assert_eq!(body["id"], THROUGHLINE);
    assert_eq!(body["title"], "Throughline");
    assert_eq!(body["author"], "NPR");
    assert_eq!(body["episodeCount"], 521);
    assert_eq!(body["explicit"], false);
    assert_eq!(
        body["storeUrl"],
        "https://podcasts.apple.com/us/podcast/throughline/id1451109634"
    );
    assert!(body["poster"].as_str().unwrap().starts_with("is1-ssl~"));
    assert!(
        body["genres"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g != "Podcasts")
    );
    assert_eq!(body["inLibrary"], false);
    assert_eq!(body["openIn"], json!([]));
    assert_eq!(body["attributions"][0]["source"], "Apple");
    // The feed URL is never shown.
    assert!(!res.raw.contains("feeds.npr.org"), "{}", res.raw);

    // Audiobookshelf has it under its feed (no iTunes id there).
    let db = &p.env.app.state.db;
    let abs = (audiobookshelf(db).await,);
    let feed = starr_adapter_kit::feed_hash(THROUGHLINE_FEED).unwrap();
    shelf_has(
        db,
        abs.0,
        format!("podcast:feed:{feed}"),
        "li_1",
        "Throughline",
    )
    .await;
    let res = p.mia(get(&url)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["inLibrary"], true);
    assert_eq!(res.body["openIn"][0]["service"], "audiobookshelf");
    assert_eq!(
        res.body["openIn"][0]["url"],
        "https://listen.example.com/item/li_1"
    );
    // Cards say so too: The Daily, by its iTunes id.
    shelf_has(
        db,
        abs.0,
        "podcast:itunes:1200361736".to_owned(),
        "li_2",
        "The Daily",
    )
    .await;
    // The second place names no feed in the chart, Audiobookshelf knows it
    // by its feed only: the feed recorded for its iTunes id (its page was
    // opened before) makes its card say so as well.
    let second: (i64,) = sqlx::query_as(
        "INSERT INTO catalog_item (kind, title, created_at, updated_at)
         VALUES ('podcast', 'Second', '2026-12-01T00:00:00.000Z', '2026-12-01T00:00:00.000Z')
         RETURNING id",
    )
    .fetch_one(db.pool())
    .await
    .unwrap();
    let second_feed = "cd".repeat(32);
    sqlx::query(
        "INSERT INTO catalog_key (catalog_item_id, scheme, value)
         VALUES (?1, 'itunes_podcast', '1222114325'), (?1, 'podcast_feed', ?2)",
    )
    .bind(second.0)
    .bind(&second_feed)
    .execute(db.pool())
    .await
    .unwrap();
    shelf_has(
        db,
        abs.0,
        format!("podcast:feed:{second_feed}"),
        "li_3",
        "Second",
    )
    .await;
    let top = p.mia(get("/api/v1/discover/podcasts/popular")).await;
    let status: Vec<&str> = top.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["status"].as_str().unwrap())
        .collect();
    assert_eq!(status[..2], ["available", "available"], "{status:?}");
    assert!(status[2..].iter().all(|s| *s == "new"), "{status:?}");
    let hidden = p
        .mia(get("/api/v1/discover/podcasts/popular?hideOwned=true"))
        .await;
    assert_ne!(hidden.body["items"][0]["title"], "The Daily");
}

#[tokio::test]
async fn podcasts_need_the_entitlement_and_a_ready_catalog() {
    let p = podcasts(None).await;
    // Switched on, but not ready yet (no relevance saved).
    let res = p.mia(get(&format!("/api/v1/podcasts/{THROUGHLINE}"))).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "discover.not_ready");
    let url = format!("/api/v1/categories/podcasts/roles/{}/relevance", p.role);
    p.admin(put(&url, json!({}))).await;
    // Another member without the entitlement sees nothing.
    let lena = member(
        &p.env,
        "lena",
        json!([{ "category": "music", "enabled": true, "requestMode": "approval" }]),
    )
    .await;
    let res = get(&format!("/api/v1/podcasts/{THROUGHLINE}"))
        .cookie(&lena.cookie)
        .send(&p.env.app)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    let res = get("/api/v1/discover/podcasts/popular")
        .cookie(&lena.cookie)
        .send(&p.env.app)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert!(
        p.apple
            .received_requests()
            .await
            .unwrap()
            .iter()
            .all(|r| r.url.path() != "/search")
    );
}

#[tokio::test]
async fn other_ids_are_no_podcast_page() {
    let p = podcasts(Some(json!({}))).await;
    // Not a podcast, or no podcast id at all: not found.
    for (id, code) in [
        ("125443881", "catalog.not_found"),
        ("0123", "catalog.not_found"),
        ("x", "catalog.not_found"),
    ] {
        let res = p.mia(get(&format!("/api/v1/podcasts/{id}"))).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{id}: {}", res.raw);
        assert_eq!(res.code(), code, "{id}");
    }
}

/// Audiobookshelf `abs` becomes the podcast source with its library `pods`
/// and folder `fold`.
async fn podcast_source(db: &starr_db::Database, abs: i64) {
    sqlx::query(
        "INSERT INTO service_role (category, kind, service_instance_id, source_library_id,
             source_folder_id, created_at, updated_at)
         VALUES ('podcasts', 'source', ?, 'pods', 'fold', '2026-12-01T00:00:00.000Z',
             '2026-12-01T00:00:00.000Z')",
    )
    .bind(abs)
    .execute(db.pool())
    .await
    .unwrap();
}

fn request_podcast() -> common::Req {
    post(
        "/api/v1/requests",
        json!({ "kind": "podcast", "titleId": THROUGHLINE }),
    )
}

/// A podcast is one unit: no seasons, no follow.
async fn refuses_seasons_and_follow(p: &Podcasts) {
    for (body, code) in [
        (
            json!({ "kind": "podcast", "titleId": THROUGHLINE, "seasons": [1] }),
            "requests.seasons_unexpected",
        ),
        (
            json!({ "kind": "podcast", "titleId": THROUGHLINE, "follow": true }),
            "requests.follow_podcast",
        ),
    ] {
        let res = p.mia(post("/api/v1/requests", body)).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
        assert_eq!(res.code(), code);
    }
}

#[tokio::test]
async fn members_request_a_podcast_once_audiobookshelf_is_the_source() {
    let p = podcasts(Some(json!({}))).await;
    let db = &p.env.app.state.db;
    let abs = audiobookshelf(db).await;
    podcast_source(db, abs).await;
    let categories = p.admin(get("/api/v1/categories")).await;
    let podcasts = categories
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category"] == "podcasts")
        .unwrap()
        .clone();
    assert_eq!(podcasts["requestsReady"], true, "{podcasts}");

    let url = format!("/api/v1/podcasts/{THROUGHLINE}");
    let page = p.mia(get(&url)).await;
    assert_eq!(page.body["requestable"], true, "{}", page.raw);
    assert_eq!(page.body["status"], "new");

    refuses_seasons_and_follow(&p).await;

    let res = p.mia(request_podcast()).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let request = &res.body["request"];
    assert_eq!(request["kind"], "podcast");
    assert_eq!(request["titleId"], THROUGHLINE);
    assert_eq!(request["state"], "pending_approval");
    assert!(request["poster"].as_str().unwrap().starts_with("is1-ssl~"));
    // The feed URL shows nowhere.
    assert!(!res.raw.contains("feeds.npr.org"), "{}", res.raw);
    let again = p.mia(request_podcast()).await;
    assert_eq!(again.status, StatusCode::CONFLICT, "{}", again.raw);
    assert_eq!(again.code(), "requests.already_requested");

    // The page shows it requested, with its journey (no arriving step:
    // Audiobookshelf is the library too).
    let page = p.mia(get(&url)).await;
    assert_eq!(page.body["status"], "requested", "{}", page.raw);
    assert_eq!(page.body["requestedByMe"], true);
    let steps: Vec<&str> = page.body["journeys"][0]["journey"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["step"].as_str().unwrap())
        .collect();
    assert!(steps.contains(&"awaiting_approval"), "{steps:?}");
    assert!(!steps.contains(&"arriving"), "{steps:?}");
    let mine = p.mia(get("/api/v1/requests")).await;
    assert_eq!(mine.body[0]["kind"], "podcast", "{}", mine.raw);

    // Noah asks too, in auto mode: approved, and Mia's decision is still
    // the admin's. Approving Mia's links her to the same acquisition.
    let noah = member(
        &p.env,
        "noah",
        json!([{ "category": "podcasts", "enabled": true, "requestMode": "auto" }]),
    )
    .await;
    let res = request_podcast()
        .cookie(&noah.cookie)
        .send(&p.env.app)
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    assert_eq!(res.body["request"]["state"], "approved");
    let mia_request = request["id"].as_i64().unwrap();
    let res = p
        .admin(post(
            "/api/v1/admin/approvals/approve",
            json!({ "requests": [{ "id": mia_request, "memberId": p.mia.id }] }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let acquisitions = db.list_acquisitions(None, None).await.unwrap();
    assert_eq!(acquisitions.len(), 1);
    assert_eq!(acquisitions[0].requests, 2);

    // Paused writes at Audiobookshelf hold it: the services list says so.
    sqlx::query(
        "UPDATE service_instance SET accounts_live_since = '2026-12-01T00:00:00.000Z',
             writes_paused_at = '2026-12-02T00:00:00.000Z', writes_paused_by = 'root'
         WHERE id = ?",
    )
    .bind(abs)
    .execute(db.pool())
    .await
    .unwrap();
    let services = p.admin(get("/api/v1/services")).await;
    let shelf = services
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == abs)
        .unwrap()
        .clone();
    assert_eq!(shelf["writes"]["state"], "paused", "{shelf}");
    assert_eq!(
        shelf["writes"]["waiting"],
        json!({ "count": 1, "reason": "held" })
    );
    // The Inbox lists the held podcast at the paused Audiobookshelf.
    let attention = p.admin(get("/api/v1/admin/attention")).await;
    assert_eq!(attention.status, StatusCode::OK, "{}", attention.raw);
    let held = attention.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "held")
        .unwrap_or_else(|| panic!("{}", attention.raw))
        .clone();
    assert_eq!(held["writes"]["kind"], "accounts", "{held}");
    assert_eq!(held["writes"]["held"]["total"], 1, "{held}");
}

/// Audiobookshelf as `p`'s podcast source, with Mia's approved podcast that
/// is still to be added there.
async fn approved_podcast(p: &Podcasts) -> i64 {
    let db = &p.env.app.state.db;
    let abs = audiobookshelf(db).await;
    podcast_source(db, abs).await;
    let res = p.mia(request_podcast()).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let res = p
        .admin(post(
            "/api/v1/admin/approvals/approve",
            json!({ "requests": [{ "id": res.body["request"]["id"], "memberId": p.mia.id }] }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    abs
}

#[tokio::test]
async fn podcasts_pause_while_account_writes_were_never_live() {
    let mut p = podcasts(Some(json!({}))).await;
    let db = p.env.app.state.db.clone();
    let abs = approved_podcast(&p).await;
    let pause = |paused: bool| {
        put(
            &format!("/api/v1/services/{abs}/writes-paused"),
            json!({ "paused": paused }),
        )
    };
    let submits = async || {
        let sql = "SELECT count(*) FROM job WHERE kind = 'requests.submit'";
        let (n,): (i64,) = sqlx::query_as(sql).fetch_one(db.pool()).await.unwrap();
        n
    };

    // Account writes are plan only, podcasts go out: they can be held.
    let res = p.admin(pause(true)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let writes = &res.body["writes"];
    assert_eq!(writes["state"], "planOnly", "{writes}");
    assert_eq!(writes["podcasts"], json!({ "paused": true }), "{writes}");
    assert_eq!(writes["waiting"], json!({ "count": 1, "reason": "held" }));
    assert!(writes["pausedAt"].is_string(), "{writes}");
    let account_writes = db.account_writes(abs).await.unwrap().unwrap();
    assert_eq!(
        account_writes.mode(),
        starr_core::provisioning::WritesMode::PlanOnly
    );
    // The Inbox lists the held podcast like a source's.
    let attention = p.admin(get("/api/v1/admin/attention")).await;
    let held = attention.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "held")
        .unwrap_or_else(|| panic!("{}", attention.raw))
        .clone();
    assert_eq!(held["writes"]["kind"], "source", "{held}");
    assert_eq!(held["writes"]["held"]["total"], 1, "{held}");

    // Going live would end the pause unnoticed: resume them first.
    p.env.enable_totp().await;
    p.env.elevate().await;
    db.store_account_plan(&starr_db::service_accounts::StoredPlan {
        service_instance_id: abs,
        computed_at: p.env.app.state.clock.now(),
        complete: true,
        fingerprint: "fp".to_owned(),
        plan: r#"{"complete":true,"entries":[]}"#.to_owned(),
        counts: "{}".to_owned(),
    })
    .await
    .unwrap();
    let res = p
        .admin(post(
            &format!("/api/v1/services/{abs}/account-plan/confirm"),
            json!({ "fingerprint": "fp" }),
        ))
        .await;
    assert_eq!(
        (res.status, res.code()),
        (StatusCode::CONFLICT, "accounts.podcasts_paused"),
        "{}",
        res.raw
    );

    // Resuming sends it out.
    sqlx::query("DELETE FROM job WHERE kind = 'requests.submit'")
        .execute(db.pool())
        .await
        .unwrap();
    let res = p.admin(pause(false)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["writes"]["podcasts"], json!({ "paused": false }));
    assert_eq!(res.body["writes"]["pausedAt"], Value::Null);
    assert_eq!(submits().await, 1);

    // Once account writes went live, their own pause holds both.
    sqlx::query(
        "UPDATE service_instance SET accounts_live_since = '2026-12-01T00:00:00.000Z' WHERE id = ?",
    )
    .bind(abs)
    .execute(db.pool())
    .await
    .unwrap();
    let res = p.admin(pause(true)).await;
    assert_eq!(
        (res.status, res.code()),
        (StatusCode::CONFLICT, "accounts.already_live")
    );
}

#[tokio::test]
async fn an_audiobookshelf_that_is_not_the_podcast_source_has_no_podcasts_to_pause() {
    let p = podcasts(Some(json!({}))).await;
    let abs = audiobookshelf(&p.env.app.state.db).await;
    let res = p.admin(get(&format!("/api/v1/services/{abs}"))).await;
    assert_eq!(res.body["writes"]["podcasts"], Value::Null, "{}", res.raw);
    let res = p
        .admin(put(
            &format!("/api/v1/services/{abs}/writes-paused"),
            json!({ "paused": true }),
        ))
        .await;
    assert_eq!(
        (res.status, res.code()),
        (StatusCode::UNPROCESSABLE_ENTITY, "sources.not_a_source")
    );
}

#[tokio::test]
async fn a_podcast_in_the_library_is_not_requested_again() {
    let p = podcasts(Some(json!({}))).await;
    let db = &p.env.app.state.db;
    let abs = audiobookshelf(db).await;
    podcast_source(db, abs).await;
    shelf_has(
        db,
        abs,
        format!("podcast:itunes:{THROUGHLINE}"),
        "li_1",
        "Throughline",
    )
    .await;
    let res = p.mia(request_podcast()).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "requests.already_available");
}

/// Noah (auto mode) has Throughline: requested, approved and in the
/// library with the auto-download Starr turned on (as `requests.submit`
/// leaves it). Returns his request and its acquisition.
async fn noah_has_throughline(p: &Podcasts, abs: i64) -> (Member, i64, i64) {
    let db = &p.env.app.state.db;
    let noah = member(
        &p.env,
        "noah",
        json!([{ "category": "podcasts", "enabled": true, "requestMode": "auto" }]),
    )
    .await;
    let res = request_podcast()
        .cookie(&noah.cookie)
        .send(&p.env.app)
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let request = res.body["request"]["id"].as_i64().unwrap();
    let acquisition = db.list_acquisitions(None, None).await.unwrap()[0].id;
    sqlx::query("UPDATE acquisition SET state = 'available', starr_monitored = 1")
        .execute(db.pool())
        .await
        .unwrap();
    shelf_has(
        db,
        abs,
        format!("podcast:itunes:{THROUGHLINE}"),
        "li_1",
        "Throughline",
    )
    .await;
    (noah, request, acquisition)
}

async fn revoke(p: &Podcasts, request: i64, member: &Member) {
    let res = p
        .admin(post(
            "/api/v1/admin/requests/revoke",
            json!({ "requests": [{ "id": request, "memberId": member.id }], "reason": "not now" }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
}

#[tokio::test]
async fn a_podcast_whose_auto_download_starr_turned_off_is_requested_again() {
    let p = podcasts(Some(json!({}))).await;
    let db = &p.env.app.state.db;
    let abs = audiobookshelf(db).await;
    podcast_source(db, abs).await;
    let (noah, noahs, acquisition) = noah_has_throughline(&p, abs).await;
    let url = url_of_throughline();
    assert_eq!(p.mia(get(&url)).await.body["status"], "available");
    let res = p.mia(request_podcast()).await;
    assert_eq!(res.code(), "requests.already_available", "{}", res.raw);

    // Nobody wants it any more: Starr turns its auto-download off (the
    // stop waits, then goes out). Its episodes stay, new ones no longer
    // come: partly available, and requestable again.
    revoke(&p, noahs, &noah).await;
    let page = p.mia(get(&url)).await;
    assert_eq!(page.body["status"], "partially_available", "{}", page.raw);
    db.record_stopped(acquisition, true, chrono::Utc::now())
        .await
        .unwrap();
    let page = p.mia(get(&url)).await;
    assert_eq!(page.body["status"], "partially_available", "{}", page.raw);
    assert_eq!(page.body["inLibrary"], true);
    assert_eq!(page.body["openIn"][0]["service"], "audiobookshelf");

    // Mia asks for it: a request like any other (her mode: approval).
    let res = p.mia(request_podcast()).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    assert_eq!(res.body["request"]["state"], "pending_approval");
    let mias = res.body["request"]["id"].as_i64().unwrap();
    let res = p
        .admin(post(
            "/api/v1/admin/approvals/approve",
            json!({ "requests": [{ "id": mias, "memberId": p.mia.id }] }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    // Approved, it starts over: the submit turns the auto-download back on.
    let all = db.list_acquisitions(None, None).await.unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].id, acquisition);
    assert_eq!(
        all[0].state,
        starr_core::requests::AcquisitionState::Pending
    );
    assert!(all[0].stopped_at.is_some(), "until a submit turned it on");
    assert_eq!(all[0].requests, 1);

    // Taken back before the submit went out: still Starr's to turn on, so
    // requestable again.
    revoke(&p, mias, &p.mia).await;
    let all = db.list_acquisitions(None, None).await.unwrap();
    assert_eq!(
        all[0].state,
        starr_core::requests::AcquisitionState::Cancelled
    );
    let page = p.mia(get(&url)).await;
    assert_eq!(page.body["status"], "partially_available", "{}", page.raw);
    let res = p.mia(request_podcast()).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
}

#[tokio::test]
async fn a_podcast_stopped_before_its_first_episode_is_new_again() {
    let p = podcasts(Some(json!({}))).await;
    let db = &p.env.app.state.db;
    let abs = audiobookshelf(db).await;
    podcast_source(db, abs).await;
    let noah = member(
        &p.env,
        "noah",
        json!([{ "category": "podcasts", "enabled": true, "requestMode": "auto" }]),
    )
    .await;
    let res = request_podcast()
        .cookie(&noah.cookie)
        .send(&p.env.app)
        .await;
    let noahs = res.body["request"]["id"].as_i64().unwrap();
    let acquisition = db.list_acquisitions(None, None).await.unwrap()[0].id;
    // Subscribed by Starr, no episode yet: the stop cancels it.
    sqlx::query("UPDATE acquisition SET state = 'submitted', starr_added = 1, starr_monitored = 1")
        .execute(db.pool())
        .await
        .unwrap();
    revoke(&p, noahs, &noah).await;
    db.record_stopped(acquisition, true, chrono::Utc::now())
        .await
        .unwrap();
    let page = p.mia(get(&url_of_throughline())).await;
    assert_eq!(page.body["status"], "new", "{}", page.raw);
    let res = p.mia(request_podcast()).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
}

#[tokio::test]
async fn a_new_request_before_the_stop_went_out_keeps_the_auto_download() {
    let p = podcasts(Some(json!({}))).await;
    let db = &p.env.app.state.db;
    let abs = audiobookshelf(db).await;
    podcast_source(db, abs).await;
    let (noah, noahs, acquisition) = noah_has_throughline(&p, abs).await;
    revoke(&p, noahs, &noah).await;
    let res = p.mia(request_podcast()).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let mias = res.body["request"]["id"].as_i64().unwrap();
    let res = p
        .admin(post(
            "/api/v1/admin/approvals/approve",
            json!({ "requests": [{ "id": mias, "memberId": p.mia.id }] }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    // Nothing to stop and nothing to submit: still Starr's to turn off.
    let all = db.list_acquisitions(None, None).await.unwrap();
    assert_eq!(all[0].id, acquisition);
    assert_eq!(
        all[0].state,
        starr_core::requests::AcquisitionState::Available
    );
    assert!(!all[0].stop_pending);
    let (monitored,): (bool,) = sqlx::query_as("SELECT starr_monitored FROM acquisition")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert!(monitored);
    assert_eq!(
        p.mia(get(&url_of_throughline())).await.body["status"],
        "available"
    );
}

fn url_of_throughline() -> String {
    format!("/api/v1/podcasts/{THROUGHLINE}")
}

#[tokio::test]
async fn auto_download_turned_off_by_someone_else_keeps_it_available() {
    let p = podcasts(Some(json!({}))).await;
    let db = &p.env.app.state.db;
    let abs = audiobookshelf(db).await;
    podcast_source(db, abs).await;
    let (noah, noahs, _) = noah_has_throughline(&p, abs).await;
    // Starr found the auto-download on: nothing of it is Starr's to stop.
    sqlx::query("UPDATE acquisition SET starr_monitored = 0")
        .execute(db.pool())
        .await
        .unwrap();
    revoke(&p, noahs, &noah).await;
    // Whatever an admin does to it in Audiobookshelf now, Starr does not
    // know and does not undo: in the library, so available.
    let page = p.mia(get(&url_of_throughline())).await;
    assert_eq!(page.body["status"], "available", "{}", page.raw);
    let res = p.mia(request_podcast()).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "requests.already_available");
}
