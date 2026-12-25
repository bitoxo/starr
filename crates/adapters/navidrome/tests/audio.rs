//! Reading a track's original file, against a local fake whose answers have
//! the shape of throwaway Navidrome 0.58.0 and 0.66.0 servers.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use secrecy::SecretString;
use serde_json::json;
use starr_adapter_kit::{Endpoint, LoginCredential, ServiceClient};
use starr_adapter_navidrome::{AUTH, DESCRIPTOR, Navidrome};
use starr_core::adapters::AdapterError;
use starr_core::audio::AudioSource;
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const PASSWORD: &str = "throwaway-1";
const TOKEN: &str = "session.token.1";
const SONG: &str = "4GeszYgn6cTxTY1inT1z27";

/// A server that knows one login and answers `/rest/stream` with `stream`.
async fn server(
    stream: impl Fn(&Request) -> ResponseTemplate + Send + Sync + 'static,
) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/auth/login"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "token": TOKEN, "isAdmin": true })),
        )
        .mount(&server)
        .await;
    Mock::given(path("/rest/stream"))
        .respond_with(stream)
        .mount(&server)
        .await;
    server
}

fn navidrome(server: &MockServer) -> Navidrome {
    let endpoint = Endpoint {
        base_url: Url::parse(&server.uri()).unwrap(),
        auth: AUTH,
        credential: LoginCredential::encode("mia", &SecretString::from(PASSWORD.to_owned())),
    };
    Navidrome::new(ServiceClient::new(&DESCRIPTOR, endpoint).unwrap())
}

fn audio(content_type: &str, body: &[u8]) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body, content_type)
}

fn refusal(code: u8, message: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "subsonic-response": {
        "status": "failed", "version": "1.16.1", "type": "navidrome",
        "serverVersion": "0.66.0 (759695ae)", "openSubsonic": true,
        "error": { "code": code, "message": message },
    }}))
}

async fn read(navidrome: &Navidrome) -> Result<Vec<u8>, AdapterError> {
    let mut transfer = navidrome.audio(SONG).await?;
    let mut file = Vec::new();
    while let Some(piece) = Navidrome::next(&mut transfer).await? {
        file.extend(piece);
    }
    Ok(file)
}

async fn count(server: &MockServer, path: &str) -> usize {
    let requests = server.received_requests().await.unwrap();
    requests.iter().filter(|r| r.url.path() == path).count()
}

#[tokio::test]
async fn the_original_file_is_asked_for_with_the_login_in_the_body() {
    let file: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let answer = file.clone();
    let server = server(move |_| audio("audio/flac", &answer)).await;
    let navidrome = navidrome(&server);
    assert_eq!(read(&navidrome).await.unwrap(), file);
    assert_eq!(read(&navidrome).await.unwrap(), file);
    assert_eq!(count(&server, "/auth/login").await, 1);

    let requests = server.received_requests().await.unwrap();
    for request in &requests {
        assert_eq!(request.url.query(), None);
        let address = request.url.as_str();
        assert!(
            !address.contains(TOKEN) && !address.contains(SONG),
            "{address}"
        );
    }
    let stream = requests.last().unwrap();
    assert_eq!(stream.method.as_str(), "POST");
    assert!(!stream.headers.contains_key("x-nd-authorization"));
    let form: HashMap<_, _> = url::form_urlencoded::parse(&stream.body)
        .into_owned()
        .collect();
    let expected = [
        ("u", "mia"),
        ("jwt", TOKEN),
        ("v", "1.16.1"),
        ("c", "starr"),
        ("f", "json"),
        ("id", SONG),
        ("format", "raw"),
    ];
    let expected: HashMap<_, _> = expected.map(|(k, v)| (k.to_owned(), v.to_owned())).into();
    assert_eq!(form, expected);
}

/// The Subsonic API says "wrong login" with status 200.
#[tokio::test]
async fn an_expired_session_is_renewed_once() {
    let asked = Mutex::new(0);
    let server = server(move |_| {
        let mut asked = asked.lock().unwrap();
        *asked += 1;
        if *asked == 2 {
            refusal(40, "Wrong username or password")
        } else {
            audio("audio/mp4", b"file")
        }
    })
    .await;
    // Two clients, since one may log in only once in 20 seconds.
    let first = navidrome(&server);
    assert_eq!(read(&first).await.unwrap(), b"file");
    assert!(matches!(
        read(&first).await,
        Err(AdapterError::Throttled { .. })
    ));
    assert_eq!(count(&server, "/rest/stream").await, 2);
    assert_eq!(count(&server, "/auth/login").await, 1);
    assert_eq!(read(&navidrome(&server)).await.unwrap(), b"file");
}

#[tokio::test]
async fn a_subsonic_error_is_no_audio_and_is_not_quoted() {
    let secret = "open /music/Secret Artist/Secret Song.flac: no such file or directory";
    let transient = AdapterError::Transient("POST rest/stream: Subsonic error 0".into());
    let cases = [
        (
            refusal(70, secret),
            AdapterError::NotFound("POST rest/stream: Subsonic error 70".into()),
        ),
        (refusal(0, secret), transient),
        (refusal(40, secret), AdapterError::CredentialsInvalid),
        (
            refusal(50, secret),
            AdapterError::Rejected("POST rest/stream: Subsonic error 50".into()),
        ),
        (
            audio("application/xml", b"<subsonic-response status=\"failed\"/>"),
            AdapterError::Unknown("POST rest/stream: an answer that is no audio".into()),
        ),
        (
            audio(
                "text/html; charset=utf-8",
                b"<!doctype html><title>Sign in</title>",
            ),
            AdapterError::Unknown("POST rest/stream: an answer that is no audio".into()),
        ),
        (
            ResponseTemplate::new(200)
                .set_body_bytes(vec![b'x'; 200_000])
                .insert_header("content-type", "application/json"),
            AdapterError::Unknown("POST rest/stream: an answer that is no audio".into()),
        ),
    ];
    for (answer, expected) in cases {
        let server = server(move |_| answer.clone()).await;
        assert_eq!(read(&navidrome(&server)).await, Err(expected));
    }
}

#[tokio::test]
async fn files_come_under_several_content_types() {
    for content_type in [
        "audio/mp4",
        "video/mp4",
        "application/ogg",
        "application/octet-stream",
        "Audio/FLAC",
    ] {
        let server = server(move |_| audio(content_type, b"file")).await;
        assert_eq!(
            read(&navidrome(&server)).await.unwrap(),
            b"file",
            "{content_type}"
        );
    }
}

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn no_log_line_holds_a_credential_or_a_track() {
    let capture = Capture::default();
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let echo = format!("{TOKEN} {PASSWORD} Secret Song");
    let answers = [
        audio("audio/flac", b"file"),
        refusal(0, &echo),
        ResponseTemplate::new(500).set_body_string(echo),
    ];
    for answer in answers {
        let server = server(move |_| answer.clone()).await;
        let _ = read(&navidrome(&server)).await;
    }
    let logs = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("rest/stream"), "{logs}");
    for secret in [TOKEN, PASSWORD, SONG, "Secret Song"] {
        assert!(!logs.contains(secret), "{logs}");
    }
}
