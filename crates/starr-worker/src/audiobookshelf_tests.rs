//! Audiobookshelf accounts in the worker, reads and plans: against a local
//! replay of the recorded 2.38.0 answers (never a real Audiobookshelf). The
//! scan stores every user with privileged and enabled flags and Starr's own
//! service user; the planner sees a case variant as the name taken. Writes:
//! `audiobookshelf_writes_tests`.
#![allow(clippy::unwrap_used)]

use chrono::Utc;
use secrecy::SecretString;
use serde_json::{Value, json};
use starr_core::jobs::{JobKind, Report};
use starr_core::members::{Category, Entitlement, RequestMode};
use starr_core::provisioning::{Action, Conflict, Plan, State};
use starr_db::Database;
use starr_db::members::NewMember;
use starr_db::service_accounts::DecisionChange;
use starr_db::services::{NewServiceInstance, StoredCredential};
use wiremock::matchers::{header, method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::account_writes_tests::ctx;
use crate::secrets::CredentialKey;
use crate::{JobHandler, SystemJobs};

const KEY: &str = "abs-api-key";
const TOKEN: &str = "eyJhbGciOiJIUzI1NiJ9.legacy-token-of-a-user";

fn fixture(name: &str) -> Value {
    let text = std::fs::read_to_string(format!(
        "{}/../adapters/audiobookshelf/fixtures/2.38.0/recorded/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    serde_json::from_str(&text).unwrap()
}

/// The recorded users, each with a token as the service sends them.
fn users() -> Value {
    let mut users = fixture("users");
    for user in users["users"].as_array_mut().unwrap() {
        user["token"] = json!(TOKEN);
    }
    users
}

fn id_of(users: &Value, name: &str) -> String {
    users["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["username"] == name)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

struct Abs {
    db: Database,
    jobs: SystemJobs,
    server: MockServer,
    id: i64,
}

/// Mount `users` as the answer of `GET /api/users`; `replace` puts it
/// before the recorded one (once per test).
async fn serve_users(server: &MockServer, users: &Value, replace: bool) {
    Mock::given(method("GET"))
        .and(path("/api/users"))
        .and(header("authorization", format!("Bearer {KEY}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(users))
        .with_priority(if replace { 1 } else { 5 })
        .mount(server)
        .await;
}

/// A replay of the recorded answers; every other request (every write
/// among them) is refused, and recorded.
async fn fake_audiobookshelf() -> MockServer {
    let server = MockServer::start().await;
    let bearer = format!("Bearer {KEY}");
    Mock::given(path("/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("status")))
        .mount(&server)
        .await;
    let mut me = fixture("me_starr");
    me["token"] = json!(TOKEN);
    Mock::given(method("GET"))
        .and(path("/api/me"))
        .and(header("authorization", bearer.as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(me))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/libraries"))
        .and(header("authorization", bearer.as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("libraries")))
        .mount(&server)
        .await;
    serve_users(&server, &users(), false).await;
    let all = users();
    for user in all["users"].as_array().unwrap() {
        Mock::given(method("GET"))
            .and(path(format!("/api/users/{}", user["id"].as_str().unwrap())))
            .and(header("authorization", bearer.as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(user))
            .mount(&server)
            .await;
    }
    // Anything else (every write among it) is refused, and recorded.
    Mock::given(path_regex(".*"))
        .respond_with(ResponseTemplate::new(405))
        .with_priority(10)
        .mount(&server)
        .await;
    server
}

async fn setup() -> Abs {
    let server = fake_audiobookshelf().await;
    let db = Database::open_in_memory().await.unwrap();
    let jobs = SystemJobs::new(CredentialKey::ephemeral());
    let sealer = starr_secrets::CredentialSealer::parse(jobs.credentials.recipient()).unwrap();
    let (recipient, ciphertext) = sealer
        .seal(&SecretString::from(KEY.to_owned()))
        .unwrap()
        .into_parts();
    let id = db
        .create_service(
            &NewServiceInstance {
                adapter_type: "audiobookshelf",
                name: "Audiobookshelf",
                base_url: &server.uri(),
                public_url: Some("https://listen.example.org"),
                credential: &StoredCredential {
                    ciphertext,
                    recipient,
                    class: starr_core::adapters::SecretClass::ServiceCredential,
                },
            },
            Utc::now(),
        )
        .await
        .unwrap()
        .id;
    db.add_role(
        &starr_db::categories::NewRole {
            category: Category::Podcasts,
            kind: starr_core::categories::RoleKind::Consume,
            service_instance_id: id,
            offered: &[starr_core::adapters::Capability::Libraries],
        },
        Utc::now(),
    )
    .await
    .unwrap();
    let podcasts = fixture("libraries")["libraries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["mediaType"] == "podcast")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let role = db.list_roles(None).await.unwrap().remove(0);
    db.set_consume_libraries(
        role.id,
        &starr_core::libraries::ConsumeSettings {
            libraries: vec![starr_core::libraries::MappedLibrary {
                id: podcasts.clone(),
                grant_id: podcasts,
            }],
        },
        Utc::now(),
    )
    .await
    .unwrap();
    db.set_category_enabled(Category::Podcasts, true, Utc::now())
        .await
        .unwrap();
    let abs = Abs {
        db,
        jobs,
        server,
        id,
    };
    abs.run(JobKind::AccountsScan).await;
    abs
}

impl Abs {
    async fn run(&self, kind: JobKind) -> Report {
        self.jobs.run(kind, ctx(&self.db)).await.unwrap()
    }

    async fn member(&self, name: &str) -> i64 {
        let email = format!("{name}@example.org");
        self.db
            .create_member(
                &NewMember {
                    username: name,
                    email: &email,
                    display_name: name,
                    password_hash: Some("$argon2id$dummy"),
                },
                &[Entitlement {
                    category: Category::Podcasts,
                    enabled: true,
                    request_mode: RequestMode::Approval,
                }],
                Utc::now(),
            )
            .await
            .unwrap()
    }

    async fn decide(&self, member: i64, change: DecisionChange<'_>) {
        self.db
            .decide_service_account(member, self.id, change, "root", Utc::now())
            .await
            .unwrap();
    }

    async fn plan(&self) -> Plan {
        let stored = self.db.account_plan(self.id).await.unwrap().unwrap();
        serde_json::from_str(&stored.plan).unwrap()
    }

    async fn state(&self, member: i64) -> State {
        self.plan()
            .await
            .entries
            .into_iter()
            .find(|e| e.member_id == member)
            .unwrap()
            .state
    }

    /// Every request but a `GET`.
    async fn writes(&self) -> Vec<String> {
        self.server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|r| r.method.as_str() != "GET")
            .map(|r| format!("{} {}", r.method, r.url.path()))
            .collect()
    }
}

#[tokio::test]
async fn the_scan_stores_every_user_with_its_flags_and_starrs_own() {
    let abs = setup().await;
    let users = users();
    let state = abs.db.account_scan_state(abs.id).await.unwrap().unwrap();
    assert_eq!(state.complete, Some(true));
    assert_eq!(state.error, None);
    assert_eq!(state.service_user, Some(id_of(&users, "starr")));
    let rows = abs.db.remote_accounts(abs.id).await.unwrap();
    let mut seen: Vec<_> = rows
        .iter()
        .map(|r| (r.username.as_str(), r.privileged, r.enabled))
        .collect();
    seen.sort_unstable();
    assert_eq!(
        seen,
        [
            ("ALICE", false, true),
            ("Bob", false, true),
            ("bob", false, true),
            ("carol", false, false),
            ("dave", false, true),
            ("guest-listener", false, true),
            ("operator", true, true),
            ("root", true, true),
            ("starr", true, true),
        ]
    );
    // The library list the admin maps comes with the scan.
    assert_eq!(abs.db.service_libraries(abs.id).await.unwrap().len(), 2);
    assert_eq!(abs.writes().await, Vec::<String>::new());
}

#[tokio::test]
async fn privileged_users_and_starrs_own_are_never_suggested() {
    let abs = setup().await;
    let users = users();
    let root = abs.member("root").await;
    let operator = abs.member("operator").await;
    let starr = abs.member("starr").await;
    let alice = abs.member("alice").await;
    let bob = abs.member("bob").await;
    abs.run(JobKind::AccountsReconcile).await;
    for member in [root, operator, starr] {
        assert_eq!(
            abs.state(member).await,
            State::Undecided { suggestion: None }
        );
    }
    // An ordinary user of the same name ignoring case is suggested (never
    // linked) ...
    assert_eq!(
        abs.state(alice).await,
        State::Undecided {
            suggestion: Some(id_of(&users, "ALICE"))
        }
    );
    // ... unless the name is ambiguous: `Bob` and `bob` both exist.
    assert_eq!(abs.state(bob).await, State::Undecided { suggestion: None });
    // Linking a privileged account is refused.
    let refused = abs
        .db
        .decide_service_account(
            starr,
            abs.id,
            DecisionChange::Link {
                remote_id: &id_of(&users, "starr"),
            },
            "root",
            Utc::now(),
        )
        .await
        .unwrap();
    assert!(
        matches!(
            refused,
            starr_db::service_accounts::DecideOutcome::Refused(
                starr_db::service_accounts::LinkRefusal::Privileged
            )
        ),
        "{refused:?}"
    );
}

/// Two members: `alice` meets `ALICE` (login ignores case in
/// Audiobookshelf), `eve` meets nobody.
#[tokio::test]
async fn a_case_variant_is_the_name_taken_never_a_twin() {
    let abs = setup().await;
    let users = users();
    let alice = abs.member("alice").await;
    let eve = abs.member("eve").await;
    abs.decide(alice, DecisionChange::Create).await;
    abs.decide(eve, DecisionChange::Create).await;
    abs.run(JobKind::AccountsReconcile).await;
    assert_eq!(
        abs.state(alice).await,
        State::Conflict {
            conflict: Conflict::NameTaken {
                remote_id: id_of(&users, "ALICE")
            }
        }
    );
    let plan = abs.plan().await;
    let eve_entry = plan.entries.iter().find(|e| e.member_id == eve).unwrap();
    assert_eq!(eve_entry.state, State::ToCreate);
    assert!(matches!(
        eve_entry.steps.first().map(|s| &s.action),
        Some(Action::Create { .. })
    ));
}

#[tokio::test]
async fn an_incomplete_listing_never_makes_an_account_go() {
    let abs = setup().await;
    let mut odd = users();
    let list = odd["users"].as_array_mut().unwrap();
    // carol is not listed, and one entry has no ID.
    list.retain(|u| u["username"] != "carol");
    list[0].as_object_mut().unwrap().remove("id");
    serve_users(&abs.server, &odd, true).await;
    for _ in 0..3 {
        abs.run(JobKind::AccountsScan).await;
    }
    let state = abs.db.account_scan_state(abs.id).await.unwrap().unwrap();
    assert_eq!(state.complete, Some(false));
    let carol = abs
        .db
        .remote_accounts(abs.id)
        .await
        .unwrap()
        .into_iter()
        .find(|r| r.username == "carol")
        .unwrap();
    assert_eq!((carol.missing_runs, carol.gone_since), (0, None));
}

#[tokio::test]
async fn an_unreadable_reply_fails_the_scan_and_keeps_every_account() {
    let abs = setup().await;
    serve_users(&abs.server, &users()["users"], true).await;
    abs.run(JobKind::AccountsScan).await;
    let state = abs.db.account_scan_state(abs.id).await.unwrap().unwrap();
    assert!(state.error.is_some());
    let rows = abs.db.remote_accounts(abs.id).await.unwrap();
    assert_eq!(rows.len(), 9);
    assert!(
        rows.iter()
            .all(|r| r.missing_runs == 0 && r.gone_since.is_none())
    );
}

#[tokio::test]
async fn source_lists_store_the_podcast_libraries_with_their_folders() {
    let abs = setup().await;
    let source = abs
        .db
        .add_role(
            &starr_db::categories::NewRole {
                category: Category::Podcasts,
                kind: starr_core::categories::RoleKind::Source,
                service_instance_id: abs.id,
                offered: starr_adapter_audiobookshelf::DESCRIPTOR.capabilities,
            },
            Utc::now(),
        )
        .await
        .unwrap();
    // A folder this server does not have (another Audiobookshelf behind a
    // changed address) is cleared; the library stays.
    let library = "314239eb-2921-448c-88cc-6d23fddc5123";
    let chosen = starr_core::categories::SourceSettings {
        library_id: Some(library.to_owned()),
        folder_id: Some("gone".to_owned()),
        ..starr_core::categories::SourceSettings::default()
    };
    abs.db
        .set_source_settings(source.id, &chosen, Utc::now())
        .await
        .unwrap();
    let report = abs
        .jobs
        .run(
            JobKind::SourcesLists,
            crate::JobContext {
                payload: json!({ "instanceId": abs.id }),
                ..ctx(&abs.db)
            },
        )
        .await
        .unwrap();
    assert!(
        matches!(report.expectation(), starr_core::jobs::Expectation::Met(_)),
        "{report:?}"
    );
    assert_eq!(report.counter("libraries"), Some(1), "books are not listed");
    assert_eq!(report.counter("settings_cleared"), Some(1));
    let lists = abs.db.source_lists(abs.id).await.unwrap().unwrap();
    assert_eq!(lists.libraries.len(), 1);
    assert_eq!(lists.libraries[0].id, library);
    assert_eq!(lists.libraries[0].folders[0].path, "/podcasts");
    assert!(lists.quality_profiles.is_empty() && lists.root_folders.is_empty());
    let kept = abs.db.get_role(source.id).await.unwrap().unwrap();
    assert_eq!(
        kept.source_settings().unwrap(),
        starr_core::categories::SourceSettings {
            folder_id: None,
            ..chosen
        }
    );
    assert_eq!(abs.writes().await, Vec::<String>::new());
}
