//! Starting scans in Jellyfin and seeing how they go, against answers recorded
//! from a throwaway 12.4.0 server with two music libraries
//! (`fixtures/12.4.0/scan/`).
#![allow(clippy::unwrap_used)]

use secrecy::SecretString;
use starr_adapter_jellyfin::{AUTH, DESCRIPTOR, Jellyfin};
use starr_adapter_kit::{Endpoint, ServiceClient};
use starr_core::adapters::{AdapterError, Capability};
use starr_core::scan::{Scan, ScanState};
use url::Url;
use wiremock::matchers::{any, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const MUSIC: &str = "7e64e319657a9516ec78490da03edccb";
const MORE: &str = "7561a836d3eb3d067a9d09a4027bc86d";
const WHOLE_BEGAN: &str = "2026-12-28T16:18:32.7996143Z";

fn read(file: &str) -> String {
    let path = format!("{}/fixtures/12.4.0/scan/{file}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).unwrap()
}

async fn server(folders: &str, tasks: &str) -> (Jellyfin, MockServer) {
    let server = MockServer::start().await;
    for (route, file) in [
        ("/Library/VirtualFolders", folders),
        ("/ScheduledTasks", tasks),
    ] {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_string(read(file)))
            .mount(&server)
            .await;
    }
    Mock::given(method("POST"))
        .and(path(format!("/Items/{MUSIC}/Refresh")))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/Items/{MORE}/Refresh")))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let endpoint = Endpoint {
        base_url: Url::parse(&server.uri()).unwrap(),
        auth: AUTH,
        credential: SecretString::from("throwaway-key"),
    };
    (
        Jellyfin::new(ServiceClient::new(&DESCRIPTOR, endpoint).unwrap()),
        server,
    )
}

async fn state(folders: &str, tasks: &str, libraries: &[&str]) -> ScanState {
    let (adapter, _server) = server(folders, tasks).await;
    let libraries: Vec<String> = libraries.iter().map(|&id| id.to_owned()).collect();
    adapter.scan_state(&libraries).await.unwrap()
}

#[tokio::test]
async fn an_idle_server_tells_when_everything_was_last_scanned() {
    assert!(DESCRIPTOR.capabilities.contains(&Capability::Scan));
    let idle = state("folders_idle.json", "tasks_idle.json", &[MUSIC]).await;
    assert!(!idle.running && !idle.failed);
    assert_eq!(idle.last_began, Some(WHOLE_BEGAN.parse().unwrap()));
}

#[tokio::test]
async fn a_scan_of_a_watched_library_or_of_everything_runs() {
    let running = ScanState {
        running: true,
        ..ScanState::default()
    };
    let watched = state("folders_scanning.json", "tasks_idle.json", &[MUSIC]).await;
    assert_eq!(watched, running);
    let whole = state("folders_idle.json", "tasks_whole_server.json", &[MUSIC]).await;
    assert_eq!(whole, running);
    // Whatever else the server scans is no reason to wait.
    let other = state("folders_scanning.json", "tasks_idle.json", &["another"]).await;
    assert!(!other.running);
}

#[tokio::test]
async fn a_library_that_waits_for_its_turn_counts_as_running() {
    let more = state("folders_scanning.json", "tasks_idle.json", &[MORE]).await;
    assert!(more.running);
}

#[tokio::test]
async fn only_the_watched_libraries_are_scanned_for_what_is_new() {
    let (adapter, server) = server("folders_idle.json", "tasks_idle.json").await;
    adapter
        .start_scan(&[MUSIC.to_owned(), MORE.to_owned()])
        .await
        .unwrap();
    let requests = server.received_requests().await.unwrap();
    let sent: Vec<_> = requests.iter().map(|r| r.url.path().to_owned()).collect();
    assert_eq!(
        sent,
        [
            format!("/Items/{MUSIC}/Refresh"),
            format!("/Items/{MORE}/Refresh")
        ]
    );
    for request in &requests {
        assert_eq!(
            request.url.query(),
            Some("Recursive=true&MetadataRefreshMode=Default&ImageRefreshMode=Default")
        );
        assert!(!request.url.as_str().contains("throwaway-key"));
    }
}

#[tokio::test]
async fn a_refusal_is_an_error() {
    let (adapter, server) = server("folders_idle.json", "tasks_idle.json").await;
    server.reset().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    let libraries = [MUSIC.to_owned()];
    assert_eq!(
        adapter.start_scan(&libraries).await,
        Err(AdapterError::CredentialsInvalid)
    );
    assert_eq!(
        adapter.scan_state(&libraries).await,
        Err(AdapterError::CredentialsInvalid)
    );
}
