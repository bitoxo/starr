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
use wiremock::matchers::{header, path, query_param};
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

/// `MusicBrainz` and Deezer as music catalogs, Discover ready with albums
/// and EPs without compilations.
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
    // The check reads one album, and it passes.
    m.env.drain().await;
    let service = m.admin(get(&format!("/api/v1/services/{id}"))).await;
    assert_eq!(service.body["lastError"], Value::Null, "{}", service.raw);
    assert_eq!(service.body["detectedVersion"], "1.0.0.0");
    assert_eq!(paths(&fake).await, ["/album/302127"]);
}

#[tokio::test]
async fn deezer_is_a_music_catalog_beside_musicbrainz_and_never_the_default() {
    let m = music(Some(json!({}))).await;
    let fake = fake_deezer().await;
    let deezer = add_deezer(&m, &fake.uri()).await;
    // Not without MusicBrainz: Deezer-only music is not offered yet.
    let mb_service = m
        .admin(get("/api/v1/categories"))
        .await
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category"] == "music")
        .unwrap()["catalogs"][0]["serviceId"]
        .as_i64()
        .unwrap();
    let res = m
        .admin(delete(&format!(
            "/api/v1/categories/music/roles/{}",
            m.catalog_role
        )))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let res = add_catalog(&m, deezer).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "categories.deezer_needs_musicbrainz");

    let res = add_catalog(&m, mb_service).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let res = add_catalog(&m, deezer).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let catalogs = res.body["catalogs"].as_array().unwrap().clone();
    let role = |adapter: &str| {
        catalogs
            .iter()
            .find(|c| c["adapterType"] == adapter)
            .unwrap()
            .clone()
    };
    let (mb_role, deezer_role) = (role("musicbrainz"), role("deezer"));
    assert_eq!(mb_role["isDefault"], true);
    assert_eq!(deezer_role["isDefault"], false);
    let deezer_role = deezer_role["id"].as_i64().unwrap();
    let mb_role = mb_role["id"].as_i64().unwrap();

    let res = m
        .admin(post(
            &format!("/api/v1/categories/music/roles/{deezer_role}/default"),
            json!({}),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "categories.deezer_not_default");
    // Deezer takes no relevance (search does not use one).
    let res = m
        .admin(common::media::put(
            &format!("/api/v1/categories/music/roles/{deezer_role}/relevance"),
            json!({}),
        ))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
    assert_eq!(res.code(), "validation.relevance_not_offered");
    // MusicBrainz stays while Deezer is there: as a role and as a service.
    let res = m
        .admin(delete(&format!("/api/v1/categories/music/roles/{mb_role}")))
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "categories.musicbrainz_needed");
    let res = m
        .admin(delete(&format!("/api/v1/services/{mb_service}")))
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "services.musicbrainz_needed");
    // Deezer goes first, then MusicBrainz can.
    let res = m
        .admin(delete(&format!(
            "/api/v1/categories/music/roles/{deezer_role}"
        )))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let res = m
        .admin(delete(&format!("/api/v1/categories/music/roles/{mb_role}")))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
}

/// With both, artists and albums come from Deezer (popular first, `deezer:`
/// ids, Deezer covers) and labels from `MusicBrainz`, side by side;
/// `MusicBrainz` is not asked for artists or albums.
#[tokio::test]
async fn search_takes_artists_and_albums_from_deezer_and_labels_from_musicbrainz() {
    let (m, deezer, id) = both().await;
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
        let (m, deezer, _) = both().await;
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
    let (m, deezer, _) = both().await;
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
/// request, nothing stored; credited to Deezer with its terms.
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
    let credit = album["attributions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["data"] == "catalog")
        .unwrap();
    assert_eq!(credit["source"], "Deezer");
    assert_eq!(credit["url"], "https://developers.deezer.com/termsofuse");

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
    assert!(
        artist["attributions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["data"] == "catalog")
    );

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
