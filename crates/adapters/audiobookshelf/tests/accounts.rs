//! Audiobookshelf's accounts (read half) against its own answers, recorded
//! read-only from a disposable Audiobookshelf 2.38.0 container with
//! placeholder users (`fixtures/2.38.0/recorded/`, README there): root, the
//! key's admin `starr`, a second admin, users with case variants, a guest,
//! an inactive user and one limited to a library. A local replay, never a
//! real Audiobookshelf.
#![allow(clippy::unwrap_used)]

use secrecy::SecretString;
use serde_json::{Value, json};
use starr_adapter_audiobookshelf::{
    ACCOUNT_RULES, AUTH, AccountListing, Audiobookshelf, DESCRIPTOR, READ_ONLY,
};
use starr_adapter_kit::{Endpoint, ServiceClient};
use starr_core::accounts::{
    AccountRules, Accounts, DisableMode, LibraryGrant, NameMatching, NewAccount, NonEmpty,
    RemoteAccount, VisibilityGranularity,
};
use starr_core::adapters::{AdapterError, Capability};
use url::Url;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const RECORDED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/2.38.0/recorded");
const KEY: &str = "replay-api-key";
/// A legacy token as Audiobookshelf puts it into every user object.
const TOKEN: &str = "eyJhbGciOiJIUzI1NiJ9.legacy-token-of-a-user";

fn recorded(name: &str) -> Value {
    let text = std::fs::read_to_string(format!("{RECORDED}/{name}.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// The recorded users with a real-looking token in each (as the service
/// sends them; the fixtures have it redacted).
fn users_with_tokens() -> Value {
    let mut users = recorded("users");
    for user in users["users"].as_array_mut().unwrap() {
        user["token"] = json!(TOKEN);
    }
    users
}

fn id_of(users: &Value, username: &str) -> String {
    users["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["username"] == username)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

struct Replay {
    me: Value,
    users: Value,
}

impl Respond for Replay {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        assert_eq!(request.method.as_str(), "GET", "reads only");
        assert!(
            !request.url.query().unwrap_or_default().contains("token"),
            "never ?token="
        );
        let auth = request
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok());
        if auth != Some(format!("Bearer {KEY}").as_str()) {
            return ResponseTemplate::new(401).set_body_string("Unauthorized");
        }
        let path = request.url.path();
        match path {
            "/api/me" => ResponseTemplate::new(200).set_body_json(&self.me),
            "/api/users" => ResponseTemplate::new(200).set_body_json(&self.users),
            p if p.starts_with("/api/users/") => {
                let id = p.trim_start_matches("/api/users/");
                match self.users["users"]
                    .as_array()
                    .and_then(|all| all.iter().find(|u| u["id"] == id))
                {
                    Some(user) => ResponseTemplate::new(200).set_body_json(user),
                    None => ResponseTemplate::new(404).set_body_string("Not Found"),
                }
            }
            _ => ResponseTemplate::new(404).set_body_string("Not Found"),
        }
    }
}

async fn serve(users: Value) -> (MockServer, Audiobookshelf) {
    let server = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(Replay {
            me: recorded("me_starr"),
            users,
        })
        .mount(&server)
        .await;
    let client = ServiceClient::new(
        &DESCRIPTOR,
        Endpoint {
            base_url: Url::parse(&server.uri()).unwrap(),
            auth: AUTH,
            credential: SecretString::from(KEY.to_owned()),
        },
    )
    .unwrap();
    (server, Audiobookshelf::new(client))
}

fn by_name<'a>(listing: &'a AccountListing, name: &str) -> &'a RemoteAccount {
    listing
        .accounts
        .items
        .iter()
        .find(|a| a.username == name)
        .unwrap()
}

#[test]
fn audiobookshelf_declares_accounts_with_its_rules() {
    assert!(DESCRIPTOR.capabilities.contains(&Capability::Accounts));
    assert_eq!(
        ACCOUNT_RULES,
        AccountRules {
            disable: DisableMode::Flag,
            delete: true,
            visibility: VisibilityGranularity::PerLibrary,
            username_matching: NameMatching::CaseSensitiveCreate,
            password_change_signs_out: false,
        }
    );
}

#[tokio::test]
async fn the_recorded_users_are_listed_completely() {
    let users = recorded("users");
    let (_server, abs) = serve(users.clone()).await;
    let listing = abs.account_listing().await.unwrap();
    assert!(listing.accounts.complete);
    let mut names: Vec<_> = listing
        .accounts
        .items
        .iter()
        .map(|a| (a.username.as_str(), a.privileged, a.enabled))
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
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
    // The key acts as `starr`: Starr's own service user.
    assert_eq!(listing.service_user, Some(id_of(&users, "starr")));
    // No lockout in Audiobookshelf.
    assert!(listing.accounts.items.iter().all(|a| !a.locked_by_service));
    // Library rights: all, or exactly the allow list.
    assert_eq!(by_name(&listing, "ALICE").libraries, LibraryGrant::All);
    assert_eq!(
        by_name(&listing, "dave").libraries,
        LibraryGrant::Only(vec!["a83fd11b-43fc-4633-87de-60a755633ebf".to_owned()])
    );
    // The trait's listing is the same.
    assert_eq!(abs.accounts().await.unwrap(), listing.accounts);
}

#[tokio::test]
async fn the_key_user_is_never_unprivileged() {
    let mut users = recorded("users");
    for user in users["users"].as_array_mut().unwrap() {
        if user["username"] == "starr" {
            // Even if the key's user were demoted meanwhile.
            user["type"] = json!("user");
        }
    }
    let (_server, abs) = serve(users).await;
    let listing = abs.account_listing().await.unwrap();
    assert!(by_name(&listing, "starr").privileged);
}

#[tokio::test]
async fn unreadable_entries_and_repeated_ids_make_the_listing_incomplete() {
    let base = recorded("users");
    let first = base["users"][3].clone();
    let mut no_id = first.clone();
    no_id.as_object_mut().unwrap().remove("id");
    let mut no_name = first.clone();
    no_name["username"] = json!("");
    for (label, extra) in [
        ("no id", no_id),
        ("no name", no_name),
        ("repeated id", first.clone()),
    ] {
        let mut users = base.clone();
        users["users"].as_array_mut().unwrap().push(extra);
        let (_server, abs) = serve(users).await;
        let listing = abs.account_listing().await.unwrap();
        assert!(!listing.accounts.complete, "{label}");
        // Everything readable is still listed, once.
        assert_eq!(listing.accounts.items.len(), 9, "{label}");
    }
}

#[tokio::test]
async fn a_listing_without_the_key_user_is_incomplete() {
    for keep in [&[][..], &["ALICE", "carol"][..]] {
        let mut users = recorded("users");
        users["users"]
            .as_array_mut()
            .unwrap()
            .retain(|u| keep.iter().any(|k| u["username"] == *k));
        let (_server, abs) = serve(users).await;
        let listing = abs.account_listing().await.unwrap();
        assert!(!listing.accounts.complete, "{keep:?}");
        assert_eq!(listing.accounts.items.len(), keep.len());
    }
}

#[tokio::test]
async fn an_odd_reply_is_an_error_never_an_empty_listing() {
    for body in [
        // A bare list instead of `{users: [...]}`.
        users_with_tokens()["users"].clone(),
        json!({"users": TOKEN}),
        json!({}),
    ] {
        let (_server, abs) = serve(body).await;
        let err = abs.accounts().await.unwrap_err();
        assert!(matches!(err, AdapterError::Unknown(_)), "{err:?}");
        let text = err.to_string();
        assert!(!text.contains(TOKEN), "{text}");
        assert!(text.contains("api/users"), "{text}");
    }
}

#[tokio::test]
async fn tokens_are_never_decoded() {
    let (_server, abs) = serve(users_with_tokens()).await;
    let listing = abs.account_listing().await.unwrap();
    let shown = format!("{listing:?}");
    assert!(!shown.contains(TOKEN), "{shown}");
    assert!(!shown.contains("eyJ"), "{shown}");
}

#[tokio::test]
async fn one_account_is_read_by_id() {
    let users = recorded("users");
    let (_server, abs) = serve(users.clone()).await;
    let carol = abs.account(&id_of(&users, "carol")).await.unwrap();
    assert_eq!(carol.username, "carol");
    assert!(!carol.enabled);
    assert!(!carol.privileged);
    let starr = abs.account(&id_of(&users, "starr")).await.unwrap();
    assert!(starr.privileged);
    assert!(matches!(
        abs.account("00000000-0000-0000-0000-000000000000").await,
        Err(AdapterError::NotFound(_))
    ));
}

#[test]
fn the_recorded_single_user_reads_like_the_listed_one() {
    let dave = recorded("user_dave");
    let listed = recorded("users")["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["username"] == "dave")
        .unwrap()
        .clone();
    for field in ["id", "username", "type", "isActive", "librariesAccessible"] {
        assert_eq!(dave[field], listed[field], "{field}");
    }
    assert_eq!(
        dave["permissions"]["accessAllLibraries"],
        listed["permissions"]["accessAllLibraries"]
    );
    assert_eq!(recorded("user_unknown")["status"], 404);
}

#[tokio::test]
async fn every_write_is_refused_without_a_request() {
    let users = recorded("users");
    let (server, abs) = serve(users.clone()).await;
    let alice = id_of(&users, "ALICE");
    let password = SecretString::from("a member password".to_owned());
    let libraries = NonEmpty::new(vec!["a83fd11b-43fc-4633-87de-60a755633ebf".to_owned()]).unwrap();
    let refused = |r: Result<(), AdapterError>| {
        assert_eq!(r, Err(AdapterError::Rejected(READ_ONLY.to_owned())));
    };
    refused(
        abs.create_account(&NewAccount {
            username: "alice",
            password: &password,
            libraries: &libraries,
        })
        .await
        .map(|_| ()),
    );
    refused(abs.set_enabled(&alice, false).await.map(|_| ()));
    refused(abs.set_libraries(&alice, &libraries).await.map(|_| ()));
    refused(abs.set_password(&alice, &password).await);
    // A `DeletePlan` only comes from the planner; the remaining write
    // methods already showed that nothing goes out.
    assert!(server.received_requests().await.unwrap().is_empty());
}
