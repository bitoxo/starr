//! The budget of the operator's `MusicBrainz` service by host: the
//! public servers (`musicbrainz.org` and its subdomains) keep about one
//! request per second, any other host is the operator's own mirror and
//! gets [`MIRROR_RATE_LIMIT`]. Split mode shares either budget between web
//! and worker. The fakes run on `127.0.0.1`, a mirror host.
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use secrecy::SecretString;
use starr_adapter_kit::{Endpoint, ServiceClient};
use starr_adapter_musicbrainz::{
    AUTH, DESCRIPTOR, MAX_WAIT, MIRROR_RATE_LIMIT, RATE_LIMIT, client_options, is_public_host,
    service_options,
};
use starr_core::adapters::RateLimit;
use url::Url;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

fn url(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn rate(limit: RateLimit) -> f64 {
    f64::from(limit.requests) / limit.per.as_secs_f64()
}

#[test]
fn musicbrainz_org_and_its_subdomains_are_public() {
    for public in [
        "https://musicbrainz.org",
        "https://musicbrainz.org/",
        "http://musicbrainz.org:80/ws/2",
        "https://beta.musicbrainz.org",
        "https://test.musicbrainz.org",
        "https://a.b.musicbrainz.org",
        // The URL parser lowercases hosts.
        "https://MusicBrainz.ORG",
        "https://BETA.MusicBrainz.org",
        // A trailing dot names the same host in DNS.
        "https://musicbrainz.org.",
        "https://beta.musicbrainz.org.",
        "https://musicbrainz.org..",
        // Full-width letters map to the same ASCII host (IDNA).
        "https://ｍusicbrainz.org",
    ] {
        assert!(is_public_host(&url(public)), "{public} is public");
    }
}

#[test]
fn every_other_host_is_a_mirror() {
    for mirror in [
        "http://musicbrainz:5000",
        "http://localhost:5000",
        "http://192.168.1.20:5000",
        "http://127.0.0.1:5000",
        "http://[::1]:5000",
        "https://mb.example.net",
        "https://mirror.example.org/musicbrainz.org",
        "https://example.com/?host=musicbrainz.org",
        "https://musicbrainz.org@mirror.example.com",
        // Lookalikes are not musicbrainz.org.
        "https://musicbrainz.org.evil.com",
        "https://notmusicbrainz.org",
        "https://musicbrainz-org.example",
        "https://musicbrainz.com",
        "https://musicbrainz.org.local",
    ] {
        assert!(!is_public_host(&url(mirror)), "{mirror} is a mirror");
    }
}

#[test]
fn the_mirror_budget_is_ten_per_second_with_a_burst_of_five() {
    assert_eq!(MIRROR_RATE_LIMIT.requests, 5);
    assert!((rate(MIRROR_RATE_LIMIT) - 10.0).abs() < 1e-9);
}

#[test]
fn the_public_host_keeps_the_public_budget_and_a_mirror_gets_the_mirror_budget() {
    for percent in [100, 70, 30] {
        let public = service_options(&url("https://musicbrainz.org"), percent);
        assert_eq!(public, client_options(percent));
        let beta = service_options(&url("https://beta.musicbrainz.org"), percent);
        assert_eq!(beta, client_options(percent));

        let mirror = service_options(&url("http://musicbrainz:5000"), percent);
        assert_eq!(
            mirror.rate_limit,
            starr_adapter_kit::share_of(MIRROR_RATE_LIMIT, percent)
        );
        // Everything but the budget is as for the public server: 503
        // pauses every caller, a request waits at most `MAX_WAIT`.
        assert!(mirror.unavailable_is_throttle);
        assert_eq!(mirror.max_wait, Some(MAX_WAIT));
        assert!(!mirror.private_content);
    }
    assert_eq!(
        service_options(&url("https://musicbrainz.org"), 100).rate_limit,
        RATE_LIMIT
    );
    assert_eq!(
        service_options(&url("http://musicbrainz:5000"), 100).rate_limit,
        MIRROR_RATE_LIMIT
    );
}

#[test]
fn split_mode_shares_never_exceed_either_budget() {
    for base in ["https://musicbrainz.org", "http://musicbrainz:5000"] {
        let base = url(base);
        let whole = rate(service_options(&base, 100).rate_limit);
        let web = rate(service_options(&base, 70).rate_limit);
        let worker = rate(service_options(&base, 30).rate_limit);
        // Nanosecond rounding of the shared periods aside.
        assert!(web + worker <= whole * (1.0 + 1e-6), "{base}");
    }
}

/// Ten requests against a mirror finish in well under a second (burst 5,
/// then one every 100 ms); at the public budget they would take nine.
#[tokio::test]
async fn a_mirror_answers_ten_requests_without_the_public_throttle() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
        .mount(&server)
        .await;
    let base = url(&server.uri());
    let client = ServiceClient::with_options(
        &DESCRIPTOR,
        Endpoint {
            base_url: base.clone(),
            auth: AUTH,
            credential: SecretString::from(String::new()),
        },
        service_options(&base, 100),
    )
    .unwrap();

    let started = Instant::now();
    for _ in 0..10 {
        let _: serde_json::Value = client.get_json("ws/2/artist").await.unwrap();
    }
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "took {:?}",
        started.elapsed()
    );
}
