//! Audiobookshelf's account writes against the stateful local fake
//! (`starr_adapter_kit::contract::audiobookshelf`, never a real
//! Audiobookshelf), seeded from the users and libraries recorded from a
//! disposable Audiobookshelf 2.38.0 container (`fixtures/2.38.0/recorded/`,
//! README there). Every trap verified there is a case here: `isActive`
//! defaults to false, an empty password is ignored, `librariesAccessible`
//! outside `permissions` is ignored, unknown library IDs are accepted,
//! case variants and concurrent twins are created, admins and root are
//! never written, nobody deletes themselves, `isLocked` is no lock.
#![allow(clippy::unwrap_used)]

use secrecy::SecretString;
use serde_json::{Value, json};
use starr_adapter_audiobookshelf::{AUTH, Audiobookshelf, DESCRIPTOR};
use starr_adapter_kit::contract::audiobookshelf::{AbsFake, legacy_token};
use starr_adapter_kit::contract::media_server::Write;
use starr_core::accounts::{
    Accounts, CreateOutcome, DisableMode, LibraryGrant, NewAccount, NonEmpty,
};
use starr_core::adapters::AdapterError;

const RECORDED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/2.38.0/recorded");
const KEY: &str = "fake-api-key-of-starr";
/// The test password set's spirit (`capabilities.md` cross-service 5).
const PASSWORD: &str = " pässwört \"q\" \\ %20 🎧 ";
const PODCASTS: &str = "fad77f10-d10c-4f7d-8a9d-0de6458601c7";
const BOOKS: &str = "4bc3aa76-d44d-40d2-ade6-eb1d03b91b94";
const KIDS: &str = "62c176ad-8ecf-42c6-a855-1f60dc8feeff";

fn read(name: &str) -> String {
    std::fs::read_to_string(format!("{RECORDED}/{name}")).unwrap()
}

async fn fake() -> (AbsFake, Audiobookshelf) {
    let fake = AbsFake::start(
        &read("users.json"),
        &read("writes/libraries_accounts.json"),
        KEY,
        "starr",
        &[("Bob", "bob-old-password"), ("carol", "carol-old-password")],
    )
    .await;
    let abs = Audiobookshelf::new(fake.client(&DESCRIPTOR, AUTH));
    (fake, abs)
}

fn libs(ids: &[&str]) -> NonEmpty<String> {
    NonEmpty::new(ids.iter().map(|s| (*s).to_owned()).collect()).unwrap()
}

fn patch(id: &str, body: Value) -> Write {
    Write {
        method: "PATCH".to_owned(),
        target: format!("/api/users/{id}"),
        body,
    }
}

fn secret(text: &str) -> SecretString {
    SecretString::from(text.to_owned())
}

#[tokio::test]
async fn create_makes_an_inactive_user_with_exactly_its_libraries_then_activates_it() {
    let (fake, abs) = fake().await;
    let password = secret(PASSWORD);
    let outcome = abs
        .create_account(&NewAccount {
            username: "mia",
            password: &password,
            libraries: &libs(&[PODCASTS, BOOKS]),
        })
        .await
        .unwrap();
    let CreateOutcome::Created(account) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(account.username, "mia");
    assert!(account.enabled && !account.privileged && !account.locked_by_service);
    assert_eq!(
        account.libraries,
        LibraryGrant::Only(vec![PODCASTS.to_owned(), BOOKS.to_owned()])
    );
    let writes = fake.writes().await;
    assert_eq!(
        writes,
        vec![
            Write {
                method: "POST".to_owned(),
                target: "/api/users".to_owned(),
                body: json!({
                    "username": "mia",
                    "password": PASSWORD,
                    "type": "user",
                    "isActive": false,
                    "permissions": {
                        "accessAllLibraries": false,
                        "librariesAccessible": [PODCASTS, BOOKS],
                    },
                }),
            },
            patch(&account.remote_id, json!({ "isActive": true })),
        ]
    );
    let stored = fake.user(&account.remote_id).unwrap();
    assert_eq!(stored["type"], "user");
    assert_eq!(stored["permissions"]["accessAllLibraries"], false);
    // Audiobookshelf's default for a new user stays: Starr owns no more.
    assert_eq!(stored["permissions"]["accessExplicitContent"], false);
    // The member logs in with the Starr password (any case, like ABS).
    assert!(fake.login_works("mia", PASSWORD));
    assert!(fake.login_works("MIA", PASSWORD));
}

#[tokio::test]
async fn a_case_variant_blocks_the_create_and_nothing_is_written() {
    let (fake, abs) = fake().await;
    let password = secret(PASSWORD);
    // `ALICE` exists; Audiobookshelf would create `alice` next to it.
    let outcome = abs
        .create_account(&NewAccount {
            username: "alice",
            password: &password,
            libraries: &libs(&[PODCASTS]),
        })
        .await
        .unwrap();
    assert_eq!(
        outcome,
        CreateOutcome::NameTaken {
            remote_id: fake.id_of("ALICE")
        }
    );
    // Two case variants: the oldest one is named.
    let outcome = abs
        .create_account(&NewAccount {
            username: "bob",
            password: &password,
            libraries: &libs(&[PODCASTS]),
        })
        .await
        .unwrap();
    assert_eq!(
        outcome,
        CreateOutcome::NameTaken {
            remote_id: fake.id_of("Bob")
        }
    );
    assert_eq!(fake.writes().await, vec![]);
    assert_eq!(fake.named("alice").len(), 0);
}

#[tokio::test]
async fn a_twin_created_at_the_same_time_wins_and_starrs_account_stays_inactive() {
    let (fake, abs) = fake().await;
    fake.twin_on_create();
    let password = secret(PASSWORD);
    let outcome = abs
        .create_account(&NewAccount {
            username: "nora",
            password: &password,
            libraries: &libs(&[PODCASTS]),
        })
        .await
        .unwrap();
    let twins = fake.named("nora");
    assert_eq!(twins.len(), 2);
    let older = twins[0]["id"].as_str().unwrap().to_owned();
    let mine = twins[1]["id"].as_str().unwrap().to_owned();
    assert_eq!(outcome, CreateOutcome::NameTaken { remote_id: older });
    // Starr's younger twin was never activated: nobody logs in with it.
    assert_eq!(fake.user(&mine).unwrap()["isActive"], false);
    let writes = fake.writes().await;
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert_eq!(writes[0].method, "POST");
}

#[tokio::test]
async fn create_refuses_an_empty_password_and_unknown_libraries_without_a_write() {
    let (fake, abs) = fake().await;
    let empty = secret("");
    let err = abs
        .create_account(&NewAccount {
            username: "mia",
            password: &empty,
            libraries: &libs(&[PODCASTS]),
        })
        .await
        .unwrap_err();
    assert!(matches!(err, AdapterError::Rejected(_)), "{err:?}");
    let password = secret(PASSWORD);
    let err = abs
        .create_account(&NewAccount {
            username: "mia",
            password: &password,
            libraries: &libs(&[PODCASTS, "00000000-0000-4000-8000-000000000000"]),
        })
        .await
        .unwrap_err();
    assert!(matches!(err, AdapterError::Rejected(_)), "{err:?}");
    assert!(
        err.to_string()
            .contains("00000000-0000-4000-8000-000000000000")
    );
    assert_eq!(fake.writes().await, vec![]);
}

#[tokio::test]
async fn a_create_whose_activation_did_not_land_is_unfinished_and_inactive() {
    let (fake, abs) = fake().await;
    fake.ignore_patches();
    let password = secret(PASSWORD);
    let outcome = abs
        .create_account(&NewAccount {
            username: "mia",
            password: &password,
            libraries: &libs(&[PODCASTS]),
        })
        .await
        .unwrap();
    let CreateOutcome::Unfinished { remote_id, error } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(remote_id, fake.id_of("mia"));
    assert!(matches!(error, AdapterError::Unknown(_)), "{error:?}");
    assert_eq!(fake.user(&remote_id).unwrap()["isActive"], false);
    assert!(!fake.login_works("mia", PASSWORD));
}

#[tokio::test]
async fn a_create_answer_without_an_id_is_unfinished_on_the_new_account() {
    let (fake, abs) = fake().await;
    fake.create_without_id();
    let password = secret(PASSWORD);
    let outcome = abs
        .create_account(&NewAccount {
            username: "mia",
            password: &password,
            libraries: &libs(&[PODCASTS]),
        })
        .await
        .unwrap();
    let CreateOutcome::Unfinished { remote_id, .. } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(remote_id, fake.id_of("mia"));
    // Not activated: it stays as created, inactive.
    assert_eq!(fake.user(&remote_id).unwrap()["isActive"], false);
}

#[tokio::test]
async fn a_lost_create_answer_is_unfinished_on_the_new_account() {
    let (fake, abs) = fake().await;
    fake.lose_create_answer();
    let password = secret(PASSWORD);
    let outcome = abs
        .create_account(&NewAccount {
            username: "mia",
            password: &password,
            libraries: &libs(&[PODCASTS]),
        })
        .await
        .unwrap();
    // Not a name conflict with Starr's own account on the next run.
    let CreateOutcome::Unfinished { remote_id, .. } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(remote_id, fake.id_of("mia"));
    assert_eq!(fake.user(&remote_id).unwrap()["isActive"], false);
}

#[tokio::test]
async fn suspension_and_reactivation_write_only_is_active() {
    let (fake, abs) = fake().await;
    let bob = fake.id_of("Bob");
    let account = abs.set_enabled(&bob, false).await.unwrap();
    assert!(!account.enabled);
    // Locked out at once.
    assert!(!fake.login_works("Bob", "bob-old-password"));
    // Already in effect: nothing written.
    abs.set_enabled(&bob, false).await.unwrap();
    let account = abs.set_enabled(&bob, true).await.unwrap();
    assert!(account.enabled);
    assert!(fake.login_works("Bob", "bob-old-password"));
    assert_eq!(
        fake.writes().await,
        vec![
            patch(&bob, json!({ "isActive": false })),
            patch(&bob, json!({ "isActive": true })),
        ]
    );
}

#[tokio::test]
async fn libraries_go_inside_permissions_and_other_rights_survive() {
    let (fake, abs) = fake().await;
    let bob = fake.id_of("Bob");
    // Rights the operator set in Audiobookshelf.
    fake.edit_user(&bob, |u| {
        u["permissions"]["accessExplicitContent"] = json!(true);
        u["permissions"]["download"] = json!(false);
    });
    // `Bob` sees every library: becomes exactly the list (duplicates dropped).
    let account = abs
        .set_libraries(&bob, &libs(&[PODCASTS, KIDS, PODCASTS]))
        .await
        .unwrap();
    assert_eq!(
        account.libraries,
        LibraryGrant::Only(vec![PODCASTS.to_owned(), KIDS.to_owned()])
    );
    let stored = fake.user(&bob).unwrap();
    assert_eq!(stored["permissions"]["accessAllLibraries"], false);
    assert_eq!(stored["permissions"]["accessExplicitContent"], true);
    assert_eq!(stored["permissions"]["download"], false);
    // Already granted (any order): nothing written.
    abs.set_libraries(&bob, &libs(&[KIDS, PODCASTS]))
        .await
        .unwrap();
    assert_eq!(
        fake.writes().await,
        vec![patch(
            &bob,
            json!({ "permissions": {
                "accessAllLibraries": false,
                "librariesAccessible": [PODCASTS, KIDS],
            }})
        )]
    );
}

#[tokio::test]
async fn unknown_library_ids_are_refused_before_writing() {
    let (fake, abs) = fake().await;
    // `dave`'s recorded grant names a library this instance does not list:
    // replacing it works, writing an unknown one never does.
    let dave = fake.id_of("dave");
    let err = abs
        .set_libraries(&dave, &libs(&["a83fd11b-43fc-4633-87de-60a755633ebf"]))
        .await
        .unwrap_err();
    assert!(matches!(err, AdapterError::Rejected(_)), "{err:?}");
    assert_eq!(fake.writes().await, vec![]);
    let account = abs.set_libraries(&dave, &libs(&[BOOKS])).await.unwrap();
    assert_eq!(
        account.libraries,
        LibraryGrant::Only(vec![BOOKS.to_owned()])
    );
}

#[tokio::test]
async fn a_write_the_service_ignored_fails_the_read_back() {
    let (fake, abs) = fake().await;
    fake.ignore_patches();
    let bob = fake.id_of("Bob");
    for err in [
        abs.set_enabled(&bob, false).await.unwrap_err(),
        abs.set_libraries(&bob, &libs(&[PODCASTS]))
            .await
            .unwrap_err(),
    ] {
        assert!(matches!(err, AdapterError::Unknown(_)), "{err:?}");
        assert!(err.to_string().contains("read-back"), "{err}");
    }
}

#[tokio::test]
async fn passwords_are_patched_never_empty_and_never_quoted() {
    let (fake, abs) = fake().await;
    let bob = fake.id_of("Bob");
    let err = abs.set_password(&bob, &secret("")).await.unwrap_err();
    assert!(matches!(err, AdapterError::Rejected(_)), "{err:?}");
    assert_eq!(fake.writes().await, vec![]);
    abs.set_password(&bob, &secret(PASSWORD)).await.unwrap();
    assert_eq!(
        fake.writes().await,
        vec![patch(&bob, json!({ "password": PASSWORD }))]
    );
    assert!(fake.login_works("bob", PASSWORD));
    assert!(!fake.login_works("Bob", "bob-old-password"));
    // A failing write never quotes what it sent.
    fake.fail_patches();
    let err = abs.set_password(&bob, &secret(PASSWORD)).await.unwrap_err();
    assert!(!format!("{err:?}").contains("pässwört"), "{err:?}");
}

#[tokio::test]
async fn admins_root_and_starrs_own_user_are_never_written() {
    let (fake, abs) = fake().await;
    let password = secret(PASSWORD);
    for name in ["root", "operator", "starr"] {
        let id = fake.id_of(name);
        let refused = |r: Result<(), AdapterError>| {
            assert!(matches!(r, Err(AdapterError::Rejected(_))), "{name}: {r:?}");
        };
        refused(abs.set_enabled(&id, false).await.map(|_| ()));
        refused(abs.set_libraries(&id, &libs(&[PODCASTS])).await.map(|_| ()));
        refused(abs.set_password(&id, &password).await);
    }
    // Starr's own user stays privileged even if demoted meanwhile.
    let starr = fake.id_of("starr");
    fake.edit_user(&starr, |u| {
        u["type"] = json!("user");
    });
    assert!(matches!(
        abs.set_enabled(&starr, false).await,
        Err(AdapterError::Rejected(_))
    ));
    assert_eq!(fake.writes().await, vec![]);
}

#[tokio::test]
async fn an_unknown_account_is_not_found() {
    let (fake, abs) = fake().await;
    let err = abs
        .set_enabled("00000000-0000-4000-8000-000000000000", false)
        .await
        .unwrap_err();
    assert!(matches!(err, AdapterError::NotFound(_)), "{err:?}");
    assert_eq!(fake.writes().await, vec![]);
}

#[tokio::test]
async fn is_locked_is_no_lock() {
    // Verified on 2.38.0: a user with `isLocked: true` (set in the database;
    // the API cannot write it) logs in, uses the API and changes their own
    // password. Starr reads no lock from it.
    let (fake, abs) = fake().await;
    let bob = fake.id_of("Bob");
    fake.edit_user(&bob, |u| {
        u["isLocked"] = json!(true);
    });
    let account = abs.account(&bob).await.unwrap();
    assert!(!account.locked_by_service);
    assert!(account.enabled);
    // And it does not stop a write.
    abs.set_enabled(&bob, false).await.unwrap();
}

#[tokio::test]
async fn deletes_need_the_plan_of_a_due_deletion_and_read_back() {
    use starr_core::members::MemberStatus;
    use starr_core::provisioning::{
        Decision, Instance, Link, Observed, Origin, PasswordNeed, Wanted, delete_plan, plan,
    };
    let (fake, abs) = fake().await;
    let carol = fake.id_of("carol");
    let accounts = [Observed {
        remote_id: carol.clone(),
        username: "carol".to_owned(),
        enabled: false,
        privileged: false,
        locked_by_service: false,
        libraries: Some(vec![]),
        gone: false,
        ignored: false,
        locked_by_starr: false,
    }];
    let planned = plan(
        &Instance {
            listing_complete: true,
            disable: DisableMode::Flag,
            accounts: &accounts,
        },
        &[(
            Wanted {
                member_id: 1,
                username: "carol".to_owned(),
                status: MemberStatus::Retired,
                libraries: vec![],
                unmapped: vec![],
                deletion_due: true,
            },
            Some(Link {
                decision: Decision::Create,
                remote_id: Some(carol.clone()),
                password: PasswordNeed::Nothing,
                expected: None,
                origin: Some(Origin::Provisioned),
            }),
        )],
    );
    let entry = &planned.entries[0];
    let step = entry
        .steps
        .iter()
        .find(|s| delete_plan(entry, s).is_some())
        .unwrap();
    let plan = delete_plan(entry, step).unwrap();
    // Another account than the plan names: refused without a request.
    assert!(matches!(
        abs.delete_account(&fake.id_of("Bob"), &plan).await,
        Err(AdapterError::Rejected(_))
    ));
    assert_eq!(fake.writes().await, vec![]);
    abs.delete_account(&carol, &plan).await.unwrap();
    assert!(fake.user(&carol).is_none());
    assert_eq!(
        fake.writes().await,
        vec![Write {
            method: "DELETE".to_owned(),
            target: format!("/api/users/{carol}"),
            body: Value::Null,
        }]
    );
    // Gone already: done without a write.
    abs.delete_account(&carol, &plan).await.unwrap();
    assert_eq!(fake.writes().await.len(), 1);
}

#[tokio::test]
async fn tokens_never_leave_the_adapter() {
    let (fake, abs) = fake().await;
    let password = secret(PASSWORD);
    let outcome = abs
        .create_account(&NewAccount {
            username: "mia",
            password: &password,
            libraries: &libs(&[PODCASTS]),
        })
        .await
        .unwrap();
    let bob = fake.id_of("Bob");
    let changed = abs.set_libraries(&bob, &libs(&[BOOKS])).await.unwrap();
    let shown = format!("{outcome:?} {changed:?}");
    assert!(!shown.contains("legacy-token"), "{shown}");
    assert!(!shown.contains(&legacy_token(&bob)), "{shown}");
}

fn recorded(name: &str) -> Value {
    serde_json::from_str(&read(&format!("writes/{name}.json"))).unwrap()
}

/// The fake's rules, checked against what the container answered.
#[test]
fn the_fake_follows_the_recorded_answers() {
    let created = &recorded("create_alice")["user"];
    assert_eq!(
        created["isActive"], false,
        "isActive as sent (default false)"
    );
    assert_eq!(created["librariesAccessible"], json!([PODCASTS]));
    assert_eq!(created["permissions"]["accessAllLibraries"], false);
    assert_eq!(created["permissions"]["accessExplicitContent"], false);
    assert_eq!(created["token"], "<redacted>");
    // Outside `permissions`: 200, nothing changed.
    let top = &recorded("patch_alice_libraries_top_level");
    assert_eq!(top["success"], true);
    assert_eq!(top["user"]["librariesAccessible"], json!([PODCASTS]));
    let inside = &recorded("patch_alice_libraries")["user"];
    assert_eq!(inside["librariesAccessible"], json!([PODCASTS, BOOKS]));
    let unknown = &recorded("patch_alice_unknown_library")["user"];
    assert_eq!(
        unknown["librariesAccessible"],
        json!([PODCASTS, "00000000-0000-4000-8000-000000000000"])
    );
    assert_eq!(recorded("patch_alice_activate")["user"]["isActive"], true);
    assert_eq!(recorded("patch_alice_suspend")["user"]["isActive"], false);
    assert_eq!(recorded("patch_alice_is_locked")["user"]["isLocked"], false);
    assert_eq!(recorded("user_dora_locked")["isLocked"], true);
    // `ALICE` next to `alice`.
    assert_eq!(recorded("create_case_variant")["user"]["username"], "ALICE");
    for (name, status, body) in [
        ("create_name_taken", 400, "Username already taken"),
        ("patch_root", 403, "Forbidden"),
        ("delete_root", 403, "Forbidden"),
        ("delete_self", 400, "Bad Request"),
        ("patch_unknown", 404, "Not Found"),
        ("delete_unknown", 404, "Not Found"),
        ("user_alice_deleted", 404, "Not Found"),
    ] {
        let answer = recorded(name);
        assert_eq!(
            (answer["status"].as_u64(), answer["body"].as_str()),
            (Some(status), Some(body)),
            "{name}"
        );
    }
    assert_eq!(recorded("delete_alice"), json!({ "success": true }));
}
