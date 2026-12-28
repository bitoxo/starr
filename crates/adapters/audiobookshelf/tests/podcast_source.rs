//! Audiobookshelf as the podcast source against the stateful local fake
//! (`starr_adapter_kit::contract::audiobookshelf`, never a real
//! Audiobookshelf), seeded from answers recorded from a disposable
//! Audiobookshelf 2.38.0 container (`fixtures/2.38.0/recorded/podcasts/`,
//! README there). Every trap verified there is a case here: creates dedupe
//! only by path, the same feed at another path is a second podcast, a new
//! subscription downloads nothing, `download-episodes` stores a second copy
//! of an episode that is already there, Audiobookshelf turns auto-download
//! off on its own after failed feed checks, and only admins subscribe.
#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use starr_adapter_audiobookshelf::{AUTH, Audiobookshelf, DESCRIPTOR, PodcastSource, feed_hash};
use starr_adapter_kit::contract::audiobookshelf::AbsFake;
use starr_adapter_kit::contract::media_server::Write;
use starr_core::adapters::AdapterError;
use starr_core::library::Library;
use starr_core::source::{
    AddOutcome, AddRequest, Deviation, FeedUrl, Files, Lookup, MonitorScope, NaturalKey,
    PodcastAdd, QueueState, Source, UnitId,
};

const RECORDED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/2.38.0/recorded");
const KEY: &str = "fake-api-key-of-starr";
const LIBRARY: &str = "c4bd49eb-03f3-4f74-8517-a53933553195";
const FOLDER: &str = "5e359911-5f7f-4b45-be9f-5ff27a35b47c";
const FOLDER_TWO: &str = "8ff4cd70-db3c-4f5a-a432-15bb972a4245";
const BOOKS: &str = "ba9c333c-56a4-4b22-8061-021351400ce5";
/// The recorded podcasts' iTunes ID and feed.
const SHOW_ONE: u64 = 1_000_000_101;
const RECORDED_FEED: &str = "http://host.docker.internal:18381/show-one.xml";
/// The oldest of the two recorded subscriptions of that feed.
const SHOW_ONE_ID: &str = "ce930f6d-6d76-445f-9354-2743a5d23164";
/// A private feed: its URL carries a secret that must never show.
const FEED: &str = "https://feeds.example.com/private/s3cret-feed-token/show-one.xml";
/// Another show's feed.
const SHOW_TWO_FEED: &str = "https://feeds.example.com/show-two.xml";

fn read(name: &str) -> String {
    std::fs::read_to_string(format!("{RECORDED}/{name}")).unwrap()
}

fn recorded(name: &str) -> Value {
    serde_json::from_str(&read(&format!("podcasts/{name}.json"))).unwrap()
}

async fn fake_as(key_user: &str) -> AbsFake {
    let fake = AbsFake::start(
        &read("users.json"),
        &read("podcasts/libraries_source.json"),
        KEY,
        key_user,
        &[],
    )
    .await;
    // The recorded feed (episodes in feed order 1, 3, 2), served under the
    // private URL and the recorded one.
    let parsed = recorded("podcast_feed")["podcast"].clone();
    fake.serve_feed(FEED, parsed.clone());
    fake.serve_feed(SHOW_TWO_FEED, parsed.clone());
    fake.serve_feed(RECORDED_FEED, parsed);
    fake
}

async fn fake() -> AbsFake {
    fake_as("starr").await
}

fn source(fake: &AbsFake, feed: Option<&str>) -> PodcastSource {
    Audiobookshelf::new(fake.client(&DESCRIPTOR, AUTH))
        .podcast_source(LIBRARY.to_owned(), feed.and_then(feed_hash))
}

fn key() -> NaturalKey {
    NaturalKey::ItunesPodcast(SHOW_ONE)
}

fn add_request(folder: &str) -> AddRequest {
    AddRequest {
        key: key(),
        quality_profile_id: 0,
        root_folder_path: "/podcasts".to_owned(),
        scope: MonitorScope::Item,
        search: true,
        minimum_availability: None,
        metadata_profile_id: None,
        podcast: Some(PodcastAdd {
            folder_id: folder.to_owned(),
            title: "Placeholder Show One".to_owned(),
            feed_url: FeedUrl::new(FEED.to_owned()),
            image_url: Some("https://is1-ssl.mzstatic.com/image/thumb/x/600x600bb.jpg".to_owned()),
            author: Some("Placeholder Host".to_owned()),
        }),
    }
}

/// The newest episode of the recorded feed (by publication date, not feed
/// order), as Audiobookshelf parsed it.
fn newest() -> Value {
    recorded("podcast_feed")["podcast"]["episodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["guid"] == "placeholder-show-one-ep3")
        .unwrap()
        .clone()
}

fn targets(writes: &[Write]) -> Vec<String> {
    writes
        .iter()
        .map(|w| format!("{} {}", w.method, w.target))
        .collect()
}

/// A podcast of another show at `path` (not ours: other iTunes ID, other
/// feed).
fn other_show(id: &str, library: &str, path: &str) -> String {
    json!({ "results": [{
        "id": id, "libraryId": library, "folderId": FOLDER, "path": path,
        "addedAt": 1, "mediaType": "podcast", "isMissing": false, "isInvalid": false,
        "media": {
            "autoDownloadEpisodes": false, "numEpisodes": 4,
            "metadata": { "title": "Another Show", "itunesId": "999",
                          "feedUrl": "https://feeds.example.com/another.xml" },
        },
    }]})
    .to_string()
}

#[tokio::test]
async fn lookup_finds_a_podcast_by_itunes_id_then_by_feed_and_the_oldest_wins() {
    let fake = fake().await;
    // Two subscriptions of the same feed and iTunes ID at different paths
    // (Audiobookshelf dedupes by path only).
    fake.seed_items(&read("podcasts/items_with_episodes.json"));
    let Lookup::InLibrary(item) = source(&fake, None).lookup(key()).await.unwrap() else {
        panic!("not found");
    };
    assert_eq!(item.remote_id, SHOW_ONE_ID);
    assert_eq!(item.key, key());
    assert_eq!(item.title, "Placeholder Show One");
    assert!(item.monitored, "auto-download is on");
    assert_eq!(item.root_folder_path.as_deref(), Some("/podcasts"));
    assert_eq!(item.units, vec![]);
    assert_eq!(
        source(&fake, None)
            .lookup(NaturalKey::ItunesPodcast(42))
            .await
            .unwrap(),
        Lookup::NotInLibrary
    );

    // Without an iTunes ID (an OPML or RSS import) only the feed finds it.
    for item in fake.items() {
        fake.edit_item(item["id"].as_str().unwrap(), |i| {
            i["media"]["metadata"]["itunesId"] = Value::Null;
        });
    }
    assert_eq!(
        source(&fake, None).lookup(key()).await.unwrap(),
        Lookup::NotInLibrary
    );
    let by_feed = source(&fake, Some(RECORDED_FEED)).lookup(key()).await;
    assert!(
        matches!(&by_feed, Ok(Lookup::InLibrary(item)) if item.remote_id == SHOW_ONE_ID),
        "{by_feed:?}"
    );
    // The same feed written differently is the same feed.
    let shouted = source(
        &fake,
        Some("HTTP://Host.Docker.Internal:18381/show-one.xml"),
    )
    .lookup(key())
    .await;
    assert!(matches!(shouted, Ok(Lookup::InLibrary(_))), "{shouted:?}");
    // Only GETs.
    assert_eq!(fake.writes().await, vec![]);
}

#[tokio::test]
async fn add_subscribes_with_auto_download_and_downloads_the_newest_episode_once() {
    let fake = fake().await;
    let abs = source(&fake, None);
    let outcome = abs.add(&add_request(FOLDER)).await.unwrap();
    let AddOutcome::Added(report) = outcome else {
        panic!("{outcome:?}");
    };
    assert!(report.written);
    assert_eq!(report.deviations, vec![]);
    assert!(report.item.monitored);
    assert_eq!(report.item.root_folder_path.as_deref(), Some("/podcasts"));
    let writes = fake.writes().await;
    assert_eq!(
        targets(&writes),
        [
            "POST /api/podcasts",
            "POST /api/podcasts/feed",
            format!(
                "POST /api/podcasts/{}/download-episodes",
                report.item.remote_id
            )
            .as_str(),
        ]
    );
    assert_eq!(
        writes[0].body,
        json!({
            "libraryId": LIBRARY,
            "folderId": FOLDER,
            "path": "/podcasts/Placeholder Show One",
            "media": {
                "metadata": {
                    "title": "Placeholder Show One",
                    "author": "Placeholder Host",
                    "feedUrl": FEED,
                    "imageUrl": "https://is1-ssl.mzstatic.com/image/thumb/x/600x600bb.jpg",
                    "itunesId": SHOW_ONE.to_string(),
                },
                "autoDownloadEpisodes": true,
            },
        }),
        "no maxEpisodesToKeep, schedule or episode limit: Audiobookshelf's defaults"
    );
    assert_eq!(writes[1].body, json!({ "rssFeed": FEED }));
    // The newest by publication date (the feed lists it second).
    assert_eq!(writes[2].body, json!([newest()]));
    let created = fake.item(&report.item.remote_id);
    assert_eq!(created["media"]["metadata"]["itunesId"], "1000000101");
    assert_eq!(created["media"]["autoDownloadEpisodes"], true);

    // Downloading: not there yet, one entry in the queue.
    let progress = abs.progress(key()).await.unwrap();
    assert_eq!(progress.files, Files::Movie { has_file: false });
    assert!(progress.queue.complete);
    assert_eq!(progress.queue.items.len(), 1);
    assert_eq!(progress.queue.items[0].state, QueueState::Downloading);
    // Downloaded: available.
    fake.finish_downloads();
    let progress = abs.progress(key()).await.unwrap();
    assert_eq!(progress.files, Files::Movie { has_file: true });
    assert!(progress.queue.items.is_empty() && progress.queue.complete);
    assert!(progress.item.monitored);
}

#[tokio::test]
async fn adding_again_or_retrying_never_subscribes_or_downloads_twice() {
    let fake = fake().await;
    let abs = source(&fake, None);
    let AddOutcome::Added(first) = abs.add(&add_request(FOLDER)).await.unwrap() else {
        panic!("not added");
    };
    // A second add finds the podcast: left untouched.
    let again = abs.add(&add_request(FOLDER)).await.unwrap();
    assert!(
        matches!(&again, AddOutcome::AlreadyExists(item) if item.remote_id == first.item.remote_id),
        "{again:?}"
    );
    // A retry while the episode still downloads: nothing new.
    let report = abs
        .extend_monitoring(key(), &MonitorScope::Item, true)
        .await
        .unwrap();
    assert!(!report.written);
    assert_eq!(report.deviations, vec![]);
    // And after it arrived: still nothing (it is there).
    fake.finish_downloads();
    abs.extend_monitoring(key(), &MonitorScope::Item, true)
        .await
        .unwrap();
    let writes = targets(&fake.writes().await);
    assert_eq!(
        writes
            .iter()
            .filter(|w| w.ends_with("/download-episodes"))
            .count(),
        1,
        "{writes:?}"
    );
    assert_eq!(
        writes.iter().filter(|w| *w == "POST /api/podcasts").count(),
        1
    );
    assert_eq!(fake.items().len(), 1);
    let episodes = &fake.item(&first.item.remote_id)["media"]["episodes"];
    assert_eq!(episodes.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_lost_create_answer_is_found_again_on_retry() {
    let fake = fake().await;
    fake.lose_podcast_answer();
    let abs = source(&fake, None);
    assert!(abs.add(&add_request(FOLDER)).await.is_err());
    // Audiobookshelf created it: the retry finds it, and the extend that
    // follows downloads the newest episode exactly once.
    let again = abs.add(&add_request(FOLDER)).await.unwrap();
    assert!(matches!(again, AddOutcome::AlreadyExists(_)), "{again:?}");
    abs.extend_monitoring(key(), &MonitorScope::Item, true)
        .await
        .unwrap();
    abs.extend_monitoring(key(), &MonitorScope::Item, true)
        .await
        .unwrap();
    assert_eq!(fake.items().len(), 1);
    assert_eq!(fake.downloads().len(), 1);
}

#[tokio::test]
async fn a_taken_path_gets_the_itunes_id_as_suffix() {
    let fake = fake().await;
    fake.seed_items(&other_show(
        "other-1",
        LIBRARY,
        "/podcasts/Placeholder Show One",
    ));
    let AddOutcome::Added(report) = source(&fake, None).add(&add_request(FOLDER)).await.unwrap()
    else {
        panic!("not added");
    };
    assert_eq!(
        fake.item(&report.item.remote_id)["path"],
        "/podcasts/Placeholder Show One-1000000101"
    );
    // One create: the listing showed the path taken.
    let writes = targets(&fake.writes().await);
    assert_eq!(
        writes.iter().filter(|w| *w == "POST /api/podcasts").count(),
        1
    );
}

#[tokio::test]
async fn a_path_taken_outside_the_library_is_retried_with_the_suffix() {
    let fake = fake().await;
    // Audiobookshelf checks paths across libraries; Starr only lists its own.
    fake.seed_items(&other_show(
        "book-1",
        BOOKS,
        "/podcasts-two/Placeholder Show One",
    ));
    let AddOutcome::Added(report) = source(&fake, None)
        .add(&add_request(FOLDER_TWO))
        .await
        .unwrap()
    else {
        panic!("not added");
    };
    assert_eq!(
        fake.item(&report.item.remote_id)["path"],
        "/podcasts-two/Placeholder Show One-1000000101"
    );
    assert_eq!(
        report.item.root_folder_path.as_deref(),
        Some("/podcasts-two")
    );
}

#[tokio::test]
async fn the_same_feed_under_another_path_is_found_before_creating() {
    let fake = fake().await;
    fake.seed_items(&read("podcasts/items_after_create.json"));
    for item in fake.items() {
        fake.edit_item(item["id"].as_str().unwrap(), |i| {
            i["media"]["metadata"]["itunesId"] = Value::Null;
            i["media"]["metadata"]["feedUrl"] = Value::String(FEED.to_owned());
        });
    }
    // Audiobookshelf would happily create a third copy: Starr does not.
    let outcome = source(&fake, None).add(&add_request(FOLDER)).await.unwrap();
    assert!(
        matches!(&outcome, AddOutcome::AlreadyExists(item) if item.remote_id == SHOW_ONE_ID),
        "{outcome:?}"
    );
    assert_eq!(fake.writes().await, vec![]);
}

#[tokio::test]
async fn an_existing_podcast_with_auto_download_off_gets_exactly_one_write() {
    let fake = fake().await;
    fake.seed_items(&read("podcasts/items_with_episodes.json"));
    fake.edit_item(SHOW_ONE_ID, |i| {
        i["media"]["autoDownloadEpisodes"] = Value::Bool(false);
    });
    let abs = source(&fake, None);
    let report = abs
        .extend_monitoring(key(), &MonitorScope::Item, true)
        .await
        .unwrap();
    assert!(report.written && report.item.monitored);
    assert_eq!(
        fake.writes().await,
        vec![Write {
            method: "PATCH".to_owned(),
            target: format!("/api/items/{SHOW_ONE_ID}/media"),
            body: json!({ "autoDownloadEpisodes": true }),
        }],
        "it has episodes: nothing downloaded"
    );
    // On already: nothing to write.
    let again = abs
        .extend_monitoring(key(), &MonitorScope::Item, true)
        .await
        .unwrap();
    assert!(!again.written);
    assert_eq!(fake.writes().await.len(), 1);
}

#[tokio::test]
async fn stop_turns_auto_download_off_and_deletes_nothing() {
    let fake = fake().await;
    fake.seed_items(&read("podcasts/items_with_episodes.json"));
    let abs = source(&fake, None);
    let report = abs
        .stop_monitoring(key(), &MonitorScope::Item)
        .await
        .unwrap();
    assert!(report.written);
    assert!(!report.item.monitored);
    assert_eq!(report.deviations, vec![]);
    assert_eq!(
        fake.writes().await,
        vec![Write {
            method: "PATCH".to_owned(),
            target: format!("/api/items/{SHOW_ONE_ID}/media"),
            body: json!({ "autoDownloadEpisodes": false }),
        }]
    );
    assert_eq!(fake.items().len(), 2, "nothing deleted");
    // Off already: nothing to write.
    let again = abs
        .stop_monitoring(key(), &MonitorScope::Item)
        .await
        .unwrap();
    assert!(!again.written);
    assert_eq!(fake.writes().await.len(), 1);
    // Not in the library.
    let missing = abs
        .stop_monitoring(NaturalKey::ItunesPodcast(42), &MonitorScope::Item)
        .await;
    assert!(
        matches!(missing, Err(AdapterError::NotFound(_))),
        "{missing:?}"
    );
}

#[tokio::test]
async fn auto_download_turned_off_by_audiobookshelf_reads_as_not_monitored() {
    let fake = fake().await;
    let abs = source(&fake, None);
    let AddOutcome::Added(report) = abs.add(&add_request(FOLDER)).await.unwrap() else {
        panic!("not added");
    };
    fake.finish_downloads();
    // 24 failed feed checks (recorded with the limit set to 2).
    let failing = recorded("item_feed_failing_auto_download_off");
    assert_eq!(failing["media"]["autoDownloadEpisodes"], false);
    fake.edit_item(&report.item.remote_id, |i| {
        i["media"]["autoDownloadEpisodes"] = Value::Bool(false);
    });
    let progress = abs.progress(key()).await.unwrap();
    assert!(!progress.item.monitored);
    assert_eq!(progress.files, Files::Movie { has_file: true });
}

/// An episode stored between the two reads shows as there, never as
/// "nothing there and nothing loading".
#[tokio::test]
async fn an_episode_stored_between_the_reads_is_not_missed() {
    let fake = fake().await;
    let abs = source(&fake, None);
    abs.add(&add_request(FOLDER)).await.unwrap();
    fake.finish_downloads_after_next_read();
    let progress = abs.progress(key()).await.unwrap();
    assert!(fake.downloads().is_empty(), "stored meanwhile");
    assert_eq!(progress.files, Files::Movie { has_file: true });
}

/// A library that is gone is a wrong setting, not a podcast that left it.
#[tokio::test]
async fn progress_in_a_library_that_is_gone_is_refused_not_not_found() {
    let fake = fake().await;
    let gone =
        Audiobookshelf::new(fake.client(&DESCRIPTOR, AUTH)).podcast_source("gone".to_owned(), None);
    let progress = gone.progress(key()).await;
    assert!(
        matches!(progress, Err(AdapterError::Rejected(_))),
        "{progress:?}"
    );
}

#[tokio::test]
async fn only_an_admin_key_subscribes_and_nothing_is_sent_without_one() {
    // `dave` is a plain user.
    let fake = fake_as("dave").await;
    let abs = source(&fake, None);
    let err = abs.add(&add_request(FOLDER)).await.unwrap_err();
    assert!(matches!(err, AdapterError::Rejected(_)), "{err:?}");
    fake.seed_items(&read("podcasts/items_with_episodes.json"));
    assert!(
        abs.extend_monitoring(key(), &MonitorScope::Item, true)
            .await
            .is_err()
    );
    assert!(
        abs.stop_monitoring(key(), &MonitorScope::Item)
            .await
            .is_err()
    );
    assert_eq!(fake.writes().await, vec![]);
}

#[tokio::test]
async fn podcasts_have_no_units_and_an_add_needs_its_podcast_details() {
    let fake = fake().await;
    fake.seed_items(&read("podcasts/items_with_episodes.json"));
    let abs = source(&fake, None);
    let units = MonitorScope::Units([UnitId::Season(1)].into());
    for result in [
        abs.extend_monitoring(key(), &units, false).await,
        abs.stop_monitoring(key(), &units).await,
    ] {
        assert!(
            matches!(result, Err(AdapterError::Rejected(_))),
            "{result:?}"
        );
    }
    let mut request = add_request(FOLDER);
    request.podcast = None;
    request.key = NaturalKey::ItunesPodcast(7);
    assert!(matches!(
        abs.add(&request).await,
        Err(AdapterError::Rejected(_))
    ));
    let mut movie = add_request(FOLDER);
    movie.key = NaturalKey::TmdbMovie(603);
    assert!(matches!(
        abs.add(&movie).await,
        Err(AdapterError::Rejected(_))
    ));
    // A folder of another library is refused before anything is sent.
    let mut elsewhere = add_request("3d1f9398-1673-49b5-9301-eec3dcf344d4");
    elsewhere.key = NaturalKey::ItunesPodcast(7);
    assert!(matches!(
        abs.add(&elsewhere).await,
        Err(AdapterError::Rejected(_))
    ));
    assert_eq!(fake.writes().await, vec![]);
}

#[tokio::test]
async fn the_queue_names_what_downloads_and_what_waits() {
    let fake = fake().await;
    fake.seed_items(&read("podcasts/items_with_episodes.json"));
    let abs = source(&fake, None);
    // Another podcast downloads first; ours waits behind it.
    let AddOutcome::Added(report) = source(&fake, None)
        .add(&{
            let mut r = add_request(FOLDER);
            r.key = NaturalKey::ItunesPodcast(77);
            r.podcast.as_mut().unwrap().title = "Placeholder Show Two".to_owned();
            // Not the same feed: show one's feed would find show one.
            r.podcast.as_mut().unwrap().feed_url = FeedUrl::new(SHOW_TWO_FEED.to_owned());
            r
        })
        .await
        .unwrap()
    else {
        panic!("not added");
    };
    assert_ne!(report.item.remote_id, SHOW_ONE_ID);
    // Show one has episodes but none in the fake's item: give it none and
    // ask for the newest.
    fake.edit_item(SHOW_ONE_ID, |i| {
        i["media"]["numEpisodes"] = json!(0);
    });
    abs.extend_monitoring(key(), &MonitorScope::Item, true)
        .await
        .unwrap();
    let mine = abs.progress(key()).await.unwrap();
    assert_eq!(mine.queue.items.len(), 1);
    assert_eq!(mine.queue.items[0].state, QueueState::Queued);
    assert_eq!(mine.queue.items[0].unit, None);
    let theirs = source(&fake, None)
        .progress(NaturalKey::ItunesPodcast(77))
        .await
        .unwrap();
    assert_eq!(theirs.queue.items[0].state, QueueState::Downloading);
}

#[tokio::test]
async fn podcast_libraries_list_podcast_libraries_with_their_folders() {
    let fake = fake().await;
    let abs = Audiobookshelf::new(fake.client(&DESCRIPTOR, AUTH));
    let listed = abs.podcast_libraries().await.unwrap();
    assert!(listed.complete);
    assert_eq!(listed.items.len(), 1, "books are no podcast library");
    let library = &listed.items[0];
    assert_eq!(library.id, LIBRARY);
    assert_eq!(library.name, "Podcasts");
    let folders: Vec<(&str, &str)> = library
        .folders
        .iter()
        .map(|f| (f.id.as_str(), f.path.as_str()))
        .collect();
    assert_eq!(
        folders,
        [(FOLDER, "/podcasts"), (FOLDER_TWO, "/podcasts-two")]
    );
}

#[tokio::test]
async fn inventory_leaves_out_podcasts_without_a_downloaded_episode() {
    let fake = fake().await;
    // Freshly subscribed: no episode yet. Available means one is there.
    fake.seed_items(&read("podcasts/items_after_create.json"));
    let abs = Audiobookshelf::new(fake.client(&DESCRIPTOR, AUTH));
    let listed = abs.items(LIBRARY).await.unwrap();
    assert!(listed.complete, "left out on purpose, not unread");
    assert!(listed.items.is_empty(), "{:?}", listed.items);
    // With episodes they are listed.
    let fake = self::fake().await;
    fake.seed_items(&read("podcasts/items_with_episodes.json"));
    let abs = Audiobookshelf::new(fake.client(&DESCRIPTOR, AUTH));
    let listed = abs.items(LIBRARY).await.unwrap();
    assert!(listed.complete);
    assert_eq!(listed.items.len(), 2);
}

/// The fake's rules, checked against what the container answered.
#[test]
fn the_fake_follows_the_recorded_answers() {
    let taken = recorded("podcast_create_path_taken");
    assert_eq!(taken["status"], 400);
    assert_eq!(taken["body"], "Podcast already exists");
    let second = recorded("podcast_create_same_feed_other_path");
    assert_eq!(
        second["path"], "/podcasts/Placeholder Show One-1000000101",
        "the same feed at another path is a second podcast"
    );
    let created = recorded("item_created");
    assert_eq!(created["media"]["metadata"]["itunesId"], "1000000101");
    assert_eq!(
        created["media"]["episodes"],
        json!([]),
        "nothing downloaded"
    );
    assert_eq!(recorded("podcast_create_not_admin")["status"], 403);
    assert_eq!(recorded("patch_media_not_admin")["status"], 403);
    // A second download of a downloaded episode is a second copy.
    let twice = recorded("item_duplicate_episode");
    let guids: Vec<&Value> = twice["media"]["episodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| &e["guid"])
        .collect();
    assert_eq!(guids.len(), 2);
    assert_eq!(guids[0], guids[1]);
    // The library queue while downloading, and idle.
    let running = recorded("episode_downloads_library");
    assert!(running["currentDownload"]["libraryItemId"].is_string());
    assert_eq!(running["queue"].as_array().unwrap().len(), 2);
    let idle = recorded("episode_downloads_library_idle");
    assert_eq!(idle, json!({ "queue": [] }));
    // The per-podcast list leaves the running download out.
    assert_eq!(recorded("downloads_a_running"), json!({ "downloads": [] }));
}

#[tokio::test]
async fn a_listing_that_never_completes_subscribes_nothing() {
    let fake = fake().await;
    fake.seed_items(&read("podcasts/items_after_create.json"));
    fake.overcount_items();
    let mut other = add_request(FOLDER);
    other.key = NaturalKey::ItunesPodcast(77);
    other.podcast.as_mut().unwrap().feed_url = FeedUrl::new(SHOW_TWO_FEED.to_owned());
    // Show one might be the item that did not arrive: nothing is created.
    assert!(matches!(
        source(&fake, None).add(&other).await,
        Err(AdapterError::Transient(_))
    ));
    assert_eq!(fake.writes().await, vec![]);
}

#[tokio::test]
async fn a_created_podcast_is_added_even_when_its_feed_cannot_be_read() {
    let fake = AbsFake::start(
        &read("users.json"),
        &read("podcasts/libraries_source.json"),
        KEY,
        "starr",
        &[],
    )
    .await;
    // No feed served: parsing it answers 404.
    let outcome = source(&fake, None).add(&add_request(FOLDER)).await.unwrap();
    let AddOutcome::Added(report) = outcome else {
        panic!("not added: {outcome:?}");
    };
    // Starr created it with auto-download on: a stop must revert that.
    assert!(report.written);
    assert!(report.item.monitored);
    assert_eq!(fake.downloads(), Vec::<serde_json::Value>::new());
    // Once the feed answers, asking again downloads the newest episode.
    fake.serve_feed(FEED, recorded("podcast_feed")["podcast"].clone());
    source(&fake, None)
        .extend_monitoring(key(), &MonitorScope::Item, true)
        .await
        .unwrap();
    assert_eq!(fake.downloads().len(), 1);
}

#[tokio::test]
async fn a_feed_larger_than_starr_reads_subscribes_and_says_so() {
    let fake = fake().await;
    fake.oversize_feeds();
    let abs = source(&fake, None);
    let AddOutcome::Added(report) = abs.add(&add_request(FOLDER)).await.unwrap() else {
        panic!("not added");
    };
    // Subscribed (a stop must revert it), the newest episode not asked for.
    assert!(report.written && report.item.monitored);
    assert_eq!(
        report.deviations,
        vec![Deviation::NewestEpisodeNotRequested]
    );
    assert_eq!(fake.downloads(), Vec::<Value>::new());
    // Asking again reports the same, and still succeeds.
    let again = abs
        .extend_monitoring(key(), &MonitorScope::Item, true)
        .await
        .unwrap();
    assert!(!again.written);
    assert_eq!(again.deviations, vec![Deviation::NewestEpisodeNotRequested]);
}

#[tokio::test]
async fn turning_auto_download_on_is_reported_even_when_the_download_fails() {
    let fake = fake().await;
    fake.seed_items(&read("podcasts/items_after_create.json"));
    let id = fake.items()[0]["id"].as_str().unwrap().to_owned();
    fake.edit_item(&id, |i| {
        i["media"]["autoDownloadEpisodes"] = Value::Bool(false);
    });
    fake.oversize_feeds();
    let report = source(&fake, None)
        .extend_monitoring(key(), &MonitorScope::Item, true)
        .await
        .unwrap();
    // Starr turned it on: the report must say so, or a stop would leave it.
    assert!(report.written && report.item.monitored);
    assert_eq!(
        report.deviations,
        vec![Deviation::NewestEpisodeNotRequested]
    );
}

#[tokio::test]
async fn podcast_writes_wait_for_a_verified_version() {
    // 2.26.0 is the oldest version the podcast writes were verified on.
    let fake = fake().await;
    fake.seed_items(&read("podcasts/items_after_create.json"));
    fake.serve_version("2.25.1");
    let abs = source(&fake, None);
    let refused =
        |r: &Result<_, AdapterError>| matches!(r, Err(AdapterError::VersionUnsupported { .. }));
    let mut other = add_request(FOLDER);
    other.key = NaturalKey::ItunesPodcast(77);
    other.podcast.as_mut().unwrap().feed_url = FeedUrl::new(SHOW_TWO_FEED.to_owned());
    assert!(refused(&abs.add(&other).await.map(|_| ())));
    assert!(refused(
        &abs.extend_monitoring(key(), &MonitorScope::Item, true)
            .await
            .map(|_| ())
    ));
    assert!(refused(
        &abs.stop_monitoring(key(), &MonitorScope::Item)
            .await
            .map(|_| ())
    ));
    assert_eq!(fake.writes().await, vec![]);
    // The oldest verified version writes.
    fake.serve_version("2.26.0");
    abs.stop_monitoring(key(), &MonitorScope::Item)
        .await
        .unwrap();
    assert_eq!(fake.writes().await.len(), 1);
}
