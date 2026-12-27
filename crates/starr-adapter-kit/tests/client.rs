//! Client behaviour added for catalog adapters: bearer auth (redacted when
//! echoed), query parameters, body size cap, public clients.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use secrecy::SecretString;
use starr_adapter_kit::{AuthScheme, ClientOptions, Endpoint, ServiceClient};
use starr_core::adapters::{
    AdapterDescriptor, AdapterError, Budgets, IdentityRule, RateLimit, SecretClass, Version,
};
use url::Url;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "eyJhbGciOiJIUzI1NiJ9.bearer-secret-4711";

const DESCRIPTOR: AdapterDescriptor = AdapterDescriptor {
    type_id: "test",
    display_name: "Test",
    capabilities: &[],
    min_version: Version::new(1, 0, 0, 0),
    budgets: Budgets {
        rate_limit: RateLimit {
            requests: 100,
            per: Duration::from_secs(1),
        },
        login_limit: None,
        expensive_endpoints: &[],
    },
    identity: IdentityRule::SingleUser,
    secret_class: SecretClass::ServiceCredential,
    lists: &[],
};

fn bearer(uri: &str) -> ServiceClient {
    ServiceClient::new(
        &DESCRIPTOR,
        Endpoint {
            base_url: Url::parse(uri).unwrap(),
            auth: AuthScheme::Bearer,
            credential: SecretString::from(TOKEN.to_owned()),
        },
    )
    .unwrap()
}

#[tokio::test]
async fn bearer_token_and_query_are_sent_and_an_echoed_token_is_redacted() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/3/search"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .and(query_param("query", "a b&c"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"ok": true}"#))
        .mount(&server)
        .await;
    Mock::given(path("/3/echo"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(format!("not json: Bearer {TOKEN}")),
        )
        .mount(&server)
        .await;
    let client = bearer(&server.uri());
    let value: serde_json::Value = client
        .get_json_cached("3/search", &[("query", "a b&c".to_owned())], None)
        .await
        .unwrap();
    assert_eq!(value["ok"], true);

    let err = client
        .get_json::<serde_json::Value>("3/echo")
        .await
        .unwrap_err();
    let text = err.to_string();
    assert!(!text.contains(TOKEN), "{text}");
    assert!(text.contains("[redacted]"), "{text}");
}

#[tokio::test]
async fn oversized_bodies_are_rejected() {
    let server = MockServer::start().await;
    Mock::given(path("/big.jpg"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b'x'; 2048]))
        .mount(&server)
        .await;
    let client = ServiceClient::public(
        "cdn",
        DESCRIPTOR.budgets.rate_limit,
        Url::parse(&server.uri()).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        client.get_bytes("big.jpg", None, 1024).await,
        Err(AdapterError::Rejected(_))
    ));
    let ok = client.get_bytes("big.jpg", None, 2048).await.unwrap();
    assert_eq!(ok.body.len(), 2048);
    // A public client sends no credential.
    let requests = server.received_requests().await.unwrap();
    assert!(
        requests
            .iter()
            .all(|r| r.headers.get("authorization").is_none())
    );
}

const USER_AGENT: &str = concat!(
    "Starr/",
    env!("CARGO_PKG_VERSION"),
    " ( https://github.com/bitoxo/starr )"
);

fn no_credential(uri: &str, unavailable_is_throttle: bool) -> ServiceClient {
    ServiceClient::with_options(
        &DESCRIPTOR,
        Endpoint {
            base_url: Url::parse(uri).unwrap(),
            auth: AuthScheme::None,
            credential: SecretString::from(String::new()),
        },
        ClientOptions {
            rate_limit: DESCRIPTOR.budgets.rate_limit,
            unavailable_is_throttle,
            max_wait: None,
            private_content: false,
        },
    )
    .unwrap()
}

#[tokio::test]
async fn every_request_carries_the_project_user_agent_and_no_credential_scheme_sends_nothing() {
    let server = MockServer::start().await;
    Mock::given(path("/ws/2/artist"))
        .and(header("user-agent", USER_AGENT))
        .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
        .mount(&server)
        .await;
    assert_eq!(starr_adapter_kit::USER_AGENT, USER_AGENT);
    let client = no_credential(&server.uri(), false);
    let _: serde_json::Value = client.get_json("ws/2/artist").await.unwrap();
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].headers.get("authorization").is_none());
    // A client with a credential sends the same agent.
    let _: serde_json::Value = bearer(&server.uri()).get_json("ws/2/artist").await.unwrap();
}

#[tokio::test]
async fn a_503_is_a_throttle_only_where_the_service_says_so_and_pauses_every_caller() {
    let server = MockServer::start().await;
    Mock::given(path("/busy"))
        .respond_with(ResponseTemplate::new(503).insert_header("retry-after", "7"))
        .mount(&server)
        .await;
    let plain = no_credential(&server.uri(), false);
    assert!(matches!(
        plain.get_json::<serde_json::Value>("busy").await,
        Err(AdapterError::Transient(_))
    ));
    let strict = no_credential(&server.uri(), true);
    assert_eq!(
        strict.get_json::<serde_json::Value>("busy").await,
        Err(AdapterError::Throttled {
            retry_after: Some(Duration::from_secs(7))
        })
    );
    // The gate holds: the next call fails without a request.
    let before = server.received_requests().await.unwrap().len();
    assert!(matches!(
        strict.get_json::<serde_json::Value>("other").await,
        Err(AdapterError::Throttled { .. })
    ));
    assert_eq!(server.received_requests().await.unwrap().len(), before);
}

#[tokio::test]
async fn an_empty_reply_reads_as_none() {
    let server = MockServer::start().await;
    Mock::given(path("/stats"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let client = no_credential(&server.uri(), false);
    let value: Option<serde_json::Value> =
        client.get_json_cached("stats", &[], None).await.unwrap();
    assert_eq!(value, None);
}

#[tokio::test]
async fn redirects_are_followed_only_where_allowed() {
    let server = MockServer::start().await;
    let target = format!("{}/files/cover.jpg", server.uri());
    let again = format!("{}/rg/front-250", server.uri());
    Mock::given(path("/rg/front-250"))
        .respond_with(ResponseTemplate::new(307).insert_header("location", target.as_str()))
        .mount(&server)
        .await;
    let looping = format!("{}/rg/loop", server.uri());
    Mock::given(path("/rg/loop"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", looping.as_str()))
        .mount(&server)
        .await;
    Mock::given(path("/rg/twice"))
        .respond_with(ResponseTemplate::new(307).insert_header("location", again.as_str()))
        .mount(&server)
        .await;
    Mock::given(path("/files/cover.jpg"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/jpeg")
                .set_body_bytes(vec![1, 2, 3]),
        )
        .mount(&server)
        .await;
    let client = no_credential(&server.uri(), false);
    let image = client
        .get_bytes_redirected("rg/front-250", None, 1024, |url| {
            url.path().starts_with("/files/")
        })
        .await
        .unwrap();
    assert_eq!(image.body, [1, 2, 3]);
    assert_eq!(image.content_type.as_deref(), Some("image/jpeg"));
    assert!(matches!(
        client
            .get_bytes_redirected("rg/front-250", None, 1024, |_| false)
            .await,
        Err(AdapterError::Rejected(_))
    ));
    // A chain (the archive's 307, then archive.org's 302) is followed when
    // every hop is allowed, refused when one in the middle is not.
    let chained = client
        .get_bytes_redirected("rg/twice", None, 1024, |_| true)
        .await
        .unwrap();
    assert_eq!(chained.body, [1, 2, 3]);
    assert!(matches!(
        client
            .get_bytes_redirected("rg/twice", None, 1024, |url| {
                url.path().starts_with("/files/")
            })
            .await,
        Err(AdapterError::Rejected(_))
    ));
    // A loop ends after a few hops.
    let before = server.received_requests().await.unwrap().len();
    assert!(matches!(
        client
            .get_bytes_redirected("rg/loop", None, 1024, |_| true)
            .await,
        Err(AdapterError::Rejected(_))
    ));
    let hops = server.received_requests().await.unwrap().len() - before;
    assert_eq!(hops, starr_adapter_kit::MAX_REDIRECTS + 1);
    // A client with a credential never follows one.
    assert!(matches!(
        bearer(&server.uri())
            .get_bytes_redirected("rg/front-250", None, 1024, |_| true)
            .await,
        Err(AdapterError::Rejected(_))
    ));
}

#[tokio::test]
async fn retry_after_is_capped_and_a_slow_budget_fails_fast() {
    let server = MockServer::start().await;
    Mock::given(path("/busy"))
        .respond_with(
            ResponseTemplate::new(503).insert_header("retry-after", "18446744073709551615"),
        )
        .mount(&server)
        .await;
    Mock::given(path("/ok"))
        .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
        .mount(&server)
        .await;
    let strict = no_credential(&server.uri(), true);
    // No overflow, at most an hour.
    assert_eq!(
        strict.get_json::<serde_json::Value>("busy").await,
        Err(AdapterError::Throttled {
            retry_after: Some(Duration::from_hours(1))
        })
    );
    // One request per minute, waiting at most 50 ms: the second one fails
    // as throttled instead of queueing.
    let slow = ServiceClient::with_options(
        &DESCRIPTOR,
        Endpoint {
            base_url: Url::parse(&server.uri()).unwrap(),
            auth: AuthScheme::None,
            credential: SecretString::from(String::new()),
        },
        ClientOptions {
            rate_limit: RateLimit {
                requests: 1,
                per: Duration::from_mins(1),
            },
            unavailable_is_throttle: false,
            max_wait: Some(Duration::from_millis(50)),
            private_content: false,
        },
    )
    .unwrap();
    let _: serde_json::Value = slow.get_json("ok").await.unwrap();
    assert!(matches!(
        slow.get_json::<serde_json::Value>("ok").await,
        Err(AdapterError::Throttled { .. })
    ));
}

/// `ListenBrainz`'s rate-limit headers (seen live 2026-11-07:
/// `X-RateLimit-Limit`, `-Remaining`, `-Reset-In` in seconds): a reply
/// that used up the window pauses every caller until it resets, and a 429
/// without `Retry-After` waits for `X-RateLimit-Reset-In`.
#[tokio::test]
async fn rate_limit_headers_pause_until_the_window_resets() {
    let server = MockServer::start().await;
    Mock::given(path("/last"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-ratelimit-limit", "30")
                .insert_header("x-ratelimit-remaining", "0")
                .insert_header("x-ratelimit-reset-in", "9")
                .set_body_string("[]"),
        )
        .mount(&server)
        .await;
    Mock::given(path("/more"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-ratelimit-remaining", "12")
                .insert_header("x-ratelimit-reset-in", "9")
                .set_body_string("[]"),
        )
        .mount(&server)
        .await;
    Mock::given(path("/over"))
        .respond_with(ResponseTemplate::new(429).insert_header("x-ratelimit-reset-in", "4"))
        .mount(&server)
        .await;

    // Requests left: no pause.
    let client = no_credential(&server.uri(), false);
    let _: serde_json::Value = client.get_json("more").await.unwrap();
    let _: serde_json::Value = client.get_json("more").await.unwrap();

    // The window is used up: the reply still counts, then everyone waits.
    let _: serde_json::Value = client.get_json("last").await.unwrap();
    let before = server.received_requests().await.unwrap().len();
    match client.get_json::<serde_json::Value>("more").await {
        Err(AdapterError::Throttled {
            retry_after: Some(wait),
        }) => assert!(wait <= Duration::from_secs(9) && wait > Duration::from_secs(7)),
        other => panic!("{other:?}"),
    }
    assert_eq!(server.received_requests().await.unwrap().len(), before);

    let fresh = no_credential(&server.uri(), false);
    assert_eq!(
        fresh.get_json::<serde_json::Value>("over").await,
        Err(AdapterError::Throttled {
            retry_after: Some(Duration::from_secs(4))
        })
    );
}
/// Only `Remaining: 0` together with `Reset-In` pauses after a success;
/// other or malformed rate-limit headers (`MusicBrainz`'s epoch
/// `X-RateLimit-Reset`, a non-numeric value) never do, and the pause after
/// a success is capped at a minute (`ListenBrainz`'s window is seconds).
#[tokio::test]
async fn only_a_used_up_window_with_reset_in_pauses_and_briefly() {
    let server = MockServer::start().await;
    for (route, headers) in [
        ("/no-reset-in", vec![("x-ratelimit-remaining", "0")]),
        (
            "/epoch",
            vec![
                ("x-ratelimit-remaining", "0"),
                ("x-ratelimit-reset", "1762480000"),
            ],
        ),
        (
            "/garbled",
            vec![
                ("x-ratelimit-remaining", "none"),
                ("x-ratelimit-reset-in", "30"),
            ],
        ),
        (
            "/huge",
            vec![
                ("x-ratelimit-remaining", "0"),
                ("x-ratelimit-reset-in", "86400"),
            ],
        ),
    ] {
        let mut reply = ResponseTemplate::new(200).set_body_string("[]");
        for (name, value) in headers {
            reply = reply.insert_header(name, value);
        }
        Mock::given(path(route))
            .respond_with(reply)
            .mount(&server)
            .await;
    }
    let client = no_credential(&server.uri(), false);
    for route in ["no-reset-in", "epoch", "garbled", "no-reset-in"] {
        let _: serde_json::Value = client.get_json(route).await.unwrap();
    }
    let _: serde_json::Value = client.get_json("huge").await.unwrap();
    match client.get_json::<serde_json::Value>("epoch").await {
        Err(AdapterError::Throttled {
            retry_after: Some(wait),
        }) => assert!(wait <= Duration::from_secs(60), "{wait:?}"),
        other => panic!("{other:?}"),
    }
}

/// A 503 without `Retry-After` from a service that answers overload with
/// 503 pauses every caller briefly, for two seconds (`MusicBrainz` sends
/// such 503s at its 1 req/s limit, and the pause holds every member).
#[tokio::test]
async fn a_503_without_retry_after_pauses_two_seconds() {
    let server = MockServer::start().await;
    Mock::given(path("/busy"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let strict = no_credential(&server.uri(), true);
    assert_eq!(
        strict.get_json::<serde_json::Value>("busy").await,
        Err(AdapterError::Throttled {
            retry_after: Some(Duration::from_secs(2))
        })
    );
    let paused = strict.throttled_for().unwrap();
    assert!(paused <= Duration::from_secs(2), "{paused:?}");
    // Meanwhile the next call fails without a request.
    assert!(matches!(
        strict.get_json::<serde_json::Value>("busy").await,
        Err(AdapterError::Throttled { .. })
    ));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

/// The Cover Art Archive's 307 goes to `archive.org`, whose 302 goes to a
/// storage host: with `get_bytes_redirected` only requests to the client's
/// own origin take from its budget, hops to other origins do not (each
/// host has its own limits). A hop back to the client's own origin still
/// does. `get_bytes_anonymous` (a catalog's images on its CDN) keeps every
/// hop on the budget.
#[tokio::test]
async fn only_requests_to_the_clients_own_origin_take_from_its_budget() {
    let archive = MockServer::start().await;
    let storage = MockServer::start().await;
    let download = format!("{}/download/cover.jpg", storage.uri());
    let image = format!("{}/items/cover.jpg", storage.uri());
    let home = format!("{}/files/cover.jpg", archive.uri());
    Mock::given(path("/rg/front-250"))
        .respond_with(ResponseTemplate::new(307).insert_header("location", download.as_str()))
        .mount(&archive)
        .await;
    Mock::given(path("/rg/home"))
        .respond_with(ResponseTemplate::new(307).insert_header("location", home.as_str()))
        .mount(&archive)
        .await;
    Mock::given(path("/download/cover.jpg"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", image.as_str()))
        .mount(&storage)
        .await;
    Mock::given(path("/items/cover.jpg"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/jpeg")
                .set_body_bytes(vec![1, 2, 3]),
        )
        .mount(&storage)
        .await;
    // Two requests per minute, waiting at most 50 ms.
    let budgeted = || {
        ServiceClient::with_options(
            &DESCRIPTOR,
            Endpoint {
                base_url: Url::parse(&archive.uri()).unwrap(),
                auth: AuthScheme::None,
                credential: SecretString::from(String::new()),
            },
            ClientOptions {
                rate_limit: RateLimit {
                    requests: 2,
                    per: Duration::from_mins(1),
                },
                unavailable_is_throttle: true,
                max_wait: Some(Duration::from_millis(50)),
                private_content: false,
            },
        )
        .unwrap()
    };
    let client = budgeted();
    // Three requests, one of them to the archive: one unit of the budget.
    let cover = client
        .get_bytes_redirected("rg/front-250", None, 1024, |_| true)
        .await
        .unwrap();
    assert_eq!(cover.body, [1, 2, 3]);
    assert_eq!(storage.received_requests().await.unwrap().len(), 2);
    // The second unit goes to this request; its hop back to the archive
    // finds the budget used up.
    assert!(matches!(
        client
            .get_bytes_redirected("rg/home", None, 1024, |_| true)
            .await,
        Err(AdapterError::Throttled { .. })
    ));
    assert_eq!(archive.received_requests().await.unwrap().len(), 2);
    // Anonymous fetches meter every hop: the third request (the image)
    // finds the budget of two used up.
    assert!(matches!(
        budgeted()
            .get_bytes_anonymous("rg/front-250", &[], None, 1024, |_| true)
            .await,
        Err(AdapterError::Throttled { .. })
    ));
    assert_eq!(storage.received_requests().await.unwrap().len(), 3);
}

// ------------------------------------------------- stale-while-revalidate

/// A cache that knows how old its bodies are (`age` for every body).
#[derive(Debug, Default)]
struct AgedCache {
    entries: std::sync::Mutex<std::collections::HashMap<String, (Vec<u8>, Duration)>>,
    age: std::sync::Mutex<Duration>,
}

impl starr_adapter_kit::ResponseCache for AgedCache {
    fn get<'a>(&'a self, key: &'a str) -> starr_adapter_kit::BoxFuture<'a, Option<Vec<u8>>> {
        let hit = self
            .entries
            .lock()
            .unwrap()
            .get(key)
            .map(|(b, _)| b.clone());
        Box::pin(async move { hit })
    }

    fn get_with_age<'a>(
        &'a self,
        key: &'a str,
    ) -> starr_adapter_kit::BoxFuture<'a, Option<starr_adapter_kit::AgedBody>> {
        let age = *self.age.lock().unwrap();
        let hit =
            self.entries
                .lock()
                .unwrap()
                .get(key)
                .map(|(body, _)| starr_adapter_kit::AgedBody {
                    body: body.clone(),
                    age,
                });
        Box::pin(async move { hit })
    }

    fn put<'a>(
        &'a self,
        key: &'a str,
        body: &'a [u8],
        ttl: Duration,
    ) -> starr_adapter_kit::BoxFuture<'a, ()> {
        self.entries
            .lock()
            .unwrap()
            .insert(key.to_owned(), (body.to_vec(), ttl));
        Box::pin(async {})
    }
}

/// A cache that does not know when it stored a body (only `get`).
#[derive(Debug, Default)]
struct AgelessCache(std::sync::Mutex<Option<Vec<u8>>>);

impl starr_adapter_kit::ResponseCache for AgelessCache {
    fn get<'a>(&'a self, _key: &'a str) -> starr_adapter_kit::BoxFuture<'a, Option<Vec<u8>>> {
        let hit = self.0.lock().unwrap().clone();
        Box::pin(async move { hit })
    }

    fn put<'a>(
        &'a self,
        _key: &'a str,
        body: &'a [u8],
        _ttl: Duration,
    ) -> starr_adapter_kit::BoxFuture<'a, ()> {
        *self.0.lock().unwrap() = Some(body.to_vec());
        Box::pin(async {})
    }
}

const MONTH: starr_adapter_kit::CachePolicy = starr_adapter_kit::CachePolicy {
    min_ttl: Duration::from_hours(30 * 24),
    max_ttl: Duration::from_hours(30 * 24),
};

/// A body stored under the caller's key (not the request's) is read back
/// with its age; a cache that does not know ages answers no aged read (so
/// such reads fetch).
#[tokio::test]
async fn bodies_stored_under_a_key_are_read_back_with_their_age() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/ws/2/release-group"))
        .and(query_param("artist", "x"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"n": 1}"#))
        .expect(2)
        .mount(&server)
        .await;
    let client = no_credential(&server.uri(), true);
    let query = [("artist", "x".to_owned())];
    let cache = AgedCache::default();
    let fetched: serde_json::Value = client
        .get_json_stored("ws/2/release-group", &query, "swr:rg", (&cache, MONTH))
        .await
        .unwrap();
    assert_eq!(fetched["n"], 1);
    {
        let entries = cache.entries.lock().unwrap();
        assert_eq!(entries.keys().collect::<Vec<_>>(), ["swr:rg"]);
        assert_eq!(entries["swr:rg"].1, MONTH.max_ttl);
    }
    *cache.age.lock().unwrap() = Duration::from_hours(36);
    let (value, age) = client
        .get_json_cached_with_age::<serde_json::Value>("swr:rg", &cache)
        .await
        .unwrap();
    assert_eq!(
        (value["n"].as_u64(), age),
        (Some(1), Duration::from_hours(36))
    );
    assert!(
        client
            .get_json_cached_with_age::<serde_json::Value>("swr:other", &cache)
            .await
            .is_none()
    );
    // A body of another shape reads as nothing.
    assert!(
        client
            .get_json_cached_with_age::<Vec<u8>>("swr:rg", &cache)
            .await
            .is_none()
    );
    let ageless = AgelessCache::default();
    let _: serde_json::Value = client
        .get_json_stored("ws/2/release-group", &query, "swr:rg", (&ageless, MONTH))
        .await
        .unwrap();
    assert!(
        starr_adapter_kit::ResponseCache::get(&ageless, "swr:rg")
            .await
            .is_some()
    );
    assert!(
        client
            .get_json_cached_with_age::<serde_json::Value>("swr:rg", &ageless)
            .await
            .is_none()
    );
}

/// However many readers find a copy stale at once, one refresh runs per
/// key; another key refreshes on its own, and once a refresh ended (also
/// by failing) the key can be refreshed again.
#[tokio::test]
async fn a_key_is_refreshed_once_at_a_time() {
    let client = no_credential("http://127.0.0.1:9", true);
    let runs = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (release, gate) = tokio::sync::watch::channel(false);
    let refresh = |fail: bool| {
        let runs = std::sync::Arc::clone(&runs);
        let mut gate = gate.clone();
        async move {
            runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            gate.wait_for(|open| *open).await.unwrap();
            if fail {
                Err(AdapterError::Transient("down".to_owned()))
            } else {
                Ok(())
            }
        }
    };
    let started: Vec<bool> = (0..5)
        .map(|_| client.refresh_once("swr:a", refresh(true)))
        .collect();
    assert_eq!(started, [true, false, false, false, false]);
    assert!(client.refresh_once("swr:b", refresh(false)));
    release.send(true).unwrap();
    // Both ended: the failed one leaves its key free again.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !client.refresh_once("swr:a", refresh(false)) {
        assert!(
            std::time::Instant::now() < deadline,
            "the key stays claimed"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    while runs.load(std::sync::atomic::Ordering::SeqCst) < 3 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 3);
}

/// A refresh that panics frees its key too.
#[tokio::test]
async fn a_panicking_refresh_frees_its_key() {
    let client = no_credential("http://127.0.0.1:9", true);
    assert!(client.refresh_once("swr:a", async { panic!("refresh panicked") }));
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !client.refresh_once("swr:a", async { Ok(()) }) {
        assert!(
            std::time::Instant::now() < deadline,
            "the key stays claimed"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A client that treats 503 as "slow down" and waits at most `max_wait`.
fn bounded(uri: &str, unavailable_is_throttle: bool, max_wait: Duration) -> ServiceClient {
    ServiceClient::with_options(
        &DESCRIPTOR,
        Endpoint {
            base_url: Url::parse(uri).unwrap(),
            auth: AuthScheme::None,
            credential: SecretString::from(String::new()),
        },
        ClientOptions {
            rate_limit: DESCRIPTOR.budgets.rate_limit,
            unavailable_is_throttle,
            max_wait: Some(max_wait),
            private_content: false,
        },
    )
    .unwrap()
}

/// A read that earns a 503 with a pause shorter than the client's longest
/// wait (`MusicBrainz` when busy) waits the pause out and asks once more,
/// so a brief overload does not fail the page. Once only: a second 503
/// fails as throttled.
#[tokio::test]
async fn a_503_with_a_short_pause_is_retried_once() {
    let server = MockServer::start().await;
    Mock::given(path("/blip"))
        .respond_with(ResponseTemplate::new(503).insert_header("retry-after", "1"))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(path("/blip"))
        .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
        .mount(&server)
        .await;
    Mock::given(path("/down"))
        .respond_with(ResponseTemplate::new(503).insert_header("retry-after", "1"))
        .mount(&server)
        .await;
    let client = bounded(&server.uri(), true, Duration::from_secs(5));
    let started = std::time::Instant::now();
    let value: serde_json::Value = client.get_json("blip").await.unwrap();
    assert_eq!(value, serde_json::json!({}));
    assert!(started.elapsed() >= Duration::from_secs(1));
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
    assert_eq!(
        client.get_json::<serde_json::Value>("down").await,
        Err(AdapterError::Throttled {
            retry_after: Some(Duration::from_secs(1))
        })
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 4);
}

/// No retry where the pause is longer than the client waits, where 503 is
/// not "slow down", or for a write.
#[tokio::test]
async fn a_503_is_not_retried_for_a_long_pause_a_plain_service_or_a_write() {
    let server = MockServer::start().await;
    Mock::given(path("/busy"))
        .respond_with(ResponseTemplate::new(503).insert_header("retry-after", "30"))
        .mount(&server)
        .await;
    Mock::given(path("/blip"))
        .respond_with(ResponseTemplate::new(503).insert_header("retry-after", "1"))
        .mount(&server)
        .await;
    let strict = bounded(&server.uri(), true, Duration::from_secs(5));
    assert_eq!(
        strict.get_json::<serde_json::Value>("busy").await,
        Err(AdapterError::Throttled {
            retry_after: Some(Duration::from_secs(30))
        })
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
    let plain = bounded(&server.uri(), false, Duration::from_secs(5));
    assert!(matches!(
        plain.get_json::<serde_json::Value>("blip").await,
        Err(AdapterError::Transient(_))
    ));
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
    let writer = bounded(&server.uri(), true, Duration::from_secs(5));
    assert!(matches!(
        writer
            .post_json::<_, serde_json::Value>("blip", &serde_json::json!({}))
            .await,
        Err(AdapterError::Throttled { .. })
    ));
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

/// `MusicBrainz` usually sends its 503 without `Retry-After`: the short
/// default pause is waited out and the read asked once more.
#[tokio::test]
async fn a_503_without_retry_after_is_retried_once_where_the_client_waits() {
    let server = MockServer::start().await;
    Mock::given(path("/blip"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(path("/blip"))
        .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
        .mount(&server)
        .await;
    let client = bounded(&server.uri(), true, Duration::from_secs(10));
    let value: serde_json::Value = client.get_json("blip").await.unwrap();
    assert_eq!(value, serde_json::json!({}));
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_file_is_sent_as_a_form() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/cover"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let client = bearer(&server.uri());
    client
        .post_file("cover", "image", b"\x89PNG\r\n\0\xff")
        .await
        .unwrap();
    let requests = server.received_requests().await.unwrap();
    let request = &requests[0];
    let content_type = request.headers["content-type"].to_str().unwrap();
    let boundary = content_type
        .strip_prefix("multipart/form-data; boundary=")
        .unwrap();
    let mut expected = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"image\"; filename=\"image\"\r\n\
         Content-Type: application/octet-stream\r\n\r\n"
    )
    .into_bytes();
    expected.extend(b"\x89PNG\r\n\0\xff");
    expected.extend(format!("\r\n--{boundary}--\r\n").as_bytes());
    assert_eq!(request.body, expected);
    // A file that would end the form early is not sent.
    assert!(matches!(
        client
            .post_file("cover", "image", boundary.as_bytes())
            .await,
        Err(AdapterError::Rejected(_))
    ));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_large_list_has_its_own_time_and_size_limit() {
    let server = MockServer::start().await;
    Mock::given(path("/all"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(["an item"])
                .set_delay(Duration::from_millis(400)),
        )
        .mount(&server)
        .await;
    let client = bearer(&server.uri());
    let read = async |max_body, timeout| {
        client
            .get_json_large::<Vec<String>>("all", max_body, timeout)
            .await
    };
    let long = Duration::from_secs(20);
    assert_eq!(read(1024, long).await, Ok(vec!["an item".to_owned()]));
    let slow = read(1024, Duration::from_millis(50)).await;
    assert!(matches!(slow, Err(AdapterError::Transient(_))), "{slow:?}");
    let large = read(4, long).await;
    assert!(large.is_err(), "{large:?}");
}
