//! Audiobookshelf against its own answers, recorded read-only from a
//! disposable Audiobookshelf 2.38.0 container with placeholder libraries
//! (`fixtures/2.38.0/recorded/`, README there). A local replay, never a
//! real Audiobookshelf: it answers the API only with the replay's key.
#![allow(clippy::unwrap_used)]

use secrecy::SecretString;
use serde_json::{Value, json};
use starr_adapter_audiobookshelf::{
    AUTH, Audiobookshelf, CheckError, DESCRIPTOR, PAGE_SIZE, Right, feed_hash,
};
use starr_adapter_kit::{Endpoint, ServiceClient};
use starr_core::adapters::{AdapterError, Probe, Version};
use starr_core::library::{InventoryKey, ItemKind, Library, LibraryContent, UnitCounts};
use url::Url;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const RECORDED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/2.38.0/recorded");
const KEY: &str = "replay-api-key";
const PODCASTS: &str = "314239eb-2921-448c-88cc-6d23fddc5123";

fn recorded(name: &str) -> Value {
    let text = std::fs::read_to_string(format!("{RECORDED}/{name}.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// The recorded library ID of `media_type`.
fn library_id(media_type: &str) -> String {
    recorded("libraries")["libraries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["mediaType"] == media_type)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Answers like the recorded server; `status` and `me` replace the
/// recorded `/status` and `/api/me` bodies, `pages` the item pages of the
/// podcast library (by page number).
struct Replay {
    status: Value,
    me: Value,
    pages: Option<Vec<Value>>,
}

impl Replay {
    fn recorded() -> Self {
        Self {
            status: recorded("status"),
            me: recorded("me_admin"),
            pages: None,
        }
    }
}

impl Respond for Replay {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let path = request.url.path();
        let auth = request
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok());
        if path == "/status" {
            // Asked without a credential.
            assert_eq!(auth, None, "/status carries no credential");
            return ResponseTemplate::new(200).set_body_json(&self.status);
        }
        assert!(
            !request.url.query().unwrap_or_default().contains("token"),
            "never ?token="
        );
        if auth != Some(format!("Bearer {KEY}").as_str()) {
            return ResponseTemplate::new(401).set_body_string("Unauthorized");
        }
        let query: std::collections::HashMap<String, String> =
            request.url.query_pairs().into_owned().collect();
        let page: usize = query.get("page").and_then(|p| p.parse().ok()).unwrap_or(0);
        match path {
            "/api/me" => ResponseTemplate::new(200).set_body_json(&self.me),
            "/api/libraries" => ResponseTemplate::new(200).set_body_json(recorded("libraries")),
            p if p.starts_with("/api/libraries/") && p.ends_with("/items") => {
                assert_eq!(
                    query.get("limit").map(String::as_str),
                    Some(PAGE_SIZE.to_string().as_str())
                );
                let id = p
                    .trim_start_matches("/api/libraries/")
                    .trim_end_matches("/items");
                let body = if id == library_id("podcast") {
                    match &self.pages {
                        Some(pages) => pages.get(page).cloned().unwrap_or_else(|| {
                            let mut past = pages[0].clone();
                            past["results"] = json!([]);
                            past
                        }),
                        None if page == 0 => recorded("items_podcasts_page0"),
                        None => recorded("items_podcasts_past_end"),
                    }
                } else if id == library_id("book") {
                    // Recorded with two per page; the replay pages by 100.
                    let mut all = recorded("items_books_page0");
                    let more = recorded("items_books_page1")["results"].clone();
                    all["results"]
                        .as_array_mut()
                        .unwrap()
                        .extend(more.as_array().unwrap().iter().cloned());
                    if page == 0 {
                        all
                    } else {
                        recorded("items_books_past_end")
                    }
                } else {
                    return ResponseTemplate::new(404).set_body_string("Library not found");
                };
                ResponseTemplate::new(200).set_body_json(body)
            }
            _ => ResponseTemplate::new(404).set_body_string("Not Found"),
        }
    }
}

async fn serve(replay: Replay) -> (MockServer, Audiobookshelf) {
    let server = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(replay)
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

#[tokio::test]
async fn the_recorded_audiobookshelf_probes_with_an_admin_key() {
    let (_server, abs) = serve(Replay::recorded()).await;
    assert_eq!(
        abs.probe().await.unwrap().version,
        Version::new(2, 38, 0, 0)
    );
    assert_eq!(
        abs.check().await.unwrap().version,
        Version::new(2, 38, 0, 0)
    );
}

#[tokio::test]
async fn versions_from_the_minimum_on_are_accepted_and_older_ones_refused() {
    for (raw, ok) in [
        ("2.26.0", true),
        ("2.37.2", true),
        ("2.25.1", false),
        ("3.0.0", true),
    ] {
        let mut replay = Replay::recorded();
        replay.status["serverVersion"] = json!(raw);
        let (_server, abs) = serve(replay).await;
        let got = abs.probe().await;
        if ok {
            assert_eq!(got.unwrap().version, raw.parse().unwrap(), "{raw}");
        } else {
            assert_eq!(
                got.unwrap_err(),
                AdapterError::VersionUnsupported {
                    found: raw.parse().unwrap(),
                    min: Version::new(2, 26, 0, 0),
                },
            );
        }
    }
}

#[tokio::test]
async fn another_service_is_refused() {
    for status in [
        json!({"app": "jellyfin", "serverVersion": "2.38.0"}),
        json!({}),
    ] {
        let (_server, abs) = serve(Replay {
            status,
            ..Replay::recorded()
        })
        .await;
        assert!(matches!(abs.probe().await, Err(AdapterError::Unknown(_))));
    }
}

#[tokio::test]
async fn a_wrong_key_is_rejected_as_credentials() {
    let (server, _) = serve(Replay::recorded()).await;
    let client = ServiceClient::new(
        &DESCRIPTOR,
        Endpoint {
            base_url: Url::parse(&server.uri()).unwrap(),
            auth: AUTH,
            credential: SecretString::from("not-the-key".to_owned()),
        },
    )
    .unwrap();
    let abs = Audiobookshelf::new(client);
    assert_eq!(abs.probe().await, Err(AdapterError::CredentialsInvalid));
}

#[tokio::test]
async fn a_key_of_no_admin_is_refused() {
    let (_server, abs) = serve(Replay {
        me: recorded("me_user"),
        ..Replay::recorded()
    })
    .await;
    let err = abs.check().await.unwrap_err();
    assert_eq!(
        err,
        CheckError::NotAdmin {
            version: Version::new(2, 38, 0, 0),
            kind: "user".to_owned(),
        }
    );
    assert_eq!(err.version(), Some(Version::new(2, 38, 0, 0)));
    assert!(matches!(abs.probe().await, Err(AdapterError::Rejected(_))));
}

#[tokio::test]
async fn each_missing_right_is_named() {
    let all = [
        ("accessAllLibraries", Right::AllLibraries),
        ("accessAllTags", Right::AllTags),
        ("accessExplicitContent", Right::ExplicitContent),
    ];
    for (field, right) in all {
        let mut me = recorded("me_admin");
        me["permissions"][field] = json!(false);
        let (_server, abs) = serve(Replay {
            me,
            ..Replay::recorded()
        })
        .await;
        let err = abs.check().await.unwrap_err();
        assert_eq!(
            err,
            CheckError::MissingRights {
                version: Version::new(2, 38, 0, 0),
                missing: vec![right],
            },
            "{field}"
        );
        assert!(err.to_string().contains(field), "{err}");
        // The listing it would give is never complete.
        assert!(!abs.libraries().await.unwrap().complete, "{field}");
    }
    // The recorded restricted admin lacks all three.
    let (_server, abs) = serve(Replay {
        me: recorded("me_restricted_admin"),
        ..Replay::recorded()
    })
    .await;
    match abs.check().await.unwrap_err() {
        CheckError::MissingRights { missing, .. } => {
            assert_eq!(missing, all.map(|(_, r)| r));
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn root_keys_pass() {
    let mut me = recorded("me_admin");
    me["type"] = json!("root");
    let (_server, abs) = serve(Replay {
        me,
        ..Replay::recorded()
    })
    .await;
    assert!(abs.check().await.is_ok());
}

#[tokio::test]
async fn a_user_object_that_does_not_parse_is_never_quoted() {
    let secret = "eyJhbGciOiJIUzI1NiJ9.legacy-token-of-the-key-user";
    // A body with the token where a permissions object belongs.
    let me = json!({"type": "admin", "permissions": secret, "token": secret});
    let (_server, abs) = serve(Replay {
        me,
        ..Replay::recorded()
    })
    .await;
    let err = abs.check().await.unwrap_err().to_string();
    assert!(!err.contains(secret), "{err}");
    assert!(err.contains("api/me"), "{err}");
}

#[tokio::test]
async fn libraries_are_typed_by_media_type() {
    let (_server, abs) = serve(Replay::recorded()).await;
    let listing = abs.libraries().await.unwrap();
    assert!(listing.complete);
    let got: Vec<_> = listing
        .items
        .iter()
        .map(|l| {
            (
                l.name.as_str(),
                l.content,
                l.grant_id.as_deref() == Some(l.id.as_str()),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("Podcasts", LibraryContent::Podcasts, true),
            ("Audiobooks", LibraryContent::Books, true),
        ]
    );
    assert_eq!(listing.items[0].id, PODCASTS);
}

#[tokio::test]
async fn podcasts_are_keyed_by_itunes_id_or_feed_url() {
    let (_server, abs) = serve(Replay::recorded()).await;
    let listing = abs.items(PODCASTS).await.unwrap();
    assert!(listing.complete);
    let mut keys: Vec<_> = listing
        .items
        .iter()
        .map(|i| {
            assert_eq!(i.kind, ItemKind::Podcast);
            assert_eq!(i.units, UnitCounts::Whole);
            (
                i.title.as_str(),
                InventoryKey::of(i.kind, &i.provider_ids).map(|k| k.to_string()),
            )
        })
        .collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            (
                "Placeholder Podcast One",
                Some("podcast:itunes:1000000001".to_owned())
            ),
            // Recorded as `HTTPS://Feeds.Example.com/placeholder-two/`.
            (
                "Placeholder Podcast Two",
                Some(format!(
                    "podcast:feed:{}",
                    feed_hash("https://feeds.example.com/placeholder-two").unwrap()
                ))
            ),
        ]
    );
}

#[tokio::test]
async fn audiobooks_are_keyed_by_asin_or_isbn_and_never_by_title() {
    let (_server, abs) = serve(Replay::recorded()).await;
    let listing = abs.items(&library_id("book")).await.unwrap();
    assert!(listing.complete);
    let mut keys: Vec<_> = listing
        .items
        .iter()
        .map(|i| {
            assert_eq!(i.kind, ItemKind::Audiobook);
            (
                i.title.as_str(),
                InventoryKey::of(i.kind, &i.provider_ids).map(|k| k.to_string()),
            )
        })
        .collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            (
                "Placeholder Book One",
                Some("audiobook:asin:B000000001".to_owned())
            ),
            // ISBN-10 `0-000-00000-0` as ISBN-13.
            ("Placeholder Book Three", None),
            (
                "Placeholder Book Two",
                Some("audiobook:isbn:9780000000002".to_owned())
            ),
        ]
    );
}

/// A page of `n` podcast items starting at `start`, reporting `total`.
fn page(start: usize, n: usize, total: u64) -> Value {
    let template = recorded("items_podcasts_page0")["results"][0].clone();
    let results: Vec<Value> = (start..start + n)
        .map(|i| {
            let mut item = template.clone();
            item["id"] = json!(format!("item-{i}"));
            item["media"]["metadata"]["itunesId"] = json!((i + 1).to_string());
            item
        })
        .collect();
    json!({"results": results, "total": total, "limit": PAGE_SIZE, "page": start / PAGE_SIZE})
}

#[tokio::test]
async fn items_are_paged_until_the_total_arrived() {
    let pages = vec![
        page(0, PAGE_SIZE, 230),
        page(100, PAGE_SIZE, 230),
        page(200, 30, 230),
    ];
    let (_server, abs) = serve(Replay {
        pages: Some(pages),
        ..Replay::recorded()
    })
    .await;
    let listing = abs.items(PODCASTS).await.unwrap();
    assert!(listing.complete);
    assert_eq!(listing.items.len(), 230);
}

#[tokio::test]
async fn a_server_that_ignores_the_page_is_not_asked_again_and_again() {
    let same = page(0, PAGE_SIZE, 1000);
    let (server, abs) = serve(Replay {
        pages: Some(vec![same; 10]),
        ..Replay::recorded()
    })
    .await;
    let listing = abs.items(PODCASTS).await.unwrap();
    assert!(!listing.complete);
    assert_eq!(listing.items.len(), PAGE_SIZE);
    let item_pages = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path().ends_with("/items"))
        .count();
    assert_eq!(item_pages, 2, "stops at the first page with nothing new");
}

#[tokio::test]
async fn an_empty_library_is_complete() {
    let (_server, abs) = serve(Replay {
        pages: Some(vec![page(0, 0, 0)]),
        ..Replay::recorded()
    })
    .await;
    let listing = abs.items(PODCASTS).await.unwrap();
    assert!(listing.complete);
    assert_eq!(listing.items.len(), 0);
}

#[tokio::test]
async fn short_listings_are_incomplete() {
    // A page past the end arrives before the total did (items removed
    // while paging).
    let ended_early = vec![page(0, PAGE_SIZE, 150)];
    // The total changed between pages.
    let total_moved = vec![page(0, PAGE_SIZE, 150), page(100, 50, 151)];
    // The same items again on the next page.
    let repeated = vec![page(0, PAGE_SIZE, 200), page(0, PAGE_SIZE, 200)];
    for pages in [ended_early, total_moved, repeated] {
        let (_server, abs) = serve(Replay {
            pages: Some(pages),
            ..Replay::recorded()
        })
        .await;
        let listing = abs.items(PODCASTS).await.unwrap();
        assert!(!listing.complete);
        assert!(listing.items.len() <= 150);
    }
}

#[tokio::test]
async fn missing_items_are_counted_not_listed() {
    let mut first = page(0, 3, 3);
    first["results"][1]["isMissing"] = json!(true);
    let (_server, abs) = serve(Replay {
        pages: Some(vec![first]),
        ..Replay::recorded()
    })
    .await;
    let listing = abs.items(PODCASTS).await.unwrap();
    assert!(listing.complete);
    assert_eq!(listing.items.len(), 2);
}

#[tokio::test]
async fn an_unknown_library_is_not_found() {
    let (_server, abs) = serve(Replay::recorded()).await;
    assert!(matches!(
        abs.items("00000000-0000-0000-0000-000000000000").await,
        Err(AdapterError::NotFound(_))
    ));
}

#[test]
fn the_fixtures_carry_no_token() {
    let mut dirs = vec![std::path::PathBuf::from(RECORDED)];
    let mut files = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                files.push(path);
            }
        }
    }
    assert!(
        files
            .iter()
            .any(|f| f.starts_with(format!("{RECORDED}/writes")))
    );
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap();
        // JWTs start with a base64 `{"`.
        assert!(!text.contains("eyJ"), "{}", path.display());
        if path.extension().is_some_and(|e| e == "json") {
            let value: Value = serde_json::from_str(&text).unwrap();
            check_tokens(&value, &path.display().to_string());
        }
    }
}

fn check_tokens(value: &Value, file: &str) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                if key.to_ascii_lowercase().contains("token") {
                    // `isOldToken` is a flag, no token.
                    assert!(
                        value.is_null() || value.is_boolean() || value == "<redacted>",
                        "{file}: {key} = {value}"
                    );
                }
                check_tokens(value, file);
            }
        }
        Value::Array(items) => items.iter().for_each(|v| check_tokens(v, file)),
        _ => {}
    }
}
