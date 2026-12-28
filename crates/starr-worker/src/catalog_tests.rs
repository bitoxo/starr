#![allow(clippy::unwrap_used)]

use secrecy::SecretString;
use serde_json::json;
use starr_core::adapters::Probe;
use starr_core::catalog::{Catalog, CatalogRef, MediaKind};
use starr_core::jobs::ItemOutcome;
use starr_db::services::{NewServiceInstance, StoredCredential};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{header, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::catalog::{AnyCatalog, CATALOG_RECIPIENT_META_KEY, CatalogAccess, CatalogOpenError};
use crate::image_cache::{ImageCache, ImageFormat};
use crate::secrets::{CredentialKey, ResealReport};
use crate::services_tests::TempDir;
use starr_core::adapters::SecretClass;
use starr_secrets::CatalogTokenKey;

const TOKEN: &str = "eyJhbGciOiJIUzI1NiJ9.worker-test";

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../adapters/tmdb/fixtures/v3/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// Sealed with the worker's key, as every credential was before catalog
/// tokens moved to the web key.
fn seal(key: &CredentialKey, value: &str) -> StoredCredential {
    let sealer = starr_secrets::CredentialSealer::parse(key.recipient()).unwrap();
    let (recipient, ciphertext) = sealer
        .seal(&SecretString::from(value.to_owned()))
        .unwrap()
        .into_parts();
    StoredCredential {
        ciphertext,
        recipient,
        class: SecretClass::ServiceCredential,
    }
}

/// Sealed with the web key, as catalog tokens are now.
pub(crate) fn seal_catalog(access: &CatalogAccess, value: &str) -> StoredCredential {
    let (recipient, ciphertext) = access
        .sealer()
        .seal(&SecretString::from(value.to_owned()))
        .unwrap()
        .into_parts();
    StoredCredential {
        ciphertext,
        recipient,
        class: SecretClass::CatalogReadToken,
    }
}

/// A worker as in single-process mode: worker key plus the web key.
fn single_process_jobs() -> SystemJobs {
    SystemJobs::new(CredentialKey::ephemeral())
        .with_catalog(Arc::new(CatalogAccess::new(CatalogTokenKey::generate())))
}

pub(crate) async fn insert(
    db: &Database,
    adapter_type: &str,
    url: &str,
    credential: &StoredCredential,
) -> i64 {
    db.create_service(
        &NewServiceInstance {
            adapter_type,
            name: &format!("{adapter_type}-{}", uuid::Uuid::new_v4()),
            base_url: url,
            public_url: None,
            credential,
        },
        Utc::now(),
    )
    .await
    .unwrap()
    .id
}

/// Add an instance sealed the way the API seals it: by the adapter's
/// secret class.
async fn add(db: &Database, jobs: &SystemJobs, adapter_type: &str, url: &str) -> i64 {
    let credential = match crate::adapters::descriptor(adapter_type)
        .unwrap()
        .secret_class
    {
        SecretClass::ServiceCredential => seal(&jobs.credentials, TOKEN),
        SecretClass::CatalogReadToken => seal_catalog(jobs.catalog.get().unwrap(), TOKEN),
    };
    insert(db, adapter_type, url, &credential).await
}

fn ctx(db: &Database, payload: serde_json::Value) -> JobContext {
    JobContext {
        db: db.clone(),
        payload,
        cancel: CancellationToken::new(),
    }
}

#[tokio::test]
async fn tmdb_check_uses_the_bearer_token() {
    let db = Database::open_in_memory().await.unwrap();
    let server = MockServer::start().await;
    Mock::given(path("/3/authentication"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_string(fixture("authentication.json")))
        .expect(1)
        .mount(&server)
        .await;
    let jobs = single_process_jobs();
    let id = add(&db, &jobs, "tmdb", &server.uri()).await;
    let report = jobs
        .run(
            JobKind::ServicesCheck,
            ctx(&db, json!({ "instanceId": id })),
        )
        .await
        .unwrap();
    assert!(
        matches!(report.expectation(), starr_core::jobs::Expectation::Met(_)),
        "{report:?}"
    );
    let service = db.get_service(id).await.unwrap().unwrap();
    assert_eq!(service.detected_version.as_deref(), Some("3.0.0.0"));
    assert_eq!(service.capabilities, vec!["metadata".to_owned()]);
}

fn stashdb_fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../adapters/stashdb/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// Every probe checks the key's roles; a key that could write fails
/// the check, a read-only one passes.
#[tokio::test]
async fn stashdb_checks_refuse_a_key_that_could_write() {
    let db = Database::open_in_memory().await.unwrap();
    let jobs = single_process_jobs();
    for (file, ok) in [("probe_read.json", true), ("probe_edit.json", false)] {
        let server = MockServer::start().await;
        Mock::given(path("/graphql"))
            .and(header("apikey", TOKEN))
            .respond_with(ResponseTemplate::new(200).set_body_string(stashdb_fixture(file)))
            .mount(&server)
            .await;
        let id = add(&db, &jobs, "stashdb", &server.uri()).await;
        jobs.run(
            JobKind::ServicesCheck,
            ctx(&db, json!({ "instanceId": id })),
        )
        .await
        .unwrap();
        let service = db.get_service(id).await.unwrap().unwrap();
        if ok {
            assert_eq!(service.last_error, None, "{file}");
            assert_eq!(service.detected_version.as_deref(), Some("0.10.3.0"));
        } else {
            assert_eq!(service.last_error.as_deref(), Some("rejected"), "{file}");
        }
    }
}

/// `MusicBrainz` takes no credential: the API seals an empty value of the
/// catalog class, and nothing but Starr's agent is ever sent.
#[tokio::test]
async fn musicbrainz_checks_searches_and_lists_without_a_credential() {
    let db = Database::open_in_memory().await.unwrap();
    let mb = MockServer::start().await;
    let lb = MockServer::start().await;
    let agent = starr_adapter_kit::USER_AGENT;
    Mock::given(path(
        "/ws/2/artist/a74b1b7f-71a5-4011-9441-d0b5e4122711",
    ))
    .and(header("user-agent", agent))
    .respond_with(ResponseTemplate::new(200).set_body_string(
        r#"{"id":"a74b1b7f-71a5-4011-9441-d0b5e4122711","name":"Radiohead","sort-name":"Radiohead"}"#,
    ))
    .expect(1)
    .mount(&mb)
    .await;
    Mock::given(path("/ws/2/release-group"))
        .and(header("user-agent", agent))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"count":1,"offset":0,"release-groups":[{"id":"b1392450-e666-3926-a536-22c65f834433","title":"OK Computer","primary-type":"Album"}]}"#,
        ))
        .expect(1)
        .mount(&mb)
        .await;
    Mock::given(path("/1/stats/sitewide/release-groups"))
        .and(header("user-agent", agent))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&lb)
        .await;
    Mock::given(path("/similar-artists/json"))
        .and(header("user-agent", agent))
        .respond_with(ResponseTemplate::new(200).set_body_string("[]"))
        .expect(1)
        .mount(&lb)
        .await;
    let access = CatalogAccess::new(CatalogTokenKey::generate())
        .with_listenbrainz_base(&url::Url::parse(&lb.uri()).unwrap());
    let jobs = SystemJobs::new(CredentialKey::ephemeral()).with_catalog(Arc::new(access));
    let credential = seal_catalog(jobs.catalog.get().unwrap(), "");
    let id = insert(&db, "musicbrainz", &mb.uri(), &credential).await;
    let report = jobs
        .run(
            JobKind::ServicesCheck,
            ctx(&db, json!({ "instanceId": id })),
        )
        .await
        .unwrap();
    assert!(
        matches!(report.expectation(), starr_core::jobs::Expectation::Met(_)),
        "{report:?}"
    );
    let service = db.get_service(id).await.unwrap().unwrap();
    assert_eq!(service.detected_version.as_deref(), Some("2.0.0.0"));

    let catalog = jobs.catalog(&db, id).await.unwrap();
    assert_eq!(catalog.descriptor().type_id, "musicbrainz");
    let found = catalog
        .search(&starr_core::catalog::SearchQuery {
            text: "ok computer",
            kinds: &[MediaKind::Album],
            page: 1,
            language: "en-US",
        })
        .await
        .unwrap();
    assert_eq!(found.items[0].title, "OK Computer");
    let relevance = starr_core::catalog::Relevance::music_default();
    let lane = catalog
        .list(&starr_core::catalog::ListQuery {
            kind: MediaKind::Album,
            list: starr_core::catalog::ListKind::Trending,
            page: 1,
            language: "en-US",
            relevance: &relevance,
            filter: None,
        })
        .await
        .unwrap();
    assert_eq!(lane.items.len(), 0);
    // The other base moves the experimental data sets, too: no fake
    // environment asks the real host.
    let similar = catalog
        .similar_artists(&starr_core::catalog::CatalogRef {
            kind: MediaKind::Artist,
            id: "a0000000-0000-4000-8000-000000000001".into(),
        })
        .await
        .unwrap();
    assert_eq!(similar, []);
    for server in [&mb, &lb] {
        server.verify().await;
        for request in server.received_requests().await.unwrap() {
            assert!(request.headers.get("authorization").is_none());
        }
    }
}

/// `catalog.refresh-lists`: one `MusicBrainz` search per fixed genre,
/// stored in the catalog cache for a day, only while music is on with a
/// `MusicBrainz` catalog; the web side then reads them without a request.
#[tokio::test]
async fn refresh_lists_fetches_every_genre_lane_into_the_cache() {
    let db = Database::open_in_memory().await.unwrap();
    let mb = MockServer::start().await;
    let lb = MockServer::start().await;
    // Each lane is ranked by one ListenBrainz popularity lookup.
    mount_listenbrainz_lanes(&lb).await;
    Mock::given(path("/ws/2/release-group"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"count":1,"offset":0,"release-groups":[{"id":"b1392450-e666-3926-a536-22c65f834433","title":"OK Computer","primary-type":"Album"}]}"#,
        ))
        .mount(&mb)
        .await;
    let access = Arc::new(
        CatalogAccess::new(CatalogTokenKey::generate())
            .with_listenbrainz_base(&url::Url::parse(&lb.uri()).unwrap()),
    );
    let jobs = SystemJobs::new(CredentialKey::ephemeral())
        .with_catalog(Arc::clone(&access))
        .with_list_runs_of(Duration::from_mins(1));
    let credential = seal_catalog(&access, "");
    let id = insert(&db, "musicbrainz", &mb.uri(), &credential).await;

    // Music off, no catalog: nothing to do.
    assert!(
        !jobs
            .has_work(JobKind::CatalogRefreshLists, &db)
            .await
            .unwrap()
    );
    let report = jobs
        .run(JobKind::CatalogRefreshLists, ctx(&db, json!({})))
        .await
        .unwrap();
    assert_eq!(
        report.expectation(),
        &starr_core::jobs::Expectation::NotApplicable
    );
    assert_eq!(mb.received_requests().await.unwrap().len(), 0);

    db.add_role(
        &starr_db::categories::NewRole {
            category: starr_core::members::Category::Music,
            kind: starr_core::categories::RoleKind::Catalog,
            service_instance_id: id,
            offered: &[starr_core::adapters::Capability::Metadata],
        },
        Utc::now(),
    )
    .await
    .unwrap();
    db.set_category_enabled(starr_core::members::Category::Music, true, Utc::now())
        .await
        .unwrap();
    assert!(
        jobs.has_work(JobKind::CatalogRefreshLists, &db)
            .await
            .unwrap()
    );
    let started = std::time::Instant::now();
    let report = jobs
        .run(JobKind::CatalogRefreshLists, ctx(&db, json!({})))
        .await
        .unwrap();
    assert!(
        matches!(report.expectation(), starr_core::jobs::Expectation::Met(_)),
        "{report:?}"
    );
    let genres = starr_adapter_musicbrainz::GENRES.len();
    // Within the budget (1 request/s in one process): twelve requests
    // take at least eleven seconds.
    assert!(
        started.elapsed() >= std::time::Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    // The genre lanes, then the three ListenBrainz lanes.
    assert_eq!(report.items().len(), genres + 3);
    // Without an archive client the covers are left to the web process.
    assert_eq!(report.counter("covers_fetched"), None);
    assert_eq!(mb.received_requests().await.unwrap().len(), genres);
    // The web side reads every lane from the cache, sending nothing.
    let AnyCatalog::MusicBrainz(web) = access.catalog(&db, id).await.unwrap() else {
        panic!("not MusicBrainz");
    };
    for (genre, _) in starr_adapter_musicbrainz::GENRES {
        let lane = web.cached_genre_lane(genre).await.unwrap();
        assert_eq!(lane.items[0].title, "OK Computer", "{genre}");
    }
    assert_eq!(mb.received_requests().await.unwrap().len(), genres);
    // A day, in the instance's cache rows.
    let (rows,): (i64,) = sqlx::query_as(
        "SELECT count(*) FROM catalog_cache WHERE service_instance_id = ? AND request LIKE 'ws/2/release-group?query=tag%'",
    )
    .bind(id)
    .fetch_one(db.pool())
    .await
    .unwrap();
    assert_eq!(usize::try_from(rows).unwrap(), genres);
}

#[tokio::test]
async fn catalog_responses_are_cached_in_the_database() {
    let db = Database::open_in_memory().await.unwrap();
    let server = MockServer::start().await;
    Mock::given(path("/3/movie/27205"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("cache-control", "public, max-age=3600")
                .set_body_string(fixture("movie_27205.json")),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/3/authentication"))
        .respond_with(ResponseTemplate::new(200).set_body_string(fixture("authentication.json")))
        .mount(&server)
        .await;
    let jobs = single_process_jobs();
    let id = add(&db, &jobs, "tmdb", &server.uri()).await;
    let item = CatalogRef {
        kind: MediaKind::Movie,
        id: "27205".into(),
    };
    let first = jobs
        .catalog(&db, id)
        .await
        .unwrap()
        .details(&item, "en-US")
        .await
        .unwrap();
    // A fresh adapter (e.g. the next job) is served from the cache.
    let catalog = jobs.catalog(&db, id).await.unwrap();
    let second = catalog.details(&item, "en-US").await.unwrap();
    assert_eq!(first, second);
    catalog.probe().await.unwrap();
    server.verify().await;

    // Expired rows are pruned by housekeeping.
    let later = Utc::now() + chrono::TimeDelta::hours(2);
    assert_eq!(db.catalog_cache_prune(later, 100).await.unwrap(), 1);
}

#[tokio::test]
async fn catalog_refuses_other_services_and_missing_ones() {
    let db = Database::open_in_memory().await.unwrap();
    let jobs = single_process_jobs();
    let radarr = add(&db, &jobs, "radarr", "http://radarr:7878").await;
    assert!(matches!(
        jobs.catalog(&db, radarr).await,
        Err(CatalogOpenError::NotACatalog { .. })
    ));
    assert!(matches!(
        jobs.catalog(&db, radarr + 1).await,
        Err(CatalogOpenError::Missing(_))
    ));
    // Sealed for another key: unreadable, no request.
    let other = single_process_jobs();
    let tmdb = add(&db, &other, "tmdb", "http://127.0.0.1:9").await;
    assert!(matches!(
        jobs.catalog(&db, tmdb).await,
        Err(CatalogOpenError::Unavailable {
            code: "credentials_unreadable",
            ..
        })
    ));
}

#[tokio::test]
async fn housekeeping_evicts_images_over_the_limit_and_reports_it() {
    let db = Database::open_in_memory().await.unwrap();
    let dir = TempDir::new("housekeeping-images");
    let cache = ImageCache::new(dir.0.clone());
    cache
        .store("tmdb", "w92", "abc", ImageFormat::Jpeg, b"x")
        .unwrap();
    let jobs = single_process_jobs().with_image_cache(cache, 1024 * 1024);
    let report = jobs
        .run(JobKind::Housekeeping, ctx(&db, json!({})))
        .await
        .unwrap();
    // Far under the limit: nothing evicted, but the step ran.
    assert_eq!(report.counter("images_evicted"), Some(0));
    assert_eq!(report.counter("catalog_cache_rows_deleted"), Some(0));
}

/// Adult images not used for 30 days go; while the adult category is off,
/// every adult image and cached adult catalog answer goes.
#[tokio::test]
async fn housekeeping_keeps_adult_caches_short_lived() {
    let db = Database::open_in_memory().await.unwrap();
    let dir = TempDir::new("housekeeping-adult");
    let cache = ImageCache::new(dir.0.clone());
    let poster = cache
        .store("tmdb", "w92", "abc", ImageFormat::Jpeg, b"x")
        .unwrap();
    let scene = cache
        .adult()
        .store("stashdb", "300", "abc", ImageFormat::Jpeg, b"x")
        .unwrap();
    let jobs = single_process_jobs().with_image_cache(cache.clone(), 1024 * 1024);
    let stashdb = add(&db, &jobs, "stashdb", "http://127.0.0.1:9").await;
    let tmdb = add(&db, &jobs, "tmdb", "http://127.0.0.1:9").await;
    let now = chrono::Utc::now();
    let hour = std::time::Duration::from_hours(1);
    db.catalog_cache_put(stashdb, "adult:1", b"x", now, hour)
        .await
        .unwrap();
    db.catalog_cache_put(tmdb, "3/movie/1", b"x", now, hour)
        .await
        .unwrap();

    // On: recent adult files and rows stay.
    db.enable_with_statement(starr_core::members::Category::Adult, "root", now)
        .await
        .unwrap();
    let report = jobs
        .run(JobKind::Housekeeping, ctx(&db, json!({})))
        .await
        .unwrap();
    assert_eq!(report.counter("private_images_deleted"), Some(0));
    assert!(scene.exists());
    assert!(
        db.catalog_cache_get(stashdb, "adult:1", now)
            .await
            .unwrap()
            .is_some()
    );

    // Off: they go, nothing else does.
    db.set_category_enabled(starr_core::members::Category::Adult, false, now)
        .await
        .unwrap();
    let report = jobs
        .run(JobKind::Housekeeping, ctx(&db, json!({})))
        .await
        .unwrap();
    assert_eq!(report.counter("private_images_deleted"), Some(1));
    assert_eq!(report.counter("private_cache_rows_deleted"), Some(1));
    assert!(!scene.exists() && poster.exists());
    assert!(
        db.catalog_cache_get(stashdb, "adult:1", now)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        db.catalog_cache_get(tmdb, "3/movie/1", now)
            .await
            .unwrap()
            .is_some()
    );
}

/// The private category's in-app notifications go after 90 days,
/// everything else after the general 180.
#[tokio::test]
async fn housekeeping_deletes_private_notifications_after_ninety_days() {
    let db = Database::open_in_memory().await.unwrap();
    let now = chrono::Utc::now();
    for (category, days) in [
        ("adult", 91),
        ("adult", 89),
        ("movies", 91),
        ("movies", 181),
    ] {
        sqlx::query(
            "INSERT INTO notification (member_id, kind, payload, dedup_key, created_at)
             VALUES (NULL, 'approval_pending', ?1, ?2, ?3)",
        )
        .bind(json!({ "category": category, "title": "Placeholder" }).to_string())
        .bind(format!("{category}:{days}"))
        .bind(
            (now - chrono::TimeDelta::days(days))
                .format("%Y-%m-%dT%H:%M:%S%.3fZ")
                .to_string(),
        )
        .execute(db.pool())
        .await
        .unwrap();
    }
    let report = single_process_jobs()
        .run(JobKind::Housekeeping, ctx(&db, json!({})))
        .await
        .unwrap();
    assert_eq!(report.counter("private_notifications_deleted"), Some(1));
    assert_eq!(report.counter("notifications_deleted"), Some(1));
    let left: Vec<(String,)> =
        sqlx::query_as("SELECT dedup_key FROM notification ORDER BY dedup_key")
            .fetch_all(db.pool())
            .await
            .unwrap();
    assert_eq!(
        left,
        vec![("adult:89".to_owned(),), ("movies:91".to_owned(),)]
    );
}

/// A Radarr row relabelled as TMDB (e.g. by a compromised web process) is
/// never re-sealed to the web key.
#[tokio::test]
async fn a_relabelled_service_key_is_not_moved_to_the_web_key() {
    let db = Database::open_in_memory().await.unwrap();
    let jobs = single_process_jobs();
    jobs.catalog.get().unwrap().publish(&db).await.unwrap();
    let radarr_key = "0123456789abcdef0123456789abcdef";
    let forged = insert(
        &db,
        "tmdb",
        "http://127.0.0.1:9",
        &seal(&jobs.credentials, radarr_key),
    )
    .await;
    let report = jobs.credentials.reseal_catalog_tokens(&db).await.unwrap();
    assert_eq!(report.resealed, 0);
    assert_eq!(report.unreadable, 1);
    let conn = db.service_connection(forged).await.unwrap().unwrap();
    assert_eq!(conn.credential.class, SecretClass::ServiceCredential);
    assert_eq!(conn.credential.recipient, jobs.credentials.recipient());
}

/// The web side may open catalog tokens, never a service credential, even
/// for a TMDB row still sealed with the worker key.
#[tokio::test]
async fn catalog_access_opens_catalog_tokens_only() {
    let db = Database::open_in_memory().await.unwrap();
    let jobs = single_process_jobs();
    let web = jobs.catalog.get().unwrap();
    let radarr = add(&db, &jobs, "radarr", "http://radarr:7878").await;
    assert!(matches!(
        web.catalog(&db, radarr).await,
        Err(CatalogOpenError::NotACatalog { .. })
    ));
    // A Radarr key forged into a catalog row: the web key cannot open it.
    let forged = StoredCredential {
        class: SecretClass::CatalogReadToken,
        ..seal(&jobs.credentials, "radarr-key")
    };
    let tmdb_forged = insert(&db, "tmdb", "http://127.0.0.1:9", &forged).await;
    assert!(matches!(
        web.catalog(&db, tmdb_forged).await,
        Err(CatalogOpenError::Unavailable {
            code: "credentials_unreadable",
            ..
        })
    ));
    // Not re-sealed yet: refused by class, before any decryption.
    let legacy = insert(
        &db,
        "tmdb",
        "http://127.0.0.1:9",
        &seal(&jobs.credentials, TOKEN),
    )
    .await;
    let err = web.catalog(&db, legacy).await.unwrap_err();
    assert!(err.to_string().contains("not a catalog token"), "{err}");
}

#[tokio::test]
async fn a_worker_without_the_web_key_reports_catalog_checks_as_unavailable() {
    let db = Database::open_in_memory().await.unwrap();
    let with_key = single_process_jobs();
    let id = add(&db, &with_key, "tmdb", "http://127.0.0.1:9").await;
    let split_worker = SystemJobs::new(CredentialKey::ephemeral());
    let report = split_worker
        .run(
            JobKind::ServicesCheck,
            ctx(&db, json!({ "instanceId": id })),
        )
        .await
        .unwrap();
    assert_eq!(
        report.items()[0].code.as_deref(),
        Some("catalog_key_unavailable")
    );
    assert!(matches!(
        split_worker.catalog(&db, id).await,
        Err(CatalogOpenError::Unavailable {
            code: "catalog_key_unavailable",
            ..
        })
    ));
}

/// A split-mode worker that looks for its web key in `path`.
fn split_worker(path: &std::path::Path) -> SystemJobs {
    SystemJobs::new(CredentialKey::ephemeral())
        .with_web_key_file(path.to_path_buf(), CatalogAccess::new)
}

/// The code `services.check` reports for instance `id`; `None` if it worked.
async fn check_code(jobs: &SystemJobs, db: &Database, id: i64) -> Option<String> {
    let report = jobs
        .run(JobKind::ServicesCheck, ctx(db, json!({ "instanceId": id })))
        .await
        .unwrap();
    report.items()[0].code.clone()
}

async fn tmdb_server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(path("/3/authentication"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_string(fixture("authentication.json")))
        .mount(&server)
        .await;
    server
}

/// The worker started before the web side made `web.key`: the next job
/// after that finds it and moves tokens still under the worker key too.
#[tokio::test]
async fn a_web_key_that_appears_later_is_found_by_the_next_job() {
    let dir = TempDir::new("late-web-key");
    let file = dir.0.join("web.key");
    let db = Database::open_in_memory().await.unwrap();
    let server = tmdb_server().await;
    let jobs = split_worker(&file);
    let legacy = insert(&db, "tmdb", &server.uri(), &seal(&jobs.credentials, TOKEN)).await;
    jobs.on_lease_acquired(&db).await.unwrap();
    jobs.run(JobKind::Noop, ctx(&db, json!({}))).await.unwrap();
    assert!(jobs.catalog.get().is_none());
    assert!(!file.exists(), "the worker never creates the web key");

    let web = CatalogAccess::new(CatalogTokenKey::load_or_create(&file).unwrap());
    web.publish(&db).await.unwrap();
    let id = insert(&db, "tmdb", &server.uri(), &seal_catalog(&web, TOKEN)).await;

    assert_eq!(check_code(&jobs, &db, id).await, None);
    assert_eq!(jobs.catalog.get().unwrap().recipient(), web.recipient());
    let conn = db.service_connection(legacy).await.unwrap().unwrap();
    assert_eq!(conn.credential.class, SecretClass::CatalogReadToken);
    assert_eq!(conn.credential.recipient, web.recipient());
}

#[tokio::test]
async fn a_web_key_that_never_appears_leaves_catalog_checks_unavailable() {
    let dir = TempDir::new("no-web-key");
    let file = dir.0.join("web.key");
    let db = Database::open_in_memory().await.unwrap();
    let web = CatalogAccess::new(CatalogTokenKey::generate());
    let id = insert(
        &db,
        "tmdb",
        "http://127.0.0.1:9",
        &seal_catalog(&web, TOKEN),
    )
    .await;
    let jobs = split_worker(&file);
    for _ in 0..2 {
        assert_eq!(
            check_code(&jobs, &db, id).await.as_deref(),
            Some("catalog_key_unavailable")
        );
    }
    assert!(!file.exists(), "the worker never creates the web key");
}

/// Half-written, or writable by others: refused, but the worker goes on
/// and takes the key once the file is right.
#[cfg(unix)]
#[tokio::test]
async fn an_unusable_web_key_is_refused_until_it_is_repaired() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("bad-web-key");
    let file = dir.0.join("web.key");
    let mode = |mode| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode));
    let db = Database::open_in_memory().await.unwrap();
    let server = tmdb_server().await;
    let web = CatalogAccess::new(CatalogTokenKey::load_or_create(&file).unwrap());
    let id = insert(&db, "tmdb", &server.uri(), &seal_catalog(&web, TOKEN)).await;
    let whole = std::fs::read(&file).unwrap();

    std::fs::write(&file, &whole[..20]).unwrap();
    let jobs = split_worker(&file);
    let unavailable = Some("catalog_key_unavailable".to_owned());
    assert_eq!(check_code(&jobs, &db, id).await, unavailable);
    std::fs::write(&file, &whole).unwrap();
    mode(0o666).unwrap();
    assert_eq!(check_code(&jobs, &db, id).await, unavailable);
    mode(0o600).unwrap();
    assert_eq!(check_code(&jobs, &db, id).await, None);
}

#[tokio::test]
async fn a_web_key_present_at_the_start_is_used_at_once() {
    let dir = TempDir::new("early-web-key");
    let file = dir.0.join("web.key");
    let web = CatalogTokenKey::load_or_create(&file).unwrap();
    let jobs = split_worker(&file);
    assert_eq!(jobs.catalog.get().unwrap().recipient(), web.recipient());
}

/// Existing TMDB instances (sealed with secret.key) are re-sealed to the
/// web key by the worker; Radarr stays with the worker key; a token the
/// worker key cannot open is marked unreadable.
#[tokio::test]
async fn existing_tmdb_tokens_are_resealed_to_the_web_key() {
    let db = Database::open_in_memory().await.unwrap();
    let server = MockServer::start().await;
    Mock::given(path("/3/authentication"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_string(fixture("authentication.json")))
        .mount(&server)
        .await;
    let jobs = single_process_jobs();
    let legacy = insert(&db, "tmdb", &server.uri(), &seal(&jobs.credentials, TOKEN)).await;
    let radarr = add(&db, &jobs, "radarr", "http://radarr:7878").await;
    let lost = insert(
        &db,
        "tmdb",
        &server.uri(),
        &seal(&CredentialKey::ephemeral(), TOKEN),
    )
    .await;

    // Before the web side published its recipient: nothing changes.
    let report = jobs.credentials.reseal_catalog_tokens(&db).await.unwrap();
    assert_eq!(
        report,
        ResealReport {
            resealed: 0,
            unreadable: 0,
            waiting: 2
        }
    );
    let web = jobs.catalog.get().unwrap();
    web.publish(&db).await.unwrap();
    assert_eq!(
        db.meta_get(CATALOG_RECIPIENT_META_KEY)
            .await
            .unwrap()
            .as_deref(),
        Some(web.recipient())
    );

    jobs.on_lease_acquired(&db).await.unwrap();
    let conn = db.service_connection(legacy).await.unwrap().unwrap();
    assert_eq!(conn.credential.class, SecretClass::CatalogReadToken);
    assert_eq!(conn.credential.recipient, web.recipient());
    let radarr_conn = db.service_connection(radarr).await.unwrap().unwrap();
    assert_eq!(radarr_conn.credential.class, SecretClass::ServiceCredential);
    assert_eq!(
        radarr_conn.credential.recipient,
        jobs.credentials.recipient()
    );
    let lost_service = db.get_service(lost).await.unwrap().unwrap();
    assert_eq!(
        lost_service.last_error.as_deref(),
        Some("credentials_unreadable")
    );
    // The re-sealed token works from the web side.
    web.catalog(&db, legacy)
        .await
        .unwrap()
        .probe()
        .await
        .unwrap();
    // Idempotent: nothing left to do (the lost one stays marked).
    let again = jobs.credentials.reseal_catalog_tokens(&db).await.unwrap();
    assert_eq!(again.resealed, 0);
    // The worker key's own publish never marks catalog tokens.
    jobs.credentials.publish(&db).await.unwrap();
    assert_eq!(
        db.get_service(legacy).await.unwrap().unwrap().last_error,
        None
    );
}
/// A 503 from `MusicBrainz` during `catalog.refresh-lists` (seen live on
/// 2026-11-07): the lane fails as throttled, the client pauses every
/// caller, the remaining lanes are skipped without a request, and lanes
/// cached before stay readable until the next run retries.
#[tokio::test]
async fn refresh_lists_stops_at_a_503_and_keeps_the_cached_lanes() {
    let db = Database::open_in_memory().await.unwrap();
    let mb = MockServer::start().await;
    let lb = MockServer::start().await;
    // Each lane is ranked by one ListenBrainz popularity lookup.
    mount_listenbrainz_lanes(&lb).await;
    Mock::given(path("/ws/2/release-group"))
        .and(wiremock::matchers::query_param_contains(
            "query",
            "tag:\"jazz\"",
        ))
        .respond_with(ResponseTemplate::new(503))
        .with_priority(1)
        .mount(&mb)
        .await;
    Mock::given(path("/ws/2/release-group"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"count":1,"offset":0,"release-groups":[{"id":"b1392450-e666-3926-a536-22c65f834433","title":"OK Computer","primary-type":"Album"}]}"#,
        ))
        .with_priority(2)
        .mount(&mb)
        .await;
    let access = Arc::new(
        CatalogAccess::new(CatalogTokenKey::generate())
            .with_listenbrainz_base(&url::Url::parse(&lb.uri()).unwrap()),
    );
    let jobs = SystemJobs::new(CredentialKey::ephemeral())
        .with_catalog(Arc::clone(&access))
        .with_list_runs_of(Duration::from_mins(1));
    let credential = seal_catalog(&access, "");
    let id = insert(&db, "musicbrainz", &mb.uri(), &credential).await;
    db.add_role(
        &starr_db::categories::NewRole {
            category: starr_core::members::Category::Music,
            kind: starr_core::categories::RoleKind::Catalog,
            service_instance_id: id,
            offered: &[starr_core::adapters::Capability::Metadata],
        },
        Utc::now(),
    )
    .await
    .unwrap();
    db.set_category_enabled(starr_core::members::Category::Music, true, Utc::now())
        .await
        .unwrap();

    let report = jobs
        .run(JobKind::CatalogRefreshLists, ctx(&db, json!({})))
        .await
        .unwrap();
    assert!(
        matches!(
            report.expectation(),
            starr_core::jobs::Expectation::Unmet(_)
        ),
        "{report:?}"
    );
    let outcomes: Vec<(ItemOutcome, Option<&str>)> = report
        .items()
        .iter()
        .map(|i| (i.outcome, i.code.as_deref()))
        .collect();
    // indie, electronic, then jazz (third in the fixed list) answers 503.
    assert_eq!(
        outcomes[..3],
        [
            (ItemOutcome::Succeeded, None),
            (ItemOutcome::Succeeded, None),
            (ItemOutcome::Failed, Some("throttled")),
        ]
    );
    let genres = starr_adapter_musicbrainz::GENRES.len();
    assert!(
        outcomes[3..genres]
            .iter()
            .all(|o| *o == (ItemOutcome::Skipped, Some("throttled")))
    );
    // ListenBrainz is another host: its lanes are refreshed all the same.
    assert_eq!(outcomes[genres..], [(ItemOutcome::Succeeded, None); 3]);
    // Jazz's 503 is retried once, then no request after it.
    assert_eq!(mb.received_requests().await.unwrap().len(), 4);
    let AnyCatalog::MusicBrainz(web) = access.catalog(&db, id).await.unwrap() else {
        panic!("not MusicBrainz");
    };
    assert!(web.cached_genre_lane("indie").await.is_some());
    assert!(web.cached_genre_lane("jazz").await.is_none());
}

/// The `ListenBrainz` answers of `catalog.refresh-lists`: the popularity
/// lookup ranking the genre lanes (only OK Computer has listens) and
/// page 1 of Trending, Popular and Fresh releases.
pub(crate) async fn mount_listenbrainz_lanes(lb: &MockServer) {
    Mock::given(path("/1/popularity/release-group"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"[{"release_group_mbid":"b1392450-e666-3926-a536-22c65f834433","total_listen_count":5,"total_user_count":1}]"#,
        ))
        .mount(lb)
        .await;
    for (route, file) in [
        (
            "/1/stats/sitewide/release-groups",
            "sitewide_release_groups_week.json",
        ),
        ("/1/explore/fresh-releases/", "fresh_releases.json"),
    ] {
        Mock::given(path(route))
            .and(header("user-agent", starr_adapter_kit::USER_AGENT))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(
                    std::fs::read_to_string(format!(
                        "{}/../adapters/musicbrainz/fixtures/listenbrainz/{file}",
                        env!("CARGO_MANIFEST_DIR")
                    ))
                    .unwrap(),
                ),
            )
            .mount(lb)
            .await;
    }
}

/// The Cover Art Archive: every cover in the lane sizes is a JPEG.
async fn mount_covers(caa: &MockServer) {
    Mock::given(wiremock::matchers::path_regex(
        "^/release-group/[0-9a-f-]{36}/front-(250|500)$",
    ))
    .and(header("user-agent", starr_adapter_kit::USER_AGENT))
    .respond_with(
        ResponseTemplate::new(200)
            .insert_header("content-type", "image/jpeg")
            .set_body_bytes(b"JPEG".to_vec()),
    )
    .mount(caa)
    .await;
}

/// Music on with `instance` as its catalog.
pub(crate) async fn music_on(db: &Database, instance: i64) {
    db.add_role(
        &starr_db::categories::NewRole {
            category: starr_core::members::Category::Music,
            kind: starr_core::categories::RoleKind::Catalog,
            service_instance_id: instance,
            offered: &[starr_core::adapters::Capability::Metadata],
        },
        Utc::now(),
    )
    .await
    .unwrap();
    db.set_category_enabled(starr_core::members::Category::Music, true, Utc::now())
        .await
        .unwrap();
}

/// `catalog.refresh-lists` also refreshes page 1 of the `ListenBrainz`
/// lanes and then warms the covers of every lane (genre lanes included)
/// in both card sizes into the image cache, where the proxy reads them;
/// the run reports what it fetched.
#[tokio::test]
async fn refresh_lists_refreshes_the_listenbrainz_lanes_and_warms_lane_covers() {
    let db = Database::open_in_memory().await.unwrap();
    let mb = MockServer::start().await;
    let lb = MockServer::start().await;
    let caa = MockServer::start().await;
    mount_listenbrainz_lanes(&lb).await;
    Mock::given(path("/ws/2/release-group"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"count":1,"offset":0,"release-groups":[{"id":"b1392450-e666-3926-a536-22c65f834433","title":"OK Computer","primary-type":"Album"}]}"#,
        ))
        .mount(&mb)
        .await;
    mount_covers(&caa).await;
    let dir = TempDir::new("refresh-lists-covers");
    let cache = ImageCache::new(dir.0.clone());
    let access = Arc::new(
        CatalogAccess::new(CatalogTokenKey::generate())
            .with_listenbrainz_base(&url::Url::parse(&lb.uri()).unwrap()),
    );
    let jobs = SystemJobs::new(CredentialKey::ephemeral())
        .with_catalog(Arc::clone(&access))
        .with_image_cache(cache.clone(), u64::MAX)
        .with_list_runs_of(Duration::from_mins(1))
        .with_covers(
            starr_adapter_musicbrainz::covers::CoverArchive::with_base(
                url::Url::parse(&caa.uri()).unwrap(),
                100,
            )
            .unwrap(),
        );
    let credential = seal_catalog(&access, "");
    let id = insert(&db, "musicbrainz", &mb.uri(), &credential).await;
    music_on(&db, id).await;

    let report = jobs
        .run(JobKind::CatalogRefreshLists, ctx(&db, json!({})))
        .await
        .unwrap();
    assert!(
        matches!(report.expectation(), starr_core::jobs::Expectation::Met(_)),
        "{report:?}"
    );
    let targets: Vec<&str> = report.items()[starr_adapter_musicbrainz::GENRES.len()..]
        .iter()
        .map(|i| i.target.as_str())
        .collect();
    assert_eq!(
        targets,
        ["list trending", "list fresh_releases", "list popular"]
    );
    // Trending and Popular (one fixture): Monsters, After Hours; Fresh
    // releases (default relevance): The Marvelous Real, Profound Mysteries
    // IV; every genre lane: OK Computer. Each cover once, in 250 and 500.
    let albums = [
        "326b4a29-dff5-4fab-87dc-efc1494001c6",
        "78570bea-2a26-467c-a3db-c52723ceb394",
        "30ac1ded-c254-46ac-a41f-7453dada6ae7",
        "4f1c579a-8a9c-4f96-92ae-befcdf3e0d32",
        "b1392450-e666-3926-a536-22c65f834433",
    ];
    assert_eq!(report.counter("covers_fetched"), Some(10), "{report:?}");
    assert_eq!(report.counter("covers_cached"), Some(0));
    assert_eq!(report.counter("covers_skipped"), Some(0));
    assert_eq!(report.counter("covers_failed"), Some(0));
    assert_eq!(caa.received_requests().await.unwrap().len(), 10);
    for album in albums {
        for size in crate::covers::LANE_SIZES {
            assert!(
                crate::covers::lookup(&cache, size, album)
                    .unwrap()
                    .is_some(),
                "{album} {size}"
            );
        }
    }
    // The web side reads the ListenBrainz lanes without a request.
    let requests = lb.received_requests().await.unwrap().len();
    let AnyCatalog::MusicBrainz(web) = access.catalog(&db, id).await.unwrap() else {
        panic!("not MusicBrainz");
    };
    let relevance = starr_core::catalog::Relevance::music_default();
    for list in [
        starr_core::catalog::ListKind::Trending,
        starr_core::catalog::ListKind::FreshReleases,
        starr_core::catalog::ListKind::Popular,
    ] {
        let page = web
            .list(&starr_core::catalog::ListQuery {
                kind: MediaKind::Album,
                list,
                page: 1,
                language: "en-US",
                relevance: &relevance,
                filter: None,
            })
            .await
            .unwrap();
        assert!(!page.items.is_empty(), "{list:?}");
    }
    assert_eq!(lb.received_requests().await.unwrap().len(), requests);
}

/// A refresh in short runs: music on, one album in every genre lane, and
/// the covers from `caa`.
struct Refresh {
    db: Database,
    mb: MockServer,
    lb: MockServer,
    caa: MockServer,
    access: Arc<CatalogAccess>,
    jobs: SystemJobs,
    service: i64,
    _images: TempDir,
}

const EVERY_GENRE: &str = r#"{"count":1,"offset":0,"release-groups":[{"id":"b1392450-e666-3926-a536-22c65f834433","title":"OK Computer","primary-type":"Album"}]}"#;

impl Refresh {
    async fn new(name: &str, runs: Duration) -> Self {
        let db = Database::open_in_memory().await.unwrap();
        let (mb, lb) = (MockServer::start().await, MockServer::start().await);
        let caa = MockServer::start().await;
        mount_listenbrainz_lanes(&lb).await;
        let images = TempDir::new(name);
        let access = Arc::new(
            CatalogAccess::new(CatalogTokenKey::generate())
                .with_listenbrainz_base(&url::Url::parse(&lb.uri()).unwrap()),
        );
        let archive = starr_adapter_musicbrainz::covers::CoverArchive::with_base(
            url::Url::parse(&caa.uri()).unwrap(),
            100,
        );
        let jobs = SystemJobs::new(CredentialKey::ephemeral())
            .with_catalog(Arc::clone(&access))
            .with_image_cache(ImageCache::new(images.0.clone()), u64::MAX)
            .with_covers(archive.unwrap())
            .with_list_runs_of(runs);
        let credential = seal_catalog(&access, "");
        let service = insert(&db, "musicbrainz", &mb.uri(), &credential).await;
        music_on(&db, service).await;
        Self {
            db,
            mb,
            lb,
            caa,
            access,
            jobs,
            service,
            _images: images,
        }
    }

    async fn genres_answer(&self, answer: ResponseTemplate) {
        Mock::given(path("/ws/2/release-group"))
            .respond_with(answer)
            .mount(&self.mb)
            .await;
    }

    async fn web(&self) -> starr_adapter_musicbrainz::MusicBrainz {
        match self.access.catalog(&self.db, self.service).await.unwrap() {
            AnyCatalog::MusicBrainz(web) => web,
            _ => panic!("not MusicBrainz"),
        }
    }

    async fn run(&self, payload: serde_json::Value) -> Report {
        self.jobs
            .run(JobKind::CatalogRefreshLists, ctx(&self.db, payload))
            .await
            .unwrap()
    }

    /// Every run of one refresh, from `payload` on.
    async fn through(&self, mut payload: serde_json::Value) -> Vec<Report> {
        let mut runs = Vec::new();
        loop {
            let report = self.run(payload).await;
            let next = report.goes_on_with().map(ToOwned::to_owned);
            runs.push(report);
            assert!(runs.len() < 50, "the refresh never ends");
            match next {
                Some(next) => payload = serde_json::from_str(&next).unwrap(),
                None => return runs,
            }
        }
    }

    /// The `ListenBrainz` lanes are in the cache: the payload of a run that
    /// comes to their covers (four albums, eight covers), with `limits`.
    async fn at_the_covers(&self, limits: serde_json::Value) -> serde_json::Value {
        let web = self.web().await;
        let relevance = starr_core::catalog::Relevance::music_default();
        let mut payload = json!({
            "lanes": starr_adapter_musicbrainz::GENRES.len() + 3,
            "refreshed": ["trending", "fresh_releases", "popular"],
        });
        for list in [
            starr_core::catalog::ListKind::Trending,
            starr_core::catalog::ListKind::FreshReleases,
            starr_core::catalog::ListKind::Popular,
        ] {
            web.refresh_list(list, &relevance).await.unwrap();
        }
        for (key, value) in limits.as_object().unwrap() {
            payload[key] = value.clone();
        }
        payload
    }
}

fn sum(runs: &[Report], counter: &str) -> u64 {
    runs.iter().filter_map(|r| r.counter(counter)).sum()
}

/// A refresh in many short runs does what one long run does: every lane and
/// every cover once.
#[tokio::test]
async fn a_refresh_in_short_runs_asks_for_every_lane_and_cover_once() {
    let w = Refresh::new("refresh-short", Duration::from_secs(1)).await;
    w.genres_answer(ResponseTemplate::new(200).set_body_string(EVERY_GENRE))
        .await;
    mount_covers(&w.caa).await;
    let runs = w.through(json!({})).await;
    assert!(runs.len() > 3, "{}", runs.len());
    let genres = starr_adapter_musicbrainz::GENRES.len();
    let lanes: Vec<&str> = runs
        .iter()
        .flat_map(starr_core::jobs::Report::items)
        .map(|i| i.target.as_str())
        .collect();
    assert_eq!(lanes.len(), genres + 3, "{lanes:?}");
    assert_eq!(w.mb.received_requests().await.unwrap().len(), genres);
    assert_eq!(sum(&runs, "covers_fetched"), 10);
    assert_eq!(w.caa.received_requests().await.unwrap().len(), 10);
    // Trending, Fresh releases and Popular, and one ranking per genre lane.
    assert_eq!(w.lb.received_requests().await.unwrap().len(), genres + 3);
}

/// Between two runs members see every lane: the new one where it was
/// refreshed, else the one from before.
#[tokio::test]
async fn a_half_finished_refresh_keeps_the_lanes_it_did_not_come_to() {
    let w = Refresh::new("refresh-half", Duration::ZERO).await;
    let before = EVERY_GENRE.replace("OK Computer", "From before");
    Mock::given(path("/ws/2/release-group"))
        .respond_with(ResponseTemplate::new(200).set_body_string(before))
        .up_to_n_times(2)
        .with_priority(1)
        .mount(&w.mb)
        .await;
    w.genres_answer(ResponseTemplate::new(200).set_body_string(EVERY_GENRE))
        .await;
    let web = w.web().await;
    for genre in ["indie", "punk"] {
        web.refresh_genre_lane(genre).await.unwrap();
    }
    let report = w.run(json!({})).await;
    assert!(report.goes_on_with().is_some(), "{report:?}");
    let title = async |genre| {
        web.cached_genre_lane(genre).await.unwrap().items[0]
            .title
            .clone()
    };
    assert_eq!(title("indie").await, "OK Computer");
    assert_eq!(title("punk").await, "From before");
}

/// `MusicBrainz` asks to slow down: the genre lanes are over for this
/// refresh, the other lanes follow, and the refresh ends.
#[tokio::test]
async fn a_refresh_in_short_runs_ends_while_musicbrainz_is_down() {
    let w = Refresh::new("refresh-down", Duration::from_millis(300)).await;
    w.genres_answer(ResponseTemplate::new(503)).await;
    mount_covers(&w.caa).await;
    let runs = w.through(json!({})).await;
    let outcomes: Vec<ItemOutcome> = runs
        .iter()
        .flat_map(starr_core::jobs::Report::items)
        .map(|i| i.outcome)
        .collect();
    let genres = starr_adapter_musicbrainz::GENRES.len();
    assert_eq!(outcomes.len(), genres + 3);
    assert_eq!(outcomes[0], ItemOutcome::Failed);
    assert!(
        outcomes[1..genres]
            .iter()
            .all(|o| *o == ItemOutcome::Skipped)
    );
    assert!(
        outcomes[genres..]
            .iter()
            .all(|o| *o == ItemOutcome::Succeeded)
    );
    // The one search, tried twice.
    assert_eq!(w.mb.received_requests().await.unwrap().len(), 2);
}

/// Covers that fail count against the allowance of the whole refresh and
/// are not tried again by its next runs.
#[tokio::test]
async fn failing_covers_end_the_refresh_within_its_allowance() {
    let w = Refresh::new("refresh-covers-fail", Duration::from_millis(300)).await;
    Mock::given(wiremock::matchers::any())
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/html")
                .set_body_string("<html>")
                .set_delay(Duration::from_millis(400)),
        )
        .mount(&w.caa)
        .await;
    let all = w.at_the_covers(json!({})).await;
    let runs = w.through(all.clone()).await;
    assert!(runs.len() > 1, "{runs:?}");
    assert_eq!(sum(&runs, "covers_failed"), 8);
    assert_eq!(w.caa.received_requests().await.unwrap().len(), 8);

    let mut few = all;
    few["coversLeft"] = json!(5);
    let runs = w.through(few).await;
    assert_eq!(sum(&runs, "covers_failed"), 5);
    assert_eq!(w.caa.received_requests().await.unwrap().len(), 8 + 5);
}

/// The time for covers is that of the whole refresh, not of each run.
#[tokio::test]
async fn slow_covers_end_the_refresh_when_its_time_is_used_up() {
    let w = Refresh::new("refresh-covers-slow", Duration::from_secs(10)).await;
    Mock::given(wiremock::matchers::any())
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/jpeg")
                .set_body_bytes(b"JPEG".to_vec())
                .set_delay(Duration::from_secs(3)),
        )
        .mount(&w.caa)
        .await;
    let payload = w.at_the_covers(json!({ "coversMsLeft": 2000 })).await;
    let runs = w.through(payload).await;
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(sum(&runs, "covers_fetched"), 4);
    assert_eq!(sum(&runs, "covers_skipped"), 4);
}

/// Runs that get nothing done use up the time as well.
#[tokio::test]
async fn covers_without_progress_end_the_refresh() {
    let w = Refresh::new("refresh-covers-none", Duration::ZERO).await;
    let payload = w.at_the_covers(json!({ "coversMsLeft": 2000 })).await;
    let runs = w.through(payload).await;
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert_eq!(w.caa.received_requests().await.unwrap().len(), 0);
}

/// A lane `ListenBrainz` has nothing for yet is not cached. The runs for the
/// covers do not ask for it again.
#[tokio::test]
async fn an_empty_lane_is_asked_for_once_per_refresh() {
    let w = Refresh::new("refresh-empty", Duration::from_millis(300)).await;
    let statistics = "/1/stats/sitewide/release-groups";
    Mock::given(path(statistics))
        .respond_with(ResponseTemplate::new(204))
        .with_priority(1)
        .mount(&w.lb)
        .await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(404).set_delay(Duration::from_millis(400)))
        .mount(&w.caa)
        .await;
    let lists = json!({ "lanes": starr_adapter_musicbrainz::GENRES.len() });
    let runs = w.through(lists).await;
    // Both sizes of the two fresh releases.
    assert_eq!(sum(&runs, "covers_missing"), 4);
    let asked = w.lb.received_requests().await.unwrap();
    let asked = asked.iter().filter(|r| r.url.path() == statistics);
    // Trending and Popular.
    assert_eq!(asked.count(), 2);
}

/// The iTunes directory opens without a credential, searches in the
/// country the podcasts category set and reads the charts from their own
/// host.
#[tokio::test]
async fn itunes_searches_in_the_podcast_country_and_reads_charts_from_their_host() {
    let db = Database::open_in_memory().await.unwrap();
    let apple = MockServer::start().await;
    let charts = MockServer::start().await;
    Mock::given(path("/search"))
        .and(wiremock::matchers::query_param("country", "de"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(r#"{"resultCount":0,"results":[]}"#),
        )
        .expect(1)
        .mount(&apple)
        .await;
    Mock::given(path("/api/v2/de/podcasts/top/100/podcasts.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"feed":{"results":[]}}"#))
        .expect(1)
        .mount(&charts)
        .await;
    let access = CatalogAccess::new(CatalogTokenKey::generate())
        .with_itunes_charts_base(&url::Url::parse(&charts.uri()).unwrap());
    let credential = seal_catalog(&access, "");
    let id = insert(&db, "itunes", &apple.uri(), &credential).await;
    let role = db
        .add_role(
            &starr_db::categories::NewRole {
                category: starr_core::members::Category::Podcasts,
                kind: starr_core::categories::RoleKind::Catalog,
                service_instance_id: id,
                offered: &[starr_core::adapters::Capability::Metadata],
            },
            Utc::now(),
        )
        .await
        .unwrap();
    db.set_role_settings(role.id, r#"{"country":"DE"}"#, Utc::now())
        .await
        .unwrap();

    let AnyCatalog::Itunes(itunes) = access.catalog(&db, id).await.unwrap() else {
        panic!("not iTunes");
    };
    let found = itunes
        .search(&starr_core::catalog::SearchQuery {
            text: "history",
            kinds: &[MediaKind::Podcast],
            page: 1,
            language: "en-US",
        })
        .await
        .unwrap();
    assert_eq!(found.items.len(), 0);
    let relevance = starr_core::catalog::Relevance {
        country: Some("DE".to_owned()),
        ..starr_core::catalog::Relevance::default()
    };
    let top = itunes
        .list(&starr_core::catalog::ListQuery {
            kind: MediaKind::Podcast,
            list: starr_core::catalog::ListKind::Popular,
            page: 1,
            language: "en-US",
            relevance: &relevance,
            filter: None,
        })
        .await
        .unwrap();
    assert_eq!(top.items.len(), 0);
    apple.verify().await;
    charts.verify().await;
}

/// Deezer opens without a credential and without a response cache: every
/// search asks Deezer, and `catalog_cache` holds nothing of it.
#[tokio::test]
async fn deezer_opens_without_a_cache_and_stores_nothing() {
    let db = Database::open_in_memory().await.unwrap();
    let deezer = MockServer::start().await;
    for kind in ["artist", "album"] {
        Mock::given(path(format!("/search/{kind}")))
            .and(header("user-agent", starr_adapter_kit::USER_AGENT))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"data":[],"total":0}"#))
            .expect(2)
            .mount(&deezer)
            .await;
    }
    let access = CatalogAccess::new(CatalogTokenKey::generate());
    let credential = seal_catalog(&access, "");
    let id = insert(&db, "deezer", &deezer.uri(), &credential).await;
    let catalog = access.catalog(&db, id).await.unwrap();
    assert!(matches!(catalog, AnyCatalog::Deezer(_)));
    for _ in 0..2 {
        let found = catalog
            .search(&starr_core::catalog::SearchQuery {
                text: "radiohead",
                kinds: &[MediaKind::Artist, MediaKind::Album],
                page: 1,
                language: "en-US",
            })
            .await
            .unwrap();
        assert_eq!(found.items.len(), 0);
    }
    let (rows,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM catalog_cache WHERE service_instance_id = ?")
            .bind(id)
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!(rows, 0);
    deezer.verify().await;
}

/// Lookups by MBID where music runs on Deezer alone go through the
/// admin's `MusicBrainz` service (a mirror too, no music role needed).
/// Without one there is no `MusicBrainz` at all: the typed error, and no
/// request leaves Starr.
#[tokio::test]
async fn musicbrainz_lookups_need_a_musicbrainz_service() {
    let db = Database::open_in_memory().await.unwrap();
    let mirror = MockServer::start().await;
    Mock::given(path("/ws/2/artist/a74b1b7f-71a5-4011-9441-d0b5e4122711"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(
                std::fs::read_to_string(format!(
                    "{}/../adapters/musicbrainz/fixtures/ws2/artist_radiohead.json",
                    env!("CARGO_MANIFEST_DIR")
                ))
                .unwrap(),
            ),
        )
        .mount(&mirror)
        .await;
    let access = CatalogAccess::new(CatalogTokenKey::generate());
    let radiohead = CatalogRef {
        kind: MediaKind::Artist,
        id: "a74b1b7f-71a5-4011-9441-d0b5e4122711".to_owned(),
    };
    let err = access.musicbrainz_lookups(&db).await.unwrap_err();
    assert!(matches!(err, CatalogOpenError::NoMusicBrainz), "{err:?}");

    let credential = seal_catalog(&access, "");
    let id = insert(&db, "musicbrainz", &mirror.uri(), &credential).await;
    let service = access.musicbrainz_lookups(&db).await.unwrap();
    assert_eq!(service.instance_id, id);
    service.catalog.artist_alone(&radiohead).await.unwrap();
    assert_eq!(mirror.received_requests().await.unwrap().len(), 1);
}

/// With Deezer as music's priority 1 the lanes still come from music's
/// `MusicBrainz` catalog, with priority 1's relevance; with Deezer alone
/// there are none.
#[tokio::test]
async fn music_lanes_come_from_musicbrainz_whatever_its_priority() {
    use starr_core::categories::RoleKind;
    use starr_core::members::Category;
    let db = Database::open_in_memory().await.unwrap();
    let access = CatalogAccess::new(CatalogTokenKey::generate());
    let credential = seal_catalog(&access, "");
    let deezer = insert(&db, "deezer", "https://api.deezer.com", &credential).await;
    let mb = insert(&db, "musicbrainz", "https://musicbrainz.org", &credential).await;
    let role = |id| starr_db::categories::NewRole {
        category: Category::Music,
        kind: RoleKind::Catalog,
        service_instance_id: id,
        offered: &[starr_core::adapters::Capability::Metadata],
    };
    let first = db.add_role(&role(deezer), Utc::now()).await.unwrap();
    db.set_role_settings(first.id, r#"{"releaseTypes":["single"]}"#, Utc::now())
        .await
        .unwrap();
    db.set_category_enabled(Category::Music, true, Utc::now())
        .await
        .unwrap();
    assert_eq!(
        crate::catalog::music_lanes_catalog(&db).await.unwrap(),
        None
    );
    let second = db.add_role(&role(mb), Utc::now()).await.unwrap();
    assert!(!second.is_default);
    let (instance, relevance) = crate::catalog::music_lanes_catalog(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(instance, mb);
    assert_eq!(
        relevance.release_types,
        vec![starr_core::catalog::ReleaseType::Single]
    );
}
