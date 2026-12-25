//! From the music server to the result: the worker's side with the real
//! binary as its child, against a local fake Navidrome.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use secrecy::SecretString;
use serde_json::json;
use starr_adapter_kit::{AuthScheme, Endpoint, LoginCredential, ServiceClient};
use starr_worker::adapters;
use starr_worker::audio::{AudioAnalyser, Outcome, Unreadable};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn client(base_url: &str) -> ServiceClient {
    let password = SecretString::from("throwaway-1".to_owned());
    let endpoint = Endpoint {
        base_url: Url::parse(base_url).unwrap(),
        auth: AuthScheme::Session("X-ND-Authorization"),
        credential: LoginCredential::encode("admin", &password),
    };
    ServiceClient::new(adapters::descriptor("navidrome").unwrap(), endpoint).unwrap()
}

/// Measures `file` as a track on the server; also how often it was fetched.
async fn measure(file: Vec<u8>) -> (Outcome, usize) {
    let server = MockServer::start().await;
    let login = json!({ "token": "session.token.1", "isAdmin": true });
    Mock::given(path("/auth/login"))
        .respond_with(ResponseTemplate::new(200).set_body_json(login))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/rest/stream"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(file, "audio/flac"))
        .mount(&server)
        .await;

    let data = std::env::temp_dir().join(format!("starr-source-{}", uuid::Uuid::new_v4()));
    let analyser = AudioAnalyser::new(PathBuf::from(env!("CARGO_BIN_EXE_starr")), &data);
    let source = adapters::audio_source("navidrome", client(&server.uri())).unwrap();
    let outcome = analyser.measure(&source, "track").await;
    if let Ok(left) = std::fs::read_dir(data.join("audio-tmp")) {
        assert_eq!(left.count(), 0);
    }
    let _ = std::fs::remove_dir_all(&data);
    let requests = server.received_requests().await.unwrap();
    let fetched = requests.iter().filter(|r| r.url.path() == "/rest/stream");
    (outcome, fetched.count())
}

fn fixture(name: &str) -> Vec<u8> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../starr-audio/tests/fixtures");
    std::fs::read(fixtures.join(name)).unwrap()
}

#[tokio::test]
async fn a_track_on_the_server_is_measured() {
    for (name, times) in [
        ("tone.flac", 1),
        ("tone.m4a", 1),
        ("tone-index-last.m4a", 2),
    ] {
        let (outcome, fetched) = measure(fixture(name)).await;
        let Outcome::Measured(sound) = outcome else {
            panic!("{name}: {outcome:?}")
        };
        let tonic = sound.analysis.key.map(|key| key.tonic);
        assert_eq!(tonic, Some(9), "{name}");
        assert!(sound.vector.is_some(), "{name}");
        assert_eq!(fetched, times, "{name}");
    }
}

#[tokio::test]
async fn a_file_that_is_no_audio_is_unreadable_for_good() {
    let (outcome, fetched) = measure(b"no audio at all".repeat(1_000)).await;
    let Outcome::Unreadable(Unreadable::Refused(reason)) = outcome else {
        panic!("{outcome:?}")
    };
    assert!(reason.starts_with("unreadable audio: "), "{reason}");
    assert_eq!(fetched, 1);
}

/// Small on the disk, large in memory: 8.8 million tags of three characters,
/// within the 64 MiB one step of the decoder may read.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn on_linux_a_file_that_needs_too_much_memory_ends_only_the_child() {
    let tags: u32 = 2_200_000;
    let mut block = Vec::new();
    block.extend(1_u32.to_le_bytes());
    block.push(b'x');
    block.extend(tags.to_le_bytes());
    for _ in 0..tags {
        block.extend(3_u32.to_le_bytes());
        block.extend(b"a=b");
    }
    let tone = fixture("tone.flac");
    // The marker and the stream info, which is not the last block now.
    let mut file = tone[..42].to_vec();
    file[4] = 0;
    let length = u32::try_from(block.len()).unwrap().to_be_bytes();
    for last in [0, 0, 0, 0x80] {
        file.extend([last | 4, length[1], length[2], length[3]]);
        file.extend(&block);
    }
    file.extend(&tone[42..]);
    let (outcome, _) = measure(file).await;
    assert_eq!(outcome, Outcome::Unreadable(Unreadable::Crashed));
}
