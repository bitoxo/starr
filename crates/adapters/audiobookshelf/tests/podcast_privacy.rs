//! Feed URLs never reach logs or errors: private feeds carry a secret in
//! their URL, Audiobookshelf's podcast replies carry the feed URL, and its
//! error replies may echo it. Its own test binary: `tracing` caches
//! callsite interest per process, so a capturing subscriber next to tests
//! without one can miss events.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use serde_json::Value;
use starr_adapter_audiobookshelf::{AUTH, Audiobookshelf, DESCRIPTOR};
use starr_adapter_kit::contract::audiobookshelf::AbsFake;
use starr_core::source::{
    AddOutcome, AddRequest, FeedUrl, MonitorScope, NaturalKey, PodcastAdd, Source,
};
use tracing::Level;

const RECORDED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/2.38.0/recorded");
const LIBRARY: &str = "c4bd49eb-03f3-4f74-8517-a53933553195";
const FOLDER: &str = "5e359911-5f7f-4b45-be9f-5ff27a35b47c";
const SECRET: &str = "s3cret-feed-token";
const FEED: &str = "https://feeds.example.com/private/s3cret-feed-token/show.xml";

#[derive(Clone)]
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

fn read(name: &str) -> String {
    std::fs::read_to_string(format!("{RECORDED}/{name}")).unwrap()
}

fn request(id: u64, title: &str) -> AddRequest {
    AddRequest {
        key: NaturalKey::ItunesPodcast(id),
        quality_profile_id: 0,
        root_folder_path: "/podcasts".to_owned(),
        scope: MonitorScope::Item,
        search: true,
        minimum_availability: None,
        metadata_profile_id: None,
        podcast: Some(PodcastAdd {
            folder_id: FOLDER.to_owned(),
            title: title.to_owned(),
            feed_url: FeedUrl::new(FEED.to_owned()),
            image_url: None,
            author: None,
        }),
    }
}

#[tokio::test]
async fn feed_urls_reach_neither_logs_nor_errors() {
    let capture = Capture(Arc::new(Mutex::new(Vec::new())));
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let fake = AbsFake::start(
        &read("users.json"),
        &read("podcasts/libraries_source.json"),
        "fake-api-key-of-starr",
        "starr",
        &[],
    )
    .await;
    fake.echo_feed_in_errors();
    let source = || {
        Audiobookshelf::new(fake.client(&DESCRIPTOR, AUTH)).podcast_source(LIBRARY.to_owned(), None)
    };
    let mut shown: Vec<String> = Vec::new();

    // The feed cannot be read (404, echoing the URL): the podcast is
    // created (and reported so), the newest episode is not.
    let first = source().add(&request(1, "Show")).await;
    shown.push(format!("{first:?}"));
    assert!(matches!(first, Ok(AddOutcome::Added(_))));
    // A second create at the same path (the reply echoes the URL).
    fake.lose_podcast_answer();
    let second = source().add(&request(2, "Show")).await;
    shown.push(format!("{second:?}"));
    // Now the feed answers; the retry finds the podcast and downloads.
    let parsed: Value = serde_json::from_str(&read("podcasts/podcast_feed.json")).unwrap();
    fake.serve_feed(FEED, parsed["podcast"].clone());
    let retried = source().add(&request(1, "Show")).await;
    shown.push(format!("{retried:?}"));
    assert!(matches!(retried, Ok(AddOutcome::AlreadyExists(_))));
    for result in [
        source()
            .extend_monitoring(NaturalKey::ItunesPodcast(1), &MonitorScope::Item, true)
            .await,
        source()
            .stop_monitoring(NaturalKey::ItunesPodcast(1), &MonitorScope::Item)
            .await,
    ] {
        shown.push(format!("{result:?}"));
    }
    shown.push(format!(
        "{:?}",
        source().progress(NaturalKey::ItunesPodcast(1)).await
    ));
    shown.push(format!(
        "{:?}",
        source().lookup(NaturalKey::ItunesPodcast(1)).await
    ));

    let logs = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(!logs.is_empty(), "the capture works");
    assert!(!logs.contains(SECRET), "{logs}");
    for text in shown {
        assert!(!text.contains(SECRET), "{text}");
    }
}

#[tokio::test]
async fn a_library_listing_that_does_not_parse_never_quotes_a_feed() {
    let capture = Capture(Arc::new(Mutex::new(Vec::new())));
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let fake = AbsFake::start(
        &read("users.json"),
        &read("podcasts/libraries_source.json"),
        "fake-api-key-of-starr",
        "starr",
        &[],
    )
    .await;
    // An item of a shape Starr does not read (its id a number), next to
    // its feed URL.
    fake.seed_items(
        &serde_json::json!({ "results": [{
            "id": 7, "libraryId": LIBRARY, "folderId": FOLDER, "path": "/podcasts/x",
            "mediaType": "podcast",
            "media": { "metadata": { "title": "Show", "feedUrl": FEED } },
        }]})
        .to_string(),
    );
    let result = starr_core::library::Library::items(
        &Audiobookshelf::new(fake.client(&DESCRIPTOR, AUTH)),
        LIBRARY,
    )
    .await;
    let shown = format!("{result:?}");
    assert!(result.is_err(), "{shown}");
    assert!(!shown.contains(SECRET), "{shown}");
    let logs = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(!logs.contains(SECRET), "{logs}");
}
