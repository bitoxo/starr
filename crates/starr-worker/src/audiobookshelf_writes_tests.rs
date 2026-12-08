//! Audiobookshelf account writes end to end in the worker, against the
//! stateful local fake seeded from the recorded 2.38.0 users and libraries
//! (never a real Audiobookshelf): plan, go live, create from a handoff with
//! exactly the libraries of the member's categories, suspension locks out
//! at once, reactivation enables again, an adopted account switches to the
//! Starr password. Admins, root and Starr's own user are never written;
//! undecided members get nothing; without every right of its key user
//! Starr writes nothing at all.
#![allow(clippy::unwrap_used)]

use chrono::Utc;
use secrecy::SecretString;
use starr_adapter_kit::contract::audiobookshelf::{AbsFake, legacy_token};
use starr_core::jobs::{JobKind, Report};
use starr_core::members::{Category, Entitlement, RequestMode};
use starr_core::provisioning::{Action, PasswordUse, Plan};
use starr_db::Database;
use starr_db::account_writes::ConfirmOutcome;
use starr_db::members::NewMember;
use starr_db::service_accounts::{DecisionChange, ServiceAccountRow};
use starr_db::services::{NewServiceInstance, StoredCredential};

use crate::account_writes_tests::ctx;
use crate::secrets::{CredentialKey, seal_password_handoff};
use crate::{JobHandler, SystemJobs};

const KEY: &str = "abs-api-key-of-starr";
const PODCASTS: &str = "fad77f10-d10c-4f7d-8a9d-0de6458601c7";
const BOOKS: &str = "4bc3aa76-d44d-40d2-ade6-eb1d03b91b94";
const KIDS: &str = "62c176ad-8ecf-42c6-a855-1f60dc8feeff";
const MIA_PASSWORD: &str = "Mia hört 🎧 \"laut\" \\ %20";
const EVE_PASSWORD: &str = "Eve's own pass";
const BOB_PASSWORD: &str = "Bob nimmt Starr";

fn recorded(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../adapters/audiobookshelf/fixtures/2.38.0/recorded/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

struct Abs {
    db: Database,
    jobs: SystemJobs,
    fake: AbsFake,
    id: i64,
}

async fn consume(db: &Database, id: i64, category: Category, libraries: &[&str]) {
    let role = db
        .add_role(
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
    db.set_consume_libraries(
        role.id,
        &starr_core::libraries::ConsumeSettings {
            libraries: libraries
                .iter()
                .map(|l| starr_core::libraries::MappedLibrary {
                    id: (*l).to_owned(),
                    grant_id: (*l).to_owned(),
                })
                .collect(),
        },
        Utc::now(),
    )
    .await
    .unwrap();
    db.set_category_enabled(category, true, Utc::now())
        .await
        .unwrap();
}

/// Podcasts map the podcast library, Audiobooks both book libraries.
async fn setup() -> Abs {
    let fake = AbsFake::start(
        &recorded("users.json"),
        &recorded("writes/libraries_accounts.json"),
        KEY,
        "starr",
        &[("Bob", "bob-old-password")],
    )
    .await;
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
                base_url: &fake.server.uri(),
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
    consume(&db, id, Category::Podcasts, &[PODCASTS]).await;
    consume(&db, id, Category::Audiobooks, &[BOOKS, KIDS]).await;
    let abs = Abs { db, jobs, fake, id };
    abs.run(JobKind::AccountsScan).await;
    abs
}

impl Abs {
    async fn run(&self, kind: JobKind) -> Report {
        self.jobs.run(kind, ctx(&self.db)).await.unwrap()
    }

    async fn member(&self, name: &str, categories: &[Category]) -> i64 {
        let email = format!("{name}@example.org");
        let entitlements: Vec<Entitlement> = categories
            .iter()
            .map(|c| Entitlement {
                category: *c,
                enabled: true,
                request_mode: RequestMode::Approval,
            })
            .collect();
        self.db
            .create_member(
                &NewMember {
                    username: name,
                    email: &email,
                    display_name: name,
                    password_hash: Some("$argon2id$dummy"),
                },
                &entitlements,
                Utc::now(),
            )
            .await
            .unwrap()
    }

    async fn create_for(&self, member: i64) {
        self.db
            .initial_service_accounts(member, &[self.id], &[], Utc::now())
            .await
            .unwrap();
    }

    async fn confirm(&self) {
        self.run(JobKind::AccountsReconcile).await;
        let fp = self
            .db
            .account_plan(self.id)
            .await
            .unwrap()
            .unwrap()
            .fingerprint;
        let outcome = self
            .db
            .confirm_account_plan(self.id, &fp, "root", Utc::now())
            .await
            .unwrap();
        assert!(
            matches!(outcome, Some(ConfirmOutcome::Confirmed { .. })),
            "{outcome:?}"
        );
    }

    async fn handoff(&self, member: i64, password: &str) {
        let generation = self
            .db
            .member_password_generation(member)
            .await
            .unwrap()
            .unwrap();
        let sealer =
            starr_secrets::CredentialSealer::parse(self.jobs.credentials.recipient()).unwrap();
        let (recipient, ciphertext) = seal_password_handoff(
            &sealer,
            member,
            generation,
            &SecretString::from(password.to_owned()),
        )
        .unwrap();
        assert!(
            self.db
                .store_password_handoff(member, generation, &recipient, &ciphertext, Utc::now())
                .await
                .unwrap()
        );
    }

    async fn row(&self, member: i64) -> ServiceAccountRow {
        self.db
            .member_service_accounts(member)
            .await
            .unwrap()
            .into_iter()
            .find(|r| r.service_instance_id == self.id)
            .unwrap()
    }

    async fn plan(&self) -> Plan {
        let stored = self.db.account_plan(self.id).await.unwrap().unwrap();
        serde_json::from_str(&stored.plan).unwrap()
    }

    /// The libraries the fake grants the user with this ID, sorted.
    fn libraries(&self, remote_id: &str) -> Vec<String> {
        let user = self.fake.user(remote_id).unwrap();
        assert_eq!(user["permissions"]["accessAllLibraries"], false);
        let mut ids: Vec<String> = user["librariesAccessible"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        ids.sort();
        ids
    }

    /// Everything Starr stored that could hold a secret.
    async fn stored_text(&self) -> String {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT coalesce(details, '') FROM audit_log
             UNION ALL SELECT plan FROM account_plan
             UNION ALL SELECT username || coalesce(libraries, '') FROM remote_account
             UNION ALL SELECT coalesce(last_error_detail, '') FROM service_account
             UNION ALL SELECT coalesce(payload, '') FROM notification
             UNION ALL SELECT coalesce(report, '') FROM run",
        )
        .fetch_all(self.db.pool())
        .await
        .unwrap();
        rows.into_iter()
            .map(|(t,)| t)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn sorted(ids: &[&str]) -> Vec<String> {
    let mut ids: Vec<String> = ids.iter().map(|s| (*s).to_owned()).collect();
    ids.sort();
    ids
}

/// Two members with different categories get one account each with
/// exactly their libraries, created from their handoff; an undecided
/// member gets nothing, not even a planned step.
#[tokio::test]
async fn members_get_exactly_their_libraries_and_log_in_with_the_starr_password() {
    let abs = setup().await;
    let mia = abs
        .member("mia", &[Category::Podcasts, Category::Audiobooks])
        .await;
    let eve = abs.member("eve", &[Category::Podcasts]).await;
    let zoe = abs.member("zoe", &[Category::Podcasts]).await;
    abs.create_for(mia).await;
    abs.create_for(eve).await;
    abs.confirm().await;
    let undecided = abs
        .plan()
        .await
        .entries
        .into_iter()
        .find(|e| e.member_id == zoe);
    assert!(
        undecided.as_ref().is_none_or(|e| e.steps.is_empty()),
        "{undecided:?}"
    );
    abs.run(JobKind::AccountsReconcile).await;
    assert_eq!(
        abs.fake.writes().await,
        vec![],
        "nothing to do without a password"
    );

    abs.handoff(mia, MIA_PASSWORD).await;
    abs.handoff(eve, EVE_PASSWORD).await;
    abs.run(JobKind::AccountsPassword).await;
    let mia_id = abs.row(mia).await.remote_id.unwrap();
    let eve_id = abs.row(eve).await.remote_id.unwrap();
    assert_eq!(abs.libraries(&mia_id), sorted(&[PODCASTS, BOOKS, KIDS]));
    assert_eq!(abs.libraries(&eve_id), sorted(&[PODCASTS]));
    for (id, name, password) in [
        (&mia_id, "mia", MIA_PASSWORD),
        (&eve_id, "eve", EVE_PASSWORD),
    ] {
        let user = abs.fake.user(id).unwrap();
        assert_eq!(user["type"], "user");
        assert_eq!(user["isActive"], true);
        assert!(abs.fake.login_works(name, password));
    }
    assert_eq!(abs.fake.named("zoe"), Vec::<serde_json::Value>::new());
    assert_eq!(abs.row(mia).await.password, Some(PasswordUse::Starr));

    // A second run writes nothing: everything is as wanted.
    let before = abs.fake.writes().await.len();
    abs.run(JobKind::AccountsScan).await;
    abs.run(JobKind::AccountsReconcile).await;
    assert_eq!(abs.fake.writes().await.len(), before);

    // Admins, root and Starr's own user were never written.
    let protected = ["root", "operator", "starr"].map(|n| abs.fake.id_of(n));
    for w in abs.fake.writes().await {
        assert!(protected.iter().all(|p| !w.target.contains(p)), "{w:?}");
    }
    // No password and no token Starr saw is stored.
    let stored = abs.stored_text().await;
    for secret in [MIA_PASSWORD, EVE_PASSWORD, "legacy-token", "eyJ"] {
        assert!(!stored.contains(secret), "{secret:?} stored");
    }
    assert!(!stored.contains(&legacy_token(&mia_id)));
}

/// Suspension sets `isActive: false` (locked out at once), the other member
/// keeps logging in; reactivation enables again without a password.
#[tokio::test]
async fn suspension_locks_out_at_once_and_reactivation_enables_again() {
    let abs = setup().await;
    let mia = abs.member("mia", &[Category::Podcasts]).await;
    let eve = abs.member("eve", &[Category::Podcasts]).await;
    abs.create_for(mia).await;
    abs.create_for(eve).await;
    abs.confirm().await;
    abs.run(JobKind::AccountsReconcile).await;
    abs.handoff(mia, MIA_PASSWORD).await;
    abs.handoff(eve, EVE_PASSWORD).await;
    abs.run(JobKind::AccountsPassword).await;
    let mia_id = abs.row(mia).await.remote_id.unwrap();
    let created = abs.fake.writes().await.len();

    abs.db.suspend_member(mia).await.unwrap();
    abs.run(JobKind::AccountsReconcile).await;
    let writes = abs.fake.writes().await;
    assert_eq!(writes.len(), created + 1, "{writes:?}");
    let last = writes.last().unwrap();
    assert_eq!(
        (last.method.as_str(), last.target.clone(), last.body.clone()),
        (
            "PATCH",
            format!("/api/users/{mia_id}"),
            serde_json::json!({ "isActive": false })
        )
    );
    assert!(!abs.fake.login_works("mia", MIA_PASSWORD));
    assert!(abs.fake.login_works("eve", EVE_PASSWORD));

    abs.db.reactivate_member(mia).await.unwrap();
    abs.run(JobKind::AccountsReconcile).await;
    assert!(abs.fake.login_works("mia", MIA_PASSWORD));
    assert_eq!(abs.fake.writes().await.len(), created + 2);
}

/// An adopted account (it saw every library) gets exactly the member's
/// libraries on going live and the Starr password only from the member's
/// handoff; the other member's account is untouched.
#[tokio::test]
async fn an_adopted_account_is_limited_and_switches_to_the_starr_password() {
    let abs = setup().await;
    let bob = abs.member("bob", &[Category::Audiobooks]).await;
    let _eve = abs.member("eve", &[Category::Podcasts]).await;
    let bob_id = abs.fake.id_of("Bob");
    abs.db
        .decide_service_account(
            bob,
            abs.id,
            DecisionChange::Link { remote_id: &bob_id },
            "root",
            Utc::now(),
        )
        .await
        .unwrap();
    abs.confirm().await;
    abs.run(JobKind::AccountsReconcile).await;
    assert_eq!(abs.libraries(&bob_id), sorted(&[BOOKS, KIDS]));
    // Still the old password until the member chooses.
    assert!(abs.fake.login_works("Bob", "bob-old-password"));
    // The member chooses "use my Starr password here".
    abs.db.request_password_switch(bob, abs.id).await.unwrap();
    abs.run(JobKind::AccountsReconcile).await;
    abs.handoff(bob, BOB_PASSWORD).await;
    abs.run(JobKind::AccountsPassword).await;
    assert!(abs.fake.login_works("bob", BOB_PASSWORD));
    assert!(!abs.fake.login_works("Bob", "bob-old-password"));
    assert_eq!(abs.row(bob).await.password, Some(PasswordUse::Starr));
    // The case variant `bob` and eve are untouched.
    let variant = abs.fake.id_of("bob");
    assert!(
        abs.fake
            .writes()
            .await
            .iter()
            .all(|w| !w.target.ends_with(&variant))
    );
    assert!(abs.fake.named("eve").is_empty(), "eve was never decided");
}

/// Without every right of its key user (here: all tags) the instance's
/// listings may be short: nothing is written, the run names the right.
#[tokio::test]
async fn without_every_key_right_nothing_is_written() {
    let abs = setup().await;
    let mia = abs.member("mia", &[Category::Podcasts]).await;
    let eve = abs.member("eve", &[Category::Podcasts]).await;
    abs.create_for(mia).await;
    abs.create_for(eve).await;
    abs.confirm().await;
    let starr = abs.fake.id_of("starr");
    abs.fake.edit_user(&starr, |u| {
        u["permissions"]["accessAllTags"] = serde_json::json!(false);
    });
    abs.handoff(mia, MIA_PASSWORD).await;
    abs.handoff(eve, EVE_PASSWORD).await;
    let password_run = abs.run(JobKind::AccountsPassword).await;
    abs.db.suspend_member(eve).await.unwrap();
    let reconcile = abs.run(JobKind::AccountsReconcile).await;
    assert_eq!(abs.fake.writes().await, vec![]);
    let reports = format!("{password_run:?} {reconcile:?}");
    assert!(reports.contains("accessAllTags"), "{reports}");
}

/// A planned create meets an account whose name differs only in case: no
/// write, a name-taken conflict (`alice` vs `ALICE`).
#[tokio::test]
async fn a_case_variant_is_never_created_next_to_it() {
    let abs = setup().await;
    let alice = abs.member("alice", &[Category::Podcasts]).await;
    let eve = abs.member("eve", &[Category::Podcasts]).await;
    abs.create_for(alice).await;
    abs.create_for(eve).await;
    abs.confirm().await;
    abs.handoff(alice, MIA_PASSWORD).await;
    abs.run(JobKind::AccountsPassword).await;
    assert_eq!(abs.fake.named("alice"), Vec::<serde_json::Value>::new());
    assert_eq!(abs.fake.named("ALICE").len(), 1);
    assert!(
        abs.fake.writes().await.iter().all(|w| w.method != "POST"),
        "no create"
    );
    let entry = abs
        .plan()
        .await
        .entries
        .into_iter()
        .find(|e| e.member_id == alice)
        .unwrap();
    assert!(
        entry
            .steps
            .iter()
            .all(|s| !matches!(s.action, Action::Create { .. })),
        "{entry:?}"
    );
    // eve had no handoff: nothing created for her either.
    assert_eq!(abs.fake.named("eve"), Vec::<serde_json::Value>::new());
    assert!(abs.row(eve).await.remote_id.is_none());
}
