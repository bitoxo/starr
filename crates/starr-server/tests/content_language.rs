//! The instance's content language: admins choose it, and every TMDB read
//! for members, the relevance preview, the login art and `follows.check`
//! asks TMDB in it.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;

use axum::http::StatusCode;
use common::media::{MOVIE, SERIES, Setup, put, setup};
use common::{get, post};
use serde_json::json;
use wiremock::Request;

/// The language of the first request TMDB got per path, for the paths that
/// carry titles (reference data and genre lists stay out; a later request
/// on a path may be the English fallback).
fn first_language_per_path(requests: &[Request]) -> BTreeMap<String, String> {
    let mut first = BTreeMap::new();
    for request in requests {
        let path = request.url.path().to_owned();
        if path.starts_with("/3/configuration")
            || path.starts_with("/3/genre/")
            || path.starts_with("/3/watch/")
            || path == "/3/authentication"
        {
            continue;
        }
        let language = request
            .url
            .query_pairs()
            .find(|(k, _)| k == "language")
            .map_or_else(String::new, |(_, v)| v.into_owned());
        first.entry(path).or_insert(language);
    }
    first
}

async fn tmdb_requests(s: &Setup) -> Vec<Request> {
    #[allow(clippy::used_underscore_binding)] // the fakes are kept alive there
    s._servers[0].received_requests().await.unwrap()
}

/// Make Discover ready in both categories (a saved relevance).
async fn make_ready(s: &Setup) {
    let categories = s.admin(get("/api/v1/categories")).await;
    for category in ["movies", "series"] {
        let catalog = categories
            .body
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["category"] == category)
            .and_then(|c| c["catalogs"].as_array())
            .and_then(|c| c.first())
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let res = s
            .admin(put(
                &format!("/api/v1/categories/{category}/roles/{catalog}/relevance"),
                json!({}),
            ))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }
}

#[tokio::test]
async fn admins_choose_an_offered_content_language() {
    let s = setup().await;
    let res = s.admin(get("/api/v1/catalog/content-language")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["language"], "en-US");
    let options = res.body["options"].as_array().unwrap();
    assert_eq!(options[0], json!({ "code": "en-US", "name": "English" }));
    assert!(options.contains(&json!({ "code": "de-DE", "name": "Deutsch" })));

    for bad in [
        json!({ "language": "de" }),
        json!({ "language": "de-CH" }),
        json!({ "language": "" }),
    ] {
        let res = s
            .admin(put("/api/v1/catalog/content-language", bad.clone()))
            .await;
        assert_eq!(
            res.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{bad}: {}",
            res.raw
        );
        assert_eq!(res.code(), "validation.content_language", "{bad}");
    }
    let res = s
        .admin(put(
            "/api/v1/catalog/content-language",
            json!({ "language": "de-DE", "region": "DE" }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);

    let res = s
        .admin(put(
            "/api/v1/catalog/content-language",
            json!({ "language": "de-DE" }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["language"], "de-DE");
    let res = s.admin(get("/api/v1/catalog/content-language")).await;
    assert_eq!(res.body["language"], "de-DE");
    let (action, details): (String, String) = sqlx::query_as(
        "SELECT action, details FROM audit_log WHERE action = 'catalog.content_language'",
    )
    .fetch_one(s.env.app.state.db.pool())
    .await
    .unwrap();
    assert_eq!(action, "catalog.content_language");
    assert_eq!(details, r#"{"language":"de-DE"}"#);

    // Members neither read nor change it.
    let res = s
        .as_member(&s.mia, get("/api/v1/catalog/content-language"))
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);
    let res = s
        .as_member(
            &s.mia,
            put(
                "/api/v1/catalog/content-language",
                json!({ "language": "en-US" }),
            ),
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);
}

/// The TMDB service's id.
async fn tmdb_service(s: &Setup) -> i64 {
    let (id,): (i64,) =
        sqlx::query_as("SELECT id FROM service_instance WHERE adapter_type = 'tmdb'")
            .fetch_one(s.env.app.state.db.pool())
            .await
            .unwrap();
    id
}

/// Every read below on Mia's side, the admin's relevance preview and
/// following a series (which records it).
async fn read_everything(s: &Setup) {
    let member_reads = [
        "/api/v1/discover".to_owned(),
        "/api/v1/discover/movies/trending".to_owned(),
        "/api/v1/discover/series/trending".to_owned(),
        "/api/v1/discover/series/popular".to_owned(),
        "/api/v1/search?query=inception".to_owned(),
        format!("/api/v1/titles/movie/{MOVIE}"),
        format!("/api/v1/titles/series/{SERIES}"),
        format!("/api/v1/titles/series/{SERIES}/seasons/1"),
    ];
    for path in &member_reads {
        let res = s.as_member(&s.mia, get(path)).await;
        assert_eq!(res.status, StatusCode::OK, "{path}: {}", res.raw);
    }
    let tmdb = tmdb_service(s).await;
    let res = s
        .admin(post(
            &format!("/api/v1/services/{tmdb}/catalog/preview"),
            json!({ "kind": "movie", "relevance": {} }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
}

/// English until an admin chooses; afterwards every path that reads titles
/// asks TMDB in the chosen language first, the English answers in the
/// cache notwithstanding, and so does `follows.check`.
#[tokio::test]
async fn every_title_read_asks_tmdb_in_the_content_language() {
    let s = setup().await;
    make_ready(&s).await;
    read_everything(&s).await;
    let english = first_language_per_path(&tmdb_requests(&s).await);
    assert!(
        english.contains_key(&format!("/3/movie/{MOVIE}")),
        "{english:?}"
    );
    assert!(english.values().all(|l| l == "en-US"), "{english:?}");

    let res = s
        .admin(put(
            "/api/v1/catalog/content-language",
            json!({ "language": "de-DE" }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let before = tmdb_requests(&s).await.len();
    read_everything(&s).await;
    let res = s
        .as_member(
            &s.mia,
            post(
                "/api/v1/follows",
                json!({ "kind": "series", "titleId": SERIES.to_string() }),
            ),
        )
        .await;
    assert!(res.status.is_success(), "{}", res.raw);
    let german = first_language_per_path(&tmdb_requests(&s).await[before..]);
    let expected: Vec<String> = [
        "/3/trending/movie/week",
        "/3/trending/tv/week",
        "/3/search/multi",
        &format!("/3/movie/{MOVIE}"),
        &format!("/3/tv/{SERIES}"),
        &format!("/3/tv/{SERIES}/season/1"),
    ]
    .iter()
    .map(|p| (*p).to_owned())
    .collect();
    for path in &expected {
        assert_eq!(
            german.get(path).map(String::as_str),
            Some("de-DE"),
            "{path}: {german:?}"
        );
    }
    assert!(german.values().all(|l| l == "de-DE"), "{german:?}");

    // The login art reads the German Trending lists from the cache.
    sqlx::query("DELETE FROM catalog_cache WHERE request LIKE '%language=en-US%'")
        .execute(s.env.app.state.db.pool())
        .await
        .unwrap();
    let res = get("/api/v1/login-art").send(&s.env.app).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert!(
        !res.body["posters"].as_array().unwrap().is_empty(),
        "{}",
        res.raw
    );

    // follows.check reads the followed series in German, too.
    sqlx::query("DELETE FROM catalog_cache")
        .execute(s.env.app.state.db.pool())
        .await
        .unwrap();
    sqlx::query("UPDATE follow SET checked_at = NULL")
        .execute(s.env.app.state.db.pool())
        .await
        .unwrap();
    let before = tmdb_requests(&s).await.len();
    let res = s
        .admin(post("/api/v1/jobs/follows.check/trigger", json!({})))
        .await;
    assert!(res.status.is_success(), "{}", res.raw);
    s.env.drain().await;
    let checked = first_language_per_path(&tmdb_requests(&s).await[before..]);
    assert_eq!(
        checked.get(&format!("/3/tv/{SERIES}")).map(String::as_str),
        Some("de-DE"),
        "{checked:?}"
    );
}
