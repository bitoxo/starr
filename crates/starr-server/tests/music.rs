//! Music catalog: `MusicBrainz` as a service without a credential, the music
//! catalog role with its release-type relevance, Discover lanes from
//! `ListenBrainz`, search over artists and albums, and the artist and album
//! views (album requests: `music_requests.rs`). `MusicBrainz` and
//! `ListenBrainz` are `wiremock` fakes serving the adapter's hand-written
//! fixtures; nothing real is contacted.
#![allow(clippy::unwrap_used, clippy::type_complexity)]

mod common;

use axum::http::StatusCode;
use common::media::{TMDB_TOKEN, fake_tmdb, member, put, service};
use common::music::{NINJA_TUNE, music};
use common::services::{API_KEY, env, patch};
use common::{TestResponse, get, post};
use serde_json::{Value, json};
use wiremock::matchers::path;
use wiremock::{Mock, ResponseTemplate};

const RADIOHEAD: &str = "a74b1b7f-71a5-4011-9441-d0b5e4122711";
const OK_COMPUTER: &str = "b1392450-e666-3926-a536-22c65f834433";

fn titles(res: &TestResponse) -> Vec<&str> {
    res.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn musicbrainz_takes_no_key_and_offers_the_music_lists() {
    let env = env().await;
    let types = env.send(get("/api/v1/service-types")).await;
    let mb = types
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["typeId"] == "musicbrainz")
        .unwrap();
    assert_eq!(mb["needsCredential"], false);
    assert_eq!(mb["defaultBaseUrl"], "https://musicbrainz.org");
    assert_eq!(mb["categories"], json!(["music"]));
    let tmdb = types
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["typeId"] == "tmdb")
        .unwrap();
    assert_eq!(tmdb["needsCredential"], true);
    // A key given to MusicBrainz is refused: nothing secret goes there.
    let res = env
        .send(post(
            "/api/v1/services",
            json!({ "adapterType": "musicbrainz", "name": "MB", "baseUrl": "https://musicbrainz.org", "apiKey": API_KEY }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
    assert_eq!(res.code(), "validation.api_key");
    // Radarr still needs one.
    let res = env
        .send(post(
            "/api/v1/services",
            json!({ "adapterType": "radarr", "name": "R", "baseUrl": "http://radarr:7878" }),
        ))
        .await;
    assert_eq!(res.code(), "validation.api_key");
}

#[tokio::test]
async fn the_music_catalog_takes_release_types_and_no_source_yet() {
    let m = music(None).await;
    let categories = m.admin(get("/api/v1/categories")).await;
    let music = categories
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category"] == "music")
        .unwrap();
    assert_eq!(music["catalogFlow"], true);
    assert_eq!(music["requestFlow"], true);
    // Without Lidarr nobody can request yet.
    assert_eq!(music["requestsReady"], false);
    assert_eq!(music["catalogs"][0]["adapterType"], "musicbrainz");
    assert_eq!(music["discoverReady"], false);
    // Albums and EPs without secondary types, as the starting point.
    assert_eq!(
        music["defaultRelevance"]["releaseTypes"],
        json!(["album", "ep"])
    );
    assert_eq!(
        music["defaultRelevance"]["excludedSecondaryTypes"]
            .as_array()
            .unwrap()
            .len(),
        12
    );
    let url = format!(
        "/api/v1/categories/music/roles/{}/relevance",
        m.catalog_role
    );
    for body in [
        json!({ "originalLanguages": ["en"] }),
        json!({ "providerRegion": "CH" }),
        json!({ "excludedGenres": [1] }),
    ] {
        let res = m.admin(put(&url, body.clone())).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(res.code(), "validation.relevance_not_offered", "{body}");
    }
    let res = m
        .admin(put(
            &url,
            json!({ "releaseTypes": ["ep", "album", "ep"], "excludedSecondaryTypes": ["live"] }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["discoverReady"], true);
    assert_eq!(
        res.body["catalogs"][0]["relevance"]["releaseTypes"],
        json!(["album", "ep"])
    );
    // Music's source is Lidarr, never Radarr.
    let radarr = m
        .admin(post(
            "/api/v1/services",
            json!({ "adapterType": "radarr", "name": "Radarr", "baseUrl": "http://127.0.0.1:9", "apiKey": API_KEY }),
        ))
        .await;
    let radarr = radarr.body["service"]["id"].as_i64().unwrap();
    let res = m
        .admin(post(
            "/api/v1/categories/music/roles",
            json!({ "kind": "source", "serviceId": radarr }),
        ))
        .await;
    assert_eq!(res.code(), "categories.adapter_unsuited");
    // TMDB-only reference data is simply empty for MusicBrainz.
    let service = music["catalogs"][0]["serviceId"].as_i64().unwrap();
    let reference = m
        .admin(get(&format!(
            "/api/v1/services/{service}/catalog/reference"
        )))
        .await;
    assert_eq!(reference.status, StatusCode::OK, "{}", reference.raw);
    assert_eq!(reference.body["languages"], json!([]));
    // The preview shows the Trending lane, from ListenBrainz.
    let preview = m
        .admin(post(
            &format!("/api/v1/services/{service}/catalog/preview"),
            json!({ "kind": "album", "relevance": { "releaseTypes": ["album"] } }),
        ))
        .await;
    assert_eq!(preview.status, StatusCode::OK, "{}", preview.raw);
    assert_eq!(preview.body[0]["title"], "Monsters");
    assert_eq!(preview.body[0]["kind"], "album");
    assert_eq!(
        preview.body[0]["poster"],
        "326b4a29-dff5-4fab-87dc-efc1494001c6"
    );
}

#[tokio::test]
async fn members_discover_music_lanes_from_the_catalogs_own_lists() {
    let m = music(Some(
        json!({ "releaseTypes": ["album", "ep"], "excludedSecondaryTypes": ["live"] }),
    ))
    .await;
    let discover = m.mia(get("/api/v1/discover")).await;
    assert_eq!(discover.status, StatusCode::OK, "{}", discover.raw);
    let music = &discover.body[0];
    assert_eq!(music["category"], "music");
    assert_eq!(music["kind"], "album");
    assert_eq!(music["discoverReady"], true);
    // No source, no request flow: requests are closed.
    assert_eq!(music["requestable"], false);
    assert_eq!(
        music["lists"],
        json!(["trending", "fresh_releases", "popular"])
    );
    // What members are offered (and follows ask for): album and EP.
    assert_eq!(music["releaseTypes"], json!(["album", "ep"]));

    let trending = m.mia(get("/api/v1/discover/music/trending")).await;
    assert_eq!(trending.status, StatusCode::OK, "{}", trending.raw);
    assert_eq!(titles(&trending), ["Monsters", "After Hours"]);
    let card = &trending.body["items"][1];
    assert_eq!(card["kind"], "album");
    assert_eq!(card["id"], "78570bea-2a26-467c-a3db-c52723ceb394");
    assert_eq!(card["artist"], "The Weeknd");
    assert_eq!(card["poster"], "78570bea-2a26-467c-a3db-c52723ceb394");
    assert_eq!(card["status"], "new");
    assert_eq!(card["requestedByMe"], false);

    let fresh = m.mia(get("/api/v1/discover/music/fresh_releases")).await;
    assert_eq!(fresh.status, StatusCode::OK, "{}", fresh.raw);
    // The relevance's release types: the live album and the single stay out.
    assert_eq!(
        titles(&fresh),
        ["The Marvelous Real", "Profound Mysteries IV"]
    );
    assert_eq!(fresh.body["items"][0]["releaseType"], "ep");

    // TMDB lists are not music lists.
    let res = m.mia(get("/api/v1/discover/music/top_rated")).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert_eq!(res.code(), "discover.unknown_list");

    // The browser never gets a foreign URL, and every upstream request
    // carried Starr's agent and nothing else identifying.
    assert!(!trending.raw.contains("http"), "{}", trending.raw);
    for server in [&m.mb, &m.lb] {
        for request in server.received_requests().await.unwrap() {
            assert_eq!(
                request.headers.get("user-agent").unwrap(),
                starr_adapter_kit::USER_AGENT
            );
            assert!(request.headers.get("authorization").is_none());
        }
    }
}

/// The `ListenBrainz` popularity lookups (album search order, genre
/// lanes) so far.
async fn popularity_requests(lb: &wiremock::MockServer) -> usize {
    lb.received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/1/popularity/release-group")
        .count()
}

/// A cold search asks `MusicBrainz` twice (artists, albums) and
/// `ListenBrainz` once for the albums' listens; albums come most listened
/// first (the fake gives OKNOTOK more listens than OK Computer), artists in
/// `MusicBrainz` order. The repeat asks nobody.
#[tokio::test]
async fn search_finds_artists_and_albums() {
    let m = music(Some(json!({}))).await;
    let (mb_start, lb_start) = (
        mb_requests(&m.mb).await.len(),
        m.lb.received_requests().await.unwrap().len(),
    );
    for _ in 0..2 {
        let res = m.mia(get("/api/v1/search?query=ok%20computer")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        let kinds: Vec<&str> = res.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["artist", "artist", "album", "album"]);
        assert_eq!(
            titles(&res),
            [
                "Radiohead",
                "Radiohead Tribute Band",
                "OK Computer OKNOTOK 1997 2017",
                "OK Computer"
            ]
        );
        assert_eq!(res.body["items"][0]["poster"], Value::Null);
        assert_eq!(res.body["items"][3]["id"], OK_COMPUTER);
        assert_eq!(res.body["items"][3]["artist"], "Radiohead");
        assert_eq!(res.body["items"][3]["releaseType"], "album");
        // The secondary types the search has, for the preview card.
        assert_eq!(
            res.body["items"][2]["secondaryTypes"],
            json!(["compilation"])
        );
        assert_eq!(res.body["items"][3]["secondaryTypes"], Value::Null);
        assert_eq!(res.body["next"], 2);
        assert_eq!(res.body["unavailable"], json!([]));
        // Artists, albums and labels: three searches, once.
        assert_eq!(mb_requests(&m.mb).await.len(), mb_start + 3);
        assert_eq!(popularity_requests(&m.lb).await, 1);
        assert_eq!(m.lb.received_requests().await.unwrap().len(), lb_start + 1);
    }
}

/// `ListenBrainz` failing or slow never fails or holds up the search: it
/// answers in `MusicBrainz` order after at most the bounded wait.
#[tokio::test]
async fn a_search_without_listenbrainz_keeps_the_musicbrainz_order() {
    for slow in [false, true] {
        let m = music(Some(json!({}))).await;
        let answer = if slow {
            ResponseTemplate::new(200)
                .set_body_string("[]")
                .set_delay(std::time::Duration::from_secs(8))
        } else {
            ResponseTemplate::new(500)
        };
        Mock::given(path("/1/popularity/release-group"))
            .respond_with(answer)
            .with_priority(1)
            .mount(&m.lb)
            .await;
        let started = std::time::Instant::now();
        let res = m.mia(get("/api/v1/search?query=ok%20computer")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(4),
            "slow: {slow}, waited {:?}",
            started.elapsed()
        );
        assert_eq!(
            titles(&res),
            [
                "Radiohead",
                "Radiohead Tribute Band",
                "OK Computer",
                "OK Computer OKNOTOK 1997 2017"
            ]
        );
        assert_eq!(popularity_requests(&m.lb).await, 1);
    }
}

/// Title and "in the default view" of each album of an artist view.
fn view(res: &TestResponse) -> Vec<(&str, bool)> {
    res.body["albums"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            (
                a["title"].as_str().unwrap(),
                a["inDefaultView"].as_bool().unwrap(),
            )
        })
        .collect()
}

/// The `MusicBrainz` requests the fake received so far, as path and query.
async fn mb_requests(mb: &wiremock::MockServer) -> Vec<String> {
    mb.received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| {
            let url = &r.url;
            format!("{}?{}", url.path(), url.query().unwrap_or(""))
        })
        .collect()
}

/// The `ListenBrainz` requests for the artist page's listens so far.
async fn listens_requests(lb: &wiremock::MockServer) -> usize {
    lb.received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| {
            r.url
                .path()
                .starts_with("/1/popularity/top-release-groups-for-artist/")
        })
        .count()
}

/// Title and listens of each album of an artist view.
fn listens(res: &TestResponse) -> Vec<(&str, Option<u64>)> {
    res.body["albums"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| (a["title"].as_str().unwrap(), a["listens"].as_u64()))
        .collect()
}

/// A cold artist page asks `MusicBrainz` twice: the artist and one search
/// built from the relevance (0.6.0: the artist and up to three browse
/// pages, here two). A warm page asks nothing; "Show all" adds only the
/// browse pages, once.
#[tokio::test]
async fn a_cold_artist_page_costs_the_artist_and_one_search() {
    let m = music(Some(json!({
        "releaseTypes": ["album", "ep"],
        "excludedSecondaryTypes": [
            "compilation", "soundtrack", "spokenword", "interview", "audiobook",
            "audio_drama", "live", "remix", "dj_mix", "mixtape", "demo", "field_recording",
        ],
    })))
    .await;
    let page = format!("/api/v1/artists/{RADIOHEAD}");
    let start = mb_requests(&m.mb).await.len();
    let res = m.mia(get(&page)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let cold: Vec<String> = mb_requests(&m.mb).await.split_off(start);
    assert_eq!(cold.len(), 2, "{cold:#?}");
    assert!(
        cold[0].starts_with(&format!("/ws/2/artist/{RADIOHEAD}?")),
        "{cold:#?}"
    );
    assert!(cold[1].contains("query=arid%3A"), "{cold:#?}");
    assert!(
        cold.iter().all(|r| !r.contains("artist=")),
        "no browse: {cold:#?}"
    );
    assert_eq!(view(&res).len(), 4);
    // And `ListenBrainz` once, in parallel, for the listens.
    assert_eq!(listens_requests(&m.lb).await, 1);
    assert_eq!(
        listens(&res),
        [
            ("Next Album", None),
            ("A Moon Shaped Pool", Some(5_000_000)),
            ("OK Computer", Some(24_000_000)),
            ("Undated EP", None),
        ]
    );
    // Warm: from the cache.
    let res = m.mia(get(&page)).await;
    assert_eq!(mb_requests(&m.mb).await.len(), start + 2);
    assert_eq!(listens_requests(&m.lb).await, 1);
    assert_eq!(listens(&res)[2], ("OK Computer", Some(24_000_000)));
    // "Show all": the two browse pages (103 release groups), then cached;
    // the listens come from the cache too.
    for _ in 0..2 {
        let res = m.mia(get(&format!("{page}?all=true"))).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        assert_eq!(view(&res).len(), 6);
        assert!(
            listens(&res).contains(&("OK Computer", Some(24_000_000))),
            "{:?}",
            listens(&res)
        );
    }
    assert_eq!(listens_requests(&m.lb).await, 1);
    let all: Vec<String> = mb_requests(&m.mb).await.split_off(start + 2);
    assert_eq!(all.len(), 2, "{all:#?}");
    assert!(
        all.iter()
            .all(|r| r.contains(&format!("artist={RADIOHEAD}"))),
        "{all:#?}"
    );
    // `all=false` is the default view.
    let res = m.mia(get(&format!("{page}?all=false"))).await;
    assert_eq!(view(&res).len(), 4);
}

/// The `MusicBrainz` default-view searches the fake received so far.
async fn default_view_searches(mb: &wiremock::MockServer) -> usize {
    mb_requests(mb)
        .await
        .iter()
        .filter(|r| r.contains("query=arid%3A"))
        .count()
}

/// A repeat artist page whose stored discography is more than a day old
/// answers from it at once, while several members open it; the copy is
/// refreshed once in the background, and the page after that reads the
/// refreshed copy without a request.
#[tokio::test]
async fn a_stale_artist_page_answers_at_once_and_is_refreshed_once() {
    let m = music(Some(json!({
        "releaseTypes": ["album", "ep"],
        "excludedSecondaryTypes": [
            "compilation", "soundtrack", "spokenword", "interview", "audiobook",
            "audio_drama", "live", "remix", "dj_mix", "mixtape", "demo", "field_recording",
        ],
    })))
    .await;
    let page = format!("/api/v1/artists/{RADIOHEAD}");
    let res = m.mia(get(&page)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let warm = mb_requests(&m.mb).await.len();
    assert_eq!(default_view_searches(&m.mb).await, 1);
    let db = m.env.app.state.db.pool();
    sqlx::query(
        "UPDATE catalog_cache SET fetched_at = strftime('%Y-%m-%dT%H:%M:%fZ', fetched_at, '-25 hours')
         WHERE request LIKE '%release-group%'",
    )
    .execute(db)
    .await
    .unwrap();
    // `MusicBrainz` takes its time with the refresh.
    Mock::given(path("/ws/2/release-group"))
        .and(wiremock::matchers::query_param_contains("query", "arid:"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(common::music::fixture(
                    "ws2/search_release_group_default_view_radiohead.json",
                ))
                .set_delay(std::time::Duration::from_secs(2)),
        )
        .with_priority(1)
        .mount(&m.mb)
        .await;
    let started = std::time::Instant::now();
    let (a, b, c) = tokio::join!(m.mia(get(&page)), m.mia(get(&page)), m.mia(get(&page)));
    assert!(
        started.elapsed() < std::time::Duration::from_millis(1500),
        "waited for the refresh: {:?}",
        started.elapsed()
    );
    for res in [a, b, c] {
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        assert_eq!(view(&res).len(), 4);
    }
    // At most the refresh went out while the pages answered.
    let during: Vec<String> = mb_requests(&m.mb).await.split_off(warm);
    assert!(
        during.iter().all(|r| r.contains("query=arid%3A")) && during.len() <= 1,
        "{during:#?}"
    );
    // Exactly one refresh for three readers, stored fresh.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let (fresh,): (bool,) = sqlx::query_as(
            "SELECT fetched_at > strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 hour')
             FROM catalog_cache WHERE request LIKE '%query=arid%'",
        )
        .fetch_one(db)
        .await
        .unwrap();
        if fresh {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "never refreshed");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(default_view_searches(&m.mb).await, 2);
    assert_eq!(mb_requests(&m.mb).await.len(), warm + 1);
    let res = m.mia(get(&page)).await;
    assert_eq!(view(&res).len(), 4);
    assert_eq!(mb_requests(&m.mb).await.len(), warm + 1, "fresh again");
}

/// `ListenBrainz` failing or slow never fails or holds up the artist page:
/// it answers without listens, after at most the bounded wait.
#[tokio::test]
async fn an_artist_page_without_listenbrainz_shows_no_listens() {
    for slow in [false, true] {
        let m = music(Some(json!({
            "releaseTypes": ["album", "ep"],
            "excludedSecondaryTypes": [
                "compilation", "soundtrack", "spokenword", "interview", "audiobook",
                "audio_drama", "live", "remix", "dj_mix", "mixtape", "demo", "field_recording",
            ],
        })))
        .await;
        let answer = if slow {
            ResponseTemplate::new(200)
                .set_body_string("[]")
                .set_delay(std::time::Duration::from_secs(8))
        } else {
            ResponseTemplate::new(500)
        };
        Mock::given(path(format!(
            "/1/popularity/top-release-groups-for-artist/{RADIOHEAD}"
        )))
        .respond_with(answer)
        .with_priority(1)
        .mount(&m.lb)
        .await;
        let started = std::time::Instant::now();
        let res = m.mia(get(&format!("/api/v1/artists/{RADIOHEAD}"))).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(4),
            "slow: {slow}, waited {:?}",
            started.elapsed()
        );
        assert_eq!(view(&res).len(), 4);
        assert!(
            listens(&res).iter().all(|(_, n)| n.is_none()),
            "{:?}",
            listens(&res)
        );
        assert_eq!(listens_requests(&m.lb).await, 1);
    }
}

/// The wait for listens counts from the page's start: listens that arrive
/// after `MusicBrainz` answered, but within the wait, are still shown.
#[tokio::test]
async fn listens_arriving_after_musicbrainz_within_the_wait_are_shown() {
    let m = music(Some(json!({
        "releaseTypes": ["album", "ep"],
        "excludedSecondaryTypes": [
            "compilation", "soundtrack", "spokenword", "interview", "audiobook",
            "audio_drama", "live", "remix", "dj_mix", "mixtape", "demo", "field_recording",
        ],
    })))
    .await;
    Mock::given(path(format!(
        "/1/popularity/top-release-groups-for-artist/{RADIOHEAD}"
    )))
    .respond_with(
        ResponseTemplate::new(200)
            .set_body_string(common::music::fixture(
                "listenbrainz/top_release_groups_radiohead.json",
            ))
            .set_delay(std::time::Duration::from_millis(1200)),
    )
    .with_priority(1)
    .mount(&m.lb)
    .await;
    let res = m.mia(get(&format!("/api/v1/artists/{RADIOHEAD}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(listens(&res)[2], ("OK Computer", Some(24_000_000)));
}

/// An artist with nothing of the category's release types (only singles,
/// compilations and the like) would show an empty page: the default view
/// then falls back to the whole discography, every album outside the
/// default view, so the member sees what there is and "Show all" costs
/// nothing more.
#[tokio::test]
async fn an_artist_without_default_releases_shows_the_whole_discography() {
    let m = music(Some(
        json!({ "releaseTypes": ["broadcast"], "excludedSecondaryTypes": [] }),
    ))
    .await;
    let page = format!("/api/v1/artists/{RADIOHEAD}");
    let start = mb_requests(&m.mb).await.len();
    let res = m.mia(get(&page)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let shown = view(&res);
    assert_eq!(shown.len(), 6, "{shown:?}");
    assert!(shown.iter().all(|(_, default)| !default), "{shown:?}");
    // The artist, the empty search, the two browse pages.
    assert_eq!(mb_requests(&m.mb).await.len(), start + 4);
    let res = m.mia(get(&format!("{page}?all=true"))).await;
    assert_eq!(view(&res).len(), 6);
    assert_eq!(
        mb_requests(&m.mb).await.len(),
        start + 4,
        "all from the cache"
    );
}

#[tokio::test]
async fn artist_and_album_views_show_the_discography_and_album_facts() {
    let m = music(Some(
        json!({ "releaseTypes": ["album", "ep"], "excludedSecondaryTypes": ["live"] }),
    ))
    .await;
    let artist = m.mia(get(&format!("/api/v1/artists/{RADIOHEAD}"))).await;
    assert_eq!(artist.status, StatusCode::OK, "{}", artist.raw);
    assert_eq!(artist.body["name"], "Radiohead");
    assert_eq!(artist.body["category"], "music");
    assert_eq!(artist.body["requestable"], false);
    // The newest released album or EP stands in for an artist picture.
    assert_eq!(artist.body["cover"], "c4d5e6f7-0a1b-4c2d-8e3f-4a5b6c7d8e9f");
    // By default only the category's release types (album and EP, no live
    // albums here).
    assert_eq!(
        view(&artist),
        [
            ("Next Album", true),
            ("A Moon Shaped Pool", true),
            ("OK Computer", true),
            ("Undated EP", true),
        ]
    );
    // "Show all": the whole discography in the same shape.
    let all = m
        .mia(get(&format!("/api/v1/artists/{RADIOHEAD}?all=true")))
        .await;
    assert_eq!(all.status, StatusCode::OK, "{}", all.raw);
    assert_eq!(all.body["name"], "Radiohead");
    assert_eq!(all.body["cover"], artist.body["cover"]);
    assert_eq!(
        view(&all),
        [
            ("Next Album", true),
            ("Live at the Astoria", false),
            ("A Moon Shaped Pool", true),
            ("Daydreaming", false),
            ("OK Computer", true),
            ("Undated EP", true),
        ]
    );
    let albums = all.body["albums"].as_array().unwrap();
    assert_eq!(albums[1]["secondaryTypes"], json!(["live"]));
    assert_eq!(albums[3]["releaseType"], "single");

    let album = m.mia(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
    assert_eq!(album.status, StatusCode::OK, "{}", album.raw);
    assert_eq!(album.body["title"], "OK Computer");
    assert_eq!(album.body["artist"], "Radiohead & Friends");
    assert_eq!(album.body["artistId"], RADIOHEAD);
    assert_eq!(album.body["year"], 1997);
    assert_eq!(album.body["trackCount"], 14);
    assert_eq!(album.body["releaseType"], "album");
    assert_eq!(album.body["cover"], OK_COMPUTER);
    assert_eq!(album.body["status"], "new");
    assert_eq!(album.body["requestable"], false);
    // Tracklist, label and genres of the counted release, with the
    // MusicBrainz genre licence credited.
    let tracks = album.body["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 14);
    assert_eq!(
        tracks[0],
        json!({ "disc": 1, "discTitle": "", "position": 1, "title": "Airbag",
                "lengthSeconds": 284, "artist": null })
    );
    assert_eq!(tracks[13]["artist"], "Radiohead");
    assert_eq!(album.body["label"], "Parlophone");
    assert_eq!(
        album.body["labelId"],
        "df7d1c7f-ef95-425f-8eef-445b3d7bcbd9"
    );
    assert_eq!(
        album.body["tracklistRelease"],
        json!({ "date": "1997-05-21", "country": "GB", "releaseCount": 3 })
    );
    assert_eq!(album.body["genres"][0], "alternative rock");
    assert_eq!(album.body["attributions"][0]["source"], "MusicBrainz");
    assert_eq!(album.body["attributions"][0]["licence"], "CC BY-NC-SA 3.0");
    assert_eq!(
        artist.body["genres"],
        json!(["alternative rock", "art rock", "electronic"])
    );
    assert_eq!(artist.body["attributions"][0]["data"], "genres");

    // Non-canonical ids name nothing; the movie view takes no music.
    let res = m
        .mia(get(&format!(
            "/api/v1/albums/{}",
            OK_COMPUTER.to_uppercase()
        )))
        .await;
    assert_eq!(res.code(), "catalog.not_found");
    let res = m
        .mia(get(&format!("/api/v1/titles/album/{OK_COMPUTER}")))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    // No music requests without a source (Lidarr).
    let res = m
        .mia(post(
            "/api/v1/requests",
            json!({ "kind": "album", "titleId": OK_COMPUTER }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "requests.category_not_ready");
}

#[tokio::test]
async fn music_views_need_the_music_entitlement_and_a_ready_catalog() {
    let m = music(None).await;
    // Not ready: no relevance saved. Music is switched on, so it is not
    // ready rather than missing (an album opened from "My requests").
    let res = m.mia(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "discover.not_ready");
    let res = m.mia(get(&format!("/api/v1/artists/{RADIOHEAD}"))).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "discover.not_ready");
    let res = m.mia(get("/api/v1/discover/music/trending")).await;
    assert_eq!(res.code(), "discover.not_ready");
    // Noah is entitled to movies only: music switched on but not ready is
    // as unknown to him as anything he may not browse.
    let noah = member(
        &m.env,
        "noah",
        json!([{ "category": "movies", "enabled": true, "requestMode": "auto" }]),
    )
    .await;
    let res = get(&format!("/api/v1/albums/{OK_COMPUTER}"))
        .cookie(&noah.cookie)
        .send(&m.env.app)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert_eq!(res.code(), "discover.unavailable");
    // Ready, but Noah is entitled to movies only.
    let url = format!(
        "/api/v1/categories/music/roles/{}/relevance",
        m.catalog_role
    );
    assert_eq!(m.admin(put(&url, json!({}))).await.status, StatusCode::OK);
    let res = get(&format!("/api/v1/artists/{RADIOHEAD}"))
        .cookie(&noah.cookie)
        .send(&m.env.app)
        .await;
    assert_eq!(res.code(), "discover.unavailable");
    // Admins use their own views.
    let res = m.admin(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

/// A busy `MusicBrainz` must not hide movie results: catalogs fail on their
/// own, the search only when every catalog failed.
#[tokio::test]
async fn a_failing_music_catalog_does_not_hide_movie_results() {
    let m = music(Some(json!({}))).await;
    let tmdb = fake_tmdb().await;
    let tmdb_id = service(&m.env, "tmdb", &tmdb.uri(), TMDB_TOKEN).await;
    let res = m
        .admin(post(
            "/api/v1/categories/movies/roles",
            json!({ "kind": "catalog", "serviceId": tmdb_id }),
        ))
        .await;
    let role = res.body["catalogs"][0]["id"].as_i64().unwrap();
    m.admin(put(
        &format!("/api/v1/categories/movies/roles/{role}/relevance"),
        json!({}),
    ))
    .await;
    m.admin(patch(
        "/api/v1/categories/movies",
        json!({ "enabled": true }),
    ))
    .await;
    let lena = member(
        &m.env,
        "lena",
        json!([
            { "category": "movies", "enabled": true, "requestMode": "auto" },
            { "category": "music", "enabled": true, "requestMode": "auto" },
        ]),
    )
    .await;
    Mock::given(path("/ws/2/artist"))
        .respond_with(ResponseTemplate::new(503))
        .with_priority(1)
        .mount(&m.mb)
        .await;
    let res = get("/api/v1/search?query=inception")
        .cookie(&lena.cookie)
        .send(&m.env.app)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let kinds: Vec<&str> = res.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"movie"), "{kinds:?}");
    assert!(!kinds.contains(&"artist"), "{kinds:?}");
    // Music could not be searched: said so, not shown as "nothing found".
    assert_eq!(res.body["unavailable"], json!(["music"]));
    // Music alone: the failure shows, without a raw upstream error.
    let res = m.mia(get("/api/v1/search?query=x")).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.raw);
    assert_eq!(res.code(), "catalog.unavailable");
}

#[tokio::test]
async fn only_one_musicbrainz_can_be_connected() {
    let m = music(None).await;
    let res = m
        .admin(post(
            "/api/v1/services",
            json!({ "adapterType": "musicbrainz", "name": "MB 2", "baseUrl": "https://musicbrainz.org" }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "services.musicbrainz_exists");
}
/// Genre lanes: the music category lists the fixed genres with the licence
/// credit; a lane is empty until `catalog.refresh-lists` filled it, and
/// the web never asks `MusicBrainz` for it.
#[tokio::test]
async fn music_genre_lanes_come_from_the_background_refresh() {
    let m = music(Some(json!({}))).await;
    let discover = m.mia(get("/api/v1/discover")).await;
    let music = &discover.body[0];
    let genres: Vec<&str> = music["genres"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["id"].as_str().unwrap())
        .collect();
    assert_eq!(genres.len(), 12);
    assert_eq!(genres[..4], ["indie", "electronic", "jazz", "hip hop"]);
    assert_eq!(music["genres"][3]["name"], "Hip-Hop");
    assert_eq!(music["providers"], json!([]));
    // No release type chosen: every type is offered.
    assert_eq!(
        music["releaseTypes"],
        json!(["album", "single", "ep", "broadcast", "other"])
    );
    assert_eq!(
        music["attributions"],
        json!([{ "data": "genres", "source": "MusicBrainz", "licence": "CC BY-NC-SA 3.0",
                 "url": "https://creativecommons.org/licenses/by-nc-sa/3.0/" }])
    );

    let lane = "/api/v1/discover/music/genre?genre=rock";
    let res = m.mia(get(lane)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["items"], json!([]));
    assert_eq!(tagged(&m.mb).await, 0, "the web asked MusicBrainz");

    let res = m
        .admin(post(
            "/api/v1/jobs/catalog.refresh-lists/trigger",
            json!({}),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    m.env.drain().await;
    assert_eq!(tagged(&m.mb).await, 12);
    let res = m.mia(get(lane)).await;
    // Ranked by ListenBrainz listens; the release without any is dropped.
    assert_eq!(
        titles(&res),
        ["OK Computer OKNOTOK 1997 2017", "OK Computer"]
    );
    assert_eq!(res.body["next"], Value::Null);
    assert_eq!(tagged(&m.mb).await, 12, "read from the cache");
    // One page per lane; unknown genres and filters on lanes are refused.
    let res = m.mia(get(&format!("{lane}&page=2"))).await;
    assert_eq!(res.body["items"], json!([]));
    for path in [
        "/api/v1/discover/music/genre?genre=polka",
        "/api/v1/discover/music/trending?genre=rock",
    ] {
        let res = m.mia(get(path)).await;
        assert_eq!(res.code(), "validation.genre", "{path}: {}", res.raw);
    }
}

/// Design target: Discover music and the music category page on the first
/// view after a worker refresh cost the web process no upstream request.
/// `catalog.refresh-lists` refreshed the lanes (genre and `ListenBrainz`)
/// and warmed their covers in both card sizes into the image cache, so the
/// lanes come from the catalog cache and every cover from disk: no
/// `MusicBrainz`, `ListenBrainz` or Cover Art Archive request.
#[tokio::test]
async fn after_a_refresh_music_lanes_and_their_covers_cost_the_web_no_upstream_request() {
    use starr_adapter_musicbrainz::covers::CoverArchive;
    use starr_adapter_tmdb::images::ImageCdn;
    use starr_server::{ImageProxy, app};
    use starr_worker::image_cache::ImageCache;

    let mut m = music(Some(json!({}))).await;
    let caa = wiremock::MockServer::start().await;
    Mock::given(wiremock::matchers::path_regex(
        "^/release-group/[0-9a-f-]{36}/front-(250|500)$",
    ))
    .respond_with(
        ResponseTemplate::new(200)
            .insert_header("content-type", "image/jpeg")
            .set_body_bytes(b"JPEG".to_vec()),
    )
    .mount(&caa)
    .await;
    let images = common::services::KeyDir::new();
    // One process: the proxy and the worker share the archive client (one
    // budget) and the image cache.
    let covers = CoverArchive::with_base(url::Url::parse(&caa.uri()).unwrap(), 100).unwrap();
    let proxy = ImageProxy::new(
        ImageCdn::with_base(url::Url::parse("http://127.0.0.1:9/").unwrap()).unwrap(),
        covers.clone(),
        ImageCache::new(images.0.clone()),
    );
    m.env.app.state = m.env.app.state.clone().with_images(proxy);
    m.env.app.router = app(m.env.app.state.clone());
    m.env
        .worker_covers(ImageCache::new(images.0.clone()), covers);

    let res = m
        .admin(post(
            "/api/v1/jobs/catalog.refresh-lists/trigger",
            json!({}),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    m.env.drain().await;
    let upstream = async || {
        let mut n = 0;
        for server in [&m.mb, &m.lb, &caa] {
            n += server.received_requests().await.unwrap().len();
        }
        n
    };
    let after_refresh = upstream().await;
    assert!(
        !caa.received_requests().await.unwrap().is_empty(),
        "the worker warmed no cover"
    );

    let discover = m.mia(get("/api/v1/discover")).await;
    assert_eq!(discover.status, StatusCode::OK, "{}", discover.raw);
    let mut lanes: Vec<String> = ["trending", "fresh_releases", "popular"]
        .iter()
        .map(|l| format!("/api/v1/discover/music/{l}"))
        .collect();
    lanes.extend(starr_adapter_musicbrainz::GENRES.iter().map(|(g, _)| {
        format!(
            "/api/v1/discover/music/genre?genre={}",
            g.replace(' ', "%20")
        )
    }));
    let mut posters = std::collections::BTreeSet::new();
    for lane in &lanes {
        let res = m.mia(get(lane)).await;
        assert_eq!(res.status, StatusCode::OK, "{lane}: {}", res.raw);
        let items = res.body["items"].as_array().unwrap();
        assert!(!items.is_empty(), "{lane} is empty");
        posters.extend(
            items
                .iter()
                .filter_map(|i| i["poster"].as_str().map(str::to_owned)),
        );
    }
    assert!(posters.len() >= 3, "{posters:?}");
    for poster in &posters {
        for size in ["250", "500"] {
            let res = m
                .mia(get(&format!("/api/v1/images/caa/{size}/{poster}")))
                .await;
            assert_eq!(res.status, StatusCode::OK, "{poster} {size}: {}", res.raw);
            assert_eq!(res.raw, "JPEG");
        }
    }
    assert_eq!(upstream().await, after_refresh, "the web asked upstream");
}

/// `MusicBrainz` requests of genre lanes the fake received.
async fn tagged(mb: &wiremock::MockServer) -> usize {
    mb.received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.query().is_some_and(|q| q.contains("tag")))
        .count()
}

#[tokio::test]
async fn search_finds_labels() {
    let m = music(Some(json!({}))).await;
    let res = m.mia(get("/api/v1/search?query=Ninja%20Tune")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let labels: Vec<&Value> = res.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == "label")
        .collect();
    assert_eq!(labels.len(), 3, "{}", res.raw);
    assert_eq!(labels[0]["id"], NINJA_TUNE);
    assert_eq!(labels[0]["title"], "Ninja Tune");
    assert_eq!(labels[0]["status"], "new");
    assert_eq!(labels[0]["poster"], Value::Null);
    // The facts the label search already has, for the preview card.
    assert_eq!(labels[0]["labelType"], "Original Production");
    assert_eq!(labels[0]["country"], "GB");
    assert_eq!(labels[0]["year"], 1990);
    assert_eq!(labels[0]["dissolved"], Value::Null);
    assert_eq!(labels[0]["ended"], Value::Null, "absent while it runs");
    assert_eq!(labels[1]["labelType"], "Imprint");
    assert_eq!(labels[1]["year"], Value::Null);
    // Other kinds carry none of them.
    let other = res.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] != "label")
        .expect("an artist or album in the results");
    assert_eq!(other["labelType"], Value::Null);
    assert_eq!(other["ended"], Value::Null);
}

#[tokio::test]
async fn a_label_page_shows_the_label_and_its_own_newest_albums() {
    let m = music(Some(json!({ "releaseTypes": ["album", "ep"] }))).await;
    let res = m.mia(get(&format!("/api/v1/labels/{NINJA_TUNE}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let label = &res.body;
    assert_eq!(label["id"], NINJA_TUNE);
    assert_eq!(label["category"], "music");
    assert_eq!(label["name"], "Ninja Tune");
    assert_eq!(label["disambiguation"], "London\u{2010}based label");
    assert_eq!(label["labelType"], "Original Production");
    assert_eq!(label["country"], "GB");
    assert_eq!(label["founded"], 1990);
    assert_eq!(label["dissolved"], Value::Null);
    assert_eq!(label["ended"], false);
    // The category's types without secondary types or samplers, each
    // release group once, newest first, undated last.
    let albums = label["albums"].as_array().unwrap();
    let titles: Vec<&str> = albums
        .iter()
        .map(|a| a["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        [
            "Air / Lemonder / Viper",
            "Radical Frame",
            "Loner",
            "TRUE MAGIC",
            "Verbal",
            "Hed Phone Sex",
            "Return Of Brother Zen / Do Your Own Thing",
            "Runcome"
        ]
    );
    let frame = &albums[1];
    assert_eq!(frame["id"], "49e2c0e8-88e0-4282-ab92-0d1e51085b52");
    assert_eq!(frame["cover"], "49e2c0e8-88e0-4282-ab92-0d1e51085b52");
    assert_eq!(frame["year"], 2026);
    assert_eq!(frame["releaseDate"], "2026-09-18");
    assert_eq!(frame["releaseType"], "album");
    assert!(frame["artist"].as_str().is_some_and(|a| !a.is_empty()));
    assert!(frame["artistId"].as_str().is_some());
    assert_eq!(frame["status"], "new");
    assert_eq!(frame["requestedByMe"], false);
    assert_eq!(albums[7]["year"], Value::Null);
    // A second visit costs MusicBrainz nothing (a day's cache).
    let before = mb_requests(&m.mb).await.len();
    let again = m.mia(get(&format!("/api/v1/labels/{NINJA_TUNE}"))).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(mb_requests(&m.mb).await.len(), before);
}

#[tokio::test]
async fn a_label_is_never_requested_and_needs_the_music_catalog() {
    let m = music(None).await;
    // Not ready: no relevance saved.
    let res = m.mia(get(&format!("/api/v1/labels/{NINJA_TUNE}"))).await;
    assert_eq!(res.code(), "discover.not_ready");
    let url = format!(
        "/api/v1/categories/music/roles/{}/relevance",
        m.catalog_role
    );
    assert_eq!(m.admin(put(&url, json!({}))).await.status, StatusCode::OK);
    // Only canonical MBIDs name a label; the title route takes none.
    let res = m
        .mia(get(&format!(
            "/api/v1/labels/{}",
            NINJA_TUNE.to_uppercase()
        )))
        .await;
    assert_eq!(res.code(), "catalog.not_found");
    let res = m
        .mia(get(&format!("/api/v1/titles/label/{NINJA_TUNE}")))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = m.admin(get(&format!("/api/v1/labels/{NINJA_TUNE}"))).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    // Never requested, whatever the source.
    let res = m
        .mia(post(
            "/api/v1/requests",
            json!({ "kind": "label", "titleId": NINJA_TUNE }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
    assert_eq!(res.code(), "validation.kind");
}

#[tokio::test]
async fn a_label_page_is_unavailable_while_musicbrainz_is_busy() {
    let m = music(Some(json!({}))).await;
    let busy = "0d4c1a2b-3c4d-4e5f-8a9b-0c1d2e3f4a5b";
    Mock::given(path(format!("/ws/2/label/{busy}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": busy, "name": "Placeholder Records", "disambiguation": ""
        })))
        .mount(&m.mb)
        .await;
    Mock::given(path("/ws/2/release"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&m.mb)
        .await;
    let res = m.mia(get(&format!("/api/v1/labels/{busy}"))).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.raw);
    assert_eq!(res.code(), "catalog.unavailable");
}

/// Similar artists are artist cards, the closest first, read apart from the
/// artist page: `MusicBrainz` is asked nothing, neither for the row nor for
/// a card, and the second read asks nobody.
#[tokio::test]
async fn similar_artists_are_cards_without_a_musicbrainz_request() {
    let m = music(Some(json!({}))).await;
    let (before, lb_before) = (
        mb_requests(&m.mb).await.len(),
        m.lb.received_requests().await.unwrap().len(),
    );
    for _ in 0..2 {
        let res = m
            .mia(get(&format!("/api/v1/artists/{RADIOHEAD}/similar")))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        let artists = res.body["artists"].as_array().unwrap();
        let names: Vec<&str> = artists
            .iter()
            .map(|a| a["title"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "Close Neighbours",
                "Middle Ground",
                "Stadium Giants",
                "[re:lorem]",
                "Nobody Counted",
                "Zero Listeners",
            ]
        );
        assert_eq!(artists[0]["kind"], "artist");
        assert_eq!(artists[0]["id"], "a0000000-0000-4000-8000-000000000002");
        assert_eq!(artists[0]["status"], "new");
        assert_eq!(artists[0]["poster"], Value::Null);
    }
    assert_eq!(mb_requests(&m.mb).await.len(), before);
    let lb_after = m.lb.received_requests().await.unwrap().len();
    assert_eq!(lb_after - lb_before, 2);
}

/// The source failing is the row's problem only: the artist page answers.
#[tokio::test]
async fn failing_similar_artists_leave_the_artist_page_alone() {
    let m = music(Some(json!({}))).await;
    Mock::given(path("/similar-artists/json"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html></html>"))
        .with_priority(1)
        .mount(&m.lb)
        .await;
    let page = format!("/api/v1/artists/{RADIOHEAD}");
    let res = m.mia(get(&format!("{page}/similar"))).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.raw);
    assert_eq!(res.code(), "catalog.unavailable");
    let res = m.mia(get(&page)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
}

/// Similar artists follow the artist page's rules: music entitlement, a
/// ready category, a member session and an artist MBID.
#[tokio::test]
async fn similar_artists_need_the_music_entitlement_and_a_ready_catalog() {
    let m = music(None).await;
    let url = format!("/api/v1/artists/{RADIOHEAD}/similar");
    let res = m.mia(get(&url)).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "discover.not_ready");
    let relevance = format!(
        "/api/v1/categories/music/roles/{}/relevance",
        m.catalog_role
    );
    let res = m.admin(put(&relevance, json!({}))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let noah = member(
        &m.env,
        "noah",
        json!([{ "category": "movies", "enabled": true, "requestMode": "auto" }]),
    )
    .await;
    let res = get(&url).cookie(&noah.cookie).send(&m.env.app).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert_eq!(res.code(), "discover.unavailable");
    assert_eq!(m.admin(get(&url)).await.status, StatusCode::FORBIDDEN);
    let res = get(&url).send(&m.env.app).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{}", res.raw);
    for bad in ["deezer:399", "nope"] {
        let res = m.mia(get(&format!("/api/v1/artists/{bad}/similar"))).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{bad}: {}", res.raw);
        assert_eq!(res.code(), "catalog.not_found", "{bad}");
    }
    let asked = m.lb.received_requests().await.unwrap();
    assert!(
        asked
            .iter()
            .all(|r| r.url.path() != "/similar-artists/json"),
        "nobody refused reaches the source"
    );
}

/// Music switched on but never given a relevance: members still see music,
/// as switched on but not ready. Switched off, it is gone as before.
#[tokio::test]
async fn members_tell_music_not_ready_from_music_switched_off() {
    let m = music(None).await;
    let discover = m.mia(get("/api/v1/discover")).await;
    assert_eq!(discover.status, StatusCode::OK, "{}", discover.raw);
    assert_eq!(discover.body[0]["category"], "music");
    assert_eq!(discover.body[0]["enabled"], true, "{}", discover.raw);
    assert_eq!(discover.body[0]["discoverReady"], false, "{}", discover.raw);

    let res = m
        .admin(patch(
            "/api/v1/categories/music",
            json!({ "enabled": false }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let discover = m.mia(get("/api/v1/discover")).await;
    assert_eq!(discover.body[0]["enabled"], false, "{}", discover.raw);
    assert_eq!(discover.body[0]["discoverReady"], false, "{}", discover.raw);
    let res = m.mia(get(&format!("/api/v1/albums/{OK_COMPUTER}"))).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert_eq!(res.code(), "discover.unavailable");
}
