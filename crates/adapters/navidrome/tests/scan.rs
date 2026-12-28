//! Starting scans in Navidrome and seeing how they go, against answers
//! recorded from a throwaway 0.65.0 server (`fixtures/0.65.0/scan/`).
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use secrecy::SecretString;
use serde_json::json;
use starr_adapter_kit::{Endpoint, LoginCredential, ServiceClient};
use starr_adapter_navidrome::{AUTH, DESCRIPTOR, Navidrome};
use starr_core::adapters::{AdapterError, Capability};
use starr_core::scan::{Scan, ScanState};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "session.token.1";

fn recorded(file: &str) -> ResponseTemplate {
    let path = format!("{}/fixtures/0.65.0/scan/{file}", env!("CARGO_MANIFEST_DIR"));
    ResponseTemplate::new(200).set_body_string(std::fs::read_to_string(path).unwrap())
}

async fn server(route: &str, answer: ResponseTemplate) -> (Navidrome, MockServer) {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/auth/login"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "token": TOKEN, "isAdmin": true })),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(route))
        .respond_with(answer)
        .mount(&server)
        .await;
    let endpoint = Endpoint {
        base_url: Url::parse(&server.uri()).unwrap(),
        auth: AUTH,
        credential: LoginCredential::encode("mia", &SecretString::from("throwaway-1".to_owned())),
    };
    let navidrome = Navidrome::new(ServiceClient::new(&DESCRIPTOR, endpoint).unwrap());
    (navidrome, server)
}

async fn state(answer: ResponseTemplate) -> Result<ScanState, AdapterError> {
    let (navidrome, _server) = server("/rest/getScanStatus", answer).await;
    navidrome.scan_state(&[]).await
}

#[tokio::test]
async fn a_quick_scan_is_asked_for_with_the_login_in_the_body() {
    assert!(DESCRIPTOR.capabilities.contains(&Capability::Scan));
    let (navidrome, server) = server("/rest/startScan", recorded("start.json")).await;
    navidrome.start_scan(&["1".to_owned()]).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let start = requests.last().unwrap();
    assert_eq!(start.url.path(), "/rest/startScan");
    assert_eq!(start.url.query(), None);
    let form: HashMap<String, String> = url::form_urlencoded::parse(&start.body)
        .into_owned()
        .collect();
    assert_eq!(form["jwt"], TOKEN);
    assert_eq!(form["u"], "mia");
    // Neither a full scan nor only some folders.
    assert!(!form.contains_key("fullScan") && !form.contains_key("target"));
}

#[tokio::test]
async fn while_one_runs_nothing_is_said_about_the_one_before() {
    let running = ScanState {
        running: true,
        ..ScanState::default()
    };
    assert_eq!(state(recorded("scanning.json")).await, Ok(running));
}

#[tokio::test]
async fn an_ended_scan_tells_when_it_began() {
    let ended = ScanState {
        running: false,
        failed: false,
        last_began: Some("2026-12-28T16:19:13Z".parse().unwrap()),
    };
    assert_eq!(state(recorded("ended.json")).await, Ok(ended));
}

#[tokio::test]
async fn a_scan_of_some_folders_says_nothing_about_the_others() {
    let state = state(recorded("ended_some_folders.json")).await;
    assert_eq!(state, Ok(ScanState::default()));
}

#[tokio::test]
async fn a_scan_that_broke_off_or_erred_has_failed() {
    let failed = ScanState {
        failed: true,
        ..ScanState::default()
    };
    // The server was stopped while it scanned.
    assert_eq!(state(recorded("broken_off.json")).await, Ok(failed));
    let erred = json!({ "subsonic-response": { "status": "ok", "scanStatus": {
        "scanning": false, "lastScan": "2026-12-28T16:19:16Z", "scanType": "quick",
        "elapsedTime": 3_000_000_000_i64, "error": "library path /music does not exist",
    }}});
    let erred = ResponseTemplate::new(200).set_body_json(erred);
    assert_eq!(state(erred).await, Ok(failed));
}

#[tokio::test]
async fn a_server_that_never_scanned_says_no_time() {
    let new = json!({ "subsonic-response": { "status": "ok", "scanStatus": {
        "scanning": false, "count": 0, "folderCount": 0, "lastScan": "0001-01-01T00:00:00Z",
    }}});
    let new = ResponseTemplate::new(200).set_body_json(new);
    assert_eq!(state(new).await, Ok(ScanState::default()));
}

#[tokio::test]
async fn who_may_not_scan_is_refused_without_a_word_of_the_server() {
    let refusal = json!({ "subsonic-response": { "status": "failed", "error": {
        "code": 50, "message": "mia is not authorized for /music",
    }}});
    let refusal = ResponseTemplate::new(200).set_body_json(refusal);
    let (navidrome, _server) = server("/rest/startScan", refusal).await;
    let err = navidrome.start_scan(&[]).await.unwrap_err();
    assert!(matches!(err, AdapterError::Rejected(_)), "{err:?}");
    assert!(!err.to_string().contains("mia"), "{err}");
}
