#![allow(clippy::unwrap_used)]

use secrecy::SecretString;
use serde_json::{Value, json};
use starr_core::jobs::{Expectation, ItemOutcome};
use starr_db::services::{NewServiceInstance, StoredCredential};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{header, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::*;
use crate::secrets::CredentialKey;

const KEY: &str = "jellyfin-key-0123456789";
const AUTH: &str = "MediaBrowser Token=\"jellyfin-key-0123456789\"";

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../adapters/jellyfin/fixtures/12.3.0/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// Serves the fixture items by type, all in one page with a total.
struct Items;

impl Respond for Items {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let episodes = request
            .url
            .query_pairs()
            .any(|(k, v)| k == "IncludeItemTypes" && v == "Episode");
        let library = request
            .url
            .query_pairs()
            .find(|(k, _)| k == "ParentId")
            .map_or_default(|(_, v)| v.into_owned());
        let albums = request
            .url
            .query_pairs()
            .any(|(k, v)| k == "IncludeItemTypes" && v == "MusicAlbum")
            && request
                .url
                .query_pairs()
                .any(|(k, v)| k == "Fields" && v.split(',').any(|f| f == "ChildCount"));
        // Everything lives in the "Shows" library, albums in "Music";
        // "Movies" is empty.
        let items: Value = if library == "7e64e319657a9516ec78490da03edccb" {
            if albums {
                serde_json::from_str(&fixture("derived_items_music_albums.json")).unwrap()
            } else {
                json!([])
            }
        } else if library == "a656b907eb3a73532e40e44b968d0225" && !albums {
            serde_json::from_str(&fixture(if episodes {
                "items_episodes.json"
            } else {
                "items_movies_series.json"
            }))
            .unwrap()
        } else {
            json!([])
        };
        let total = items.as_array().map_or(0, Vec::len);
        ResponseTemplate::new(200)
            .set_body_json(json!({ "Items": items, "TotalRecordCount": total }))
    }
}

async fn fake_jellyfin() -> MockServer {
    let server = MockServer::start().await;
    for (route, file) in [
        ("/System/Info", "system_info.json"),
        ("/Users", "users.json"),
        ("/Library/VirtualFolders", "virtual_folders.json"),
    ] {
        Mock::given(path(route))
            .and(header("authorization", AUTH))
            .respond_with(ResponseTemplate::new(200).set_body_string(fixture(file)))
            .mount(&server)
            .await;
    }
    Mock::given(path("/Items"))
        .and(header("authorization", AUTH))
        .respond_with(Items)
        .mount(&server)
        .await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    server
}

fn seal(key: &CredentialKey, value: &str) -> StoredCredential {
    let sealer = starr_secrets::CredentialSealer::parse(key.recipient()).unwrap();
    let (recipient, ciphertext) = sealer
        .seal(&SecretString::from(value.to_owned()))
        .unwrap()
        .into_parts();
    StoredCredential {
        ciphertext,
        recipient,
        class: starr_core::adapters::SecretClass::ServiceCredential,
    }
}

/// Let the movies category watch in instance `id`.
async fn watch_in(db: &Database, id: i64) {
    db.add_role(
        &starr_db::categories::NewRole {
            category: starr_core::members::Category::Movies,
            kind: starr_core::categories::RoleKind::Consume,
            service_instance_id: id,
            offered: &[starr_core::adapters::Capability::Libraries],
        },
        Utc::now(),
    )
    .await
    .unwrap();
}

async fn add(db: &Database, jobs: &SystemJobs, adapter_type: &str, url: &str, key: &str) -> i64 {
    db.create_service(
        &NewServiceInstance {
            adapter_type,
            name: &format!("{adapter_type}-{url}"),
            base_url: url,
            public_url: None,
            credential: &seal(&jobs.credentials, key),
        },
        Utc::now(),
    )
    .await
    .unwrap()
    .id
}

fn ctx(db: &Database) -> JobContext {
    JobContext {
        db: db.clone(),
        payload: json!({}),
        cancel: CancellationToken::new(),
    }
}

#[tokio::test]
async fn inventory_sync_stores_matched_items_of_consume_instances() {
    let db = Database::open_in_memory().await.unwrap();
    let server = fake_jellyfin().await;
    let jobs = SystemJobs::new(CredentialKey::ephemeral());
    let id = add(&db, &jobs, "jellyfin", &server.uri(), KEY).await;
    watch_in(&db, id).await;
    // A Jellyfin no category watches in: never listed.
    add(&db, &jobs, "jellyfin", "http://unassigned.invalid", KEY).await;
    assert!(jobs.has_work(JobKind::InventorySync, &db).await.unwrap());

    let report = jobs.run(JobKind::InventorySync, ctx(&db)).await.unwrap();
    assert!(
        matches!(report.expectation(), Expectation::Met(_)),
        "{report:?}"
    );
    assert_eq!(report.items().len(), 1);
    assert_eq!(report.counter("appeared"), Some(3));
    assert_eq!(report.counter("unmatched"), Some(2));

    let rows = db.inventory(id).await.unwrap();
    let keys: Vec<_> = rows.iter().map(|r| r.natural_key.as_str()).collect();
    assert_eq!(
        keys,
        ["movie:tmdb:603", "movie:tmdb:693134", "series:tvdb:81189"]
    );
    let bb = &rows[2];
    assert_eq!(bb.seasons, [(0, 1), (1, 4), (2, 1)].into());
    assert_eq!(
        bb.server_id.as_deref(),
        Some("5f2b8c0e1a3d4b6f9e7c2a1d0b3e4f5a")
    );
    assert!(bb.present_since.is_some());

    // The probe of the registry entry works over the same client.
    let report = jobs
        .run(
            JobKind::ServicesCheck,
            JobContext {
                payload: json!({ "instanceId": id }),
                ..ctx(&db)
            },
        )
        .await
        .unwrap();
    assert!(
        matches!(report.expectation(), Expectation::Met(_)),
        "{report:?}"
    );
    let service = db.get_service(id).await.unwrap().unwrap();
    assert_eq!(
        service.capabilities,
        vec![
            "libraries".to_owned(),
            "accounts".to_owned(),
            "scan".to_owned()
        ]
    );
}

#[tokio::test]
async fn a_failing_instance_is_reported_and_changes_nothing() {
    let db = Database::open_in_memory().await.unwrap();
    let server = fake_jellyfin().await;
    let jobs = SystemJobs::new(CredentialKey::ephemeral());
    let id = add(&db, &jobs, "jellyfin", &server.uri(), "wrong-key").await;
    watch_in(&db, id).await;

    let report = jobs.run(JobKind::InventorySync, ctx(&db)).await.unwrap();
    assert!(
        matches!(report.expectation(), Expectation::Unmet(_)),
        "{report:?}"
    );
    let item = &report.items()[0];
    assert_eq!(item.outcome, ItemOutcome::Failed);
    assert_eq!(item.code.as_deref(), Some("credentials_invalid"));
    assert_eq!(db.inventory(id).await.unwrap(), vec![]);
}

/// The next check of all may be a quarter of an hour away, and until then
/// nobody would hear that the server is off. The check tells an outage once,
/// however often a read fails meanwhile.
#[tokio::test]
async fn a_server_that_cannot_be_read_is_checked_at_once_and_not_again() {
    let db = Database::open_in_memory().await.unwrap();
    let jobs = SystemJobs::new(CredentialKey::ephemeral());
    // Port 9 (discard) refuses the connection.
    let id = add(&db, &jobs, "jellyfin", "http://127.0.0.1:9", KEY).await;
    watch_in(&db, id).await;
    let checks = async || -> Vec<(i64, String)> {
        sqlx::query_as("SELECT id, payload FROM job WHERE kind = 'services.check' ORDER BY id")
            .fetch_all(db.pool())
            .await
            .unwrap()
    };
    for _ in 0..2 {
        let report = jobs.run(JobKind::InventorySync, ctx(&db)).await.unwrap();
        assert_eq!(report.failed(), 1);
    }
    let queued = checks().await;
    assert_eq!(queued.len(), 1, "{queued:?}");
    let check = JobContext {
        payload: serde_json::from_str(&queued[0].1).unwrap(),
        ..ctx(&db)
    };
    jobs.run(JobKind::ServicesCheck, check).await.unwrap();
    // A restart passes unnoticed: only the look a minute later counts.
    let service = db.get_service(id).await.unwrap().unwrap();
    assert_eq!(service.last_error, None);
    assert!(service.failing_since.is_some());

    sqlx::query("DELETE FROM job")
        .execute(db.pool())
        .await
        .unwrap();
    jobs.run(JobKind::InventorySync, ctx(&db)).await.unwrap();
    assert_eq!(checks().await, [], "known already");
}

#[tokio::test]
async fn without_consume_instances_the_sync_has_nothing_to_do() {
    let db = Database::open_in_memory().await.unwrap();
    let jobs = SystemJobs::new(CredentialKey::ephemeral());
    add(&db, &jobs, "jellyfin", "http://unassigned.invalid", KEY).await;
    assert!(!jobs.has_work(JobKind::InventorySync, &db).await.unwrap());
    let report = jobs.run(JobKind::InventorySync, ctx(&db)).await.unwrap();
    assert_eq!(report.expectation(), &Expectation::NotApplicable);
}

/// Let `category` watch in instance `id`.
async fn watch_for(db: &Database, category: starr_core::members::Category, id: i64) {
    db.add_role(
        &starr_db::categories::NewRole {
            category,
            kind: starr_core::categories::RoleKind::Consume,
            service_instance_id: id,
            offered: &[starr_core::adapters::Capability::Libraries],
        },
        Utc::now(),
    )
    .await
    .unwrap();
}

const OK_COMPUTER: &str = "album:mbrg:b1392450-e666-3926-a536-22c65f834433";

#[tokio::test]
async fn jellyfin_music_libraries_are_read_only_for_the_music_category() {
    let db = Database::open_in_memory().await.unwrap();
    let server = fake_jellyfin().await;
    let jobs = SystemJobs::new(CredentialKey::ephemeral());
    let id = add(&db, &jobs, "jellyfin", &server.uri(), KEY).await;
    watch_in(&db, id).await;
    jobs.run(JobKind::InventorySync, ctx(&db)).await.unwrap();
    assert!(
        db.inventory(id)
            .await
            .unwrap()
            .iter()
            .all(|r| r.kind != "album"),
        "movies alone never read the music library"
    );

    watch_for(&db, starr_core::members::Category::Music, id).await;
    let report = jobs.run(JobKind::InventorySync, ctx(&db)).await.unwrap();
    assert!(
        matches!(report.expectation(), Expectation::Met(_)),
        "{report:?}"
    );
    // The untagged album is unmatched (never by name), besides the two
    // unmatched videos.
    assert_eq!(report.counter("unmatched"), Some(3));
    let rows = db.inventory(id).await.unwrap();
    let album = rows.iter().find(|r| r.natural_key == OK_COMPUTER).unwrap();
    assert_eq!(album.kind, "album");
    assert_eq!(album.tracks, Some(12));
    assert_eq!(album.play_time_ms, Some(3_209_410));
    assert_eq!(album.remote_id, "8a1b2c3d4e5f60718293a4b5c6d7e8f9");
    assert_eq!(
        album.library_ids,
        Some(vec!["7e64e319657a9516ec78490da03edccb".to_owned()])
    );
}

fn navidrome_fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../adapters/navidrome/fixtures/0.64.2/derived/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// A Navidrome that knows the admin `starr` and answers its token.
async fn fake_navidrome() -> MockServer {
    use wiremock::matchers::{body_json, method};
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/rest/ping"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(navidrome_fixture("ping_without_login.json")),
        )
        .mount(&server)
        .await;
    let mut login: Value = serde_json::from_str(&navidrome_fixture("login.json")).unwrap();
    login["token"] = json!("nd-token");
    Mock::given(method("POST"))
        .and(path("/auth/login"))
        .and(body_json(
            json!({ "username": "starr", "password": "nd-pass" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(login))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/library"))
        .and(header("x-nd-authorization", "Bearer nd-token"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-total-count", "2")
                .set_body_string(navidrome_fixture("library.json")),
        )
        .mount(&server)
        .await;
    let albums: Value = serde_json::from_str(&navidrome_fixture("albums_library_1.json")).unwrap();
    Mock::given(method("GET"))
        .and(path("/api/album"))
        .and(wiremock::matchers::query_param("library_id", "1"))
        .and(header("x-nd-authorization", "Bearer nd-token"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-total-count", "4")
                .set_body_json(albums),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/album"))
        .and(wiremock::matchers::query_param("library_id", "2"))
        .and(header("x-nd-authorization", "Bearer nd-token"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-total-count", "0")
                .set_body_json(json!([])),
        )
        .mount(&server)
        .await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn navidrome_albums_and_libraries_are_read_with_one_login() {
    let db = Database::open_in_memory().await.unwrap();
    let server = fake_navidrome().await;
    let jobs = SystemJobs::new(CredentialKey::ephemeral());
    let login = starr_adapter_kit::LoginCredential::encode(
        "starr",
        &SecretString::from("nd-pass".to_owned()),
    );
    let id = add(
        &db,
        &jobs,
        "navidrome",
        &server.uri(),
        secrecy::ExposeSecret::expose_secret(&login),
    )
    .await;
    watch_for(&db, starr_core::members::Category::Music, id).await;

    for _ in 0..2 {
        let report = jobs.run(JobKind::InventorySync, ctx(&db)).await.unwrap();
        assert!(
            matches!(report.expectation(), Expectation::Met(_)),
            "{report:?}"
        );
    }
    let rows = db.inventory(id).await.unwrap();
    let keys: Vec<_> = rows
        .iter()
        .map(|r| (r.natural_key.as_str(), r.tracks))
        .collect();
    assert_eq!(
        keys,
        [
            ("album:mbrg:1b022e01-4da6-387b-8658-8678046e4cef", Some(7)),
            (OK_COMPUTER, Some(12)),
        ],
        "the untagged and the missing album are not stored"
    );
    assert_eq!(rows[1].server_id, None);
    // Navidrome has accounts: `accounts.scan` keeps its library list for
    // the admin's mapping, the sync leaves it alone.
    assert_eq!(db.service_libraries(id).await.unwrap(), vec![]);
    // Only reads besides the one login (two runs share the token).
    let requests = server.received_requests().await.unwrap();
    assert!(
        requests
            .iter()
            .all(|r| r.method.as_str() == "GET" || r.url.path() == "/auth/login"),
        "{requests:?}"
    );
}

fn abs_fixture(name: &str) -> Value {
    let text = std::fs::read_to_string(format!(
        "{}/../adapters/audiobookshelf/fixtures/2.38.0/recorded/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    serde_json::from_str(&text).unwrap()
}

const ABS_KEY: &str = "abs-api-key";

/// An Audiobookshelf answering as recorded, one page per library.
async fn fake_audiobookshelf() -> MockServer {
    let server = MockServer::start().await;
    let bearer = format!("Bearer {ABS_KEY}");
    Mock::given(path("/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(abs_fixture("status")))
        .mount(&server)
        .await;
    for (route, body) in [
        ("/api/me".to_owned(), abs_fixture("me_admin")),
        ("/api/libraries".to_owned(), abs_fixture("libraries")),
    ] {
        Mock::given(path(route))
            .and(header("authorization", bearer.as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
    }
    let libraries = abs_fixture("libraries");
    for library in libraries["libraries"].as_array().unwrap() {
        let id = library["id"].as_str().unwrap();
        let name = if library["mediaType"] == "podcast" {
            "podcasts"
        } else {
            "books"
        };
        let mut all = abs_fixture(&format!("items_{name}_page0"));
        let more = abs_fixture(&format!("items_{name}_page1"))["results"].clone();
        all["results"]
            .as_array_mut()
            .unwrap()
            .extend(more.as_array().unwrap().iter().cloned());
        Mock::given(path(format!("/api/libraries/{id}/items")))
            .and(header("authorization", bearer.as_str()))
            .and(wiremock::matchers::query_param("page", "0"))
            .respond_with(ResponseTemplate::new(200).set_body_json(all))
            .mount(&server)
            .await;
    }
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn audiobookshelf_libraries_are_read_per_watching_category() {
    use starr_core::members::Category;
    let db = Database::open_in_memory().await.unwrap();
    let server = fake_audiobookshelf().await;
    let jobs = SystemJobs::new(CredentialKey::ephemeral());
    let id = add(&db, &jobs, "audiobookshelf", &server.uri(), ABS_KEY).await;

    watch_for(&db, Category::Podcasts, id).await;
    let report = jobs.run(JobKind::InventorySync, ctx(&db)).await.unwrap();
    assert!(
        matches!(report.expectation(), Expectation::Met(_)),
        "{report:?}"
    );
    let keys = |rows: Vec<starr_db::inventory::InventoryRow>| -> Vec<(String, String)> {
        rows.into_iter().map(|r| (r.kind, r.natural_key)).collect()
    };
    assert_eq!(
        keys(db.inventory(id).await.unwrap()),
        [
            (
                "podcast".to_owned(),
                format!(
                    "podcast:feed:{}",
                    starr_adapter_audiobookshelf::feed_hash(
                        "https://feeds.example.com/placeholder-two"
                    )
                    .unwrap()
                )
            ),
            ("podcast".to_owned(), "podcast:itunes:1000000001".to_owned()),
        ],
        "podcasts only: no category reads the book library yet"
    );
    // With accounts, the library list the admin maps comes from the account
    // scan (here its account listing fails; the libraries are kept).
    jobs.run(JobKind::AccountsScan, ctx(&db)).await.unwrap();
    let listed: Vec<_> = db
        .service_libraries(id)
        .await
        .unwrap()
        .into_iter()
        .map(|l| (l.library.name, l.library.content))
        .collect();
    assert_eq!(
        listed,
        [
            (
                "Audiobooks".to_owned(),
                starr_core::library::LibraryContent::Books
            ),
            (
                "Podcasts".to_owned(),
                starr_core::library::LibraryContent::Podcasts
            ),
        ]
    );

    watch_for(&db, Category::Audiobooks, id).await;
    let report = jobs.run(JobKind::InventorySync, ctx(&db)).await.unwrap();
    assert!(
        matches!(report.expectation(), Expectation::Met(_)),
        "{report:?}"
    );
    // The book without ASIN or ISBN is unmatched, never kept by title.
    assert_eq!(report.counter("unmatched"), Some(1));
    let rows = db.inventory(id).await.unwrap();
    let books: Vec<_> = rows
        .iter()
        .filter(|r| r.kind == "audiobook")
        .map(|r| {
            (
                r.natural_key.as_str(),
                r.title.as_str(),
                r.server_id.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        books,
        [
            ("audiobook:asin:B000000001", "Placeholder Book One", None),
            ("audiobook:isbn:9780000000002", "Placeholder Book Two", None),
        ]
    );
    // Only reads, and never with the key in a URL.
    for request in server.received_requests().await.unwrap() {
        assert_eq!(request.method.as_str(), "GET");
        assert!(!request.url.as_str().contains(ABS_KEY));
    }
}

#[tokio::test]
async fn an_audiobookshelf_key_without_every_right_never_lists_completely() {
    use starr_core::members::Category;
    let db = Database::open_in_memory().await.unwrap();
    let server = MockServer::start().await;
    let mut me = abs_fixture("me_admin");
    me["permissions"]["accessExplicitContent"] = json!(false);
    Mock::given(path("/api/me"))
        .respond_with(ResponseTemplate::new(200).set_body_json(me))
        .mount(&server)
        .await;
    Mock::given(path("/api/libraries"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"libraries": []})))
        .mount(&server)
        .await;
    let jobs = SystemJobs::new(CredentialKey::ephemeral());
    let id = add(&db, &jobs, "audiobookshelf", &server.uri(), ABS_KEY).await;
    watch_for(&db, Category::Podcasts, id).await;
    let report = jobs.run(JobKind::InventorySync, ctx(&db)).await.unwrap();
    assert!(
        matches!(report.expectation(), Expectation::Unmet(_)),
        "{report:?}"
    );
    assert_eq!(report.counter("incomplete"), Some(1));
}

#[tokio::test]
async fn audiobookshelf_libraries_stay_listed_when_their_items_fail() {
    use starr_core::members::Category;
    let db = Database::open_in_memory().await.unwrap();
    let server = fake_audiobookshelf().await;
    Mock::given(wiremock::matchers::path_regex(
        "^/api/libraries/[^/]+/items$",
    ))
    .respond_with(ResponseTemplate::new(500))
    .with_priority(1)
    .mount(&server)
    .await;
    let jobs = SystemJobs::new(CredentialKey::ephemeral());
    let id = add(&db, &jobs, "audiobookshelf", &server.uri(), ABS_KEY).await;
    watch_for(&db, Category::Podcasts, id).await;

    let report = jobs.run(JobKind::InventorySync, ctx(&db)).await.unwrap();
    assert!(
        matches!(report.expectation(), Expectation::Unmet(_)),
        "{report:?}"
    );
    // The admin can still map libraries: the account scan lists them.
    jobs.run(JobKind::AccountsScan, ctx(&db)).await.unwrap();
    assert_eq!(db.service_libraries(id).await.unwrap().len(), 2);
    assert_eq!(db.inventory(id).await.unwrap().len(), 0);
}
