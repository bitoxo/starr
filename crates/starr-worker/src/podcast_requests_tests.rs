//! Podcast requests end to end in the worker: Audiobookshelf as the source
//! (the stateful local fake seeded from the recorded 2.38.0 answers, never
//! a real Audiobookshelf), the feed from a fake iTunes directory. Two
//! members share one subscription; a retry after a lost answer creates no
//! twin and downloads nothing twice; a podcast already there is available
//! without a write; a stop turns off only what Starr turned on, and a new
//! request turns it back on (never what someone else turned off); a feed
//! Audiobookshelf gave up on reaches the admins.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use chrono::Utc;
use secrecy::SecretString;
use serde_json::{Value, json};
use starr_adapter_kit::contract::audiobookshelf::AbsFake;
use starr_core::adapters::{Capability, SecretClass};
use starr_core::categories::{RoleKind, SourceSettings};
use starr_core::jobs::{JobKind, Report};
use starr_core::members::{Category, Entitlement, RequestMode};
use starr_core::requests::{AcquisitionState, RequestState};
use starr_db::Database;
use starr_db::categories::NewRole;
use starr_db::members::NewMember;
use starr_db::requests::{
    Actor, DecisionTarget, EventTrigger, NewRequest, RequestFollow, SourceTarget, Unit,
};
use starr_db::services::{NewServiceInstance, StoredCredential};
use starr_secrets::CatalogTokenKey;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::account_writes_tests::ctx;
use crate::catalog::CatalogAccess;
use crate::secrets::CredentialKey;
use crate::{JobHandler, SystemJobs};

const KEY: &str = "fake-api-key-of-starr";
const LIBRARY: &str = "c4bd49eb-03f3-4f74-8517-a53933553195";
const FOLDER: &str = "5e359911-5f7f-4b45-be9f-5ff27a35b47c";
/// The recorded podcast's iTunes ID.
const SHOW_ONE: u64 = 1_000_000_101;
/// The oldest recorded subscription of that podcast.
const SHOW_ONE_ID: &str = "ce930f6d-6d76-445f-9354-2743a5d23164";
/// A private feed: its URL carries a secret that must never show.
const FEED: &str = "https://feeds.example.com/private/s3cret-feed-token/show-one.xml";
const ADMIN: Actor<'static> = Actor {
    trigger: EventTrigger::Admin,
    name: "root",
};

fn recorded(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../adapters/audiobookshelf/fixtures/2.38.0/recorded/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

struct World {
    db: Database,
    jobs: SystemJobs,
    abs: AbsFake,
    apple: MockServer,
    abs_id: i64,
    podcast: i64,
}

async fn member(db: &Database, name: &str) -> i64 {
    db.create_member(
        &NewMember {
            username: name,
            email: &format!("{name}@example.org"),
            display_name: name,
            password_hash: None,
        },
        &[Entitlement {
            category: Category::Podcasts,
            enabled: true,
            request_mode: RequestMode::Auto,
        }],
        Utc::now(),
    )
    .await
    .unwrap()
}

/// Apple's directory with one lookup: Placeholder Show One and its feed.
async fn apple() -> MockServer {
    let apple = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/lookup"))
        .and(query_param("id", SHOW_ONE.to_string()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "resultCount": 1,
            "results": [{
                "kind": "podcast", "collectionId": SHOW_ONE,
                "collectionName": "Placeholder Show One", "artistName": "Placeholder Host",
                "feedUrl": FEED,
                "artworkUrl600": "https://is1-ssl.mzstatic.com/image/thumb/Podcasts1/v4/aa/mza_1.jpg/600x600bb.jpg",
            }],
        })))
        .mount(&apple)
        .await;
    apple
}

/// The directory as the Podcasts catalog, Audiobookshelf as its source.
async fn podcast_roles(db: &Database, itunes: i64, abs_id: i64) {
    db.add_role(
        &NewRole {
            category: Category::Podcasts,
            kind: RoleKind::Catalog,
            service_instance_id: itunes,
            offered: &[Capability::Metadata],
        },
        Utc::now(),
    )
    .await
    .unwrap();
    let source = db
        .add_role(
            &NewRole {
                category: Category::Podcasts,
                kind: RoleKind::Source,
                service_instance_id: abs_id,
                offered: &[Capability::Requests],
            },
            Utc::now(),
        )
        .await
        .unwrap();
    db.set_source_settings(
        source.id,
        &SourceSettings {
            library_id: Some(LIBRARY.to_owned()),
            folder_id: Some(FOLDER.to_owned()),
            ..SourceSettings::default()
        },
        Utc::now(),
    )
    .await
    .unwrap();
}

async fn world() -> World {
    let abs = AbsFake::start(
        &recorded("users.json"),
        &recorded("podcasts/libraries_source.json"),
        KEY,
        "starr",
        &[],
    )
    .await;
    let feed: Value = serde_json::from_str(&recorded("podcasts/podcast_feed.json")).unwrap();
    abs.serve_feed(FEED, feed["podcast"].clone());
    let apple = apple().await;

    let db = Database::open_in_memory().await.unwrap();
    let access = Arc::new(CatalogAccess::new(CatalogTokenKey::generate()));
    let jobs = SystemJobs::new(CredentialKey::ephemeral()).with_catalog(Arc::clone(&access));
    let sealer = starr_secrets::CredentialSealer::parse(jobs.credentials.recipient()).unwrap();
    let (recipient, ciphertext) = sealer
        .seal(&SecretString::from(KEY.to_owned()))
        .unwrap()
        .into_parts();
    let abs_id = db
        .create_service(
            &NewServiceInstance {
                adapter_type: "audiobookshelf",
                name: "Audiobookshelf",
                base_url: &abs.server.uri(),
                public_url: None,
                credential: &StoredCredential {
                    ciphertext,
                    recipient,
                    class: SecretClass::ServiceCredential,
                },
            },
            Utc::now(),
        )
        .await
        .unwrap()
        .id;
    let (recipient, ciphertext) = access
        .sealer()
        .seal(&SecretString::from(String::new()))
        .unwrap()
        .into_parts();
    let itunes = db
        .create_service(
            &NewServiceInstance {
                adapter_type: "itunes",
                name: "iTunes",
                base_url: &apple.uri(),
                public_url: None,
                credential: &StoredCredential {
                    ciphertext,
                    recipient,
                    class: SecretClass::CatalogReadToken,
                },
            },
            Utc::now(),
        )
        .await
        .unwrap()
        .id;
    podcast_roles(&db, itunes, abs_id).await;
    let now = Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
    let (podcast,): (i64,) = sqlx::query_as(
        "INSERT INTO catalog_item (kind, title, created_at, updated_at)
         VALUES ('podcast', 'Placeholder Show One', ?1, ?1) RETURNING id",
    )
    .bind(&now)
    .fetch_one(db.pool())
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO catalog_key (catalog_item_id, scheme, value)
         VALUES (?1, 'itunes_podcast', ?2), (?1, 'podcast_feed', ?3)",
    )
    .bind(podcast)
    .bind(SHOW_ONE.to_string())
    .bind(starr_adapter_kit::feed_hash(FEED).unwrap())
    .execute(db.pool())
    .await
    .unwrap();
    World {
        db,
        jobs,
        abs,
        apple,
        abs_id,
        podcast,
    }
}

impl World {
    async fn run(&self, kind: JobKind) -> Report {
        self.jobs.run(kind, ctx(&self.db)).await.unwrap()
    }

    async fn request(&self, member: i64) -> i64 {
        self.try_request(member).await.unwrap()
    }

    async fn try_request(&self, member: i64) -> Result<i64, starr_db::DbError> {
        let source = self.db.source_target(Category::Podcasts).await.unwrap();
        assert_eq!(
            source,
            Some(SourceTarget {
                category: Category::Podcasts,
                service_instance_id: self.abs_id,
                quality_profile_id: 0,
                root_folder_path: format!("{LIBRARY}/{FOLDER}"),
                minimum_availability: None,
                metadata_profile_id: None,
            })
        );
        self.db
            .create_request(
                &NewRequest {
                    member_id: member,
                    catalog_item_id: self.podcast,
                    follow: RequestFollow::No,
                    units: &[Unit {
                        catalog_item_id: self.podcast,
                        season_number: None,
                    }],
                    mode: RequestMode::Auto,
                    source: &source.unwrap(),
                },
                Actor {
                    trigger: EventTrigger::Member,
                    name: "member",
                },
                Utc::now(),
            )
            .await
            .map(|created| created.request_id)
    }

    async fn acquisition(&self) -> starr_db::requests::AcquisitionRecord {
        let mut all = self.db.list_acquisitions(None, None).await.unwrap();
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }

    async fn state(&self, request: i64) -> RequestState {
        self.db.get_request(request).await.unwrap().unwrap().state
    }

    async fn writes(&self) -> Vec<String> {
        self.abs
            .writes()
            .await
            .iter()
            .map(|w| format!("{} {}", w.method, w.target))
            .collect()
    }

    async fn apple_calls(&self) -> usize {
        self.apple.received_requests().await.unwrap().len()
    }

    async fn revoke(&self, request: i64, member: i64) {
        self.db
            .revoke_requests(
                &[DecisionTarget {
                    request_id: request,
                    member_id: member,
                }],
                "not wanted",
                ADMIN,
                Utc::now(),
            )
            .await
            .unwrap();
    }

    /// Make every follow-up check of an available acquisition due now.
    async fn rewind_checks(&self) {
        sqlx::query("UPDATE acquisition SET synced_at = '2000-01-01T00:00:00.000Z'")
            .execute(self.db.pool())
            .await
            .unwrap();
    }

    async fn notifications(&self, kind: &str) -> Vec<(Option<i64>, String)> {
        sqlx::query_as("SELECT member_id, payload FROM notification WHERE kind = ? ORDER BY id")
            .bind(kind)
            .fetch_all(self.db.pool())
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn two_members_share_one_subscription_that_becomes_ready_to_listen() {
    let w = world().await;
    let mia = member(&w.db, "mia").await;
    let noah = member(&w.db, "noah").await;
    let first = w.request(mia).await;
    let second = w.request(noah).await;
    assert_eq!(w.acquisition().await.requests, 2);

    let report = w.run(JobKind::RequestsSubmit).await;
    assert_eq!(report.failed(), 0, "{report:?}");
    let created = w.abs.items();
    assert_eq!(created.len(), 1);
    let id = created[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        w.writes().await,
        [
            "POST /api/podcasts".to_owned(),
            "POST /api/podcasts/feed".to_owned(),
            format!("POST /api/podcasts/{id}/download-episodes"),
        ]
    );
    assert_eq!(created[0]["folderId"], FOLDER);
    assert_eq!(created[0]["media"]["metadata"]["itunesId"], "1000000101");
    let acquisition = w.acquisition().await;
    assert_eq!(acquisition.state, AcquisitionState::Submitted);
    assert_eq!(w.state(first).await, RequestState::Submitted);
    assert_eq!(w.state(second).await, RequestState::Submitted);
    // Nothing anywhere names the feed.
    let shown = format!("{report:?}{acquisition:?}");
    assert!(!shown.contains("s3cret"), "{shown}");

    // Downloading: one entry in Audiobookshelf's queue, no import stage.
    w.run(JobKind::AcquisitionsSync).await;
    let acquisition = w.acquisition().await;
    assert_eq!(acquisition.state, AcquisitionState::Downloading);
    assert_eq!(acquisition.stage, None);
    // The episode is there: ready to listen, both members told.
    w.abs.finish_downloads();
    w.run(JobKind::AcquisitionsSync).await;
    assert_eq!(w.acquisition().await.state, AcquisitionState::Available);
    assert_eq!(w.state(first).await, RequestState::Available);
    let told = w.notifications("request_available").await;
    let members: Vec<Option<i64>> = told.iter().map(|(m, _)| *m).collect();
    assert_eq!(members, [Some(mia), Some(noah)]);

    // Running again writes nothing more.
    w.run(JobKind::RequestsSubmit).await;
    w.run(JobKind::AcquisitionsSync).await;
    assert_eq!(w.writes().await.len(), 3);
    assert_eq!(
        w.abs.items()[0]["media"]["episodes"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn a_retry_after_a_lost_answer_neither_subscribes_nor_downloads_twice() {
    let w = world().await;
    let mia = member(&w.db, "mia").await;
    w.request(mia).await;
    w.abs.lose_podcast_answer();
    let report = w.run(JobKind::RequestsSubmit).await;
    assert_eq!(report.failed(), 1, "{report:?}");
    assert_eq!(w.abs.items().len(), 1, "created, the answer lost");
    assert_eq!(w.abs.downloads(), [] as [Value; 0]);
    let acquisition = w.acquisition().await;
    assert_eq!(acquisition.state, AcquisitionState::Pending);
    assert!(acquisition.next_attempt_at.is_some(), "retried later");

    sqlx::query("UPDATE acquisition SET next_attempt_at = NULL")
        .execute(w.db.pool())
        .await
        .unwrap();
    let report = w.run(JobKind::RequestsSubmit).await;
    assert_eq!(report.failed(), 0, "{report:?}");
    assert_eq!(w.abs.items().len(), 1, "no twin");
    assert_eq!(w.abs.downloads().len(), 1, "the newest episode, once");
    assert_eq!(w.acquisition().await.state, AcquisitionState::Submitted);
    // Known gap: found on the retry, the podcast counts as one Starr did
    // not subscribe (as for every source after a lost answer), so a later
    // stop leaves its auto-download on.
    let (added, monitored): (bool, bool) =
        sqlx::query_as("SELECT starr_added, starr_monitored FROM acquisition")
            .fetch_one(w.db.pool())
            .await
            .unwrap();
    assert!(!added && !monitored);
}

#[tokio::test]
async fn a_podcast_already_there_is_available_without_a_write() {
    let w = world().await;
    w.abs
        .seed_items(&recorded("podcasts/items_with_episodes.json"));
    let mia = member(&w.db, "mia").await;
    let request = w.request(mia).await;
    let report = w.run(JobKind::RequestsSubmit).await;
    assert_eq!(report.failed(), 0, "{report:?}");
    assert_eq!(w.writes().await, Vec::<String>::new());
    assert_eq!(w.apple_calls().await, 0, "no feed needed");
    assert_eq!(w.acquisition().await.state, AcquisitionState::Available);
    assert_eq!(w.state(request).await, RequestState::Available);

    // Starr changed nothing: removing the request sends nothing either.
    w.revoke(request, mia).await;
    w.run(JobKind::RequestsSubmit).await;
    assert_eq!(w.writes().await, Vec::<String>::new());
}

#[tokio::test]
async fn auto_download_starr_turned_on_is_turned_off_again_and_nothing_deleted() {
    let w = world().await;
    w.abs
        .seed_items(&recorded("podcasts/items_with_episodes.json"));
    w.abs.edit_item(SHOW_ONE_ID, |i| {
        i["media"]["autoDownloadEpisodes"] = Value::Bool(false);
    });
    let mia = member(&w.db, "mia").await;
    let request = w.request(mia).await;
    w.run(JobKind::RequestsSubmit).await;
    let patch = format!("PATCH /api/items/{SHOW_ONE_ID}/media");
    assert_eq!(w.writes().await, std::slice::from_ref(&patch));
    assert_eq!(
        w.abs.item(SHOW_ONE_ID)["media"]["autoDownloadEpisodes"],
        true
    );
    w.run(JobKind::AcquisitionsSync).await;
    assert_eq!(w.acquisition().await.state, AcquisitionState::Available);

    w.revoke(request, mia).await;
    let report = w.run(JobKind::RequestsSubmit).await;
    assert_eq!(report.failed(), 0, "{report:?}");
    assert_eq!(w.writes().await, [patch.clone(), patch]);
    let item = w.abs.item(SHOW_ONE_ID);
    assert_eq!(item["media"]["autoDownloadEpisodes"], false);
    assert!(
        item["media"]["numEpisodes"].as_u64().unwrap() > 0,
        "nothing deleted"
    );
}

/// Starr's own flags on the podcast's acquisition.
async fn starr_flags(db: &Database) -> (bool, bool) {
    sqlx::query_as("SELECT starr_added, starr_monitored FROM acquisition")
        .fetch_one(db.pool())
        .await
        .unwrap()
}

#[tokio::test]
async fn a_new_request_turns_back_on_the_auto_download_starr_turned_off() {
    let w = world().await;
    w.abs
        .seed_items(&recorded("podcasts/items_with_episodes.json"));
    w.abs.edit_item(SHOW_ONE_ID, |i| {
        i["media"]["autoDownloadEpisodes"] = Value::Bool(false);
    });
    let items = w.abs.items().len();
    let mia = member(&w.db, "mia").await;
    let noah = member(&w.db, "noah").await;
    let first = w.request(mia).await;
    w.run(JobKind::RequestsSubmit).await;
    w.run(JobKind::AcquisitionsSync).await;
    w.revoke(first, mia).await;
    w.run(JobKind::RequestsSubmit).await;
    let patch = format!("PATCH /api/items/{SHOW_ONE_ID}/media");
    assert_eq!(w.writes().await, [patch.clone(), patch.clone()]);
    assert_eq!(
        w.abs.item(SHOW_ONE_ID)["media"]["autoDownloadEpisodes"],
        false
    );

    // Noah asks for it again: a request like any other, and its submit
    // turns the auto-download back on with one write, remembered as
    // Starr's.
    let second = w.try_request(noah).await.expect("requestable again");
    let report = w.run(JobKind::RequestsSubmit).await;
    assert_eq!(report.failed(), 0, "{report:?}");
    assert_eq!(w.writes().await.len(), 3, "{:?}", w.writes().await);
    assert_eq!(
        w.abs.item(SHOW_ONE_ID)["media"]["autoDownloadEpisodes"],
        true
    );
    assert_eq!(starr_flags(&w.db).await, (false, true));
    assert_eq!(w.acquisition().await.stopped_at, None);
    w.run(JobKind::AcquisitionsSync).await;
    assert_eq!(w.acquisition().await.state, AcquisitionState::Available);
    assert_eq!(w.state(second).await, RequestState::Available);
    assert_eq!(w.abs.items().len(), items, "no new subscription");

    // So its stop turns it off again.
    w.revoke(second, noah).await;
    w.run(JobKind::RequestsSubmit).await;
    assert_eq!(w.writes().await.len(), 4);
    assert_eq!(
        w.abs.item(SHOW_ONE_ID)["media"]["autoDownloadEpisodes"],
        false
    );
}

#[tokio::test]
async fn auto_download_someone_else_turned_off_stays_off() {
    let w = world().await;
    w.abs
        .seed_items(&recorded("podcasts/items_with_episodes.json"));
    let mia = member(&w.db, "mia").await;
    let noah = member(&w.db, "noah").await;
    let first = w.request(mia).await;
    w.run(JobKind::RequestsSubmit).await;
    w.revoke(first, mia).await;
    w.run(JobKind::RequestsSubmit).await;
    // An admin turns it off in Audiobookshelf: their choice, not Starr's.
    w.abs.edit_item(SHOW_ONE_ID, |i| {
        i["media"]["autoDownloadEpisodes"] = Value::Bool(false);
    });
    assert!(matches!(
        w.try_request(noah).await,
        Err(starr_db::DbError::AlreadyAvailable)
    ));
    w.run(JobKind::RequestsSubmit).await;
    assert_eq!(w.writes().await, Vec::<String>::new());
}

#[tokio::test]
async fn auto_download_turned_off_after_starr_turned_it_on_stays_off() {
    let w = world().await;
    w.abs
        .seed_items(&recorded("podcasts/items_with_episodes.json"));
    w.abs.edit_item(SHOW_ONE_ID, |i| {
        i["media"]["autoDownloadEpisodes"] = Value::Bool(false);
    });
    let mia = member(&w.db, "mia").await;
    let noah = member(&w.db, "noah").await;
    let first = w.request(mia).await;
    w.run(JobKind::RequestsSubmit).await;
    w.run(JobKind::AcquisitionsSync).await;
    assert_eq!(w.acquisition().await.state, AcquisitionState::Available);
    // An admin turns it off again in Audiobookshelf before the stop.
    w.abs.edit_item(SHOW_ONE_ID, |i| {
        i["media"]["autoDownloadEpisodes"] = Value::Bool(false);
    });
    w.revoke(first, mia).await;
    w.run(JobKind::RequestsSubmit).await;
    assert_eq!(w.writes().await.len(), 1, "the stop had nothing to write");
    assert!(matches!(
        w.try_request(noah).await,
        Err(starr_db::DbError::AlreadyAvailable)
    ));
    w.run(JobKind::RequestsSubmit).await;
    assert_eq!(w.writes().await.len(), 1);
}

#[tokio::test]
async fn it_stays_where_it_was_subscribed_when_the_source_changes() {
    let w = world().await;
    w.abs
        .seed_items(&recorded("podcasts/items_with_episodes.json"));
    w.abs.edit_item(SHOW_ONE_ID, |i| {
        i["media"]["autoDownloadEpisodes"] = Value::Bool(false);
    });
    let mia = member(&w.db, "mia").await;
    let request = w.request(mia).await;
    w.run(JobKind::RequestsSubmit).await;
    // The admin picks another library, then gives up Audiobookshelf as
    // the podcasts source altogether.
    sqlx::query(
        "UPDATE service_role SET source_library_id = 'another-library'
         WHERE category = 'podcasts' AND kind = 'source'",
    )
    .execute(w.db.pool())
    .await
    .unwrap();
    let report = w.run(JobKind::AcquisitionsSync).await;
    assert_eq!(report.failed(), 0, "{report:?}");
    assert_eq!(w.acquisition().await.state, AcquisitionState::Available);
    sqlx::query("DELETE FROM service_role WHERE category = 'podcasts' AND kind = 'source'")
        .execute(w.db.pool())
        .await
        .unwrap();
    // What Starr turned on is still turned off again.
    w.revoke(request, mia).await;
    let report = w.run(JobKind::RequestsSubmit).await;
    assert_eq!(report.failed(), 0, "{report:?}");
    assert_eq!(
        w.abs.item(SHOW_ONE_ID)["media"]["autoDownloadEpisodes"],
        false
    );
}

#[tokio::test]
async fn a_feed_audiobookshelf_gave_up_on_reaches_the_admins_once() {
    let w = world().await;
    w.abs
        .seed_items(&recorded("podcasts/items_with_episodes.json"));
    let mia = member(&w.db, "mia").await;
    w.request(mia).await;
    w.run(JobKind::RequestsSubmit).await;
    assert_eq!(w.acquisition().await.state, AcquisitionState::Available);
    // Audiobookshelf turns auto-download off after failed feed checks.
    w.abs.edit_item(SHOW_ONE_ID, |i| {
        i["media"]["autoDownloadEpisodes"] = Value::Bool(false);
    });
    for _ in 0..2 {
        w.rewind_checks().await;
        w.run(JobKind::AcquisitionsSync).await;
    }
    let told = w.notifications("acquisition_failed").await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].0, None, "for the admins");
    assert!(told[0].1.contains("auto-download"), "{}", told[0].1);
    // Mia keeps what is there.
    assert_eq!(w.acquisition().await.state, AcquisitionState::Available);
    assert_eq!(w.writes().await, Vec::<String>::new());
}

#[tokio::test]
async fn auto_download_off_before_the_first_episode_fails_for_the_admins() {
    let w = world().await;
    let mia = member(&w.db, "mia").await;
    let request = w.request(mia).await;
    w.run(JobKind::RequestsSubmit).await;
    // The download never lands and Audiobookshelf gives up on the feed.
    let id = w.abs.items()[0]["id"].as_str().unwrap().to_owned();
    w.abs.edit_item(&id, |i| {
        i["media"]["autoDownloadEpisodes"] = Value::Bool(false);
    });
    sqlx::query("DELETE FROM notification")
        .execute(w.db.pool())
        .await
        .unwrap();
    w.abs.finish_downloads();
    w.abs.edit_item(&id, |i| {
        i["media"]["episodes"] = json!([]);
        i["media"]["numEpisodes"] = json!(0);
    });
    w.run(JobKind::AcquisitionsSync).await;
    let acquisition = w.acquisition().await;
    assert_eq!(acquisition.state, AcquisitionState::Failed);
    assert_eq!(acquisition.error_code.as_deref(), Some("feed_failing"));
    assert_eq!(w.state(request).await, RequestState::Failed);
    assert_eq!(w.notifications("acquisition_failed").await.len(), 1);
}

/// Auto-download is off, and the first episode is stored while Starr looks:
/// it is there, so the feed did not fail.
#[tokio::test]
async fn an_episode_stored_while_starr_looks_does_not_fail_the_request() {
    let w = world().await;
    let mia = member(&w.db, "mia").await;
    let request = w.request(mia).await;
    w.run(JobKind::RequestsSubmit).await;
    let id = w.abs.items()[0]["id"].as_str().unwrap().to_owned();
    w.abs.edit_item(&id, |i| {
        i["media"]["autoDownloadEpisodes"] = Value::Bool(false);
    });
    w.abs.finish_downloads_after_next_read();
    w.run(JobKind::AcquisitionsSync).await;
    assert!(w.abs.downloads().is_empty(), "stored meanwhile");
    let acquisition = w.acquisition().await;
    assert_eq!(acquisition.error_code, None);
    assert_eq!(acquisition.state, AcquisitionState::Available);
    assert_eq!(w.state(request).await, RequestState::Available);
    assert_eq!(w.notifications("acquisition_failed").await, vec![]);
}

#[tokio::test]
async fn paused_writes_hold_the_podcast_until_resumed() {
    let w = world().await;
    let mia = member(&w.db, "mia").await;
    w.request(mia).await;
    w.db.set_writes_paused(w.abs_id, Some("root"), Utc::now())
        .await
        .unwrap();
    let report = w.run(JobKind::RequestsSubmit).await;
    assert_eq!(report.failed(), 0, "{report:?}");
    assert_eq!(w.writes().await, Vec::<String>::new());
    assert!(w.acquisition().await.held);
    w.db.set_writes_paused(w.abs_id, None, Utc::now())
        .await
        .unwrap();
    w.run(JobKind::RequestsSubmit).await;
    assert_eq!(w.writes().await.len(), 3);
}
