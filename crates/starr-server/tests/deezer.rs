//! Deezer as an optional music search source next to `MusicBrainz`: the
//! service with its terms, the catalog role that never becomes the
//! default, search from Deezer with `MusicBrainz` answering when it fails,
//! read-only Deezer album and artist views, covers forwarded and never
//! stored, and nothing of Deezer in the database. Deezer is a `wiremock`
//! fake serving the adapter's hand-written fixtures; nothing real is
//! contacted.
#![allow(clippy::unwrap_used, clippy::too_many_lines)]

mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use axum::http::StatusCode;
use common::music::{Music, music};
use common::services::delete;
use common::{get, post};
use serde_json::{Value, json};
use starr_adapter_musicbrainz::covers::CoverArchive;
use starr_adapter_tmdb::images::ImageCdn;
use starr_server::{ImageProxy, app};
use starr_worker::image_cache::ImageCache;
use url::Url;
use wiremock::matchers::{header, path, query_param, query_param_contains};
use wiremock::{Mock, MockServer, ResponseTemplate};

const MD5: &str = "00112233445566778899aabbccddeeff";

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../adapters/deezer/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn ok(name: &str) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("content-type", "application/json")
        .set_body_string(fixture(name))
}

/// Deezer: only requests with Starr's agent get answers; unknown ids get
/// Deezer's "no data" error with HTTP 200.
async fn fake_deezer() -> MockServer {
    let server = MockServer::start().await;
    let routes = [
        ("/search/artist", "search_artist_radiohead.json"),
        ("/search/album", "search_album_ok_computer.json"),
        ("/album/302127", "album_9000.json"),
        ("/album/9000", "album_9000.json"),
        ("/artist/399", "artist_399.json"),
        ("/artist/399/albums", "artist_399_albums.json"),
    ];
    for (route, file) in routes {
        Mock::given(path(route))
            .and(header("user-agent", starr_adapter_kit::USER_AGENT))
            .respond_with(ok(file))
            .mount(&server)
            .await;
    }
    // The charts' other albums (`chart_albums.json`) are filed under Rock,
    // so the charts keep showing them once their genres are read.
    for id in [9010, 9011] {
        Mock::given(path(format!("/album/{id}")))
            .and(header("user-agent", starr_adapter_kit::USER_AGENT))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": id, "title": "Placeholder", "record_type": "album",
                "genre_id": 152, "genres": { "data": [{ "id": 152, "name": "Rock" }] },
            })))
            .mount(&server)
            .await;
    }
    Mock::given(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(ok("error_no_data.json"))
        .with_priority(10)
        .mount(&server)
        .await;
    server
}

async fn add_deezer(m: &Music, base: &str) -> i64 {
    let res = m
        .admin(post(
            "/api/v1/services",
            json!({ "adapterType": "deezer", "name": "Deezer", "baseUrl": base, "termsAccepted": true }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    res.body["service"]["id"].as_i64().unwrap()
}

async fn add_catalog(m: &Music, service: i64) -> common::TestResponse {
    m.admin(post(
        "/api/v1/categories/music/roles",
        json!({ "kind": "catalog", "serviceId": service }),
    ))
    .await
}

/// Music's catalogs as the admin sees them.
async fn music_catalogs(m: &Music) -> Vec<Value> {
    m.admin(get("/api/v1/categories"))
        .await
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category"] == "music")
        .unwrap()["catalogs"]
        .as_array()
        .unwrap()
        .clone()
}

/// The role id of music's catalog of `adapter`.
async fn role_of(m: &Music, adapter: &str) -> i64 {
    music_catalogs(m)
        .await
        .iter()
        .find(|c| c["adapterType"] == adapter)
        .unwrap()["id"]
        .as_i64()
        .unwrap()
}

/// [`both`] with Deezer as priority 1: search and mapped pages read
/// Deezer first.
async fn deezer_first() -> (Music, MockServer, i64) {
    let (m, deezer, id) = both().await;
    let role = role_of(&m, "deezer").await;
    let res = m
        .admin(post(
            &format!("/api/v1/categories/music/roles/{role}/default"),
            json!({}),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    (m, deezer, id)
}

/// `MusicBrainz` and Deezer as music catalogs, `MusicBrainz` priority 1,
/// Discover ready with albums and EPs without compilations.
async fn both() -> (Music, MockServer, i64) {
    let m = music(Some(
        json!({ "releaseTypes": ["album", "ep"], "excludedSecondaryTypes": ["compilation"] }),
    ))
    .await;
    let deezer = fake_deezer().await;
    let id = add_deezer(&m, &deezer.uri()).await;
    let res = add_catalog(&m, id).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    (m, deezer, id)
}

fn summary(res: &common::TestResponse) -> Vec<(String, String, String)> {
    res.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["kind"].as_str().unwrap().to_owned(),
                i["id"].as_str().unwrap().to_owned(),
                i["title"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

async fn paths(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.url.path().to_owned())
        .collect()
}

/// Rows with anything of Deezer: its cache, catalog items it sourced, or
/// keys and titles of its ids.
async fn deezer_rows(m: &Music, deezer: i64) -> i64 {
    let pool = m.env.app.state.db.pool();
    let mut total = 0;
    for (sql, bind) in [
        (
            "SELECT count(*) FROM catalog_cache WHERE service_instance_id = ?",
            true,
        ),
        (
            "SELECT count(*) FROM catalog_item WHERE metadata_source = 'deezer' OR metadata_instance_id = ?",
            true,
        ),
        (
            "SELECT count(*) FROM catalog_key WHERE value LIKE 'deezer:%'",
            false,
        ),
        // A note made from a Deezer page has nothing but the ID.
        (
            "SELECT count(*) FROM album_entry WHERE deezer_id IS NOT NULL AND coalesce(title,
                 release_type, released, track_count, barcode) IS NOT NULL",
            false,
        ),
    ] {
        let query = sqlx::query_as::<_, (i64,)>(sql);
        let query = if bind { query.bind(deezer) } else { query };
        total += query.fetch_one(pool).await.unwrap().0;
    }
    total
}

#[tokio::test]
async fn deezer_takes_no_key_but_its_terms_and_exists_once() {
    let m = music(None).await;
    let types = m.admin(get("/api/v1/service-types")).await;
    let deezer = types
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["typeId"] == "deezer")
        .unwrap();
    assert_eq!(deezer["needsCredential"], false);
    assert_eq!(deezer["defaultBaseUrl"], "https://api.deezer.com");
    assert_eq!(deezer["categories"], json!(["music"]));
    assert_eq!(
        deezer["termsUrl"],
        "https://developers.deezer.com/termsofuse"
    );
    let mb = types
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["typeId"] == "musicbrainz")
        .unwrap();
    assert_eq!(mb["termsUrl"], Value::Null);

    let fake = fake_deezer().await;
    // The terms must be accepted.
    for body in [
        json!({ "adapterType": "deezer", "name": "Deezer", "baseUrl": fake.uri() }),
        json!({ "adapterType": "deezer", "name": "Deezer", "baseUrl": fake.uri(), "termsAccepted": false }),
    ] {
        let res = m.admin(post("/api/v1/services", body)).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
        assert_eq!(res.code(), "validation.terms_not_accepted");
    }
    let id = add_deezer(&m, &fake.uri()).await;
    let audit = m.env.app.state.db.recent_audit(10).await.unwrap();
    let created = audit
        .iter()
        .find(|e| e.action == "services.create" && e.target.as_deref() == Some("Deezer"))
        .unwrap();
    let details: Value = serde_json::from_str(created.details.as_deref().unwrap()).unwrap();
    assert_eq!(details["termsAccepted"], true);
    assert_eq!(details["id"], id);
    // Its budget is per IP: one Deezer per Starr.
    let res = m
        .admin(post(
            "/api/v1/services",
            json!({ "adapterType": "deezer", "name": "Deezer 2", "baseUrl": fake.uri(), "termsAccepted": true }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "services.deezer_exists");
    // A check reads one album, and it passes: the one after adding it, and
    // the scheduled one of all services.
    m.env.drain().await;
    let service = m.admin(get(&format!("/api/v1/services/{id}"))).await;
    assert_eq!(service.body["lastError"], Value::Null, "{}", service.raw);
    assert_eq!(service.body["detectedVersion"], "1.0.0.0");
    assert_eq!(paths(&fake).await, ["/album/302127", "/album/302127"]);
}

/// Music's two catalogs go by priority: the first one added is priority
/// 1 (the default), either may be made priority 1, the relevance moves
/// along, and either may go, leaving the other alone.
#[tokio::test]
async fn either_music_catalog_may_be_priority_one() {
    let m = music(Some(json!({ "releaseTypes": ["album"] }))).await;
    let fake = fake_deezer().await;
    let deezer = add_deezer(&m, &fake.uri()).await;
    let res = add_catalog(&m, deezer).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let mb_service = music_catalogs(&m)
        .await
        .iter()
        .find(|c| c["adapterType"] == "musicbrainz")
        .unwrap()["serviceId"]
        .as_i64()
        .unwrap();
    let (mb_role, deezer_role) = (
        role_of(&m, "musicbrainz").await,
        role_of(&m, "deezer").await,
    );
    let default_of = |catalogs: &[Value], adapter: &str| {
        catalogs
            .iter()
            .find(|c| c["adapterType"] == adapter)
            .unwrap()["isDefault"]
            .clone()
    };
    assert_eq!(default_of(&music_catalogs(&m).await, "musicbrainz"), true);

    // Deezer as priority 1 takes the relevance along.
    let res = m
        .admin(post(
            &format!("/api/v1/categories/music/roles/{deezer_role}/default"),
            json!({}),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let catalogs = music_catalogs(&m).await;
    assert_eq!(default_of(&catalogs, "deezer"), true);
    assert_eq!(default_of(&catalogs, "musicbrainz"), false);
    let deezer_now = catalogs
        .iter()
        .find(|c| c["adapterType"] == "deezer")
        .unwrap();
    assert_eq!(deezer_now["relevance"]["releaseTypes"], json!(["album"]));
    assert_eq!(res.body["discoverReady"], true, "{}", res.raw);
    // Its relevance is a music relevance.
    let res = m
        .admin(common::media::put(
            &format!("/api/v1/categories/music/roles/{deezer_role}/relevance"),
            json!({ "language": "en" }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);

    // MusicBrainz first again, then gone as a role: Deezer alone.
    let res = m
        .admin(post(
            &format!("/api/v1/categories/music/roles/{mb_role}/default"),
            json!({}),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let res = m
        .admin(delete(&format!("/api/v1/categories/music/roles/{mb_role}")))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(default_of(&music_catalogs(&m).await, "deezer"), true);
    // Back as priority 2, then gone as a service.
    let res = add_catalog(&m, mb_service).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    assert_eq!(default_of(&music_catalogs(&m).await, "musicbrainz"), false);
    let res = m
        .admin(delete(&format!("/api/v1/services/{mb_service}")))
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let catalogs = music_catalogs(&m).await;
    assert_eq!(catalogs.len(), 1);
    assert_eq!(default_of(&catalogs, "deezer"), true);
}

/// With both, artists and albums come from Deezer (popular first, `deezer:`
/// ids, Deezer covers) and labels from `MusicBrainz`, side by side;
/// `MusicBrainz` is not asked for artists or albums.
#[tokio::test]
async fn search_takes_artists_and_albums_from_deezer_and_labels_from_musicbrainz() {
    let (m, deezer, id) = deezer_first().await;
    let mb_before = paths(&m.mb).await.len();
    let res = m.mia(get("/api/v1/search?query=ok%20computer")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let found = summary(&res);
    let expected = [
        ("artist", "deezer:399", "Radiohead"),
        ("artist", "deezer:7001", "Radiohead Tribute Band"),
        ("album", "deezer:9001", "OK Computer OKNOTOK 1997 2017"),
        ("album", "deezer:9000", "OK Computer"),
    ];
    assert_eq!(
        found,
        expected
            .iter()
            .map(|(k, i, t)| ((*k).to_owned(), (*i).to_owned(), (*t).to_owned()))
            .collect::<Vec<_>>()
    );
    let album = &res.body["items"][3];
    assert_eq!(album["poster"], format!("deezer:cover:{MD5}"));
    assert_eq!(album["artist"], "Radiohead");
    assert_eq!(album["releaseType"], "album");
    assert_eq!(album["status"], "new");
    assert_eq!(album["requestedByMe"], false);
    assert_eq!(
        res.body["items"][0]["poster"],
        "deezer:artist:0123456789abcdef0123456789abcdef"
    );
    assert_eq!(res.body["next"], 2);
    // MusicBrainz searched labels only.
    let mb_paths = paths(&m.mb).await;
    assert_eq!(mb_paths[mb_before..], ["/ws/2/label"], "{mb_paths:?}");
    assert_eq!(
        paths(&deezer)
            .await
            .iter()
            .filter(|p| p.starts_with("/search/"))
            .count(),
        2
    );
    // Nothing of it stays: no cache, no catalog item, no key.
    let again = m.mia(get("/api/v1/search?query=ok%20computer")).await;
    assert_eq!(summary(&again), found);
    assert_eq!(
        paths(&deezer)
            .await
            .iter()
            .filter(|p| p.starts_with("/search/"))
            .count(),
        4
    );
    assert_eq!(deezer_rows(&m, id).await, 0);
}

/// Deezer failing (an error, its refusal, or "slow down") never empties
/// the search: `MusicBrainz` answers artists and albums as before.
#[tokio::test]
async fn musicbrainz_answers_when_deezer_fails() {
    for answer in [
        ResponseTemplate::new(500),
        ResponseTemplate::new(403),
        ok("error_quota.json"),
        ok("error_other.json"),
    ] {
        let (m, deezer, _) = deezer_first().await;
        Mock::given(path("/search/album"))
            .respond_with(answer)
            .with_priority(1)
            .mount(&deezer)
            .await;
        let res = m.mia(get("/api/v1/search?query=ok%20computer")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        let kinds: Vec<String> = summary(&res).into_iter().map(|(k, _, _)| k).collect();
        assert_eq!(kinds, ["artist", "artist", "album", "album"]);
        // MusicBrainz answered: music is not unavailable.
        assert_eq!(res.body["unavailable"], json!([]));
        assert!(
            summary(&res)
                .iter()
                .all(|(_, id, _)| !id.starts_with("deezer:")),
            "{}",
            res.raw
        );
        assert_eq!(
            res.body["items"][3]["id"],
            "b1392450-e666-3926-a536-22c65f834433"
        );
    }
}

/// Deezer failing on a later page ends its artists and albums there:
/// `MusicBrainz`'s page 2 would follow a page 1 the member never saw.
#[tokio::test]
async fn a_later_deezer_page_that_fails_ends_artists_and_albums() {
    let (m, deezer, _) = deezer_first().await;
    Mock::given(path("/search/album"))
        .and(query_param("index", "25"))
        .respond_with(ok("error_quota.json"))
        .with_priority(1)
        .mount(&deezer)
        .await;
    let mb_before = paths(&m.mb).await.len();
    let res = m
        .mia(get("/api/v1/search?query=ok%20computer&page=2"))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let ids: Vec<String> = summary(&res).into_iter().map(|(_, i, _)| i).collect();
    assert!(ids.iter().all(|i| !i.starts_with("deezer:")), "{ids:?}");
    let mb_paths = paths(&m.mb).await;
    assert!(
        mb_paths[mb_before..].iter().all(|p| p == "/ws/2/label"),
        "{mb_paths:?}"
    );
}

/// Without Deezer nothing changes: `MusicBrainz` searches everything.
#[tokio::test]
async fn without_deezer_musicbrainz_searches_everything() {
    let m = music(Some(json!({}))).await;
    let res = m.mia(get("/api/v1/search?query=ok%20computer")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let ids: Vec<String> = summary(&res).into_iter().map(|(_, i, _)| i).collect();
    assert!(ids.iter().all(|i| !i.starts_with("deezer:")), "{ids:?}");
    assert_eq!(ids.len(), 4);
}

/// A Deezer album or artist opens read-only: Deezer's data live, no
/// request, nothing stored; members are not told it is Deezer's.
#[tokio::test]
async fn deezer_albums_and_artists_open_read_only() {
    let (m, _deezer, id) = both().await;
    let res = m.mia(get("/api/v1/albums/deezer:9000")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let album = &res.body;
    assert_eq!(album["id"], "deezer:9000");
    assert_eq!(album["title"], "OK Computer");
    assert_eq!(album["artist"], "Radiohead");
    assert_eq!(album["artistId"], "deezer:399");
    assert_eq!(album["year"], 1997);
    assert_eq!(album["cover"], format!("deezer:cover:{MD5}"));
    assert_eq!(album["trackCount"], 3);
    assert_eq!(album["tracks"].as_array().unwrap().len(), 3);
    assert_eq!(album["label"], "Placeholder Records");
    assert_eq!(album["labelId"], Value::Null);
    assert_eq!(album["status"], "new");
    assert_eq!(album["requestable"], false);
    assert_eq!(album["genres"], json!(["Rock", "Alternative"]));
    // Members are not told whose data it is.
    assert_eq!(album["attributions"], json!([]));

    let res = m.mia(get("/api/v1/artists/deezer:399")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let artist = &res.body;
    assert_eq!(artist["id"], "deezer:399");
    assert_eq!(artist["name"], "Radiohead");
    assert_eq!(
        artist["cover"],
        "deezer:artist:0123456789abcdef0123456789abcdef"
    );
    assert_eq!(artist["requestable"], false);
    let albums: Vec<(&str, bool)> = artist["albums"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            (
                a["id"].as_str().unwrap(),
                a["inDefaultView"].as_bool().unwrap(),
            )
        })
        .collect();
    // The category's release types: albums without secondary types.
    assert_eq!(
        albums,
        [
            ("deezer:9002", false),
            ("deezer:9001", false),
            ("deezer:9000", true)
        ]
    );
    assert_eq!(artist["attributions"], json!([]));

    // Unknown and malformed Deezer ids are not found.
    for url in [
        "/api/v1/albums/deezer:1",
        "/api/v1/albums/deezer:09000",
        "/api/v1/artists/deezer:1",
        "/api/v1/labels/deezer:1",
    ] {
        let res = m.mia(get(url)).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{url}: {}", res.raw);
        assert_eq!(res.code(), "catalog.not_found", "{url}");
    }
    assert_eq!(deezer_rows(&m, id).await, 0);
}

/// Without a Deezer catalog role a `deezer:` id names nothing.
#[tokio::test]
async fn deezer_ids_need_deezer() {
    let m = music(Some(json!({}))).await;
    let res = m.mia(get("/api/v1/albums/deezer:9000")).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert_eq!(res.code(), "catalog.not_found");
}

/// `deezer:` ids never reach a request or a follow: only MBIDs do.
#[tokio::test]
async fn requests_and_follows_refuse_deezer_ids() {
    let (m, _deezer, _) = both().await;
    // A complete music source, so the id is what is refused.
    let (_lidarr, server) = common::lidarr::fake_lidarr().await;
    let res = m
        .admin(post(
            "/api/v1/services",
            json!({ "adapterType": "lidarr", "name": "Lidarr", "baseUrl": server.uri(), "apiKey": common::services::API_KEY }),
        ))
        .await;
    let lidarr = res.body["service"]["id"].as_i64().unwrap();
    m.env.drain().await;
    let res = m
        .admin(common::media::put(
            "/api/v1/categories/music/source",
            json!({ "serviceId": lidarr }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    m.admin(post(
        &format!("/api/v1/services/{lidarr}/source-lists/refresh"),
        json!({}),
    ))
    .await;
    m.env.drain().await;
    let res = m
        .admin(common::media::put(
            "/api/v1/categories/music/source/settings",
            json!({ "qualityProfileId": 2, "metadataProfileId": 1, "rootFolderPath": "/music" }),
        ))
        .await;
    assert_eq!(res.body["requestsReady"], true, "{}", res.raw);

    let cases = [
        (
            "/api/v1/requests",
            json!({ "kind": "album", "titleId": "deezer:9000" }),
            "catalog.not_found",
        ),
        (
            "/api/v1/requests",
            json!({ "kind": "artist", "titleId": "a74b1b7f-71a5-4011-9441-d0b5e4122711", "albums": ["deezer:9000"] }),
            "requests.unknown_album",
        ),
        (
            "/api/v1/follows",
            json!({ "kind": "artist", "titleId": "deezer:399" }),
            "catalog.not_found",
        ),
    ];
    for (url, body, code) in cases {
        let res = m.mia(post(url, body.clone())).await;
        assert!(res.status.is_client_error(), "{body}: {}", res.raw);
        assert_eq!(res.code(), code, "{body}");
    }
}

struct CacheDir(PathBuf);

impl CacheDir {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "starr-deezer-images-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn files(&self) -> usize {
        fn walk(dir: &std::path::Path) -> usize {
            std::fs::read_dir(dir).map_or(0, |entries| {
                entries
                    .flatten()
                    .map(|e| {
                        let p = e.path();
                        if p.is_dir() { walk(&p) } else { 1 }
                    })
                    .sum()
            })
        }
        walk(&self.0)
    }
}

impl Drop for CacheDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Deezer covers are forwarded, never stored: no disk copy, `private,
/// no-store` without `ETag`, every view fetched again; only images whose
/// bytes are an image; only with Deezer set up.
#[tokio::test]
async fn deezer_covers_are_forwarded_and_never_stored() {
    let (mut m, _deezer, _) = both().await;
    let cdn = MockServer::start().await;
    // A WebP by its first bytes (text-safe for the test client), sent
    // with a type that says nothing.
    let webp = b"RIFF\0\0\0\0WEBPVP8 ".to_vec();
    Mock::given(path(format!(
        "/images/cover/{MD5}/500x500-000000-80-0-0.jpg"
    )))
    .and(header("user-agent", starr_adapter_kit::USER_AGENT))
    .respond_with(
        ResponseTemplate::new(200)
            .insert_header("content-type", "binary/octet-stream")
            .set_body_bytes(webp),
    )
    .mount(&cdn)
    .await;
    Mock::given(path(format!(
        "/images/artist/{MD5}/250x250-000000-80-0-0.jpg"
    )))
    .respond_with(
        ResponseTemplate::new(200)
            .insert_header("content-type", "image/jpeg")
            .set_body_string("<html>not an image</html>"),
    )
    .mount(&cdn)
    .await;
    Mock::given(query_param("never", "asked"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&cdn)
        .await;
    let dir = CacheDir::new();
    let proxy = ImageProxy::new(
        ImageCdn::with_base(Url::parse("http://127.0.0.1:9/").unwrap()).unwrap(),
        CoverArchive::with_base(Url::parse("http://127.0.0.1:9/").unwrap(), 100).unwrap(),
        ImageCache::new(dir.0.clone()),
    )
    .with_deezer_images(
        starr_adapter_deezer::images::DeezerImages::with_base(Url::parse(&cdn.uri()).unwrap())
            .unwrap(),
    );
    m.env.app.state = m.env.app.state.clone().with_images(proxy);
    m.env.app.router = app(m.env.app.state.clone());

    let url = format!("/api/v1/images/deezer/500/cover:{MD5}");
    for _ in 0..2 {
        let res = m.mia(get(&url)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        assert_eq!(res.headers["content-type"], "image/webp");
        assert_eq!(res.headers["cache-control"], "private, no-store");
        assert!(res.headers.get("etag").is_none());
    }
    assert_eq!(cdn.received_requests().await.unwrap().len(), 2);
    assert_eq!(dir.files(), 0);
    // Bytes that are no image are never passed through.
    let res = m
        .mia(get(&format!("/api/v1/images/deezer/250/artist:{MD5}")))
        .await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.raw);
    assert!(
        res.headers["cache-control"]
            .to_str()
            .unwrap()
            .contains("no-store")
    );
    // Strict references and sizes, checked before any request.
    let before = cdn.received_requests().await.unwrap().len();
    for bad in [
        format!("/api/v1/images/deezer/1200/cover:{MD5}"),
        format!("/api/v1/images/deezer/500/playlist:{MD5}"),
        format!("/api/v1/images/deezer/500/{MD5}"),
        "/api/v1/images/deezer/500/cover:..%2F..%2Fetc".to_owned(),
        format!("/api/v1/images/deezer/500/cover:{}", MD5.to_uppercase()),
    ] {
        let res = m.mia(get(&bad)).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    assert_eq!(cdn.received_requests().await.unwrap().len(), before);
    assert_eq!(dir.files(), 0);
}

#[tokio::test]
async fn deezer_covers_need_deezer() {
    let mut m = music(Some(json!({}))).await;
    let cdn = MockServer::start().await;
    let dir = CacheDir::new();
    let proxy = ImageProxy::new(
        ImageCdn::with_base(Url::parse("http://127.0.0.1:9/").unwrap()).unwrap(),
        CoverArchive::with_base(Url::parse("http://127.0.0.1:9/").unwrap(), 100).unwrap(),
        ImageCache::new(dir.0.clone()),
    )
    .with_deezer_images(
        starr_adapter_deezer::images::DeezerImages::with_base(Url::parse(&cdn.uri()).unwrap())
            .unwrap(),
    );
    m.env.app.state = m.env.app.state.clone().with_images(proxy);
    m.env.app.router = app(m.env.app.state.clone());
    let res = m
        .mia(get(&format!("/api/v1/images/deezer/500/cover:{MD5}")))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    // A Deezer service that is no music catalog serves nothing either.
    let deezer = fake_deezer().await;
    add_deezer(&m, &deezer.uri()).await;
    let res = m
        .mia(get(&format!("/api/v1/images/deezer/500/cover:{MD5}")))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert!(cdn.received_requests().await.unwrap().is_empty());
}

// --- Mapping Deezer titles to MusicBrainz ----------------------------------

const OK_COMPUTER: &str = "b1392450-e666-3926-a536-22c65f834433";
const OK_COMPUTER_RELEASE: &str = "0b6b4ba0-d36f-47bd-b4ea-6a5b91842d29";
const RADIOHEAD: &str = "a74b1b7f-71a5-4011-9441-d0b5e4122711";
/// A made-up release group crediting Radiohead alone.
const SOLO: &str = "2d6b4ba0-0000-4000-8000-0000000000a1";

fn mb_ok(name: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_string(common::music::fixture(name))
}

/// `MusicBrainz` knows no Deezer URL (a 404 for one, an empty list for
/// several) and no barcode, unless a test mounts more.
async fn mb_knows_nothing(mb: &MockServer) {
    Mock::given(path("/ws/2/url"))
        .respond_with(ResponseTemplate::new(404).set_body_string(r#"{"error":"Not Found"}"#))
        .with_priority(9)
        .mount(mb)
        .await;
    Mock::given(path("/ws/2/release"))
        .and(query_param_contains("query", "barcode:"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "count": 0, "offset": 0, "releases": [] })),
        )
        .with_priority(9)
        .mount(mb)
        .await;
}

/// The URL lookup naming `resource` answers `answer`.
async fn mb_url(mb: &MockServer, resource: &str, answer: ResponseTemplate) {
    Mock::given(path("/ws/2/url"))
        .and(query_param("resource", resource))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(answer)
        .with_priority(1)
        .mount(mb)
        .await;
}

/// OK Computer's release names its release group.
async fn mb_release_group_of(mb: &MockServer) {
    Mock::given(path(format!("/ws/2/release/{OK_COMPUTER_RELEASE}")))
        .and(query_param("inc", "release-groups"))
        .respond_with(mb_ok("ws2/release_ok_computer_release_group.json"))
        .with_priority(1)
        .mount(mb)
        .await;
}

/// A Deezer album answered inline (placeholders), Radiohead (399) its
/// only main artist.
async fn deezer_album(deezer: &MockServer, id: u64, upc: &str, released: &str) {
    Mock::given(path(format!("/album/{id}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": id, "title": format!("Placeholder Album {id}"), "upc": upc,
            "release_date": released, "record_type": "album", "nb_tracks": 1,
            "md5_image": MD5,
            "contributors": [{ "id": 399, "name": "Radiohead", "role": "Main" }],
            "artist": { "id": 399, "name": "Radiohead" },
            "tracks": { "data": [{ "title": "Track One", "duration": 100 }] },
        })))
        .with_priority(1)
        .mount(deezer)
        .await;
}

async fn mb_requests(m: &Music, prefix: &str) -> usize {
    paths(&m.mb)
        .await
        .iter()
        .filter(|p| p.starts_with(prefix))
        .count()
}

type MappingRow = (String, i64, Option<String>, String, String, Option<String>);

async fn mappings(m: &Music) -> Vec<MappingRow> {
    sqlx::query_as(
        "SELECT kind, deezer_id, mbid, method, checked_at, retry_after FROM deezer_mapping
         ORDER BY kind, deezer_id",
    )
    .fetch_all(m.env.app.state.db.pool())
    .await
    .unwrap()
}

fn days_between(from: &str, to: &str) -> i64 {
    let at = |t: &str| chrono::DateTime::parse_from_rfc3339(t).unwrap();
    (at(to) - at(from)).num_days()
}

/// An album `MusicBrainz` links to its Deezer page opens as its release
/// group: the answer names the MBID, the mapping is stored (only the
/// IDs), and the next open reads it instead of asking again. Search then
/// shows the album under its MBID with its status, as a `MusicBrainz` card.
#[tokio::test]
async fn an_album_musicbrainz_links_opens_as_its_release_group() {
    let (m, _deezer, id) = deezer_first().await;
    mb_knows_nothing(&m.mb).await;
    mb_url(
        &m.mb,
        "https://www.deezer.com/album/9000",
        mb_ok("ws2/url_deezer_album_9000.json"),
    )
    .await;
    mb_release_group_of(&m.mb).await;

    let res = m.mia(get("/api/v1/albums/deezer:9000")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["musicbrainzMatch"], "found");
    assert_eq!(res.body["musicbrainzId"], OK_COMPUTER);
    assert_eq!(res.body["requestable"], false);
    let rows = mappings(&m).await;
    // OK Computer credits two artists in MusicBrainz: no artist by credit.
    assert_eq!(rows.len(), 1, "{rows:?}");
    let (kind, deezer_id, mbid, method, _, retry) = &rows[0];
    assert_eq!(
        (
            kind.as_str(),
            *deezer_id,
            mbid.as_deref(),
            method.as_str(),
            retry
        ),
        ("album", 9000, Some(OK_COMPUTER), "url", &None)
    );
    // No barcode search once the URL answered.
    assert_eq!(mb_requests(&m, "/ws/2/release?").await, 0);
    assert!(
        !paths(&m.mb).await.iter().any(|p| p == "/ws/2/release"),
        "barcode searched"
    );

    // Stored: no lookup again.
    let urls = mb_requests(&m, "/ws/2/url").await;
    let res = m.mia(get("/api/v1/albums/deezer:9000")).await;
    assert_eq!(res.body["musicbrainzId"], OK_COMPUTER);
    assert_eq!(mb_requests(&m, "/ws/2/url").await, urls);

    // Search swaps in the MBID: a MusicBrainz card with Deezer's cover.
    let res = m.mia(get("/api/v1/search?query=ok%20computer")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let album = res.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["title"] == "OK Computer")
        .unwrap();
    assert_eq!(album["id"], OK_COMPUTER);
    assert_eq!(album["poster"], format!("deezer:cover:{MD5}"));
    assert_eq!(album["status"], "new");
    // Nothing of Deezer's content was kept.
    assert_eq!(deezer_rows(&m, id).await, 0);
}

/// Without a URL relation, the barcode Deezer lists (read live) finds the
/// release group in one search; the artist credited alone on both sides
/// maps the Deezer artist as well.
#[tokio::test]
async fn an_album_is_found_by_its_barcode_and_maps_its_sole_artist() {
    let (m, deezer, _) = both().await;
    mb_knows_nothing(&m.mb).await;
    deezer_album(&deezer, 9100, "0724385522925", "1997-05-21").await;
    Mock::given(path("/ws/2/release"))
        .and(query_param(
            "query",
            "barcode:0724385522925 OR barcode:724385522925",
        ))
        .respond_with(mb_ok("ws2/search_release_barcode.json"))
        .with_priority(1)
        .mount(&m.mb)
        .await;
    // The release group credits Radiohead alone here.
    Mock::given(path(format!("/ws/2/release-group/{OK_COMPUTER}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": OK_COMPUTER, "title": "OK Computer", "primary-type": "Album",
            "first-release-date": "1997-05-21",
            "artist-credit": [{ "name": "Radiohead", "joinphrase": "",
                "artist": { "id": RADIOHEAD, "name": "Radiohead" } }],
            "releases": [],
        })))
        .with_priority(1)
        .mount(&m.mb)
        .await;

    let res = m.mia(get("/api/v1/albums/deezer:9100")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["musicbrainzMatch"], "found");
    assert_eq!(res.body["musicbrainzId"], OK_COMPUTER);
    let rows: Vec<(String, i64, Option<String>, String)> = mappings(&m)
        .await
        .into_iter()
        .map(|(k, i, mb, method, _, _)| (k, i, mb, method))
        .collect();
    assert_eq!(
        rows,
        [
            (
                "album".to_owned(),
                9100,
                Some(OK_COMPUTER.to_owned()),
                "barcode".to_owned()
            ),
            (
                "artist".to_owned(),
                399,
                Some(RADIOHEAD.to_owned()),
                "credit".to_owned()
            ),
        ]
    );
    // The artist opens as MusicBrainz's from now on, without a lookup.
    let urls = mb_requests(&m, "/ws/2/url").await;
    let res = m.mia(get("/api/v1/artists/deezer:399")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["musicbrainzMatch"], "found");
    assert_eq!(res.body["musicbrainzId"], RADIOHEAD);
    assert_eq!(mb_requests(&m, "/ws/2/url").await, urls);
}

/// A barcode several release groups carry maps nothing (no guessing).
#[tokio::test]
async fn a_barcode_of_several_release_groups_maps_nothing() {
    let (m, deezer, _) = both().await;
    mb_knows_nothing(&m.mb).await;
    deezer_album(&deezer, 9101, "0000000000017", "1997-05-21").await;
    Mock::given(path("/ws/2/release"))
        .and(query_param_contains("query", "barcode:0000000000017"))
        .respond_with(mb_ok("ws2/search_release_barcode.json"))
        .with_priority(1)
        .mount(&m.mb)
        .await;
    let res = m.mia(get("/api/v1/albums/deezer:9101")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["musicbrainzMatch"], "notFound");
    assert_eq!(res.body["musicbrainzId"], Value::Null);
}

/// An album `MusicBrainz` does not know: "not found", stored with a time
/// to try again (a day for a new album, two weeks for an old one), and
/// not asked again before that.
#[tokio::test]
async fn an_album_musicbrainz_does_not_know_is_tried_again_later() {
    let (m, deezer, id) = both().await;
    mb_knows_nothing(&m.mb).await;
    let today = m.env.app.clock.now().date_naive();
    let recent = (today - chrono::TimeDelta::days(10)).to_string();
    deezer_album(&deezer, 9200, "0000000000031", &recent).await;
    deezer_album(&deezer, 9201, "0000000000048", "1997-05-21").await;
    for album in [9200, 9201] {
        let res = m.mia(get(&format!("/api/v1/albums/deezer:{album}"))).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        assert_eq!(res.body["musicbrainzMatch"], "notFound");
        assert_eq!(res.body["requestable"], false);
    }
    let rows = mappings(&m).await;
    let retry: Vec<(i64, Option<&str>, &str, i64)> = rows
        .iter()
        .map(|(_, i, mb, method, at, retry)| {
            (
                *i,
                mb.as_deref(),
                method.as_str(),
                days_between(at, retry.as_deref().unwrap()),
            )
        })
        .collect();
    assert_eq!(
        retry,
        [(9200, None, "barcode", 1), (9201, None, "barcode", 14)]
    );
    // Asked once each: the URL lookup and the barcode search.
    let asked = paths(&m.mb).await.len();
    assert_eq!(mb_requests(&m, "/ws/2/url").await, 2);
    let res = m.mia(get("/api/v1/albums/deezer:9201")).await;
    assert_eq!(res.body["musicbrainzMatch"], "notFound");
    assert_eq!(paths(&m.mb).await.len(), asked);
    // The search keeps it a Deezer card.
    assert_eq!(deezer_rows(&m, id).await, 0);
}

/// `MusicBrainz` failing (lookup and search refused) leaves the mapping
/// unknown: nothing is stored, the next open asks again.
#[tokio::test]
async fn an_unreachable_musicbrainz_leaves_the_mapping_unknown() {
    let (m, _deezer, _) = both().await;
    Mock::given(path("/ws/2/url"))
        .respond_with(ResponseTemplate::new(500))
        .with_priority(1)
        .mount(&m.mb)
        .await;
    Mock::given(path("/ws/2/release"))
        .and(query_param_contains("query", "barcode:"))
        .respond_with(ResponseTemplate::new(500))
        .with_priority(1)
        .mount(&m.mb)
        .await;
    let res = m.mia(get("/api/v1/albums/deezer:9000")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["musicbrainzMatch"], "unknown");
    assert_eq!(res.body["musicbrainzId"], Value::Null);
    assert_eq!(mappings(&m).await.len(), 0);
}

/// An artist: by their own URL relation, in the same lookup as their
/// albums' pages.
#[tokio::test]
async fn an_artist_musicbrainz_links_opens_as_that_artist() {
    let (m, _deezer, _) = both().await;
    mb_knows_nothing(&m.mb).await;
    mb_url(
        &m.mb,
        "https://www.deezer.com/artist/399",
        mb_ok("ws2/url_deezer_batch.json"),
    )
    .await;
    let res = m.mia(get("/api/v1/artists/deezer:399")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["musicbrainzMatch"], "found");
    assert_eq!(res.body["musicbrainzId"], RADIOHEAD);
    // One lookup with the artist's page and their albums' pages.
    let requests = m.mb.received_requests().await.unwrap();
    let lookup: Vec<&wiremock::Request> = requests
        .iter()
        .filter(|r| r.url.path() == "/ws/2/url")
        .collect();
    assert_eq!(lookup.len(), 1);
    let resources: Vec<String> = lookup[0]
        .url
        .query_pairs()
        .filter(|(k, _)| k == "resource")
        .map(|(_, v)| v.into_owned())
        .collect();
    assert_eq!(
        resources,
        [
            "https://www.deezer.com/artist/399",
            "https://www.deezer.com/album/9002",
            "https://www.deezer.com/album/9001",
            "https://www.deezer.com/album/9000",
        ]
    );
    let rows = mappings(&m).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].3, "url");
}

/// Without their own URL relation, an artist maps by an album of theirs
/// that `MusicBrainz` links, when both sides credit the artist alone; the
/// album is stored on the way. Otherwise "not found" for two weeks, and
/// the albums the view lists that are mapped carry their MBIDs.
#[tokio::test]
async fn an_artist_maps_by_the_sole_credit_of_a_linked_album() {
    let (m, deezer, _) = both().await;
    mb_knows_nothing(&m.mb).await;
    deezer_album(&deezer, 9000, "0000000000000", "1997-05-21").await;
    Mock::given(path("/ws/2/url"))
        .and(query_param("resource", "https://www.deezer.com/artist/399"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "url-count": 1, "url-offset": 0,
            "urls": [{ "resource": "https://www.deezer.com/album/9000",
                "relations": [{ "target-type": "release_group",
                    "release_group": { "id": SOLO } }] }],
        })))
        .with_priority(1)
        .mount(&m.mb)
        .await;
    Mock::given(path(format!("/ws/2/release-group/{SOLO}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": SOLO, "title": "Placeholder Album A", "primary-type": "Album",
            "artist-credit": [{ "name": "Radiohead", "joinphrase": "",
                "artist": { "id": RADIOHEAD, "name": "Radiohead" } }],
            "releases": [],
        })))
        .mount(&m.mb)
        .await;
    let res = m.mia(get("/api/v1/artists/deezer:399")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["musicbrainzMatch"], "found");
    assert_eq!(res.body["musicbrainzId"], RADIOHEAD);
    let rows: Vec<(String, i64, Option<String>, String)> = mappings(&m)
        .await
        .into_iter()
        .map(|(k, i, mb, method, _, _)| (k, i, mb, method))
        .collect();
    assert_eq!(
        rows,
        [
            (
                "album".to_owned(),
                9000,
                Some(SOLO.to_owned()),
                "url".to_owned()
            ),
            (
                "artist".to_owned(),
                399,
                Some(RADIOHEAD.to_owned()),
                "credit".to_owned()
            ),
        ]
    );
}

#[tokio::test]
async fn an_artist_musicbrainz_does_not_know_lists_their_mapped_albums_by_mbid() {
    let (m, _deezer, _) = both().await;
    mb_knows_nothing(&m.mb).await;
    // OK Computer is known from an earlier open.
    m.env
        .app
        .state
        .db
        .record_deezer_mapping(
            starr_db::deezer::DeezerKind::Album,
            9000,
            &starr_db::deezer::DeezerMapping::found(
                uuid::Uuid::parse_str(OK_COMPUTER).unwrap(),
                starr_db::deezer::MappingMethod::Url,
                m.env.app.clock.now(),
            ),
        )
        .await
        .unwrap();
    let res = m.mia(get("/api/v1/artists/deezer:399")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    // OK Computer credits two artists in MusicBrainz: no credit.
    assert_eq!(res.body["musicbrainzMatch"], "notFound");
    let ids: Vec<&str> = res.body["albums"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["deezer:9002", "deezer:9001", OK_COMPUTER]);
    let rows = mappings(&m).await;
    let artist = rows.iter().find(|r| r.0 == "artist").unwrap();
    assert_eq!(artist.2, None);
    assert_eq!(artist.3, "credit");
    assert_eq!(days_between(&artist.4, artist.5.as_deref().unwrap()), 14);
}

/// Two Deezer editions mapped to one release group show as one card, where
/// the first appears.
#[tokio::test]
async fn two_deezer_editions_of_one_release_group_show_once_in_search() {
    let (m, _deezer, _) = deezer_first().await;
    for album in [9000, 9001] {
        m.env
            .app
            .state
            .db
            .record_deezer_mapping(
                starr_db::deezer::DeezerKind::Album,
                album,
                &starr_db::deezer::DeezerMapping::found(
                    uuid::Uuid::parse_str(OK_COMPUTER).unwrap(),
                    starr_db::deezer::MappingMethod::Url,
                    m.env.app.clock.now(),
                ),
            )
            .await
            .unwrap();
    }
    let res = m.mia(get("/api/v1/search?query=ok%20computer")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let albums: Vec<(String, String)> = summary(&res)
        .into_iter()
        .filter(|(k, _, _)| k == "album")
        .map(|(_, i, t)| (i, t))
        .collect();
    assert_eq!(
        albums,
        [(
            OK_COMPUTER.to_owned(),
            "OK Computer OKNOTOK 1997 2017".to_owned()
        )]
    );
}

/// An artist whose URL lookup fails stays unknown: nothing is stored, and
/// Deezer's view offers no follow (a follow needs the artist MBID; the
/// member opens the artist again once `MusicBrainz` answers).
#[tokio::test]
async fn an_artist_stays_unknown_while_musicbrainz_fails() {
    let (m, _deezer, _) = both().await;
    Mock::given(path("/ws/2/url"))
        .respond_with(ResponseTemplate::new(500))
        .with_priority(1)
        .mount(&m.mb)
        .await;
    let res = m.mia(get("/api/v1/artists/deezer:399")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["musicbrainzMatch"], "unknown");
    assert_eq!(res.body["requestable"], false);
    assert_eq!(mappings(&m).await.len(), 0);
}

/// Store a found mapping, as an earlier open would have.
async fn mapped(m: &Music, kind: starr_db::deezer::DeezerKind, id: u64, mbid: &str) {
    m.env
        .app
        .state
        .db
        .record_deezer_mapping(
            kind,
            id,
            &starr_db::deezer::DeezerMapping::found(
                uuid::Uuid::parse_str(mbid).unwrap(),
                starr_db::deezer::MappingMethod::Url,
                m.env.app.clock.now(),
            ),
        )
        .await
        .unwrap();
}

/// `MusicBrainz` answers `status` to every lookup of `route`.
async fn mb_fails(m: &Music, route: &str, status: u16) {
    Mock::given(path(route))
        .respond_with(ResponseTemplate::new(status))
        .with_priority(1)
        .mount(&m.mb)
        .await;
}

/// While `MusicBrainz` fails, a mapped album's own page (its MBID) shows
/// Deezer's data read live (`fallback` set, no credit); the member's
/// status and the request button stay as `MusicBrainz`'s page has them.
/// Nothing of Deezer is stored. Without a mapping the page fails as
/// before.
#[tokio::test]
async fn a_mapped_album_page_shows_deezer_while_musicbrainz_fails() {
    use starr_db::deezer::DeezerKind;
    let (m, deezer, id) = both().await;
    mapped(&m, DeezerKind::Album, 9000, OK_COMPUTER).await;
    mapped(&m, DeezerKind::Artist, 399, RADIOHEAD).await;
    mb_fails(&m, &format!("/ws/2/release-group/{OK_COMPUTER}"), 500).await;

    let res = m.mia(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let album = &res.body;
    assert_eq!(album["id"], OK_COMPUTER);
    assert_eq!(album["fallback"], "musicbrainzUnreachable");
    assert_eq!(album["title"], "OK Computer");
    assert_eq!(album["artist"], "Radiohead");
    // The artist opens as MusicBrainz's page, mapped.
    assert_eq!(album["artistId"], RADIOHEAD);
    assert_eq!(album["cover"], format!("deezer:cover:{MD5}"));
    assert_eq!(album["tracks"].as_array().unwrap().len(), 3);
    assert_eq!(album["status"], "new");
    assert_eq!(album["musicbrainzMatch"], Value::Null);
    assert_eq!(album["labelId"], Value::Null);
    assert_eq!(album["attributions"], json!([]));
    // Requestable as far as the category is (no source here).
    assert_eq!(album["requestable"], false);
    assert!(paths(&deezer).await.contains(&"/album/9000".to_owned()));
    assert_eq!(deezer_rows(&m, id).await, 0);

    // An unmapped album: MusicBrainz's failure as before.
    mb_fails(&m, &format!("/ws/2/release-group/{SOLO}"), 500).await;
    let res = m.mia(get(&format!("/api/v1/albums/{SOLO}"))).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.raw);
    assert_eq!(res.code(), "catalog.unavailable");
}

/// The fallback needs Deezer to answer too, and Deezer as a music catalog.
#[tokio::test]
async fn no_fallback_without_deezer_or_when_it_fails_too() {
    use starr_db::deezer::DeezerKind;
    let (m, deezer, id) = both().await;
    mb_fails(&m, &format!("/ws/2/release-group/{OK_COMPUTER}"), 500).await;
    mapped(&m, DeezerKind::Album, 9000, OK_COMPUTER).await;
    Mock::given(path("/album/9000"))
        .respond_with(ResponseTemplate::new(500))
        .with_priority(1)
        .mount(&deezer)
        .await;
    let res = m.mia(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.raw);
    assert_eq!(res.code(), "catalog.unavailable");

    // Deezer removed from music: no fallback either.
    let categories = m.admin(get("/api/v1/categories")).await;
    let music = categories
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category"] == "music")
        .unwrap()
        .clone();
    let role = music["catalogs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["serviceId"] == id)
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let res = m
        .admin(delete(&format!("/api/v1/categories/music/roles/{role}")))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let asked = paths(&deezer).await.len();
    let res = m.mia(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.raw);
    // Deezer was not even asked.
    assert_eq!(paths(&deezer).await.len(), asked);
}

/// A mapped artist's page shows Deezer's albums while `MusicBrainz`
/// fails: the mapped ones under their MBID with the member's status, the
/// others mapped in one batched URL lookup where `MusicBrainz` links a
/// release group, the rest as Deezer's.
#[tokio::test]
async fn a_mapped_artist_page_shows_deezer_while_musicbrainz_fails() {
    use starr_db::deezer::DeezerKind;
    let (m, _deezer, id) = both().await;
    mapped(&m, DeezerKind::Artist, 399, RADIOHEAD).await;
    mapped(&m, DeezerKind::Album, 9000, OK_COMPUTER).await;
    mb_fails(&m, &format!("/ws/2/artist/{RADIOHEAD}"), 500).await;
    // One lookup for the two unmapped albums: 9001 is a release group.
    Mock::given(path("/ws/2/url"))
        .and(query_param_contains("resource", "deezer.com/album/9001"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "url-count": 1, "url-offset": 0,
            "urls": [{
                "id": "3f2a7c4e-0000-4000-8000-000000009001",
                "resource": "https://www.deezer.com/album/9001",
                "relations": [{ "target-type": "release_group",
                    "release_group": { "id": SOLO, "title": "Placeholder" } }],
            }],
        })))
        .with_priority(1)
        .mount(&m.mb)
        .await;
    mb_knows_nothing(&m.mb).await;

    let res = m.mia(get(&format!("/api/v1/artists/{RADIOHEAD}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    // The unmapped albums are looked up in the background; the next read
    // shows what was found.
    let mut waited = 0;
    while !mappings(&m).await.iter().any(|r| r.1 == 9001) {
        assert!(waited < 100, "9001 never mapped");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        waited += 1;
    }
    let res = m.mia(get(&format!("/api/v1/artists/{RADIOHEAD}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["id"], RADIOHEAD);
    assert_eq!(res.body["name"], "Radiohead");
    assert_eq!(res.body["fallback"], "musicbrainzUnreachable");
    assert_eq!(res.body["attributions"], json!([]));
    assert_eq!(res.body["genres"], json!([]));
    let ids: Vec<&str> = res.body["albums"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["deezer:9002", SOLO, OK_COMPUTER]);
    // One lookup per open (9002 stays unlinked, so it is asked again).
    let mut waited = 0;
    while mb_requests(&m, "/ws/2/url").await < 2 {
        assert!(waited < 100, "no second lookup");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        waited += 1;
    }
    assert_eq!(mb_requests(&m, "/ws/2/url").await, 2);
    let rows = mappings(&m).await;
    assert!(
        rows.iter()
            .any(|r| r.0 == "album" && r.1 == 9001 && r.2.as_deref() == Some(SOLO)),
        "{rows:?}"
    );
    // Only mappings: none for 9002, which MusicBrainz did not link.
    assert!(!rows.iter().any(|r| r.1 == 9002), "{rows:?}");
    assert_eq!(deezer_rows(&m, id).await, 0);

    // "Show all" falls back the same way.
    let res = m
        .mia(get(&format!("/api/v1/artists/{RADIOHEAD}?all=true")))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["fallback"], "musicbrainzUnreachable");
}

/// A mapped release group `MusicBrainz` merged into another follows it
/// when its page is opened; one `MusicBrainz` deleted is forgotten, so
/// the Deezer album is mapped afresh next time.
#[tokio::test]
async fn mappings_follow_merged_and_deleted_release_groups_on_open() {
    use starr_db::deezer::DeezerKind;
    const OLD: &str = "2d6b4ba0-0000-4000-8000-0000000000b2";
    let (m, _deezer, _) = both().await;
    mapped(&m, DeezerKind::Album, 9000, OLD).await;
    // The old MBID answers with the release group it was merged into.
    Mock::given(path(format!("/ws/2/release-group/{OLD}")))
        .respond_with(mb_ok("ws2/release_group_ok_computer.json"))
        .with_priority(1)
        .mount(&m.mb)
        .await;
    let res = m.mia(get(&format!("/api/v1/albums/{OLD}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let rows = mappings(&m).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].2.as_deref(), Some(OK_COMPUTER));

    // Deleted: 404.
    mb_fails(&m, &format!("/ws/2/release-group/{OK_COMPUTER}"), 404).await;
    let res = m.mia(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert_eq!(mappings(&m).await.len(), 0);
}

/// While `MusicBrainz` pauses Starr (a 503 with a long `Retry-After`),
/// opening a Deezer album asks no barcode search: it would only pause
/// everyone again. The mapping stays unknown.
#[tokio::test]
async fn no_barcode_search_while_musicbrainz_pauses() {
    let (m, deezer, _) = both().await;
    deezer_album(&deezer, 9300, "0724385522925", "1997-05-21").await;
    Mock::given(path("/ws/2/url"))
        .respond_with(ResponseTemplate::new(503).insert_header("retry-after", "120"))
        .with_priority(1)
        .mount(&m.mb)
        .await;
    mb_knows_nothing(&m.mb).await;
    let res = m.mia(get("/api/v1/albums/deezer:9300")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["musicbrainzMatch"], "unknown");
    let barcode =
        m.mb.received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == "/ws/2/release")
            .count();
    assert_eq!(barcode, 0);
    assert_eq!(mappings(&m).await.len(), 0);
}

/// A pause (a 503 with a long `Retry-After`) falls back the same way as a
/// failure, and the artist page then asks `MusicBrainz` nothing more: no
/// URL lookup for its albums.
#[tokio::test]
async fn a_paused_musicbrainz_falls_back_without_asking_more() {
    use starr_db::deezer::DeezerKind;
    let (m, _deezer, _) = both().await;
    mapped(&m, DeezerKind::Artist, 399, RADIOHEAD).await;
    mapped(&m, DeezerKind::Album, 9000, OK_COMPUTER).await;
    Mock::given(path(format!("/ws/2/release-group/{OK_COMPUTER}")))
        .respond_with(ResponseTemplate::new(503).insert_header("retry-after", "120"))
        .with_priority(1)
        .mount(&m.mb)
        .await;
    mb_knows_nothing(&m.mb).await;

    let res = m.mia(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["fallback"], "musicbrainzUnreachable");
    let asked = m.mb.received_requests().await.unwrap().len();

    let res = m.mia(get(&format!("/api/v1/artists/{RADIOHEAD}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["fallback"], "musicbrainzUnreachable");
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(m.mb.received_requests().await.unwrap().len(), asked);
}

/// Artist mappings follow merges and deletes on open too.
#[tokio::test]
async fn artist_mappings_follow_merges_and_deletes_on_open() {
    use starr_db::deezer::DeezerKind;
    const OLD: &str = "2d6b4ba0-0000-4000-8000-0000000000a1";
    let (m, _deezer, _) = both().await;
    mapped(&m, DeezerKind::Artist, 399, OLD).await;
    // The old MBID answers with the artist it was merged into.
    Mock::given(path(format!("/ws/2/artist/{OLD}")))
        .respond_with(mb_ok("ws2/artist_radiohead.json"))
        .with_priority(1)
        .mount(&m.mb)
        .await;
    let res = m.mia(get(&format!("/api/v1/artists/{OLD}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let rows = mappings(&m).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].2.as_deref(), Some(RADIOHEAD));

    mb_fails(&m, &format!("/ws/2/artist/{RADIOHEAD}"), 404).await;
    let res = m.mia(get(&format!("/api/v1/artists/{RADIOHEAD}"))).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert_eq!(mappings(&m).await.len(), 0);
}

/// `MusicBrainz` as priority 1 searches artists, albums and labels; Deezer
/// is not asked unless `MusicBrainz` fails, then it searches artists and
/// albums.
#[tokio::test]
async fn musicbrainz_first_searches_first_and_deezer_stands_in() {
    let (m, deezer, _) = both().await;
    let res = m.mia(get("/api/v1/search?query=ok%20computer")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert!(
        summary(&res)
            .iter()
            .all(|(_, id, _)| !id.starts_with("deezer:")),
        "{}",
        res.raw
    );
    assert_eq!(paths(&deezer).await, Vec::<String>::new());

    for route in ["/ws/2/artist", "/ws/2/release-group", "/ws/2/label"] {
        mb_fails(&m, route, 500).await;
    }
    // Another text: the first one is cached.
    let res = m.mia(get("/api/v1/search?query=radiohead")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert!(
        summary(&res)
            .iter()
            .any(|(_, id, _)| id.starts_with("deezer:")),
        "{}",
        res.raw
    );
}

/// Deezer as priority 1: a mapped album's and artist's MBID pages read
/// Deezer, not `MusicBrainz`; `MusicBrainz` answers when Deezer fails,
/// (and for titles not mapped).
#[tokio::test]
async fn deezer_first_pages_read_deezer_for_mapped_titles() {
    use starr_db::deezer::DeezerKind;
    let (m, deezer, _) = deezer_first().await;
    mapped(&m, DeezerKind::Album, 9000, OK_COMPUTER).await;
    mapped(&m, DeezerKind::Artist, 399, RADIOHEAD).await;
    mb_knows_nothing(&m.mb).await;
    let before = mb_requests(&m, "/ws/2/release-group").await;
    let res = m.mia(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["id"], OK_COMPUTER);
    assert_eq!(res.body["fallback"], "deezerFirst");
    assert_eq!(res.body["cover"], format!("deezer:cover:{MD5}"));
    assert_eq!(res.body["attributions"], json!([]));
    assert_eq!(mb_requests(&m, "/ws/2/release-group").await, before);

    let res = m.mia(get(&format!("/api/v1/artists/{RADIOHEAD}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["fallback"], "deezerFirst");
    // Deezer's albums are all there is.
    assert_eq!(res.body["showAll"], false);

    // Deezer fails: MusicBrainz answers.
    Mock::given(path("/album/9000"))
        .respond_with(ResponseTemplate::new(500))
        .with_priority(1)
        .mount(&deezer)
        .await;
    let res = m.mia(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["fallback"], Value::Null);
}

/// Deezer as the only music catalog: search asks Deezer alone (no
/// labels), an album MBID not mapped is read from `MusicBrainz` by lookup
/// (the `MusicBrainz` service, no longer a music catalog), never by
/// search; there are no label pages and no "Show all".
#[tokio::test]
async fn deezer_alone_reads_musicbrainz_by_lookup_only() {
    let (m, _deezer, _) = deezer_first().await;
    remove_musicbrainz_role(&m).await;
    let before = paths(&m.mb).await.len();

    let res = m.mia(get("/api/v1/search?query=ok%20computer")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert!(
        summary(&res).iter().all(|(kind, _, _)| kind != "label"),
        "{}",
        res.raw
    );

    let res = m.mia(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["labelId"], Value::Null);
    assert_eq!(res.body["genres"], json!([]));
    let res = m.mia(get(&format!("/api/v1/artists/{RADIOHEAD}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["showAll"], false);
    let res = m
        .mia(get(&format!(
            "/api/v1/labels/{}",
            common::music::NINJA_TUNE
        )))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);

    // Lookups and browses only: no MusicBrainz search went out.
    let asked = m.mb.received_requests().await.unwrap();
    assert!(
        !asked[before..]
            .iter()
            .any(|r| r.url.query_pairs().any(|(k, _)| k == "query")),
        "{:?}",
        asked[before..]
            .iter()
            .map(|r| r.url.to_string())
            .collect::<Vec<_>>()
    );
}

/// Deezer's charts on Discover, read live per view.
async fn mount_chart(deezer: &MockServer, answer: ResponseTemplate) {
    Mock::given(path("/chart/0/albums"))
        .and(query_param("limit", "100"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(answer)
        .with_priority(1)
        .mount(deezer)
        .await;
}

/// Music's Discover lists as the member sees them.
async fn music_lists(m: &Music) -> Value {
    let res = m.mia(get("/api/v1/discover")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    res.body
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category"] == "music")
        .unwrap()["lists"]
        .clone()
}

/// Deezer alone: `MusicBrainz` is no music catalog any more; its service
/// stays for lookups (music needs one).
async fn remove_musicbrainz_role(m: &Music) {
    let role = role_of(m, "musicbrainz").await;
    let res = m
        .admin(delete(&format!("/api/v1/categories/music/roles/{role}")))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
}

/// The charts lane is Deezer's alone, so it is there whenever Deezer is a
/// music catalog, whatever its priority, after `MusicBrainz`'s lanes; with
/// Deezer alone it is music's only lane. Without Deezer there is none.
#[tokio::test]
async fn the_charts_lane_is_there_whenever_deezer_is_a_music_catalog() {
    let without = music(Some(json!({ "releaseTypes": ["album"] }))).await;
    assert_eq!(
        music_lists(&without).await,
        json!(["trending", "fresh_releases", "popular"])
    );
    let res = without.mia(get("/api/v1/discover/music/charts")).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert_eq!(res.code(), "discover.unknown_list");

    let (m, _deezer, _) = both().await;
    assert_eq!(
        music_lists(&m).await,
        json!(["trending", "fresh_releases", "popular", "charts"])
    );
    let (m, _deezer, _) = deezer_first().await;
    assert_eq!(
        music_lists(&m).await,
        json!(["trending", "fresh_releases", "popular", "charts"])
    );
    remove_musicbrainz_role(&m).await;
    assert_eq!(music_lists(&m).await, json!(["charts"]));
    let res = m.mia(get("/api/v1/discover/music/trending")).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
}

/// The charts are read from Deezer on every view and kept nowhere: an
/// album with a stored mapping is its `MusicBrainz` card (with its
/// status), the others are `deezer:` cards. A `MusicBrainz` URL lookup
/// maps the unmapped ones in the background, at most every ten minutes,
/// so later views show more `MusicBrainz` cards.
#[tokio::test]
async fn the_charts_are_read_live_and_mapped_in_the_background() {
    use starr_db::deezer::DeezerKind;
    let (m, deezer, id) = both().await;
    mount_chart(&deezer, ok("chart_albums.json")).await;
    mapped(&m, DeezerKind::Album, 9000, OK_COMPUTER).await;
    // MusicBrainz links 9010 to a release group; 9011 it does not know.
    Mock::given(path("/ws/2/url"))
        .and(query_param_contains("resource", "deezer.com/album/9010"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "url-count": 1, "url-offset": 0,
            "urls": [{
                "id": "3f2a7c4e-0000-4000-8000-000000009010",
                "resource": "https://www.deezer.com/album/9010",
                "relations": [{ "target-type": "release_group",
                    "release_group": { "id": SOLO, "title": "Placeholder" } }],
            }],
        })))
        .with_priority(1)
        .mount(&m.mb)
        .await;
    mb_knows_nothing(&m.mb).await;

    let res = m.mia(get("/api/v1/discover/music/charts")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(
        summary(&res),
        [
            (
                "album".to_owned(),
                "deezer:9010".to_owned(),
                "Placeholder Chart Album".to_owned()
            ),
            (
                "album".to_owned(),
                OK_COMPUTER.to_owned(),
                "OK Computer".to_owned()
            ),
            (
                "album".to_owned(),
                "deezer:9011".to_owned(),
                "Placeholder EP".to_owned()
            ),
        ]
    );
    assert_eq!(res.body["next"], Value::Null);
    let first = &res.body["items"][0];
    assert_eq!(first["artist"], "Placeholder Artist");
    assert_eq!(first["status"], "new");
    assert_eq!(first["requestedByMe"], false);
    assert_eq!(
        first["poster"],
        "deezer:cover:aabbccddeeff00112233445566778899"
    );

    // The background lookup maps 9010; the next view shows its MBID.
    let mut waited = 0;
    while !mappings(&m).await.iter().any(|r| r.1 == 9010) {
        assert!(waited < 100, "9010 never mapped");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        waited += 1;
    }
    let res = m.mia(get("/api/v1/discover/music/charts")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let ids: Vec<String> = summary(&res).into_iter().map(|(_, id, _)| id).collect();
    assert_eq!(ids, [SOLO, OK_COMPUTER, "deezer:9011"]);

    // Read live: one chart request per view, no other Deezer request.
    let charts = paths(&deezer)
        .await
        .iter()
        .filter(|p| p.as_str() == "/chart/0/albums")
        .count();
    assert_eq!(charts, 2);
    // Within ten minutes of the first lookup no other one; then one,
    // naming only the albums still unmapped.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(mb_requests(&m, "/ws/2/url").await, 1);
    m.env.app.clock.advance(chrono::TimeDelta::minutes(10));
    let res = m.mia(get("/api/v1/discover/music/charts")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let mut waited = 0;
    while mb_requests(&m, "/ws/2/url").await < 2 {
        assert!(waited < 100, "no second lookup");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        waited += 1;
    }
    let lookups: Vec<Vec<String>> =
        m.mb.received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == "/ws/2/url")
            .map(|r| {
                r.url
                    .query_pairs()
                    .filter(|(k, _)| k == "resource")
                    .map(|(_, v)| v.into_owned())
                    .collect()
            })
            .collect();
    assert_eq!(
        lookups,
        [
            vec![
                "https://www.deezer.com/album/9010".to_owned(),
                "https://www.deezer.com/album/9011".to_owned()
            ],
            vec!["https://www.deezer.com/album/9011".to_owned()],
        ]
    );
    // Only mappings were stored, nothing from Deezer.
    assert!(!mappings(&m).await.iter().any(|r| r.1 == 9011));
    assert_eq!(deezer_rows(&m, id).await, 0);
}

/// However often the charts are viewed, their albums are mapped in the
/// background at most every ten minutes.
#[tokio::test]
async fn the_charts_are_mapped_at_most_every_ten_minutes() {
    let (m, deezer, _) = both().await;
    mount_chart(&deezer, ok("chart_albums.json")).await;
    mb_knows_nothing(&m.mb).await;
    for _ in 0..3 {
        let res = m.mia(get("/api/v1/discover/music/charts")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(mb_requests(&m, "/ws/2/url").await, 1);
    m.env.app.clock.advance(chrono::TimeDelta::minutes(9));
    let res = m.mia(get("/api/v1/discover/music/charts")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(mb_requests(&m, "/ws/2/url").await, 1);
    m.env.app.clock.advance(chrono::TimeDelta::minutes(1));
    let res = m.mia(get("/api/v1/discover/music/charts")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let mut waited = 0;
    while mb_requests(&m, "/ws/2/url").await < 2 {
        assert!(waited < 100, "no second lookup");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        waited += 1;
    }
}

/// Charts whose albums are of every kind: an album, a children's story
/// (Kids), a film score (Films/Games), an EP, a single and a compilation.
fn mixed_chart() -> ResponseTemplate {
    let album = |id: u64, title: &str, record_type: &str| {
        json!({ "id": id, "title": title, "record_type": record_type,
            "md5_image": format!("{id:032x}"),
            "artist": { "id": 499, "name": "Placeholder Artist", "type": "artist" },
            "type": "album" })
    };
    ResponseTemplate::new(200).set_body_json(json!({
        "data": [
            album(9020, "Placeholder Story", "album"),
            album(9021, "Placeholder Rock Album", "album"),
            album(9022, "Placeholder Film Score", "album"),
            album(9023, "Placeholder EP", "ep"),
            album(9024, "Placeholder Single", "single"),
            album(9025, "Placeholder Compilation", "compile"),
        ],
        "total": 6,
    }))
}

/// Deezer's own view of album `id` with these genres (`-1`: none).
async fn album_genres(deezer: &MockServer, id: u64, genre_id: i64, genres: &[i64]) {
    let genres: Vec<Value> = genres.iter().map(|g| json!({ "id": g })).collect();
    Mock::given(path(format!("/album/{id}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": id, "title": "Placeholder", "record_type": "album",
            "genre_id": genre_id, "genres": { "data": genres },
        })))
        .with_priority(1)
        .mount(deezer)
        .await;
}

/// The titles of the charts lane as the member sees it.
async fn chart_titles(m: &Music) -> Vec<String> {
    let res = m.mia(get("/api/v1/discover/music/charts")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    summary(&res)
        .into_iter()
        .map(|(_, _, title)| title)
        .collect()
}

/// The charts follow the admin's music relevance as the other lanes do:
/// the release types and the left-out kinds. The chart carries the record
/// type (a compilation is one); what else an album is, its Deezer genres
/// say (Kids is an audio drama, Films/Games a soundtrack, no genre at all
/// is no music for the charts), read per album in the background and kept
/// in memory only, so an album shows until its genres are known (while the
/// lane is short). Each album's genres are read once.
#[tokio::test]
async fn the_charts_follow_the_release_types_and_left_out_kinds() {
    let m = music(Some(json!({
        "releaseTypes": ["album", "ep"],
        "excludedSecondaryTypes": ["compilation", "audio_drama"],
    })))
    .await;
    let deezer = fake_deezer().await;
    let id = add_deezer(&m, &deezer.uri()).await;
    let res = add_catalog(&m, id).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    mount_chart(&deezer, mixed_chart()).await;
    mb_knows_nothing(&m.mb).await;
    album_genres(&deezer, 9020, 95, &[95, 97]).await;
    album_genres(&deezer, 9021, 152, &[152, 85]).await;
    album_genres(&deezer, 9022, 173, &[173, 174]).await;
    album_genres(&deezer, 9023, -1, &[]).await;

    // The single and the compilation are left out at once; the story shows
    // until its genres are known.
    assert_eq!(
        chart_titles(&m).await,
        [
            "Placeholder Story",
            "Placeholder Rock Album",
            "Placeholder Film Score",
            "Placeholder EP"
        ]
    );
    let mut waited = 0;
    loop {
        let titles = chart_titles(&m).await;
        if titles.len() == 2 {
            // Soundtracks are not left out here: the film score stays. The
            // EP Deezer files under no genre goes, whatever the settings.
            assert_eq!(titles, ["Placeholder Rock Album", "Placeholder Film Score"]);
            break;
        }
        assert!(waited < 60, "the story and the EP never left: {titles:?}");
        // Views spend Deezer's budget too: leave the background reads room.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        waited += 1;
    }
    // Every album's genres read once, one after another, however many
    // views.
    let reads = |paths: Vec<String>| {
        [9020, 9021, 9022, 9023, 9024, 9025].map(|album| {
            paths
                .iter()
                .filter(|p| **p == format!("/album/{album}"))
                .count()
        })
    };
    let mut waited = 0;
    while reads(paths(&deezer).await)[..4].contains(&0) {
        assert!(waited < 100, "not every album was read");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        waited += 1;
    }
    chart_titles(&m).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    // The single and the compilation are never read: the chart's record
    // type leaves them out already.
    assert_eq!(reads(paths(&deezer).await), [1, 1, 1, 1, 0, 0]);
    // Nothing from Deezer was stored.
    assert_eq!(deezer_rows(&m, id).await, 0);

    // The admin's preview filters the same way, by the relevance being
    // edited: with soundtracks left out too, the film score goes; the
    // compilation, admitted now, shows until its genres are read.
    let res = m
        .admin(post(
            &format!("/api/v1/services/{id}/catalog/preview"),
            json!({ "kind": "album", "relevance": {
                "releaseTypes": ["album", "ep"],
                "excludedSecondaryTypes": ["audio_drama", "soundtrack"],
            } }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let titles: Vec<&str> = res
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        ["Placeholder Rock Album", "Placeholder Compilation"]
    );
}

/// Music with `MusicBrainz` and Deezer, audio dramas left out, and
/// Deezer's charts `count` plain albums (`deezer:9100` on).
async fn chart_of_albums(count: u64) -> (Music, MockServer) {
    let m = music(Some(json!({
        "releaseTypes": ["album", "ep"],
        "excludedSecondaryTypes": ["audio_drama"],
    })))
    .await;
    let deezer = fake_deezer().await;
    let id = add_deezer(&m, &deezer.uri()).await;
    let res = add_catalog(&m, id).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    mb_knows_nothing(&m.mb).await;
    let data: Vec<Value> = (0..count)
        .map(|n| {
            json!({ "id": 9100 + n, "title": format!("Placeholder Album {n}"),
                "record_type": "album", "md5_image": format!("{n:032x}"),
                "artist": { "id": 499, "name": "Placeholder Artist" }, "type": "album" })
        })
        .collect();
    mount_chart(
        &deezer,
        ResponseTemplate::new(200).set_body_json(json!({ "data": data, "total": count })),
    )
    .await;
    (m, deezer)
}

/// The lane shows at most 50 of the chart albums it admits.
#[tokio::test]
async fn the_charts_lane_shows_fifty_albums_at_most() {
    let (m, _deezer) = chart_of_albums(60).await;
    let titles = chart_titles(&m).await;
    assert_eq!(titles.len(), 50);
    assert_eq!(titles[49], "Placeholder Album 49");
}

/// An album whose genres could not be read shows and is read again by a
/// later view: a failure is not remembered, and the background read ends,
/// so another one can start.
#[tokio::test]
async fn chart_genres_that_failed_are_read_again() {
    let (m, deezer) = chart_of_albums(3).await;
    album_genres(&deezer, 9101, 132, &[132]).await;
    album_genres(&deezer, 9102, 132, &[132]).await;
    // The first album's read fails once; then it is a children's story.
    Mock::given(path("/album/9100"))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&deezer)
        .await;
    album_genres(&deezer, 9100, 95, &[95]).await;

    assert_eq!(chart_titles(&m).await[0], "Placeholder Album 0");
    let mut waited = 0;
    loop {
        let titles = chart_titles(&m).await;
        if titles[0] != "Placeholder Album 0" {
            assert_eq!(titles, ["Placeholder Album 1", "Placeholder Album 2"]);
            break;
        }
        assert!(waited < 60, "the story never left");
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        waited += 1;
    }
    let reads = paths(&deezer)
        .await
        .iter()
        .filter(|p| p.as_str() == "/album/9100")
        .count();
    assert_eq!(reads, 2);
}

/// An album Deezer has no data for is filed under no genre and leaves the
/// charts; one whose answer Starr cannot read stays (judged by its record
/// type), ends the background read and is read again by a later view.
#[tokio::test]
async fn chart_albums_deezer_does_not_know_leave_and_garbled_ones_stay() {
    let (m, deezer) = chart_of_albums(2).await;
    // 9100: Deezer's "no data" (the fallback); 9101: no album at all.
    Mock::given(path("/album/9101"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "x" })))
        .with_priority(1)
        .mount(&deezer)
        .await;
    let reads = |paths: Vec<String>, album: &str| paths.iter().filter(|p| *p == album).count();
    let mut waited = 0;
    loop {
        let titles = chart_titles(&m).await;
        if titles == ["Placeholder Album 1"] {
            break;
        }
        assert!(waited < 60, "album 0 never left: {titles:?}");
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        waited += 1;
    }
    let mut waited = 0;
    while reads(paths(&deezer).await, "/album/9101") < 2 {
        assert!(waited < 60, "album 1 was not read again");
        assert_eq!(chart_titles(&m).await, ["Placeholder Album 1"]);
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        waited += 1;
    }
    assert_eq!(reads(paths(&deezer).await, "/album/9100"), 1);
}

/// When Deezer fails, the charts are an empty lane and the rest of
/// Discover loads; the lane takes no filters and has one page.
#[tokio::test]
async fn failing_charts_are_left_out_quietly() {
    let (m, deezer, _) = both().await;
    mount_chart(&deezer, ok("error_other.json")).await;
    let res = m.mia(get("/api/v1/discover/music/charts")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["items"], json!([]));
    assert_eq!(res.body["next"], Value::Null);
    let res = m.mia(get("/api/v1/discover/music/trending")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(
        music_lists(&m).await,
        json!(["trending", "fresh_releases", "popular", "charts"])
    );

    for (query, code) in [
        ("genre=rock", "validation.genre"),
        ("provider=8", "validation.provider"),
        ("sort=rating", "validation.sort"),
    ] {
        let res = m
            .mia(get(&format!("/api/v1/discover/music/charts?{query}")))
            .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
        assert_eq!(res.code(), code);
    }
    let before = paths(&deezer).await.len();
    let res = m.mia(get("/api/v1/discover/music/charts?page=2")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["items"], json!([]));
    assert_eq!(paths(&deezer).await.len(), before);
}

/// With Deezer as the only music catalog, the charts map through the
/// `MusicBrainz` service, by URL lookup only.
#[tokio::test]
async fn deezer_alone_maps_the_charts_by_lookup() {
    let (m, deezer, _) = deezer_first().await;
    remove_musicbrainz_role(&m).await;
    mount_chart(&deezer, ok("chart_albums.json")).await;
    mb_knows_nothing(&m.mb).await;
    let before = paths(&m.mb).await.len();
    let res = m.mia(get("/api/v1/discover/music/charts")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["items"].as_array().unwrap().len(), 3);
    let mut waited = 0;
    while mb_requests(&m, "/ws/2/url").await < 1 {
        assert!(waited < 100, "no lookup");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        waited += 1;
    }
    let asked = m.mb.received_requests().await.unwrap();
    assert!(
        asked[before..].iter().all(|r| r.url.path() == "/ws/2/url"),
        "{:?}",
        asked[before..]
            .iter()
            .map(|r| r.url.to_string())
            .collect::<Vec<_>>()
    );
}

/// Deezer album pages are usually linked to releases: the background
/// mapping of the charts looks up their release group (a few per run).
#[tokio::test]
async fn charts_albums_linked_to_releases_map_through_them() {
    let (m, deezer, _) = both().await;
    mount_chart(&deezer, ok("chart_albums.json")).await;
    Mock::given(path("/ws/2/url"))
        .and(query_param_contains("resource", "deezer.com/album/9010"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "url-count": 1, "url-offset": 0,
            "urls": [{
                "id": "3f2a7c4e-0000-4000-8000-000000009010",
                "resource": "https://www.deezer.com/album/9010",
                "relations": [{ "target-type": "release",
                    "release": { "id": OK_COMPUTER_RELEASE, "title": "OK Computer" } }],
            }],
        })))
        .with_priority(1)
        .mount(&m.mb)
        .await;
    mb_release_group_of(&m.mb).await;
    mb_knows_nothing(&m.mb).await;

    let res = m.mia(get("/api/v1/discover/music/charts")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let mut waited = 0;
    while !mappings(&m).await.iter().any(|r| r.1 == 9010) {
        assert!(waited < 100, "9010 never mapped");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        waited += 1;
    }
    let rows = mappings(&m).await;
    assert!(
        rows.iter()
            .any(|r| r.1 == 9010 && r.2.as_deref() == Some(OK_COMPUTER) && r.3 == "url"),
        "{rows:?}"
    );
    let res = m.mia(get("/api/v1/discover/music/charts")).await;
    let ids: Vec<String> = summary(&res).into_iter().map(|(_, id, _)| id).collect();
    assert_eq!(ids, [OK_COMPUTER, "deezer:9000", "deezer:9011"]);
}

/// One background mapping of the charts makes at most five release
/// lookups: an album whose releases would go past them waits for a later
/// run, and nothing is stored for it.
#[tokio::test]
async fn the_charts_mapping_makes_few_release_lookups() {
    let (m, deezer, _) = both().await;
    mount_chart(&deezer, ok("chart_albums.json")).await;
    let urls: Vec<Value> = [9010, 9000, 9011]
        .iter()
        .map(|id| {
            let releases: Vec<Value> = (1..=3)
                .map(|n| {
                    json!({ "target-type": "release",
                        "release": { "id": format!("0b6b4ba0-0000-4000-8000-00000{id}00{n}"), "title": "Placeholder" } })
                })
                .collect();
            json!({ "id": format!("3f2a7c4e-0000-4000-8000-00000000{id}"),
                "resource": format!("https://www.deezer.com/album/{id}"), "relations": releases })
        })
        .collect();
    Mock::given(path("/ws/2/url"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "url-count": 3, "url-offset": 0, "urls": urls,
        })))
        .with_priority(1)
        .mount(&m.mb)
        .await;
    Mock::given(wiremock::matchers::path_regex("^/ws/2/release/[0-9a-f-]+$"))
        .and(query_param("inc", "release-groups"))
        .respond_with(mb_ok("ws2/release_ok_computer_release_group.json"))
        .with_priority(1)
        .mount(&m.mb)
        .await;

    let res = m.mia(get("/api/v1/discover/music/charts")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let mut waited = 0;
    while !mappings(&m).await.iter().any(|r| r.1 == 9010) {
        assert!(waited < 100, "9010 never mapped");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        waited += 1;
    }
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    // 9010 took three lookups; 9000 would need three more than are left.
    assert_eq!(mb_requests(&m, "/ws/2/release/").await, 3);
    let rows = mappings(&m).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].2.as_deref(), Some(OK_COMPUTER));
}

/// The `MusicBrainz` service can be removed once Deezer is music's
/// priority 1, with its catalog role still in place (priority 2).
#[tokio::test]
async fn musicbrainz_service_is_removable_as_priority_2() {
    musicbrainz_service_is_removable_after_deezer_took_over(false).await;
}

/// ...and after its role was removed from music first.
#[tokio::test]
async fn musicbrainz_service_is_removable_after_its_role_went() {
    musicbrainz_service_is_removable_after_deezer_took_over(true).await;
}

/// Music keeps Deezer as its only catalog, still priority 1, and is not
/// ready until a `MusicBrainz` service is back (no refusal: the admin
/// sees why on the music category).
async fn musicbrainz_service_is_removable_after_deezer_took_over(remove_role_first: bool) {
    let (m, _deezer, _) = deezer_first().await;
    let mb_service = music_catalogs(&m)
        .await
        .iter()
        .find(|c| c["adapterType"] == "musicbrainz")
        .unwrap()["serviceId"]
        .as_i64()
        .unwrap();
    if remove_role_first {
        let role = role_of(&m, "musicbrainz").await;
        let res = m
            .admin(delete(&format!("/api/v1/categories/music/roles/{role}")))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }
    let res = m
        .admin(delete(&format!("/api/v1/services/{mb_service}")))
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let services = m.admin(get("/api/v1/services")).await;
    assert!(
        !services
            .body
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["id"] == mb_service),
        "{}",
        services.raw
    );
    let catalogs = music_catalogs(&m).await;
    assert_eq!(catalogs.len(), 1, "{catalogs:?}");
    assert_eq!(catalogs[0]["adapterType"], "deezer");
    assert_eq!(catalogs[0]["isDefault"], true);
    let res = m.admin(get("/api/v1/categories")).await;
    let music = res
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category"] == "music")
        .unwrap();
    assert_eq!(music["musicbrainzNeeded"], true, "{music}");
    assert_eq!(music["discoverReady"], false, "{music}");
}

/// The admin's relevance preview for Deezer shows what Discover shows for
/// it: Deezer's album charts, live, filtered by the relevance being edited
/// (here albums only: the EP is left out), under their Deezer ids.
/// Nothing is stored.
#[tokio::test]
async fn the_relevance_preview_of_deezer_is_its_charts() {
    let (m, deezer, id) = both().await;
    mount_chart(&deezer, ok("chart_albums.json")).await;

    let res = m
        .admin(post(
            &format!("/api/v1/services/{id}/catalog/preview"),
            json!({ "kind": "album", "relevance": { "releaseTypes": ["album"] } }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let titles: Vec<&str> = res
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Placeholder Chart Album", "OK Computer"]);
    let first = &res.body[0];
    assert_eq!(first["kind"], "album");
    assert_eq!(first["id"], "deezer:9010");
    assert_eq!(
        first["poster"],
        "deezer:cover:aabbccddeeff00112233445566778899"
    );
    assert_eq!(mappings(&m).await.len(), 0);
}

/// When Deezer's charts cannot be read, the preview says so (Discover's
/// lane stays empty instead); kinds other than albums have no preview.
#[tokio::test]
async fn the_deezer_preview_reports_failing_charts_and_knows_albums_only() {
    let (m, deezer, id) = both().await;
    mount_chart(&deezer, ResponseTemplate::new(502)).await;
    let preview = |kind: &str| {
        post(
            &format!("/api/v1/services/{id}/catalog/preview"),
            json!({ "kind": kind, "relevance": {} }),
        )
    };
    let res = m.admin(preview("album")).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.raw);
    assert_eq!(res.code(), "catalog.unavailable");

    let res = m.admin(preview("artist")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body, json!([]));
}

// --- Albums the library has part of ----------------------------------------

/// Which music catalog answers the album page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Priority {
    MusicBrainzFirst,
    DeezerFirst,
    DeezerAlone,
    /// `MusicBrainz` first, its lookups failing: Deezer stands in.
    MusicBrainzUnreachable,
}

/// Music under `priority`, OK Computer mapped to Deezer's 9000 (3 tracks
/// on its page, 12 in its search), Lidarr (fake) as the source and a music
/// library holding `tracks` tracks of OK Computer (14 in `MusicBrainz`).
async fn partly_present(priority: Priority, tracks: u32) -> (Music, MockServer, MockServer) {
    use starr_db::deezer::DeezerKind;
    let (m, deezer, _) = match priority {
        Priority::MusicBrainzFirst | Priority::MusicBrainzUnreachable => both().await,
        Priority::DeezerFirst | Priority::DeezerAlone => deezer_first().await,
    };
    if priority == Priority::DeezerAlone {
        remove_musicbrainz_role(&m).await;
    }
    mapped(&m, DeezerKind::Album, 9000, OK_COMPUTER).await;
    mapped(&m, DeezerKind::Artist, 399, RADIOHEAD).await;
    mb_knows_nothing(&m.mb).await;
    let (_lidarr, lidarr) = common::lidarr::fake_lidarr().await;
    let res = m
        .admin(post(
            "/api/v1/services",
            json!({ "adapterType": "lidarr", "name": "Lidarr", "baseUrl": lidarr.uri(),
                    "apiKey": common::services::API_KEY }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    let lidarr_id = res.body["service"]["id"].as_i64().unwrap();
    m.env.drain().await;
    let res = m
        .admin(common::media::put(
            "/api/v1/categories/music/source",
            json!({ "serviceId": lidarr_id }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    m.admin(post(
        &format!("/api/v1/services/{lidarr_id}/source-lists/refresh"),
        json!({}),
    ))
    .await;
    m.env.drain().await;
    let res = m
        .admin(common::media::put(
            "/api/v1/categories/music/source/settings",
            json!({ "qualityProfileId": 2, "metadataProfileId": 1, "rootFolderPath": "/music" }),
        ))
        .await;
    assert_eq!(res.body["requestsReady"], true, "{}", res.raw);
    // A music library (never asked here) that has part of the album.
    let library = MockServer::start().await;
    let res = m
        .admin(post(
            "/api/v1/services",
            json!({ "adapterType": "navidrome", "name": "Navidrome", "baseUrl": library.uri(),
                    "username": "admin", "password": "placeholder" }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    let navidrome = res.body["service"]["id"].as_i64().unwrap();
    let res = m
        .admin(post(
            "/api/v1/categories/music/roles",
            json!({ "kind": "consume", "serviceId": navidrome }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    sqlx::query(
        "INSERT INTO inventory (service_instance_id, natural_key, kind, remote_id, title,
             present_since, last_seen, tracks)
         VALUES (?, ?, 'album', 'nd1', 'OK Computer', '2026-11-01T00:00:00.000Z',
             '2026-11-01T00:00:00.000Z', ?)",
    )
    .bind(navidrome)
    .bind(format!("album:mbrg:{OK_COMPUTER}"))
    .bind(tracks)
    .execute(m.env.app.state.db.pool())
    .await
    .unwrap();
    if priority == Priority::MusicBrainzUnreachable {
        mb_fails(&m, &format!("/ws/2/release-group/{OK_COMPUTER}"), 500).await;
    }
    (m, deezer, lidarr)
}

/// The status of OK Computer's card in a search for it.
async fn searched_status(m: &Music) -> Value {
    let res = m.mia(get("/api/v1/search?query=ok%20computer")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    res.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == OK_COMPUTER)
        .unwrap_or_else(|| panic!("no OK Computer: {}", res.raw))["status"]
        .clone()
}

/// An album the library has fewer tracks of than the album has is
/// partially available on its page and its card, whichever catalog
/// answers, and a request for it is not skipped as available.
#[tokio::test]
async fn a_partly_present_album_is_partially_available_and_requestable() {
    for priority in [
        Priority::MusicBrainzFirst,
        Priority::DeezerFirst,
        Priority::DeezerAlone,
        Priority::MusicBrainzUnreachable,
    ] {
        let (m, _deezer, _lidarr) = partly_present(priority, 2).await;
        let page = m.mia(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
        assert_eq!(page.status, StatusCode::OK, "{priority:?}: {}", page.raw);
        assert_eq!(
            page.body["status"], "partially_available",
            "{priority:?}: {}",
            page.raw
        );
        assert_eq!(page.body["requestable"], true, "{priority:?}");
        assert_eq!(
            searched_status(&m).await,
            "partially_available",
            "{priority:?}"
        );
        if priority == Priority::MusicBrainzUnreachable {
            // Requests read MusicBrainz by lookup: none while it fails.
            continue;
        }
        let res = m
            .mia(post(
                "/api/v1/requests",
                json!({ "kind": "album", "titleId": OK_COMPUTER }),
            ))
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{priority:?}: {}", res.raw);
        assert_eq!(res.body["skipped"], json!([]), "{priority:?}");
    }
}

/// Deezer's count makes the album whole when the library has that many
/// tracks; a card without any count never says available.
#[tokio::test]
async fn deezers_count_completes_an_album_and_unknown_counts_stay_partial() {
    let (m, _deezer, _lidarr) = partly_present(Priority::DeezerAlone, 3).await;
    let page = m.mia(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
    assert_eq!(page.body["status"], "available", "{}", page.raw);

    // MusicBrainz's search carries no track count.
    let (m, _deezer, _lidarr) = partly_present(Priority::MusicBrainzFirst, 14).await;
    assert_eq!(searched_status(&m).await, "partially_available");
    let page = m.mia(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
    assert_eq!(page.body["status"], "available", "{}", page.raw);
}

/// An album requested from its artist's page, which the library has part
/// of, is read in full for its track count: stored, and the request is
/// not skipped. The artist page lists it as partially available.
#[tokio::test]
async fn an_artist_page_request_of_a_partly_present_album_counts_its_tracks() {
    for priority in [Priority::MusicBrainzFirst, Priority::DeezerAlone] {
        let (m, _deezer, _lidarr) = partly_present(priority, 7).await;
        let artist = m.mia(get(&format!("/api/v1/artists/{RADIOHEAD}"))).await;
        assert_eq!(
            artist.status,
            StatusCode::OK,
            "{priority:?}: {}",
            artist.raw
        );
        let listed = artist.body["albums"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == OK_COMPUTER)
            .unwrap_or_else(|| panic!("{priority:?}: {}", artist.raw))["status"]
            .clone();
        assert_eq!(listed, "partially_available", "{priority:?}");

        let res = m
            .mia(post(
                "/api/v1/requests",
                json!({ "kind": "artist", "titleId": RADIOHEAD, "albums": [OK_COMPUTER] }),
            ))
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{priority:?}: {}", res.raw);
        assert_eq!(res.body["skipped"], json!([]), "{priority:?}");
        let (count,): (Option<i64>,) = sqlx::query_as(
            "SELECT json_extract(metadata, '$.trackCount') FROM catalog_item
             WHERE kind = 'album' AND title = 'OK Computer'",
        )
        .fetch_one(m.env.app.state.db.pool())
        .await
        .unwrap();
        assert_eq!(count, Some(14), "{priority:?}");
        let page = m.mia(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
        assert_eq!(
            page.body["status"], "partially_available",
            "{priority:?}: {}",
            page.raw
        );
    }
}

/// When the album cannot be read for its count, an artist-page request
/// still goes out (the album counts as partly there), without a count.
#[tokio::test]
async fn an_unreadable_track_count_does_not_hold_back_a_request() {
    let (m, _deezer, _lidarr) = partly_present(Priority::MusicBrainzFirst, 14).await;
    mb_fails(&m, &format!("/ws/2/release-group/{OK_COMPUTER}"), 500).await;
    let res = m
        .mia(post(
            "/api/v1/requests",
            json!({ "kind": "artist", "titleId": RADIOHEAD, "albums": [OK_COMPUTER] }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    assert_eq!(res.body["skipped"], json!([]));
    let (count,): (Option<i64>,) = sqlx::query_as(
        "SELECT json_extract(metadata, '$.trackCount') FROM catalog_item
         WHERE kind = 'album' AND title = 'OK Computer'",
    )
    .fetch_one(m.env.app.state.db.pool())
    .await
    .unwrap();
    assert_eq!(count, None);
}

// --- One artist picture -----------------------------------------------------

/// The newest released album of Radiohead's discography in the fakes,
/// whose cover stands in for a picture where Deezer has none.
const NEWEST_COVER: &str = "c4d5e6f7-0a1b-4c2d-8e3f-4a5b6c7d8e9f";

/// Deezer's picture of artist 399 in the fixtures (`artist_399.json`).
const PICTURE_MD5: &str = "0123456789abcdef0123456789abcdef";

/// Serve images from `cdn` (Deezer's CDN) through the app's proxy, with
/// its disk cache in a fresh directory.
fn with_deezer_cdn(m: &mut Music, cdn: &MockServer) -> CacheDir {
    let dir = CacheDir::new();
    let proxy = ImageProxy::new(
        ImageCdn::with_base(Url::parse("http://127.0.0.1:9/").unwrap()).unwrap(),
        CoverArchive::with_base(Url::parse("http://127.0.0.1:9/").unwrap(), 100).unwrap(),
        ImageCache::new(dir.0.clone()),
    )
    .with_deezer_images(
        starr_adapter_deezer::images::DeezerImages::with_base(Url::parse(&cdn.uri()).unwrap())
            .unwrap(),
    );
    m.env.app.state = m.env.app.state.clone().with_images(proxy);
    m.env.app.router = app(m.env.app.state.clone());
    dir
}

/// Mia follows Radiohead (stored directly: no source needed here).
async fn mia_follows_radiohead(m: &Music) {
    let db = &m.env.app.state.db;
    let now = m.env.app.clock.now();
    let artist = db
        .ensure_catalog_item(
            starr_core::catalog::MediaKind::Artist,
            &starr_core::catalog::ExternalId::MbArtist(uuid::Uuid::parse_str(RADIOHEAD).unwrap()),
            "Radiohead",
            now,
        )
        .await
        .unwrap();
    db.follow(
        m.mia.id,
        artist.id,
        starr_core::members::Category::Music,
        starr_db::follows::Cutoff::Date(now.date_naive()),
        now,
    )
    .await
    .unwrap();
}

/// One picture of an artist wherever it is shown: Deezer's while Deezer
/// is a music catalog and the artist is mapped to it, named by the Deezer
/// artist ID (no Deezer image reference is stored or needed to load the
/// page), else the newest album's cover. The artist page, a search card
/// and the followed artist agree.
#[tokio::test]
async fn an_artist_has_one_picture_on_the_page_in_search_and_follows() {
    use starr_db::deezer::DeezerKind;
    let (m, deezer, id) = both().await;
    mia_follows_radiohead(&m).await;
    let picture = |res: &common::TestResponse| {
        res.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "artist" && i["id"] == RADIOHEAD)
            .map_or_else(
                || panic!("no Radiohead card: {}", res.raw),
                |i| i["poster"].clone(),
            )
    };

    // Not mapped: the newest album's cover on the page.
    let res = m.mia(get(&format!("/api/v1/artists/{RADIOHEAD}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["cover"], NEWEST_COVER);

    // Mapped: Deezer's picture, by the artist's Deezer ID, in all three
    // places; the page asks Deezer nothing.
    mapped(&m, DeezerKind::Artist, 399, RADIOHEAD).await;
    let res = m.mia(get(&format!("/api/v1/artists/{RADIOHEAD}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["cover"], "deezer:artist-id:399");
    assert_eq!(paths(&deezer).await, Vec::<String>::new());
    let res = m.mia(get("/api/v1/search?query=ok%20computer")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(picture(&res), "deezer:artist-id:399");
    let follows = m.mia(get("/api/v1/follows")).await;
    assert_eq!(follows.status, StatusCode::OK, "{}", follows.raw);
    assert_eq!(follows.body[0]["poster"], "deezer:artist-id:399");
    assert_eq!(paths(&deezer).await, Vec::<String>::new());

    // Deezer first: its search card carries the picture it read, the page
    // the same picture.
    let role = role_of(&m, "deezer").await;
    let res = m
        .admin(post(
            &format!("/api/v1/categories/music/roles/{role}/default"),
            json!({}),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let res = m.mia(get("/api/v1/search?query=ok%20computer")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(picture(&res), format!("deezer:artist:{PICTURE_MD5}"));
    let res = m.mia(get(&format!("/api/v1/artists/{RADIOHEAD}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["cover"], format!("deezer:artist:{PICTURE_MD5}"));
    assert_eq!(deezer_rows(&m, id).await, 0);
    let stored: (Option<String>,) = sqlx::query_as(
        "SELECT poster_path FROM catalog_item WHERE kind = 'artist' AND title = 'Radiohead'",
    )
    .fetch_one(m.env.app.state.db.pool())
    .await
    .unwrap();
    assert!(
        !stored.0.unwrap_or_default().starts_with("deezer:"),
        "nothing of Deezer is stored"
    );
}

/// A mapping alone is not enough: without Deezer as a music catalog the
/// newest album's cover stays the picture.
#[tokio::test]
async fn without_deezer_a_mapped_artist_shows_the_newest_album() {
    use starr_db::deezer::DeezerKind;
    let m = music(Some(
        json!({ "releaseTypes": ["album", "ep"], "excludedSecondaryTypes": ["compilation"] }),
    ))
    .await;
    mapped(&m, DeezerKind::Artist, 399, RADIOHEAD).await;
    mia_follows_radiohead(&m).await;
    let res = m.mia(get(&format!("/api/v1/artists/{RADIOHEAD}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["cover"], NEWEST_COVER);
    // Followed but never read: no picture yet (the monogram).
    let follows = m.mia(get("/api/v1/follows")).await;
    assert_eq!(follows.body[0]["poster"], Value::Null);
}

/// Similar artists have the one artist picture, too; the row asks Deezer
/// nothing.
#[tokio::test]
async fn similar_artists_have_deezers_picture_where_mapped() {
    use starr_db::deezer::DeezerKind;
    let (m, deezer, _) = both().await;
    let close = "a0000000-0000-4000-8000-000000000002";
    mapped(&m, DeezerKind::Artist, 399, close).await;
    let res = m
        .mia(get(&format!("/api/v1/artists/{RADIOHEAD}/similar")))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["artists"][0]["id"], close);
    assert_eq!(res.body["artists"][0]["poster"], "deezer:artist-id:399");
    assert_eq!(res.body["artists"][1]["poster"], Value::Null);
    assert_eq!(paths(&deezer).await, Vec::<String>::new());
}

/// A picture named by the Deezer artist ID: the proxy reads the artist
/// from Deezer (one request, the artist alone), remembers its picture's hash
/// in memory for a day and forwards the picture, never storing it; an
/// artist without a picture is not found.
#[tokio::test]
async fn a_picture_by_deezer_artist_id_is_remembered_in_memory_and_never_stored() {
    let (mut m, deezer, _) = both().await;
    let cdn = MockServer::start().await;
    let webp = b"RIFF\0\0\0\0WEBPVP8 ".to_vec();
    Mock::given(path(format!(
        "/images/artist/{PICTURE_MD5}/500x500-000000-80-0-0.jpg"
    )))
    .and(header("user-agent", starr_adapter_kit::USER_AGENT))
    .respond_with(ResponseTemplate::new(200).set_body_bytes(webp))
    .mount(&cdn)
    .await;
    Mock::given(path("/artist/7"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 7, "name": "Placeholder Artist",
            "picture_xl": "https://cdn-images.dzcdn.net/images/artist//1000x1000-000000-80-0-0.jpg",
        })))
        .with_priority(1)
        .mount(&deezer)
        .await;
    Mock::given(path("/artist/8"))
        .respond_with(ResponseTemplate::new(500))
        .with_priority(1)
        .mount(&deezer)
        .await;
    let dir = with_deezer_cdn(&mut m, &cdn);

    // Only artists Starr mapped (the IDs it hands out), never any ID asked for.
    let res = m.mia(get("/api/v1/images/deezer/500/artist-id:399")).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert_eq!(paths(&deezer).await, Vec::<String>::new());
    for id in [399, 7, 8] {
        map_artist(&m, id).await;
    }

    for _ in 0..2 {
        let res = m.mia(get("/api/v1/images/deezer/500/artist-id:399")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        assert_eq!(res.headers["content-type"], "image/webp");
        assert_eq!(res.headers["cache-control"], "private, no-store");
    }
    // The hash is remembered: one read of Deezer's API for both views.
    assert_eq!(paths(&deezer).await, ["/artist/399"]);
    assert_eq!(cdn.received_requests().await.unwrap().len(), 2);
    assert_eq!(dir.files(), 0);

    // No picture: remembered for an hour only.
    for _ in 0..2 {
        let res = m.mia(get("/api/v1/images/deezer/500/artist-id:7")).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    }
    for bad in ["artist-id:0", "artist-id:0399", "artist-id:x"] {
        let res = m
            .mia(get(&format!("/api/v1/images/deezer/500/{bad}")))
            .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    assert_eq!(paths(&deezer).await, ["/artist/399", "/artist/7"]);
    // Deezer failing: unavailable, not missing, and not remembered.
    for _ in 0..2 {
        let res = m.mia(get("/api/v1/images/deezer/500/artist-id:8")).await;
        assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.raw);
        assert_eq!(res.body["code"], "images.upstream_unavailable");
    }
    let artist_reads = |paths: Vec<String>, id: &str| {
        paths
            .iter()
            .filter(|p| *p == &format!("/artist/{id}"))
            .count()
    };
    assert_eq!(artist_reads(paths(&deezer).await, "8"), 2);

    // An hour on, "no picture" is asked again; the picture is still known.
    m.env.app.clock.advance(chrono::TimeDelta::hours(1));
    let res = m.mia(get("/api/v1/images/deezer/500/artist-id:7")).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert_eq!(artist_reads(paths(&deezer).await, "7"), 2);
    let res = m.mia(get("/api/v1/images/deezer/500/artist-id:399")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(artist_reads(paths(&deezer).await, "399"), 1);
    // A day on, the picture is read again.
    m.env.app.clock.advance(chrono::TimeDelta::hours(23));
    let res = m.mia(get("/api/v1/images/deezer/500/artist-id:399")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(artist_reads(paths(&deezer).await, "399"), 2);
}

/// A remembered hash the CDN no longer knows (Deezer replaced the
/// picture) is forgotten: the next view reads the artist again.
#[tokio::test]
async fn a_replaced_picture_is_read_again() {
    let (mut m, deezer, _) = both().await;
    let cdn = MockServer::start().await;
    let _dir = with_deezer_cdn(&mut m, &cdn);
    map_artist(&m, 399).await;
    for _ in 0..2 {
        let res = m.mia(get("/api/v1/images/deezer/500/artist-id:399")).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    }
    assert_eq!(paths(&deezer).await, ["/artist/399", "/artist/399"]);
}

/// What the memo holds never lets an artist through that Starr no longer
/// maps: the mapping is checked before it, on every request.
#[tokio::test]
async fn a_remembered_picture_still_needs_the_mapping() {
    let (mut m, deezer, _) = both().await;
    let cdn = MockServer::start().await;
    Mock::given(path(format!(
        "/images/artist/{PICTURE_MD5}/500x500-000000-80-0-0.jpg"
    )))
    .respond_with(ResponseTemplate::new(200).set_body_bytes(b"RIFF\0\0\0\0WEBPVP8 ".to_vec()))
    .mount(&cdn)
    .await;
    let _dir = with_deezer_cdn(&mut m, &cdn);
    map_artist(&m, 399).await;
    let res = m.mia(get("/api/v1/images/deezer/500/artist-id:399")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    sqlx::query("DELETE FROM deezer_mapping")
        .execute(m.env.app.state.db.pool())
        .await
        .unwrap();
    let res = m.mia(get("/api/v1/images/deezer/500/artist-id:399")).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert_eq!(paths(&deezer).await, ["/artist/399"]);
    assert_eq!(cdn.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_picture_by_deezer_artist_id_needs_deezer_as_a_catalog() {
    let mut m = music(None).await;
    let cdn = MockServer::start().await;
    let _dir = with_deezer_cdn(&mut m, &cdn);
    map_artist(&m, 399).await;
    let res = m.mia(get("/api/v1/images/deezer/500/artist-id:399")).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert_eq!(cdn.received_requests().await.unwrap().len(), 0);
}

/// Deezer artist `id` mapped to Radiohead.
async fn map_artist(m: &Music, id: u64) {
    m.env
        .app
        .state
        .db
        .record_deezer_mapping(
            starr_db::deezer::DeezerKind::Artist,
            id,
            &starr_db::deezer::DeezerMapping::found(
                uuid::Uuid::parse_str(RADIOHEAD).unwrap(),
                starr_db::deezer::MappingMethod::Url,
                m.env.app.clock.now(),
            ),
        )
        .await
        .unwrap();
}

/// The charts follow the country of the server's internet connection:
/// read beside them (Deezer's `infos`), the page names it as an ISO code
/// for the lane's title. Unknown (Deezer says nothing usable), the page
/// names none and the charts still show.
#[tokio::test]
async fn the_charts_name_the_country_they_are_of() {
    let (m, deezer, _) = both().await;
    mount_chart(&deezer, ok("chart_albums.json")).await;
    let res = m.mia(get("/api/v1/discover/music/charts")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["items"].as_array().unwrap().len(), 3);
    assert_eq!(res.body.get("country"), None, "{}", res.raw);

    Mock::given(path("/infos"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(ok("infos.json"))
        .with_priority(1)
        .mount(&deezer)
        .await;
    let res = m.mia(get("/api/v1/discover/music/charts")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["country"], "CH");
    assert_eq!(res.body["items"].as_array().unwrap().len(), 3);
    // Other lanes name no country.
    let res = m.mia(get("/api/v1/discover/music/from_your_artists")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body.get("country"), None);
}

/// A member following 100 artists loads both follow lanes from Starr's
/// database alone: "Your artists" (their follows, with pictures by the
/// one rule: Deezer's by ID where mapped, else the newest album's cover)
/// and "New from your artists" (the kept recent albums, newest first, at
/// most 50). Neither asks `MusicBrainz`, `ListenBrainz` or Deezer anything.
#[tokio::test]
async fn a_hundred_follows_load_without_asking_any_catalog() {
    use starr_db::artist_releases::ArtistRelease;
    use starr_db::deezer::DeezerKind;
    let (m, deezer, _) = both().await;
    let mbid = |i: u64| format!("00000000-0000-4000-8000-{i:012}");
    // Followed as the follow endpoint stores them (music has no source
    // here, which following needs).
    let db = &m.env.app.state.db;
    let now = m.env.app.clock.now();
    for i in 0..100 {
        let artist = db
            .ensure_catalog_item(
                starr_core::catalog::MediaKind::Artist,
                &starr_core::catalog::ExternalId::MbArtist(
                    uuid::Uuid::parse_str(&mbid(i)).unwrap(),
                ),
                &format!("Placeholder Artist {i}"),
                now,
            )
            .await
            .unwrap();
        db.follow(
            m.mia.id,
            artist.id,
            starr_core::members::Category::Music,
            starr_db::follows::Cutoff::Date(now.date_naive()),
            now,
        )
        .await
        .unwrap();
        if i % 2 == 0 {
            mapped(&m, DeezerKind::Artist, 1000 + i, &mbid(i)).await;
        }
    }
    // What the worker keeps when it reads them: two recent albums each.
    let today = m.env.app.clock.now().date_naive();
    let since = starr_core::follows::recent_since(today);
    let artists: Vec<(i64,)> = sqlx::query_as("SELECT catalog_item_id FROM follow ORDER BY id")
        .fetch_all(db.pool())
        .await
        .unwrap();
    for (n, (artist,)) in artists.iter().enumerate() {
        let n = n as u64;
        let releases: Vec<ArtistRelease> = (0..2)
            .map(|k| ArtistRelease {
                release_group: uuid::Uuid::parse_str(&format!(
                    "10000000-0000-4000-8000-{:012}",
                    n * 2 + k
                ))
                .unwrap(),
                title: format!("Placeholder Album {n}-{k}"),
                release_date: today - chrono::TimeDelta::days(i64::try_from(n % 80 + k).unwrap()),
                poster: None,
                artist_credit: format!("Placeholder Artist {n}"),
                primary_type: Some(starr_core::catalog::ReleaseType::Album),
                secondary_types: Vec::new(),
                date_precision: starr_core::catalog::DatePrecision::Day,
            })
            .collect();
        db.store_artist_releases(*artist, &releases, since, m.env.app.clock.now())
            .await
            .unwrap();
    }
    let asked = (
        paths(&m.mb).await.len(),
        paths(&m.lb).await.len(),
        paths(&deezer).await.len(),
    );

    let started = std::time::Instant::now();
    let follows = m.mia(get("/api/v1/follows")).await;
    let lane = m.mia(get("/api/v1/discover/music/from_your_artists")).await;
    let took = started.elapsed();
    assert_eq!(follows.status, StatusCode::OK, "{}", follows.raw);
    assert_eq!(lane.status, StatusCode::OK, "{}", lane.raw);
    assert_eq!(
        (
            paths(&m.mb).await.len(),
            paths(&m.lb).await.len(),
            paths(&deezer).await.len(),
        ),
        asked,
        "no catalog read"
    );
    assert!(took < std::time::Duration::from_secs(5), "took {took:?}");

    let follows = follows.body.as_array().unwrap();
    assert_eq!(follows.len(), 100);
    let pictured = follows
        .iter()
        .filter(|f| {
            f["poster"]
                .as_str()
                .is_some_and(|p| p.starts_with("deezer:artist-id:"))
        })
        .count();
    assert_eq!(pictured, 50, "the mapped half has Deezer's picture");

    let items = lane.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 50);
    let dates: Vec<&str> = items
        .iter()
        .map(|c| c["releaseDate"].as_str().unwrap())
        .collect();
    let mut sorted = dates.clone();
    sorted.sort_unstable_by(|a, b| b.cmp(a));
    assert_eq!(dates, sorted, "newest first");
    assert_eq!(dates[0], today.to_string());
    assert!(items.iter().all(|c| c["status"] == "new"));
}

const NIGHT_HARBOR: &str = "00000000-0000-4000-8000-0000000000a1";
const PIER: &str = "00000000-0000-4000-8000-0000000000a3";

/// Deezer finds "Harbor Lights" on a sampler first, then on the band's own
/// album 9021, then on their album 9022.
async fn deezer_knows_the_song(deezer: &MockServer) {
    let hit = |album: u64, title: &str| {
        json!({ "id": album * 10, "title": "Harbor Lights",
                "artist": { "id": 77, "name": "Placeholder Band" },
                "album": { "id": album, "title": title, "md5_image": MD5 } })
    };
    Mock::given(path("/search/track"))
        .and(query_param("q", "harbor lights"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [
            hit(9020, "Party Sampler"), hit(9021, "Night Harbor"), hit(9022, "Live at the Pier"),
        ], "total": 3 })))
        .mount(deezer)
        .await;
    for (id, title, artist) in [
        (9020, "Party Sampler", "Various Artists"),
        (9021, "Night Harbor", "Placeholder Band"),
        (9022, "Live at the Pier", "Placeholder Band"),
    ] {
        Mock::given(path(format!("/album/{id}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": id, "title": title, "record_type": "album", "nb_tracks": 11,
                "md5_image": MD5, "artist": { "id": 77, "name": artist },
            })))
            .with_priority(1)
            .mount(deezer)
            .await;
    }
}

async fn musicbrainz_knows_the_song(m: &Music) {
    Mock::given(path("/ws/2/recording"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(mb_ok("ws2/search_recording_harbor_lights.json"))
        .mount(&m.mb)
        .await;
}

async fn songs(m: &Music) -> common::TestResponse {
    let res = m
        .mia(get("/api/v1/search/songs?query=harbor%20lights"))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    res
}

/// Deezer finds the songs whenever it is a music catalog, also as priority
/// 2 (`MusicBrainz` is not asked) and alone; the song names the band's own
/// album, by its MBID once mapped, and nothing of Deezer is stored.
#[tokio::test]
async fn songs_come_from_deezer_whenever_it_is_a_music_catalog() {
    for (first, alone) in [(false, false), (true, false), (true, true)] {
        let (m, deezer, id) = if first {
            deezer_first().await
        } else {
            both().await
        };
        if alone {
            remove_musicbrainz_role(&m).await;
        }
        deezer_knows_the_song(&deezer).await;
        let res = songs(&m).await;
        let items = res.body["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{}", res.raw);
        assert_eq!(items[0]["title"], "Harbor Lights");
        assert_eq!(items[0]["artist"], "Placeholder Band");
        assert_eq!(items[0]["availableOn"], Value::Null);
        let album = &items[0]["album"];
        assert_eq!(album["kind"], "album");
        assert_eq!(album["id"], "deezer:9021");
        assert_eq!(album["title"], "Night Harbor");
        assert_eq!(album["poster"], format!("deezer:cover:{MD5}"));
        assert_eq!(album["status"], "new");

        mapped(&m, starr_db::deezer::DeezerKind::Album, 9021, NIGHT_HARBOR).await;
        let res = songs(&m).await;
        assert_eq!(
            res.body["items"][0]["album"]["id"], NIGHT_HARBOR,
            "{}",
            res.raw
        );

        assert!(!paths(&m.mb).await.iter().any(|p| p == "/ws/2/recording"));
        assert_eq!(deezer_rows(&m, id).await, 0);
    }
}

/// `MusicBrainz` finds the songs without Deezer, and when Deezer fails; as
/// a mere service beside Deezer alone it is not searched.
#[tokio::test]
async fn songs_come_from_musicbrainz_without_deezer_or_when_it_fails() {
    let m = music(Some(
        json!({ "releaseTypes": ["album"], "excludedSecondaryTypes": [] }),
    ))
    .await;
    musicbrainz_knows_the_song(&m).await;
    let res = songs(&m).await;
    assert_eq!(
        res.body["items"][0]["album"]["id"], NIGHT_HARBOR,
        "{}",
        res.raw
    );
    assert_eq!(res.body["items"][0]["album"]["artist"], "Placeholder Band");
    assert_eq!(res.body["items"][1]["artist"], "Cover Band");
    // One word names no title and artist: nothing is asked.
    let before = paths(&m.mb).await.len();
    let res = m.mia(get("/api/v1/search/songs?query=harbor")).await;
    assert_eq!(res.body, json!({ "items": [] }));
    assert_eq!(paths(&m.mb).await.len(), before);

    let (m, deezer, _) = deezer_first().await;
    musicbrainz_knows_the_song(&m).await;
    Mock::given(path("/search/track"))
        .respond_with(ok("error_other.json"))
        .mount(&deezer)
        .await;
    let res = songs(&m).await;
    assert_eq!(
        res.body["items"][0]["album"]["id"], NIGHT_HARBOR,
        "{}",
        res.raw
    );

    remove_musicbrainz_role(&m).await;
    let before = paths(&m.mb).await.len();
    let res = m
        .mia(get("/api/v1/search/songs?query=harbor%20lights"))
        .await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.raw);
    assert_eq!(res.body["code"], "catalog.unavailable");
    assert_eq!(paths(&m.mb).await.len(), before);
}

/// A failing song search leaves the search over titles as it is.
#[tokio::test]
async fn a_failing_song_search_fails_alone() {
    let m = music(Some(
        json!({ "releaseTypes": ["album"], "excludedSecondaryTypes": [] }),
    ))
    .await;
    mb_fails(&m, "/ws/2/recording", 500).await;
    let res = m.mia(get("/api/v1/search/songs?query=ok%20computer")).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.raw);
    let res = m.mia(get("/api/v1/search?query=ok%20computer")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_ne!(summary(&res).len(), 0);
    assert_eq!(res.body["unavailable"], json!([]));
}

/// A song on another release the library has completely says so, by MBID;
/// not when the album it opens is there itself, nor for a part of one.
#[tokio::test]
async fn a_song_says_when_another_release_with_it_is_in_the_library() {
    for (release, tracks, status, on) in [
        (PIER, 10, "new", json!("Live at the Pier")),
        (PIER, 4, "new", Value::Null),
        (NIGHT_HARBOR, 11, "available", Value::Null),
    ] {
        let (m, deezer, _) = partly_present(Priority::DeezerFirst, 12).await;
        musicbrainz_knows_the_song(&m).await;
        Mock::given(path("/search/track"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&deezer)
            .await;
        sqlx::query("UPDATE inventory SET natural_key = ?, tracks = ?")
            .bind(format!("album:mbrg:{release}"))
            .bind(tracks)
            .execute(m.env.app.state.db.pool())
            .await
            .unwrap();
        let res = songs(&m).await;
        assert_eq!(
            res.body["items"][0]["album"]["status"], status,
            "{}",
            res.raw
        );
        assert_eq!(res.body["items"][0]["availableOn"], on, "{}", res.raw);
    }
}

/// Deezer's hits have no track count: for an album in the library it is
/// read, so a complete one is available and a part of one is not.
#[tokio::test]
async fn a_song_on_a_complete_album_is_available_on_deezer_too() {
    for (tracks, status) in [(11, "available"), (4, "partially_available")] {
        let (m, deezer, _) = partly_present(Priority::DeezerFirst, 12).await;
        mapped(&m, starr_db::deezer::DeezerKind::Album, 9021, NIGHT_HARBOR).await;
        Mock::given(path("/search/track"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [
                { "id": 1, "title": "Harbor Lights",
                  "artist": { "id": 77, "name": "Placeholder Band" },
                  "album": { "id": 9021, "title": "Night Harbor", "md5_image": MD5 } },
            ], "total": 1 })))
            .mount(&deezer)
            .await;
        Mock::given(path("/album/9021"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": 9021, "title": "Night Harbor", "record_type": "album", "nb_tracks": 11,
                "md5_image": MD5, "artist": { "id": 77, "name": "Placeholder Band" },
            })))
            .with_priority(1)
            .mount(&deezer)
            .await;
        sqlx::query("UPDATE inventory SET natural_key = ?, tracks = ?")
            .bind(format!("album:mbrg:{NIGHT_HARBOR}"))
            .bind(tracks)
            .execute(m.env.app.state.db.pool())
            .await
            .unwrap();
        let res = songs(&m).await;
        assert_eq!(
            res.body["items"][0]["album"]["status"], status,
            "{}",
            res.raw
        );
    }
}

/// Song search is for members with music, when music is ready; over-long
/// text is refused and blank text finds nothing.
#[tokio::test]
async fn song_search_is_for_members_with_music() {
    let (m, deezer, _) = both().await;
    let res = m
        .mia(get(&format!(
            "/api/v1/search/songs?query={}",
            "a".repeat(201)
        )))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
    let res = m.mia(get("/api/v1/search/songs?query=%20")).await;
    assert_eq!(res.body, json!({ "items": [] }));
    let res = m.admin(get("/api/v1/search/songs?query=harbor")).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);

    let m = music(None).await;
    let res = m.mia(get("/api/v1/search/songs?query=harbor")).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.body["code"], "discover.not_ready");
    assert!(!paths(&deezer).await.iter().any(|p| p == "/search/track"));
}
