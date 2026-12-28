//! `MusicBrainz` adapter against `wiremock` fakes replaying
//! `fixtures/`. The fixtures are hand-written from the shapes in the
//! official documentation, **not recorded**: Starr's tests never call
//! `MusicBrainz`, `ListenBrainz` or the Cover Art Archive.
//!
//! - `fixtures/ws2/`: `/ws/2` JSON as in the `MusicBrainz` API docs
//!   ("Search", "Examples"): hyphenated keys, `score` as a string,
//!   `artist-credit` with `name`/`joinphrase`/`artist`. The browse keys
//!   `release-group-count`/`release-group-offset` are inferred from the
//!   documented release browse; the 404 body is undocumented, so the
//!   adapter decides on the status alone.
//! - `fixtures/listenbrainz/`: sitewide release-group statistics (204 when
//!   not computed yet), fresh releases, and an artist's top release groups
//!   (shape of one live read, see `fixtures/README.md`). The docs show the release
//!   objects without a wrapper; `payload.releases` is an assumption to
//!   verify with the first recording.
//! - The label fixtures (`fixtures/ws2/*label*`) are the exception: trimmed
//!   recordings of the public server (2026-12-12, see `fixtures/README.md`).
//! - The Cover Art Archive is faked inline (307 to the archive, 404 when no
//!   front image was chosen).
//!
//! Every mock requires Starr's exact User-Agent, so a request without it
//! fails the test.
#![allow(clippy::unwrap_used, clippy::too_many_lines)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use secrecy::SecretString;
use starr_adapter_kit::{ClientOptions, Endpoint, ResponseCache, ServiceClient};
use starr_adapter_musicbrainz::DiscographyRead::{FreshOnly, ServeStale};
use starr_adapter_musicbrainz::covers::CoverArchive;
use starr_adapter_musicbrainz::{
    AUTH, DESCRIPTOR, DISCOGRAPHY_CACHE, DISCOGRAPHY_FRESH, DISCOGRAPHY_KEY_PREFIX, EDITION_PAGES,
    GENRE_LANE_CACHE, GENRES, MusicBrainz, RATE_LIMIT, add_listens, client_options,
    listenbrainz_client,
};
use starr_core::adapters::{AdapterError, Probe, RateLimit, Version};
use starr_core::catalog::{
    Catalog, CatalogRef, Child, ExternalId, GenreRef, ListFilter, ListKind, ListQuery, MediaKind,
    Page, ReleaseType, Relevance, SearchQuery, SecondaryType,
};
use url::Url;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const USER_AGENT: &str = concat!(
    "Starr/",
    env!("CARGO_PKG_VERSION"),
    " ( https://github.com/bitoxo/starr )"
);
const RADIOHEAD: &str = "a74b1b7f-71a5-4011-9441-d0b5e4122711";
const OK_COMPUTER: &str = "b1392450-e666-3926-a536-22c65f834433";
const OK_COMPUTER_RELEASE: &str = "0b6b4ba0-d36f-47bd-b4ea-6a5b91842d29";

/// Fast enough that functional tests do not wait; the real budget is
/// tested on its own below.
const FAST: RateLimit = RateLimit {
    requests: 100,
    per: Duration::from_secs(1),
};

fn fixture(name: &str) -> String {
    let file = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{file}: {e}"))
}

fn json(name: &str) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("content-type", "application/json; charset=utf-8")
        .set_body_string(fixture(name))
}

fn mb_client(uri: &str, options: ClientOptions) -> ServiceClient {
    ServiceClient::with_options(
        &DESCRIPTOR,
        Endpoint {
            base_url: Url::parse(uri).unwrap(),
            auth: AUTH,
            credential: SecretString::from(String::new()),
        },
        options,
    )
    .unwrap()
}

fn fast() -> ClientOptions {
    ClientOptions {
        rate_limit: FAST,
        unavailable_is_throttle: true,
        max_wait: None,
        private_content: false,
    }
}

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 3).unwrap()
}

fn adapter(mb: &MockServer, lb: &MockServer) -> MusicBrainz {
    MusicBrainz::new(mb_client(&mb.uri(), fast()))
        .with_listenbrainz(
            ServiceClient::public_with("listenbrainz", fast(), Url::parse(&lb.uri()).unwrap())
                .unwrap(),
        )
        .with_listenbrainz_labs(
            ServiceClient::public_with("labs", fast(), Url::parse(&lb.uri()).unwrap()).unwrap(),
        )
        .with_today(today())
}

/// `GET <path>` with Starr's User-Agent.
fn get(p: &str) -> wiremock::MockBuilder {
    Mock::given(method("GET"))
        .and(path(p.to_owned()))
        .and(header("user-agent", USER_AGENT))
}

/// `GET /ws/2/<p>?fmt=json` with Starr's User-Agent.
fn ws(p: &str) -> wiremock::MockBuilder {
    get(&format!("/ws/2/{p}")).and(query_param("fmt", "json"))
}

fn album(id: &str) -> CatalogRef {
    CatalogRef {
        kind: MediaKind::Album,
        id: id.into(),
    }
}

fn artist(id: &str) -> CatalogRef {
    CatalogRef {
        kind: MediaKind::Artist,
        id: id.into(),
    }
}

fn titles(items: &[starr_core::catalog::CatalogEntry]) -> Vec<&str> {
    items.iter().map(|e| e.title.as_str()).collect()
}

/// Every request a fake received carried exactly Starr's agent and nothing
/// that could identify the operator (no credential, no cookie, no
/// referrer, no forwarded address).
async fn assert_only_starr_identifies(server: &MockServer) {
    for request in server.received_requests().await.unwrap() {
        let agent = request.headers.get("user-agent").unwrap();
        assert_eq!(agent.to_str().unwrap(), USER_AGENT);
        for name in [
            "authorization",
            "cookie",
            "referer",
            "from",
            "x-forwarded-for",
        ] {
            assert!(
                request.headers.get(name).is_none(),
                "{name} sent to {}",
                request.url
            );
        }
    }
}

/// Bodies with their lifetime, and how old the bodies under a key prefix
/// read ([`MemoryCache::age`]; new bodies are zero old).
#[derive(Debug, Default)]
struct MemoryCache(
    Mutex<HashMap<String, (Vec<u8>, Duration)>>,
    Mutex<Vec<(String, Duration)>>,
);

impl MemoryCache {
    /// From now on, bodies under keys starting with `prefix` read as
    /// `age` old (and as expired once that reaches their lifetime).
    fn age(&self, prefix: &str, age: Duration) {
        self.1.lock().unwrap().push((prefix.to_owned(), age));
    }

    fn age_of(&self, key: &str) -> Duration {
        self.1
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(prefix, _)| key.starts_with(prefix.as_str()))
            .map_or(Duration::ZERO, |(_, age)| *age)
    }
}

impl ResponseCache for MemoryCache {
    fn get<'a>(&'a self, key: &'a str) -> starr_adapter_kit::BoxFuture<'a, Option<Vec<u8>>> {
        let hit = self.0.lock().unwrap().get(key).map(|(b, _)| b.clone());
        Box::pin(async move { hit })
    }

    fn get_with_age<'a>(
        &'a self,
        key: &'a str,
    ) -> starr_adapter_kit::BoxFuture<'a, Option<starr_adapter_kit::AgedBody>> {
        let age = self.age_of(key);
        let hit = self
            .0
            .lock()
            .unwrap()
            .get(key)
            .filter(|(_, ttl)| age < *ttl)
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
        // A stored body is new again.
        self.1
            .lock()
            .unwrap()
            .push((key.to_owned(), Duration::ZERO));
        self.0
            .lock()
            .unwrap()
            .insert(key.to_owned(), (body.to_vec(), ttl));
        Box::pin(async {})
    }
}

#[test]
fn descriptor_declares_one_request_per_second_and_the_music_lists() {
    assert_eq!(DESCRIPTOR.type_id, "musicbrainz");
    assert_eq!(
        DESCRIPTOR.budgets.rate_limit,
        RateLimit {
            requests: 1,
            per: Duration::from_secs(1)
        }
    );
    assert_eq!(
        DESCRIPTOR.lists,
        [
            ListKind::Trending,
            ListKind::FreshReleases,
            ListKind::Popular
        ]
    );
    // 503 pauses everyone; the split shares never add up to more than the
    // budget.
    assert!(client_options(100).unavailable_is_throttle);
    assert_eq!(client_options(100).rate_limit, RATE_LIMIT);
    let rate = |l: RateLimit| f64::from(l.requests) / l.per.as_secs_f64();
    assert!(
        rate(client_options(70).rate_limit) + rate(client_options(30).rate_limit) <= 1.0 + 1e-9
    );
}

#[tokio::test]
async fn probe_reads_a_known_artist_with_starrs_agent() {
    let mb = MockServer::start().await;
    ws(&format!("artist/{RADIOHEAD}"))
        .respond_with(json("ws2/artist_radiohead.json"))
        .expect(1)
        .mount(&mb)
        .await;
    let report = MusicBrainz::new(mb_client(&mb.uri(), fast()))
        .probe()
        .await
        .unwrap();
    assert_eq!(report.version, Version::new(2, 0, 0, 0));
    assert_only_starr_identifies(&mb).await;
}

#[tokio::test]
async fn search_finds_artists_then_albums_with_escaped_text() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws("artist")
        .and(query_param("query", "ok\\/computer"))
        .and(query_param("limit", "25"))
        .and(query_param("offset", "0"))
        .respond_with(json("ws2/search_artist_radiohead.json"))
        .expect(1)
        .mount(&mb)
        .await;
    ws("release-group")
        .and(query_param("query", "ok\\/computer"))
        .and(query_param("offset", "0"))
        .respond_with(json("ws2/search_release_group_ok_computer.json"))
        .expect(1)
        .mount(&mb)
        .await;
    let page = adapter(&mb, &lb)
        .search(&SearchQuery {
            text: " ok/computer ",
            kinds: &[MediaKind::Artist, MediaKind::Album],
            page: 1,
            language: "en-US",
        })
        .await
        .unwrap();
    // The row without a valid MBID is dropped at the boundary.
    assert_eq!(
        titles(&page.items),
        [
            "Radiohead",
            "Radiohead Tribute Band",
            "OK Computer",
            "OK Computer OKNOTOK 1997 2017"
        ]
    );
    // 27 artists: there is a second page.
    assert_eq!(page.next, Some(2));
    let tribute = &page.items[1];
    assert_eq!(tribute.item.kind, MediaKind::Artist);
    assert_eq!(tribute.overview, "US tribute act");
    assert_eq!(tribute.poster, None);
    let ok = &page.items[2];
    assert_eq!(ok.item, album(OK_COMPUTER));
    assert_eq!(ok.release_date, NaiveDate::from_ymd_opt(1997, 5, 21));
    assert_eq!(ok.poster.as_deref(), Some(&*format!("caa:{OK_COMPUTER}")));
    let facts = ok.album.as_ref().unwrap();
    assert_eq!(facts.artist_credit, "Radiohead");
    assert_eq!(facts.artist.unwrap().to_string(), RADIOHEAD);
    assert_eq!(facts.primary_type, Some(ReleaseType::Album));
    let oknotok = page.items[3].album.as_ref().unwrap();
    assert_eq!(oknotok.secondary_types, [SecondaryType::Compilation]);
    assert_eq!(
        page.items[3].release_date,
        NaiveDate::from_ymd_opt(2017, 1, 1)
    );
    assert_only_starr_identifies(&mb).await;
}

#[tokio::test]
async fn search_asks_only_for_the_requested_kinds_and_blank_text_sends_nothing() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws("release-group")
        .respond_with(json("ws2/search_release_group_ok_computer.json"))
        .expect(1)
        .mount(&mb)
        .await;
    let mb_adapter = adapter(&mb, &lb);
    let page = mb_adapter
        .search(&SearchQuery {
            text: "ok computer",
            kinds: &[MediaKind::Album],
            page: 1,
            language: "en-US",
        })
        .await
        .unwrap();
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.next, None);
    let blank = mb_adapter
        .search(&SearchQuery {
            text: "  ",
            kinds: &[MediaKind::Artist, MediaKind::Album],
            page: 1,
            language: "en-US",
        })
        .await
        .unwrap();
    assert_eq!(blank.items.len(), 0);
    // Movies are no MusicBrainz kind.
    let movies = mb_adapter
        .search(&SearchQuery {
            text: "ok computer",
            kinds: &[MediaKind::Movie],
            page: 1,
            language: "en-US",
        })
        .await
        .unwrap();
    assert_eq!(movies.items.len(), 0);
}

/// The five made-up release groups of an album search for "blue", in
/// `MusicBrainz` score order, as `(id, title)`.
const BLUE: [(&str, &str); 5] = [
    ("a0000000-0000-4000-8000-000000000001", "Blue Unknown"),
    ("a0000000-0000-4000-8000-000000000002", "Blue Ten"),
    ("a0000000-0000-4000-8000-000000000003", "Blue Fifty"),
    ("a0000000-0000-4000-8000-000000000004", "Blue Ten Too"),
    ("a0000000-0000-4000-8000-000000000005", "Blue Zero"),
];

/// `MusicBrainz`'s album search for "blue": the five release groups of
/// [`BLUE`] out of 30 (a second page exists).
async fn mount_blue_search(mb: &MockServer) {
    let groups: Vec<Group<'_>> = BLUE
        .iter()
        .map(|(id, title)| (*id, *title, "Album", &[][..]))
        .collect();
    ws("release-group")
        .and(query_param("query", "blue"))
        .respond_with(search_page(30, 0, &groups))
        .expect(1)
        .mount(mb)
        .await;
}

fn blue_query(kinds: &[MediaKind]) -> SearchQuery<'_> {
    SearchQuery {
        text: "blue",
        kinds,
        page: 1,
        language: "en-US",
    }
}

/// The cached album search: its time to live and its body as the cache
/// readers (this binary and an older one) decode it, as titles in order.
fn cached_album_search(cache: &MemoryCache) -> (Duration, Vec<String>, u64) {
    let entries = cache.0.lock().unwrap();
    let (body, ttl) = entries
        .iter()
        .find(|(k, _)| k.starts_with("ws/2/release-group?"))
        .map(|(_, v)| v)
        .unwrap();
    let wire: serde_json::Value = serde_json::from_slice(body).unwrap();
    // The fields every reader requires.
    assert!(wire["offset"].is_u64(), "{wire}");
    let titles = wire["release-groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|rg| rg["title"].as_str().unwrap().to_owned())
        .collect();
    (*ttl, titles, wire["count"].as_u64().unwrap())
}

/// Albums of a search are ordered by their `ListenBrainz` listens, most
/// first; ties and release groups without listens keep the `MusicBrainz`
/// order behind. One `POST` carries only the page's release-group MBIDs
/// (no search text, nothing else), with Starr's User-Agent. The ordered
/// body is cached under the search's own key for a day, in the search's
/// shape, so the repeat asks nobody. Artists are not reordered and never
/// sent.
#[tokio::test]
async fn album_search_is_ordered_by_listens_and_cached_so() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws("artist")
        .and(query_param("query", "blue"))
        .respond_with(json("ws2/search_artist_radiohead.json"))
        .expect(1)
        .mount(&mb)
        .await;
    mount_blue_search(&mb).await;
    let ids: Vec<&str> = BLUE.iter().map(|(id, _)| *id).collect();
    Mock::given(method("POST"))
        .and(path("/1/popularity/release-group"))
        .and(header("user-agent", USER_AGENT))
        .and(wiremock::matchers::body_json(
            serde_json::json!({ "release_group_mbids": ids }),
        ))
        .respond_with(json("listenbrainz/popularity_release_group_search.json"))
        .expect(1)
        .mount(&lb)
        .await;
    let cache = Arc::new(MemoryCache::default());
    let a = adapter(&mb, &lb).with_cache(cache.clone());
    let ordered = [
        "Radiohead",
        "Radiohead Tribute Band",
        "Blue Fifty",
        "Blue Ten",
        "Blue Ten Too",
        "Blue Unknown",
        "Blue Zero",
    ];
    for _ in 0..2 {
        let page = a
            .search(&blue_query(&[MediaKind::Artist, MediaKind::Album]))
            .await
            .unwrap();
        assert_eq!(titles(&page.items), ordered);
        assert_eq!(page.next, Some(2));
    }
    let requests = lb.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url.query(), None, "nothing but the MBIDs");
    let body: serde_json::Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(body, serde_json::json!({ "release_group_mbids": ids }));
    assert_only_starr_identifies(&lb).await;
    let (ttl, cached, count) = cached_album_search(&cache);
    assert_eq!(ttl, Duration::from_hours(24));
    assert_eq!(cached, ordered[2..]);
    // The search's own count, so paging reads as before.
    assert_eq!(count, 30);
}

/// `ListenBrainz` failing (5xx, 429, an answer of another shape), too slow
/// or paused never fails the search: it answers in `MusicBrainz` order,
/// within the bounded wait, and nothing ordered is cached. The unordered
/// answer is cached only briefly, so the order is tried again soon instead
/// of a day later.
#[tokio::test]
async fn a_failed_ranking_answers_the_search_unordered() {
    let unordered = [
        "Blue Unknown",
        "Blue Ten",
        "Blue Fifty",
        "Blue Ten Too",
        "Blue Zero",
    ];
    let slow = || {
        json("listenbrainz/popularity_release_group_search.json")
            .set_delay(starr_adapter_musicbrainz::SEARCH_LISTENS_WAIT * 4)
    };
    let wait = starr_adapter_musicbrainz::SEARCH_LISTENS_WAIT;
    for (answer, bound) in [
        (ResponseTemplate::new(500), wait),
        (
            ResponseTemplate::new(429).insert_header("x-ratelimit-reset-in", "5"),
            wait,
        ),
        (
            ResponseTemplate::new(200).set_body_string(r#"[{"mbid":"x","listens":7}]"#),
            wait,
        ),
        // Too slow: given up after the wait.
        (slow(), wait * 2),
    ] {
        let (mb, lb) = (MockServer::start().await, MockServer::start().await);
        mount_blue_search(&mb).await;
        Mock::given(method("POST"))
            .and(path("/1/popularity/release-group"))
            .respond_with(answer)
            .expect(1)
            .mount(&lb)
            .await;
        let cache = Arc::new(MemoryCache::default());
        let a = adapter(&mb, &lb).with_cache(cache.clone());
        let started = Instant::now();
        let page = a.search(&blue_query(&[MediaKind::Album])).await.unwrap();
        assert!(started.elapsed() < bound, "waited {:?}", started.elapsed());
        assert_eq!(titles(&page.items), unordered);
        assert_eq!(page.next, Some(2));
        let (ttl, cached, _) = cached_album_search(&cache);
        assert_eq!(ttl, starr_adapter_musicbrainz::UNRANKED_SEARCH_TTL);
        assert!(ttl < Duration::from_hours(24));
        assert_eq!(cached, unordered);
    }

    // Paused (its window used up by an earlier request): not asked at all.
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    mount_blue_search(&mb).await;
    get(TOP_RELEASE_GROUPS)
        .respond_with(
            json("listenbrainz/top_release_groups_radiohead.json")
                .insert_header("x-ratelimit-remaining", "0")
                .insert_header("x-ratelimit-reset-in", "9"),
        )
        .mount(&lb)
        .await;
    let cache = Arc::new(MemoryCache::default());
    let a = adapter(&mb, &lb).with_cache(cache.clone());
    a.artist_listens(&artist(RADIOHEAD)).await.unwrap();
    let page = a.search(&blue_query(&[MediaKind::Album])).await.unwrap();
    assert_eq!(titles(&page.items), unordered);
    assert_eq!(lb.received_requests().await.unwrap().len(), 1);
    let (ttl, _, _) = cached_album_search(&cache);
    assert_eq!(ttl, starr_adapter_musicbrainz::UNRANKED_SEARCH_TTL);
}

/// The album search keeps its cache key (path, query, limit, offset,
/// `fmt=json`), so an answer an older Starr cached is read without any
/// request, and an older Starr reads the ordered one.
#[tokio::test]
async fn the_album_search_keeps_its_cache_key() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    let cache = Arc::new(MemoryCache::default());
    let key = starr_adapter_kit::cache_key(
        "ws/2/release-group",
        &[
            ("query", "blue".to_owned()),
            ("limit", "25".to_owned()),
            ("offset", "0".to_owned()),
            ("fmt", "json".to_owned()),
        ],
    );
    let older = r#"{"count":1,"offset":0,"release-groups":[{"id":"a0000000-0000-4000-8000-000000000002","title":"Blue Ten"}]}"#;
    cache
        .put(&key, older.as_bytes(), Duration::from_hours(24))
        .await;
    let page = adapter(&mb, &lb)
        .with_cache(cache)
        .search(&blue_query(&[MediaKind::Album]))
        .await
        .unwrap();
    assert_eq!(titles(&page.items), ["Blue Ten"]);
    assert!(mb.received_requests().await.unwrap().is_empty());
    assert!(lb.received_requests().await.unwrap().is_empty());
}

/// A search answer whose release groups do not read as the cache readers
/// read them fails the search as before: `ListenBrainz` is not asked and
/// nothing is cached.
#[tokio::test]
async fn an_unreadable_album_search_asks_listenbrainz_nothing_and_caches_nothing() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws("release-group")
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"count":1,"offset":0,"release-groups":[{"id":"a0000000-0000-4000-8000-000000000002"}]}"#,
        ))
        .expect(1)
        .mount(&mb)
        .await;
    let cache = Arc::new(MemoryCache::default());
    let result = adapter(&mb, &lb)
        .with_cache(cache.clone())
        .search(&blue_query(&[MediaKind::Album]))
        .await;
    assert!(
        matches!(result, Err(AdapterError::Unknown(_))),
        "{result:?}"
    );
    assert!(lb.received_requests().await.unwrap().is_empty());
    assert!(cache.0.lock().unwrap().is_empty());
}

/// An artist-only search asks `ListenBrainz` nothing.
#[tokio::test]
async fn an_artist_search_is_not_ranked() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws("artist")
        .respond_with(json("ws2/search_artist_radiohead.json"))
        .expect(1)
        .mount(&mb)
        .await;
    let page = adapter(&mb, &lb)
        .search(&blue_query(&[MediaKind::Artist]))
        .await
        .unwrap();
    assert_eq!(titles(&page.items), ["Radiohead", "Radiohead Tribute Band"]);
    assert!(lb.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn album_details_count_the_tracks_of_the_usual_release() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    // Two requests: the first one tells the sizes of the releases.
    ws(&format!("release-group/{OK_COMPUTER}"))
        .and(query_param("inc", "artist-credits+releases+genres+media"))
        .respond_with(json("ws2/release_group_ok_computer.json"))
        .expect(1)
        .mount(&mb)
        .await;
    ws(&format!("release/{OK_COMPUTER_RELEASE}"))
        .and(query_param("inc", "media+recordings+artist-credits+labels"))
        .respond_with(json("ws2/release_ok_computer_media.json"))
        .expect(1)
        .mount(&mb)
        .await;
    let details = adapter(&mb, &lb)
        .details(&album(OK_COMPUTER), "en-US")
        .await
        .unwrap();
    assert_eq!(details.entry.title, "OK Computer");
    let facts = details.entry.album.as_ref().unwrap();
    assert_eq!(facts.artist_credit, "Radiohead & Friends");
    assert_eq!(facts.track_count, Some(14));
    // The tracklist of the counted release: disc and track order, track
    // credits only where they differ, lengths rounded up to seconds.
    assert_eq!(facts.tracks.len(), 14);
    let first = &facts.tracks[0];
    assert_eq!(
        (first.disc, first.position, first.title.as_str()),
        (1, 1, "Airbag")
    );
    assert_eq!(first.length_seconds, Some(284));
    assert_eq!(first.artist_credit, None);
    let bonus: Vec<_> = facts.tracks[12..]
        .iter()
        .map(|t| {
            (
                t.disc,
                t.disc_title.as_str(),
                t.position,
                t.length_seconds,
                t.artist_credit.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        bonus,
        [
            (2, "Bonus", 1, Some(201), None),
            (2, "Bonus", 2, None, Some("Radiohead"))
        ]
    );
    assert_eq!(facts.label.as_deref(), Some("Parlophone"));
    assert_eq!(
        facts.label_id,
        uuid::Uuid::parse_str("df7d1c7f-ef95-425f-8eef-445b3d7bcbd9").ok()
    );
    let release = facts.tracklist_release.as_ref().unwrap();
    assert_eq!(release.date, chrono::NaiveDate::from_ymd_opt(1997, 5, 21));
    assert_eq!(release.country.as_deref(), Some("GB"));
    assert_eq!(release.release_count, 4);
    // Genres, most voted first (ties by name), at most five.
    assert_eq!(
        facts.genres,
        [
            "alternative rock",
            "art rock",
            "rock",
            "electronic",
            "britpop"
        ]
    );
    assert_eq!(facts.primary_type, Some(ReleaseType::Album));
    assert_eq!(details.children.len(), 0);
    let rg = uuid::Uuid::parse_str(OK_COMPUTER).unwrap();
    let rh = uuid::Uuid::parse_str(RADIOHEAD).unwrap();
    assert_eq!(details.external_ids[0], ExternalId::MbReleaseGroup(rg));
    assert_eq!(details.external_ids[1], ExternalId::MbArtist(rh));
    assert_eq!(details.external_ids.len(), 3);
}

#[tokio::test]
async fn artist_details_page_through_the_discography_and_pick_the_newest_album_cover() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws(&format!("artist/{RADIOHEAD}"))
        .respond_with(json("ws2/artist_radiohead.json"))
        .expect(1)
        .mount(&mb)
        .await;
    let first = fixture("ws2/browse_radiohead_offset0.json");
    let mut first: serde_json::Value = serde_json::from_str(&first).unwrap();
    // One of its albums is by two.
    for group in first["release-groups"].as_array_mut().unwrap() {
        if group["title"] == "Live at the Astoria" {
            group["artist-credit"] = serde_json::json!([
                { "name": "RADIOHEAD", "joinphrase": " & ",
                  "artist": { "id": RADIOHEAD, "name": "Radiohead" } },
                { "name": "Somebody", "joinphrase": "",
                  "artist": { "id": OK_COMPUTER, "name": "Some Body" } },
            ]);
        }
    }
    ws("release-group")
        .and(query_param("artist", RADIOHEAD))
        .and(query_param("inc", "artist-credits"))
        .and(query_param("limit", "100"))
        .and(query_param("offset", "0"))
        .respond_with(ResponseTemplate::new(200).set_body_json(first))
        .expect(1)
        .mount(&mb)
        .await;
    ws("release-group")
        .and(query_param("artist", RADIOHEAD))
        .and(query_param("offset", "100"))
        .respond_with(json("ws2/browse_radiohead_offset100.json"))
        .expect(1)
        .mount(&mb)
        .await;
    let details = adapter(&mb, &lb)
        .details(&artist(RADIOHEAD), "en-US")
        .await
        .unwrap();
    assert_eq!(details.entry.title, "Radiohead");
    // Genres from the same lookup (`inc=genres`), keyed by name.
    let genres: Vec<_> = details
        .genres
        .iter()
        .map(|g| (g.kind, g.id, g.name.as_str()))
        .collect();
    assert_eq!(
        genres,
        [
            (MediaKind::Artist, 0, "alternative rock"),
            (MediaKind::Artist, 0, "art rock"),
            (MediaKind::Artist, 0, "electronic")
        ]
    );
    let albums: Vec<_> = details
        .children
        .iter()
        .map(|c| match c {
            Child::Album(a) => a.as_ref(),
            Child::Season(_) | Child::Scene(_) => panic!("not an album under an artist"),
        })
        .collect();
    // Newest first, undated last.
    assert_eq!(
        titles(&albums.iter().map(|a| (*a).clone()).collect::<Vec<_>>()),
        [
            "Next Album",
            "Live at the Astoria",
            "A Moon Shaped Pool",
            "Daydreaming",
            "OK Computer",
            "Undated EP"
        ]
    );
    let credit = |at: usize| albums[at].album.as_ref().unwrap().artist_credit.as_str();
    assert_eq!(credit(1), "RADIOHEAD & Somebody");
    // Without a credit it is the artist's.
    assert_eq!(credit(2), "Radiohead");
    assert_eq!(
        albums[1].album.as_ref().unwrap().secondary_types,
        [SecondaryType::Live]
    );
    // The picture: the newest released album or EP without secondary types
    // (not the announced one, not the live album, not the single).
    assert_eq!(
        details.entry.poster.as_deref(),
        Some("caa:c4d5e6f7-0a1b-4c2d-8e3f-4a5b6c7d8e9f")
    );
}

/// The relevance-built search of Radiohead's default view (album and EP,
/// no secondary types).
const DEFAULT_VIEW_QUERY: &str = "arid:a74b1b7f-71a5-4011-9441-d0b5e4122711 AND (primarytype:album OR primarytype:ep) NOT secondarytype:*";

/// A release group of a search page: id, title, primary and secondary
/// types.
type Group<'a> = (&'a str, &'a str, &'a str, &'a [&'a str]);

/// A search page of release groups as `MusicBrainz` answers it.
fn search_page(count: usize, offset: usize, groups: &[Group<'_>]) -> ResponseTemplate {
    let groups: Vec<serde_json::Value> = groups
        .iter()
        .map(|(id, title, primary, secondary)| {
            serde_json::json!({
                "id": id, "score": "100", "title": title, "primary-type": primary,
                "secondary-types": secondary, "first-release-date": "2001",
            })
        })
        .collect();
    ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "count": count, "offset": offset, "release-groups": groups,
    }))
}

/// The artist page's default view costs the artist lookup and one search
/// built from the relevance, never the unfiltered browse.
#[tokio::test]
async fn the_default_view_is_one_search_built_from_the_relevance() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws(&format!("artist/{RADIOHEAD}"))
        .respond_with(json("ws2/artist_radiohead.json"))
        .expect(1)
        .mount(&mb)
        .await;
    ws("release-group")
        .and(query_param("query", DEFAULT_VIEW_QUERY))
        .and(query_param("limit", "100"))
        .and(query_param("offset", "0"))
        .respond_with(json("ws2/search_release_group_default_view_radiohead.json"))
        .expect(1)
        .mount(&mb)
        .await;
    ws("release-group")
        .and(query_param("artist", RADIOHEAD))
        .respond_with(json("ws2/browse_radiohead_offset0.json"))
        .expect(0)
        .mount(&mb)
        .await;
    let details = adapter(&mb, &lb)
        .artist_default_view(&artist(RADIOHEAD), &Relevance::music_default(), ServeStale)
        .await
        .unwrap();
    assert_eq!(details.entry.title, "Radiohead");
    assert_eq!(details.genres.len(), 3);
    let albums: Vec<_> = details.albums().cloned().collect();
    // Newest first, undated last; the artist is known, as in the browse.
    assert_eq!(
        titles(&albums),
        [
            "Next Album",
            "A Moon Shaped Pool",
            "OK Computer",
            "Undated EP"
        ]
    );
    assert_eq!(albums[1].album.as_ref().unwrap().artist_credit, "Radiohead");
    // The picture: the newest released album or EP.
    assert_eq!(
        details.entry.poster.as_deref(),
        Some("caa:c4d5e6f7-0a1b-4c2d-8e3f-4a5b6c7d8e9f")
    );
    assert_eq!(mb.received_requests().await.unwrap().len(), 2);
    assert_only_starr_identifies(&mb).await;
}

/// More than 100 relevant release groups: the search is paged at 100 up to
/// the discography cap of three pages; anything the relevance does not
/// admit is dropped even if the search returns it, and a release group on
/// two pages appears once.
#[tokio::test]
async fn the_default_view_pages_up_to_the_cap_and_keeps_only_what_the_relevance_admits() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws(&format!("artist/{RADIOHEAD}"))
        .respond_with(json("ws2/artist_radiohead.json"))
        .mount(&mb)
        .await;
    let a = "aaaaaaaa-0000-4000-8000-000000000001";
    let b = "aaaaaaaa-0000-4000-8000-000000000002";
    let c = "aaaaaaaa-0000-4000-8000-000000000003";
    let live = "aaaaaaaa-0000-4000-8000-000000000004";
    let pages: [(&str, Vec<Group<'_>>); 3] = [
        (
            "0",
            vec![(a, "A", "Album", &[]), (live, "Live", "Album", &["Live"])],
        ),
        ("100", vec![(a, "A", "Album", &[]), (b, "B", "EP", &[])]),
        ("200", vec![(c, "C", "Album", &[])]),
    ];
    for (offset, groups) in pages {
        ws("release-group")
            .and(query_param("query", DEFAULT_VIEW_QUERY))
            .and(query_param("offset", offset))
            .respond_with(search_page(1000, offset.parse().unwrap(), &groups))
            .expect(1)
            .mount(&mb)
            .await;
    }
    ws("release-group")
        .and(query_param("offset", "300"))
        .respond_with(search_page(1000, 300, &[]))
        .expect(0)
        .mount(&mb)
        .await;
    let details = adapter(&mb, &lb)
        .artist_default_view(&artist(RADIOHEAD), &Relevance::music_default(), ServeStale)
        .await
        .unwrap();
    let mut ids: Vec<String> = details.albums().map(|e| e.item.id.clone()).collect();
    ids.sort();
    assert_eq!(ids, [a, b, c]);
}

/// The default view and "show all" are cached under their own keys, kept
/// a month and fresh for a day. Both keys carry a marker that 0.6.x never
/// asks for: 0.6.x reads a cached body until it expires, so a rolled-back
/// binary must never find these month-long entries under the keys it
/// reads (the browse's 0.6.x key, and the unmarked default-view search an
/// unreleased build read).
#[tokio::test]
async fn the_default_view_and_show_all_have_distinct_marked_cache_keys() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws(&format!("artist/{RADIOHEAD}"))
        .respond_with(json("ws2/artist_radiohead.json"))
        .expect(1)
        .mount(&mb)
        .await;
    ws("release-group")
        .and(query_param("query", DEFAULT_VIEW_QUERY))
        .respond_with(json("ws2/search_release_group_default_view_radiohead.json"))
        .expect(1)
        .mount(&mb)
        .await;
    ws("release-group")
        .and(query_param("artist", RADIOHEAD))
        .and(query_param("offset", "0"))
        .respond_with(json("ws2/browse_radiohead_offset0.json"))
        .expect(1)
        .mount(&mb)
        .await;
    ws("release-group")
        .and(query_param("artist", RADIOHEAD))
        .and(query_param("offset", "100"))
        .respond_with(json("ws2/browse_radiohead_offset100.json"))
        .expect(1)
        .mount(&mb)
        .await;
    let cache = Arc::new(MemoryCache::default());
    let a = adapter(&mb, &lb).with_cache(cache.clone());
    let keys = |cache: &MemoryCache| -> Vec<String> {
        let mut keys: Vec<String> = cache
            .0
            .lock()
            .unwrap()
            .keys()
            .filter(|k| k.contains("ws/2/release-group?"))
            .cloned()
            .collect();
        keys.sort();
        keys
    };
    for _ in 0..2 {
        a.artist_default_view(&artist(RADIOHEAD), &Relevance::music_default(), ServeStale)
            .await
            .unwrap();
    }
    let default_view = keys(&cache);
    let search = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("query", DEFAULT_VIEW_QUERY)
        .finish();
    assert_eq!(
        default_view,
        [format!(
            "{DISCOGRAPHY_KEY_PREFIX}ws/2/release-group?{search}&limit=100&offset=0&fmt=json"
        )]
    );
    // "Show all": the browse pages, read the same way.
    for _ in 0..2 {
        a.artist_discography(&artist(RADIOHEAD), ServeStale)
            .await
            .unwrap();
    }
    let all: Vec<String> = keys(&cache)
        .into_iter()
        .filter(|k| !default_view.contains(k))
        .collect();
    assert_eq!(
        all,
        [
            format!(
                "{DISCOGRAPHY_KEY_PREFIX}ws/2/release-group?artist={RADIOHEAD}&inc=artist-credits&limit=100&offset=0&fmt=json"
            ),
            format!(
                "{DISCOGRAPHY_KEY_PREFIX}ws/2/release-group?artist={RADIOHEAD}&inc=artist-credits&limit=100&offset=100&fmt=json"
            ),
        ]
    );
    // The keys a rolled-back binary reads are never written: 0.6.x's
    // browse and the unmarked search.
    let written: Vec<String> = cache.0.lock().unwrap().keys().cloned().collect();
    for old in [
        format!(
            "ws/2/release-group?artist={RADIOHEAD}&inc=artist-credits&limit=100&offset=0&fmt=json"
        ),
        format!(
            "ws/2/release-group?artist={RADIOHEAD}&inc=artist-credits&limit=100&offset=100&fmt=json"
        ),
        format!("ws/2/release-group?{search}&limit=100&offset=0&fmt=json"),
    ] {
        assert!(!written.contains(&old), "{old} in {written:?}");
    }
    // Kept a month, fresh for a day; the artist itself stays at 7 days.
    let ttls: HashMap<&str, Duration> = cache
        .0
        .lock()
        .unwrap()
        .iter()
        .map(|(k, (_, ttl))| {
            let kind = if k.starts_with(DISCOGRAPHY_KEY_PREFIX) {
                "discography"
            } else {
                "artist"
            };
            (kind, *ttl)
        })
        .collect();
    assert_eq!(ttls["discography"], Duration::from_hours(30 * 24));
    assert_eq!(DISCOGRAPHY_CACHE.min_ttl, DISCOGRAPHY_CACHE.max_ttl);
    assert_eq!(DISCOGRAPHY_CACHE.max_ttl, Duration::from_hours(30 * 24));
    assert_eq!(DISCOGRAPHY_FRESH, Duration::from_hours(24));
    assert_eq!(ttls["artist"], Duration::from_hours(7 * 24));
}

/// Radiohead's default view as `MusicBrainz` answers it a day later: one
/// new album.
fn default_view_a_day_later() -> ResponseTemplate {
    search_page(
        1,
        0,
        &[(
            "bbbbbbbb-0000-4000-8000-000000000001",
            "Brand New",
            "Album",
            &[],
        )],
    )
}

/// The `MusicBrainz` requests a fake received for the default-view search.
async fn searches(mb: &MockServer) -> usize {
    mb.received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.query().is_some_and(|q| q.contains("query=arid")))
        .count()
}

/// Wait until the searches reach `want` (a background refresh), then a
/// little longer, so a second refresh would show.
async fn settles_at(mb: &MockServer, want: usize) -> usize {
    let deadline = Instant::now() + Duration::from_secs(10);
    while searches(mb).await < want && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    searches(mb).await
}

/// Wait until every discography page in `cache` was stored again since
/// it was aged (a background refresh finished).
async fn refreshed(cache: &MemoryCache) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let keys: Vec<String> = cache.0.lock().unwrap().keys().cloned().collect();
        if keys
            .iter()
            .filter(|k| k.starts_with(DISCOGRAPHY_KEY_PREFIX))
            .all(|k| cache.age_of(k) == Duration::ZERO)
        {
            return;
        }
        assert!(Instant::now() < deadline, "never refreshed");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A warm default view (one search) whose answer changes afterwards.
async fn warm_default_view(mb: &MockServer, later: ResponseTemplate) {
    ws(&format!("artist/{RADIOHEAD}"))
        .respond_with(json("ws2/artist_radiohead.json"))
        .mount(mb)
        .await;
    ws("release-group")
        .and(query_param("query", DEFAULT_VIEW_QUERY))
        .respond_with(json("ws2/search_release_group_default_view_radiohead.json"))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(mb)
        .await;
    ws("release-group")
        .and(query_param("query", DEFAULT_VIEW_QUERY))
        .respond_with(later)
        .mount(mb)
        .await;
}

/// A day-old default view is served at once, without a request, however
/// many members open the page together; it is refreshed once in the
/// background, and the next visit shows the refreshed copy.
#[tokio::test]
async fn a_stale_default_view_is_served_at_once_and_refreshed_once() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    warm_default_view(
        &mb,
        default_view_a_day_later().set_delay(Duration::from_secs(2)),
    )
    .await;
    let cache = Arc::new(MemoryCache::default());
    let a = adapter(&mb, &lb).with_cache(cache.clone());
    let (relevance, radiohead) = (Relevance::music_default(), artist(RADIOHEAD));
    let read = || a.artist_default_view(&radiohead, &relevance, ServeStale);
    read().await.unwrap();
    assert_eq!(searches(&mb).await, 1);
    cache.age(DISCOGRAPHY_KEY_PREFIX, Duration::from_hours(25));
    let started = Instant::now();
    let pages = default_views_at_once(&a, 5).await;
    assert!(
        started.elapsed() < Duration::from_millis(1500),
        "waited for the refresh: {:?}",
        started.elapsed()
    );
    for page in pages {
        let page = page.unwrap();
        let titles = titles(&page.albums().cloned().collect::<Vec<_>>())
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        assert!(titles.contains(&"OK Computer".to_owned()), "{titles:?}");
    }
    refreshed(&cache).await;
    assert_eq!(settles_at(&mb, 2).await, 2, "one refresh for five readers");
    // The refreshed copy is fresh: the next visit shows it, no request.
    let page = read().await.unwrap();
    assert_eq!(
        titles(&page.albums().cloned().collect::<Vec<_>>()),
        ["Brand New"]
    );
    assert_eq!(searches(&mb).await, 2);
}

/// A refresh that fails keeps the stale copy: the page still answers from
/// it (and tries again in the background).
#[tokio::test]
async fn a_failed_refresh_keeps_the_stale_copy() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    warm_default_view(&mb, ResponseTemplate::new(500)).await;
    let cache = Arc::new(MemoryCache::default());
    let a = adapter(&mb, &lb).with_cache(cache.clone());
    let (relevance, radiohead) = (Relevance::music_default(), artist(RADIOHEAD));
    let read = || a.artist_default_view(&radiohead, &relevance, ServeStale);
    read().await.unwrap();
    cache.age(DISCOGRAPHY_KEY_PREFIX, Duration::from_hours(25));
    for refreshes in [2, 3] {
        let page = read().await.unwrap();
        assert_eq!(page.albums().count(), 4);
        assert_eq!(settles_at(&mb, refreshes).await, refreshes);
    }
}

/// `follows.check` reads only a fresh copy: a day-old one is fetched again
/// before it answers (and replaces the stored copy); a fresh one costs
/// nothing. No background refresh.
#[tokio::test]
async fn follows_read_only_a_fresh_default_view() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    warm_default_view(&mb, default_view_a_day_later()).await;
    let cache = Arc::new(MemoryCache::default());
    let a = adapter(&mb, &lb).with_cache(cache.clone());
    let (relevance, radiohead) = (Relevance::music_default(), artist(RADIOHEAD));
    let read = |how| a.artist_default_view(&radiohead, &relevance, how);
    read(ServeStale).await.unwrap();
    read(FreshOnly).await.unwrap();
    assert_eq!(searches(&mb).await, 1, "fresh: from the cache");
    cache.age(DISCOGRAPHY_KEY_PREFIX, Duration::from_hours(25));
    let page = read(FreshOnly).await.unwrap();
    assert_eq!(
        titles(&page.albums().cloned().collect::<Vec<_>>()),
        ["Brand New"]
    );
    assert_eq!(settles_at(&mb, 2).await, 2);
    // Stored fresh again: the web reads it without a request.
    let page = read(ServeStale).await.unwrap();
    assert_eq!(page.albums().count(), 1);
    assert_eq!(settles_at(&mb, 2).await, 2);
}

/// A copy past the month's retention is not served: fetched at once.
#[tokio::test]
async fn a_default_view_past_its_retention_is_fetched_at_once() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    warm_default_view(&mb, default_view_a_day_later()).await;
    let cache = Arc::new(MemoryCache::default());
    let a = adapter(&mb, &lb).with_cache(cache.clone());
    let (relevance, radiohead) = (Relevance::music_default(), artist(RADIOHEAD));
    let read = || a.artist_default_view(&radiohead, &relevance, ServeStale);
    read().await.unwrap();
    cache.age(DISCOGRAPHY_KEY_PREFIX, Duration::from_hours(30 * 24));
    let page = read().await.unwrap();
    assert_eq!(
        titles(&page.albums().cloned().collect::<Vec<_>>()),
        ["Brand New"]
    );
    assert_eq!(settles_at(&mb, 2).await, 2);
}

/// "Show all" is served stale and refreshed the same way: every browse
/// page once.
#[tokio::test]
async fn a_stale_show_all_is_served_at_once_and_refreshed_once() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws(&format!("artist/{RADIOHEAD}"))
        .respond_with(json("ws2/artist_radiohead.json"))
        .mount(&mb)
        .await;
    for (offset, file) in [
        ("0", "ws2/browse_radiohead_offset0.json"),
        ("100", "ws2/browse_radiohead_offset100.json"),
    ] {
        ws("release-group")
            .and(query_param("artist", RADIOHEAD))
            .and(query_param("offset", offset))
            .respond_with(json(file))
            .mount(&mb)
            .await;
    }
    let browses = || async {
        mb.received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.query().is_some_and(|q| q.contains("artist=")))
            .count()
    };
    let cache = Arc::new(MemoryCache::default());
    let a = adapter(&mb, &lb).with_cache(cache.clone());
    a.artist_discography(&artist(RADIOHEAD), ServeStale)
        .await
        .unwrap();
    assert_eq!(browses().await, 2);
    cache.age(DISCOGRAPHY_KEY_PREFIX, Duration::from_hours(25));
    let mut set = tokio::task::JoinSet::new();
    for _ in 0..3 {
        let a = a.clone();
        set.spawn(async move { a.artist_discography(&artist(RADIOHEAD), ServeStale).await });
    }
    let pages = set.join_all().await;
    for page in pages {
        assert_eq!(page.unwrap().albums().count(), 6);
    }
    refreshed(&cache).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(browses().await, 4, "both pages refreshed once");
}

/// `n` reads of `a`'s default view at once (members opening the page
/// together).
async fn default_views_at_once(
    a: &MusicBrainz,
    n: usize,
) -> Vec<Result<starr_core::catalog::CatalogDetails, AdapterError>> {
    let mut set = tokio::task::JoinSet::new();
    for _ in 0..n {
        let a = a.clone();
        set.spawn(async move {
            a.artist_default_view(&artist(RADIOHEAD), &Relevance::music_default(), ServeStale)
                .await
        });
    }
    set.join_all().await
}

#[tokio::test]
async fn the_default_view_takes_only_valid_artist_ids() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    let a = adapter(&mb, &lb);
    let relevance = Relevance::music_default();
    for bad in [
        album(OK_COMPUTER),
        artist("../artist"),
        artist(&RADIOHEAD.to_uppercase()),
    ] {
        assert!(matches!(
            a.artist_default_view(&bad, &relevance, ServeStale).await,
            Err(AdapterError::NotFound(_))
        ));
    }
    assert!(mb.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn unknown_and_malformed_ids_are_not_found() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    let unknown = "11111111-2222-4333-8444-555555555555";
    ws(&format!("release-group/{unknown}"))
        .respond_with(ResponseTemplate::new(404).set_body_string(r#"{"error":"Not Found"}"#))
        .expect(1)
        .mount(&mb)
        .await;
    let a = adapter(&mb, &lb);
    assert!(matches!(
        a.details(&album(unknown), "en-US").await,
        Err(AdapterError::NotFound(_))
    ));
    // Malformed or non-canonical ids never reach MusicBrainz.
    for bad in ["../artist", "B1392450-E666-3926-A536-22C65F834433", "42"] {
        assert!(matches!(
            a.details(&album(bad), "en-US").await,
            Err(AdapterError::NotFound(_))
        ));
    }
    let movie = CatalogRef {
        kind: MediaKind::Movie,
        id: OK_COMPUTER.into(),
    };
    assert!(matches!(
        a.details(&movie, "en-US").await,
        Err(AdapterError::NotFound(_))
    ));
    assert_eq!(mb.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_503_throttles_every_caller_and_backs_off() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws("artist")
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&mb)
        .await;
    let a = adapter(&mb, &lb);
    let query = SearchQuery {
        text: "radiohead",
        kinds: &[MediaKind::Artist],
        page: 1,
        language: "en-US",
    };
    let err = a.search(&query).await.unwrap_err();
    let AdapterError::Throttled { retry_after } = err else {
        panic!("{err:?}");
    };
    assert!(retry_after.is_some_and(|d| d >= Duration::from_secs(1)));
    // Backing off: details now fail at once, without a request.
    assert!(matches!(
        a.details(&artist(RADIOHEAD), "en-US").await,
        Err(AdapterError::Throttled { .. })
    ));
    assert_eq!(mb.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn responses_are_cached_with_the_specs_lifetimes() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws("artist")
        .respond_with(json("ws2/search_artist_radiohead.json"))
        .expect(1)
        .mount(&mb)
        .await;
    ws(&format!("release-group/{OK_COMPUTER}"))
        .respond_with(json("ws2/release_group_ok_computer.json"))
        .expect(1)
        .mount(&mb)
        .await;
    ws(&format!("release/{OK_COMPUTER_RELEASE}"))
        .respond_with(json("ws2/release_ok_computer_media.json"))
        .expect(1)
        .mount(&mb)
        .await;
    let cache = Arc::new(MemoryCache::default());
    let a = adapter(&mb, &lb).with_cache(cache.clone());
    let query = SearchQuery {
        text: "radiohead",
        kinds: &[MediaKind::Artist],
        page: 1,
        language: "en-US",
    };
    for _ in 0..2 {
        a.search(&query).await.unwrap();
        a.details(&album(OK_COMPUTER), "en-US").await.unwrap();
    }
    let ttls: HashMap<String, Duration> = cache
        .0
        .lock()
        .unwrap()
        .iter()
        .map(|(k, (_, ttl))| (k.split('?').next().unwrap().to_owned(), *ttl))
        .collect();
    assert_eq!(ttls["ws/2/artist"], Duration::from_hours(24));
    assert_eq!(
        ttls[&format!("ws/2/release-group/{OK_COMPUTER}")],
        Duration::from_hours(7 * 24)
    );
}

#[tokio::test]
async fn trending_and_popular_are_listenbrainz_statistics() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    get("/1/stats/sitewide/release-groups")
        .and(query_param("range", "week"))
        .and(query_param("count", "25"))
        .and(query_param("offset", "0"))
        .respond_with(json("listenbrainz/sitewide_release_groups_week.json"))
        .expect(1)
        .mount(&lb)
        .await;
    get("/1/stats/sitewide/release-groups")
        .and(query_param("range", "month"))
        .and(query_param("offset", "25"))
        .respond_with(json("listenbrainz/sitewide_release_groups_month.json"))
        .expect(1)
        .mount(&lb)
        .await;
    let a = adapter(&mb, &lb);
    let relevance = Relevance::music_default();
    let list = |list, page| ListQuery {
        kind: MediaKind::Album,
        list,
        page,
        language: "en-US",
        relevance: &relevance,
        filter: None,
    };
    let week = a.list(&list(ListKind::Trending, 1)).await.unwrap();
    // The entry without a release-group MBID is dropped, and so is the
    // second row of a release group (statistics count by artist credit
    // and title, so one release group can show up twice): the first,
    // most listened one stays.
    assert_eq!(titles(&week.items), ["Monsters", "After Hours"]);
    assert_eq!(week.next, Some(2));
    let monsters = week.items[0].album.as_ref().unwrap();
    assert_eq!(
        monsters.artist_credit,
        "All Time Low ft. Demi Lovato & blackbear"
    );
    assert_eq!(
        monsters.artist.unwrap().to_string(),
        "62162215-b023-4f0e-84bd-1e9412d5b32c"
    );
    let month = a.list(&list(ListKind::Popular, 2)).await.unwrap();
    assert_eq!(titles(&month.items), ["OK Computer"]);
    assert_eq!(month.next, None);
    // Artists have no lanes; nothing is asked.
    let artists = a
        .list(&ListQuery {
            kind: MediaKind::Artist,
            ..list(ListKind::Trending, 1)
        })
        .await
        .unwrap();
    assert_eq!(artists.items.len(), 0);
    assert_only_starr_identifies(&lb).await;
    assert!(mb.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn statistics_not_computed_yet_are_an_empty_lane() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    get("/1/stats/sitewide/release-groups")
        .respond_with(ResponseTemplate::new(204))
        .mount(&lb)
        .await;
    let page = adapter(&mb, &lb)
        .list(&ListQuery {
            kind: MediaKind::Album,
            list: ListKind::Trending,
            page: 1,
            language: "en-US",
            relevance: &Relevance::default(),
            filter: None,
        })
        .await
        .unwrap();
    assert_eq!(page.items.len(), 0);
    assert_eq!(page.next, None);
}

#[tokio::test]
async fn fresh_releases_follow_the_release_types_newest_first() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    get("/1/explore/fresh-releases/")
        .and(query_param("release_date", "2026-11-03"))
        .and(query_param("days", "30"))
        .and(query_param("past", "true"))
        .and(query_param("future", "true"))
        .respond_with(json("listenbrainz/fresh_releases.json"))
        .expect(2)
        .mount(&lb)
        .await;
    let a = adapter(&mb, &lb);
    let query = |relevance| ListQuery {
        kind: MediaKind::Album,
        list: ListKind::FreshReleases,
        page: 1,
        language: "en-US",
        relevance,
        filter: None,
    };
    let default = Relevance::music_default();
    let page = a.list(&query(&default)).await.unwrap();
    // Albums and EPs without secondary types, each release group once,
    // the announced one first.
    assert_eq!(
        titles(&page.items),
        ["The Marvelous Real", "Profound Mysteries IV"]
    );
    assert_eq!(
        page.items[0].album.as_ref().unwrap().primary_type,
        Some(ReleaseType::Ep)
    );
    assert_eq!(page.next, None);
    let everything = Relevance::default();
    let all = a.list(&query(&everything)).await.unwrap();
    assert_eq!(
        titles(&all.items),
        [
            "The Marvelous Real",
            "A Single",
            "Live Somewhere",
            "Profound Mysteries IV"
        ]
    );
}

/// Three uncached requests at the real budget take at least two seconds,
/// also when sent at once (never above 1 req/s per host).
#[tokio::test]
async fn the_real_budget_allows_one_request_per_second() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws("artist")
        .respond_with(json("ws2/search_artist_radiohead.json"))
        .mount(&mb)
        .await;
    let a = MusicBrainz::new(mb_client(&mb.uri(), client_options(100)))
        .with_listenbrainz(listenbrainz_client(Url::parse(&lb.uri()).unwrap(), 100).unwrap());
    let started = Instant::now();
    let search = |text: &'static str| {
        let a = a.clone();
        async move {
            a.search(&SearchQuery {
                text,
                kinds: &[MediaKind::Artist],
                page: 1,
                language: "en-US",
            })
            .await
            .unwrap();
        }
    };
    tokio::join!(search("a"), search("b"), search("c"));
    assert!(
        started.elapsed() >= Duration::from_millis(1950),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(mb.received_requests().await.unwrap().len(), 3);
}

/// The web process's share in split mode (70 %) spaces requests further.
#[tokio::test]
async fn the_web_share_spaces_requests_by_more_than_a_second() {
    let mb = MockServer::start().await;
    ws("artist")
        .respond_with(json("ws2/search_artist_radiohead.json"))
        .mount(&mb)
        .await;
    let a = MusicBrainz::new(mb_client(&mb.uri(), client_options(70)));
    let started = Instant::now();
    for text in ["a", "b"] {
        a.search(&SearchQuery {
            text,
            kinds: &[MediaKind::Artist],
            page: 1,
            language: "en-US",
        })
        .await
        .unwrap();
    }
    assert!(
        started.elapsed() >= Duration::from_millis(1400),
        "{:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn covers_follow_the_archive_redirects_and_a_missing_front_is_not_found() {
    let caa = MockServer::start().await;
    // As live: the archive's 307 to archive.org, then its 302 to a storage
    // host (here all on the fake's own origin, which a base override allows).
    let download = format!("{}/download/mbid-x/front-250.jpg", caa.uri());
    let storage = format!("{}/0/items/mbid-x/front-250.jpg", caa.uri());
    get(&format!("/release-group/{OK_COMPUTER}/front-250"))
        .respond_with(ResponseTemplate::new(307).insert_header("location", download.as_str()))
        .expect(1)
        .mount(&caa)
        .await;
    get("/download/mbid-x/front-250.jpg")
        .respond_with(ResponseTemplate::new(302).insert_header("location", storage.as_str()))
        .expect(1)
        .mount(&caa)
        .await;
    get("/0/items/mbid-x/front-250.jpg")
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/jpeg")
                .set_body_bytes(vec![0xff, 0xd8, 0xff]),
        )
        .expect(1)
        .mount(&caa)
        .await;
    let missing = "11111111-2222-4333-8444-555555555555";
    get(&format!("/release-group/{missing}/front-500"))
        .respond_with(ResponseTemplate::new(404))
        .expect(1)
        .mount(&caa)
        .await;
    get(&format!("/release-group/{OK_COMPUTER}/front-1200"))
        .respond_with(
            ResponseTemplate::new(307).insert_header("location", "https://evil.example/x.jpg"),
        )
        .expect(1)
        .mount(&caa)
        .await;
    let archive = CoverArchive::with_base(Url::parse(&caa.uri()).unwrap(), 100).unwrap();
    let cover = archive.front("250", OK_COMPUTER).await.unwrap();
    assert_eq!(cover.body, [0xff, 0xd8, 0xff]);
    assert_eq!(cover.content_type.as_deref(), Some("image/jpeg"));
    assert!(matches!(
        archive.front("500", missing).await,
        Err(AdapterError::NotFound(_))
    ));
    assert!(matches!(
        archive.front("1200", OK_COMPUTER).await,
        Err(AdapterError::Rejected(_))
    ));
    // Invalid input never reaches the archive.
    for (size, reference) in [
        ("w500", OK_COMPUTER),
        ("250", "../../etc"),
        ("250", "B1392450-E666-3926-A536-22C65F834433"),
    ] {
        assert!(matches!(
            archive.front(size, reference).await,
            Err(AdapterError::Rejected(_))
        ));
    }
    assert_eq!(caa.received_requests().await.unwrap().len(), 5);
    assert_only_starr_identifies(&caa).await;
}

#[tokio::test]
async fn genre_lanes_are_refreshed_in_the_background_and_read_from_the_cache_only() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    // One search per lane: albums of the genre first released since the
    // first of the month a year back (today 2026-11-03), by score.
    ws("release-group")
        .and(query_param(
            "query",
            "tag:\"rock\" AND primarytype:album AND firstreleasedate:[2025-11-01 TO *]",
        ))
        .and(query_param("limit", "25"))
        .and(query_param("offset", "0"))
        .respond_with(json("ws2/search_release_group_genre_rock.json"))
        .expect(2)
        .mount(&mb)
        .await;
    // Then one ListenBrainz popularity lookup for the lane's release groups
    // (shape as seen live, [V 11-07]).
    Mock::given(method("POST"))
        .and(path("/1/popularity/release-group"))
        .and(header("user-agent", USER_AGENT))
        .and(wiremock::matchers::body_json(serde_json::json!({
            "release_group_mbids": [
                "b1392450-e666-3926-a536-22c65f834433",
                "5a6f2bc7-3a5c-4d1e-9f0a-2b7c1e8d9f10",
                "c0ffee00-0000-4000-8000-000000000003",
            ]
        })))
        .respond_with(json("listenbrainz/popularity_release_group_rock.json"))
        .expect(2)
        .mount(&lb)
        .await;
    let cache = Arc::new(MemoryCache::default());
    let web = adapter(&mb, &lb).with_cache(cache.clone());
    // Nothing cached yet: the web side sends nothing and has no lane.
    assert!(web.cached_genre_lane("rock").await.is_none());
    assert_eq!(mb.received_requests().await.unwrap().len(), 0);
    assert_eq!(lb.received_requests().await.unwrap().len(), 0);

    let worker = adapter(&mb, &lb).with_cache(cache.clone());
    let refreshed = worker.refresh_genre_lane("rock").await.unwrap();
    // Most listened first; the release without listens is dropped.
    let titles: Vec<&str> = refreshed.items.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(titles, ["OK Computer OKNOTOK 1997 2017", "OK Computer"]);
    assert_eq!(refreshed.next, None);
    {
        let entries = cache.0.lock().unwrap();
        assert_eq!(entries.len(), 1);
        let (key, (_, ttl)) = entries.iter().next().unwrap();
        assert!(key.starts_with("ws/2/release-group?query=tag"), "{key}");
        assert_eq!(*ttl, GENRE_LANE_CACHE.min_ttl);
        assert_eq!(*ttl, Duration::from_hours(24));
    }
    let lane = web.cached_genre_lane("rock").await.unwrap();
    assert_eq!(lane, refreshed);
    // A refresh fetches again even while the lane is cached (`expect(2)`).
    worker.refresh_genre_lane("rock").await.unwrap();
    // `list` takes no genre filter: lanes never go through it (so no list
    // call can spend the web budget on them).
    let listed = web
        .list(&ListQuery {
            kind: MediaKind::Album,
            list: ListKind::Popular,
            page: 1,
            language: "en-US",
            relevance: &Relevance::music_default(),
            filter: Some(ListFilter::Genre(GenreRef::Name("rock".into()))),
        })
        .await
        .unwrap();
    assert_eq!(listed, Page::end());
    // Only the fixed genres and one page; nothing is sent for others.
    assert!(GENRES.iter().any(|(id, _)| *id == "hip hop"));
    assert_eq!(GENRES.len(), 12);
    assert!(web.cached_genre_lane("not a genre").await.is_none());
    assert_eq!(
        worker.refresh_genre_lane("not a genre").await.unwrap(),
        Page::end()
    );
    for (filter, page) in [
        (ListFilter::Genre(GenreRef::Name("rock".into())), 2),
        (ListFilter::Genre(GenreRef::Id(18)), 1),
        (ListFilter::Provider(8), 1),
    ] {
        let found = web
            .list(&ListQuery {
                kind: MediaKind::Album,
                list: ListKind::Popular,
                page,
                language: "en-US",
                relevance: &Relevance::music_default(),
                filter: Some(filter),
            })
            .await
            .unwrap();
        assert_eq!(found, Page::end());
    }
}

/// A 429 from `ListenBrainz`'s popularity lookup fails the lane as
/// throttled (waiting for `X-RateLimit-Reset-In`) and keeps the lane
/// cached before.
#[tokio::test]
async fn a_throttled_popularity_lookup_keeps_the_cached_lane() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws("release-group")
        .respond_with(json("ws2/search_release_group_genre_rock.json"))
        .mount(&mb)
        .await;
    Mock::given(method("POST"))
        .and(path("/1/popularity/release-group"))
        .respond_with(json("listenbrainz/popularity_release_group_rock.json"))
        .up_to_n_times(1)
        .mount(&lb)
        .await;
    Mock::given(method("POST"))
        .and(path("/1/popularity/release-group"))
        .respond_with(ResponseTemplate::new(429).insert_header("x-ratelimit-reset-in", "5"))
        .mount(&lb)
        .await;
    let cache = Arc::new(MemoryCache::default());
    let worker = adapter(&mb, &lb).with_cache(cache.clone());
    let first = worker.refresh_genre_lane("rock").await.unwrap();
    assert_eq!(first.items.len(), 2);
    assert_eq!(
        worker.refresh_genre_lane("rock").await,
        Err(AdapterError::Throttled {
            retry_after: Some(Duration::from_secs(5))
        })
    );
    let web = adapter(&mb, &lb).with_cache(cache);
    assert_eq!(web.cached_genre_lane("rock").await.unwrap(), first);
}
/// Failures after the search never replace a good lane: a release group
/// the lane cannot read, a lane where no release group has listens (a
/// changed or empty popularity answer), a popularity body of another shape
/// and a `ListenBrainz` 5xx each fail the refresh, and the lane cached
/// before stays.
#[tokio::test]
async fn a_failed_ranking_keeps_the_cached_lane() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws("release-group")
        .respond_with(json("ws2/search_release_group_genre_rock.json"))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&mb)
        .await;
    // Later searches: an element without a title, then the good answer.
    ws("release-group")
        .respond_with(
            ResponseTemplate::new(200).set_body_string(
                r#"{"count":1,"offset":0,"release-groups":[{"id":"b1392450-e666-3926-a536-22c65f834433"}]}"#,
            ),
        )
        .up_to_n_times(1)
        .with_priority(2)
        .mount(&mb)
        .await;
    ws("release-group")
        .respond_with(json("ws2/search_release_group_genre_rock.json"))
        .with_priority(3)
        .mount(&mb)
        .await;
    let popularity = || Mock::given(method("POST")).and(path("/1/popularity/release-group"));
    popularity()
        .respond_with(json("listenbrainz/popularity_release_group_rock.json"))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&lb)
        .await;
    popularity()
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"[{"release_group_mbid":"b1392450-e666-3926-a536-22c65f834433","total_listen_count":null},{"release_group_mbid":"5a6f2bc7-3a5c-4d1e-9f0a-2b7c1e8d9f10","total_listen_count":0}]"#,
        ))
        .up_to_n_times(1)
        .with_priority(2)
        .mount(&lb)
        .await;
    popularity()
        .respond_with(
            ResponseTemplate::new(200).set_body_string(
                r#"[{"mbid":"b1392450-e666-3926-a536-22c65f834433","listens":7}]"#,
            ),
        )
        .up_to_n_times(1)
        .with_priority(3)
        .mount(&lb)
        .await;
    popularity()
        .respond_with(ResponseTemplate::new(500))
        .with_priority(4)
        .mount(&lb)
        .await;
    let cache = Arc::new(MemoryCache::default());
    let worker = adapter(&mb, &lb).with_cache(cache.clone());
    let good = worker.refresh_genre_lane("rock").await.unwrap();
    assert_eq!(good.items.len(), 2);
    let web = adapter(&mb, &lb).with_cache(cache);

    // The search answers an unreadable release group.
    assert!(matches!(
        worker.refresh_genre_lane("rock").await,
        Err(AdapterError::Unknown(_))
    ));
    assert_eq!(web.cached_genre_lane("rock").await.unwrap(), good);
    // No release group has listens.
    assert!(matches!(
        worker.refresh_genre_lane("rock").await,
        Err(AdapterError::Unknown(_))
    ));
    assert_eq!(web.cached_genre_lane("rock").await.unwrap(), good);
    // The popularity answer has another shape.
    assert!(matches!(
        worker.refresh_genre_lane("rock").await,
        Err(AdapterError::Unknown(_))
    ));
    assert_eq!(web.cached_genre_lane("rock").await.unwrap(), good);
    // ListenBrainz is down.
    assert!(matches!(
        worker.refresh_genre_lane("rock").await,
        Err(AdapterError::Transient(_))
    ));
    assert_eq!(web.cached_genre_lane("rock").await.unwrap(), good);
}

/// While `ListenBrainz` pauses (its window is used up), a lane is not
/// searched at all: the `MusicBrainz` request would be wasted.
#[tokio::test]
async fn a_paused_listenbrainz_skips_the_search() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws("release-group")
        .respond_with(json("ws2/search_release_group_genre_rock.json"))
        .mount(&mb)
        .await;
    Mock::given(method("POST"))
        .and(path("/1/popularity/release-group"))
        .respond_with(
            json("listenbrainz/popularity_release_group_rock.json")
                .insert_header("x-ratelimit-remaining", "0")
                .insert_header("x-ratelimit-reset-in", "9"),
        )
        .mount(&lb)
        .await;
    let worker = adapter(&mb, &lb).with_cache(Arc::new(MemoryCache::default()));
    worker.refresh_genre_lane("rock").await.unwrap();
    let searches = mb.received_requests().await.unwrap().len();
    assert!(matches!(
        worker.refresh_genre_lane("jazz").await,
        Err(AdapterError::Throttled { .. })
    ));
    assert_eq!(mb.received_requests().await.unwrap().len(), searches);
}

const TOP_RELEASE_GROUPS: &str =
    "/1/popularity/top-release-groups-for-artist/a74b1b7f-71a5-4011-9441-d0b5e4122711";
const MOON_SHAPED_POOL: &str = "c4d5e6f7-0a1b-4c2d-8e3f-4a5b6c7d8e9f";

/// The artist page's listens: one `ListenBrainz` read of the artist's top
/// release groups, keyed by canonical release-group MBID. Only the MBID
/// travels (in the path; no query, no member data), with Starr's
/// User-Agent; the answer is cached for a day in a compact form (release
/// group and listens only), so the next page asks nothing.
#[tokio::test]
async fn artist_listens_are_one_listenbrainz_read_cached_compactly() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    get(TOP_RELEASE_GROUPS)
        .respond_with(json("listenbrainz/top_release_groups_radiohead.json"))
        .expect(1)
        .mount(&lb)
        .await;
    let cache = Arc::new(MemoryCache::default());
    let a = adapter(&mb, &lb).with_cache(cache.clone());
    for _ in 0..2 {
        let listens = a.artist_listens(&artist(RADIOHEAD)).await.unwrap();
        assert_eq!(listens.get(OK_COMPUTER), Some(&24_000_000));
        // Upper-case MBIDs are made canonical.
        assert_eq!(listens.get(MOON_SHAPED_POOL), Some(&5_000_000));
        assert_eq!(listens.len(), 3);
    }
    let requests = lb.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url.query(), None, "nothing but the MBID");
    assert_eq!(requests[0].method.as_str(), "GET");
    assert_eq!(requests[0].body.len(), 0, "no body");
    assert_only_starr_identifies(&lb).await;
    assert!(mb.received_requests().await.unwrap().is_empty());
    let entries = cache.0.lock().unwrap();
    let (body, ttl) = entries
        .get(TOP_RELEASE_GROUPS.trim_start_matches('/'))
        .unwrap();
    assert_eq!(*ttl, Duration::from_hours(24));
    let body = String::from_utf8(body.clone()).unwrap();
    assert!(!body.contains("Radiohead"), "compact: {body}");
    assert!(body.contains(OK_COMPUTER), "{body}");
}

/// `ListenBrainz` only decorates: listens join the default view by
/// release-group MBID; an entry outside it (a live bootleg typed "Album")
/// never appears, and albums `ListenBrainz` does not list have none.
#[tokio::test]
async fn listens_join_the_default_view_by_release_group() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws(&format!("artist/{RADIOHEAD}"))
        .respond_with(json("ws2/artist_radiohead.json"))
        .mount(&mb)
        .await;
    ws("release-group")
        .and(query_param("query", DEFAULT_VIEW_QUERY))
        .respond_with(json("ws2/search_release_group_default_view_radiohead.json"))
        .mount(&mb)
        .await;
    get(TOP_RELEASE_GROUPS)
        .respond_with(json("listenbrainz/top_release_groups_radiohead.json"))
        .mount(&lb)
        .await;
    let a = adapter(&mb, &lb);
    let mut details = a
        .artist_default_view(&artist(RADIOHEAD), &Relevance::music_default(), ServeStale)
        .await
        .unwrap();
    let listens = a.artist_listens(&artist(RADIOHEAD)).await.unwrap();
    add_listens(&mut details, &listens);
    let shown: Vec<(&str, Option<u64>)> = details
        .albums()
        .map(|e| (e.title.as_str(), e.album.as_ref().unwrap().listens))
        .collect();
    assert_eq!(
        shown,
        [
            ("Next Album", None),
            ("A Moon Shaped Pool", Some(5_000_000)),
            ("OK Computer", Some(24_000_000)),
            ("Undated EP", None),
        ]
    );
    // Without listens nothing changes.
    add_listens(&mut details, &HashMap::new());
    assert!(
        details
            .albums()
            .all(|e| e.album.as_ref().unwrap().listens.is_none())
    );
}

/// Listens are asked for by a valid artist MBID only, and not while
/// `ListenBrainz` pauses (the page then shows none at once).
#[tokio::test]
async fn artist_listens_take_valid_artists_and_respect_a_pause() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    let a = adapter(&mb, &lb);
    for bad in [
        album(OK_COMPUTER),
        artist("../artist"),
        artist(&RADIOHEAD.to_uppercase()),
    ] {
        assert!(matches!(
            a.artist_listens(&bad).await,
            Err(AdapterError::NotFound(_))
        ));
    }
    assert!(lb.received_requests().await.unwrap().is_empty());
    get(TOP_RELEASE_GROUPS)
        .respond_with(
            json("listenbrainz/top_release_groups_radiohead.json")
                .insert_header("x-ratelimit-remaining", "0")
                .insert_header("x-ratelimit-reset-in", "9"),
        )
        .mount(&lb)
        .await;
    a.artist_listens(&artist(RADIOHEAD)).await.unwrap();
    assert!(matches!(
        a.artist_listens(&artist(RADIOHEAD)).await,
        Err(AdapterError::Throttled { .. })
    ));
    assert_eq!(lb.received_requests().await.unwrap().len(), 1);
}

/// An artist `ListenBrainz` does not know (404, or 204 without a body) has
/// no listens, and that answer is cached like any other: the next page
/// asks nothing. Other failures are not cached.
#[tokio::test]
async fn an_unknown_artist_has_no_listens_cached_for_a_day() {
    for status in [404, 204] {
        let (mb, lb) = (MockServer::start().await, MockServer::start().await);
        get(TOP_RELEASE_GROUPS)
            .respond_with(ResponseTemplate::new(status))
            .expect(1)
            .mount(&lb)
            .await;
        let a = adapter(&mb, &lb).with_cache(Arc::new(MemoryCache::default()));
        for _ in 0..2 {
            assert!(
                a.artist_listens(&artist(RADIOHEAD))
                    .await
                    .unwrap()
                    .is_empty()
            );
        }
    }
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    get(TOP_RELEASE_GROUPS)
        .respond_with(ResponseTemplate::new(500))
        .mount(&lb)
        .await;
    let a = adapter(&mb, &lb).with_cache(Arc::new(MemoryCache::default()));
    for _ in 0..2 {
        assert!(a.artist_listens(&artist(RADIOHEAD)).await.is_err());
    }
    assert_eq!(lb.received_requests().await.unwrap().len(), 2);
}

/// The worker refreshes page 1 of the `ListenBrainz` lanes without reading
/// the cache first and stores each where the web process's `list` looks,
/// for a day (the job runs every 12 h); the web then reads them without a
/// request, Fresh releases also the day after (its request names today).
#[tokio::test]
async fn listenbrainz_lanes_are_refreshed_in_the_background_where_the_web_reads_them() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    get("/1/stats/sitewide/release-groups")
        .and(query_param("range", "week"))
        .and(query_param("offset", "0"))
        .respond_with(json("listenbrainz/sitewide_release_groups_week.json"))
        .expect(2)
        .mount(&lb)
        .await;
    get("/1/stats/sitewide/release-groups")
        .and(query_param("range", "month"))
        .and(query_param("offset", "0"))
        .respond_with(json("listenbrainz/sitewide_release_groups_month.json"))
        .expect(1)
        .mount(&lb)
        .await;
    get("/1/explore/fresh-releases/")
        .and(query_param("release_date", "2026-11-03"))
        .respond_with(json("listenbrainz/fresh_releases.json"))
        .expect(1)
        .mount(&lb)
        .await;
    let cache = Arc::new(MemoryCache::default());
    let worker = adapter(&mb, &lb).with_cache(cache.clone());
    let relevance = Relevance::music_default();
    let trending = worker
        .refresh_list(ListKind::Trending, &relevance)
        .await
        .unwrap();
    assert_eq!(titles(&trending.items), ["Monsters", "After Hours"]);
    let fresh = worker
        .refresh_list(ListKind::FreshReleases, &relevance)
        .await
        .unwrap();
    // As the web shows it: the relevance's release types, newest first.
    assert_eq!(
        titles(&fresh.items),
        ["The Marvelous Real", "Profound Mysteries IV"]
    );
    worker
        .refresh_list(ListKind::Popular, &relevance)
        .await
        .unwrap();
    // A refresh fetches again even while the lane is cached (`expect(2)`).
    worker
        .refresh_list(ListKind::Trending, &relevance)
        .await
        .unwrap();
    {
        let entries = cache.0.lock().unwrap();
        assert_eq!(entries.len(), 3);
        for (key, (_, ttl)) in entries.iter() {
            assert_eq!(*ttl, Duration::from_hours(24), "{key}");
        }
    }
    // Lists without a background refresh are not offered.
    assert_eq!(
        worker
            .refresh_list(ListKind::TopRated, &relevance)
            .await
            .unwrap(),
        Page::end()
    );
    let requests = lb.received_requests().await.unwrap().len();

    let web = adapter(&mb, &lb).with_cache(cache.clone());
    let query = |list| ListQuery {
        kind: MediaKind::Album,
        list,
        page: 1,
        language: "en-US",
        relevance: &relevance,
        filter: None,
    };
    for (list, expected) in [
        (ListKind::Trending, &trending),
        (ListKind::FreshReleases, &fresh),
    ] {
        assert_eq!(&web.list(&query(list)).await.unwrap(), expected);
    }
    web.list(&query(ListKind::Popular)).await.unwrap();
    // The next day the web reads yesterday's refresh rather than asking.
    let tomorrow = adapter(&mb, &lb)
        .with_cache(cache.clone())
        .with_today(today().succ_opt().unwrap());
    assert_eq!(
        tomorrow
            .list(&query(ListKind::FreshReleases))
            .await
            .unwrap(),
        fresh
    );
    assert_eq!(lb.received_requests().await.unwrap().len(), requests);
    assert!(mb.received_requests().await.unwrap().is_empty());
    assert_only_starr_identifies(&lb).await;
}

/// Without a cached answer from today or yesterday, Fresh releases are
/// fetched for today as before.
#[tokio::test]
async fn fresh_releases_older_than_yesterday_are_fetched_again() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    get("/1/explore/fresh-releases/")
        .and(query_param("release_date", "2026-11-01"))
        .respond_with(json("listenbrainz/fresh_releases.json"))
        .expect(1)
        .mount(&lb)
        .await;
    get("/1/explore/fresh-releases/")
        .and(query_param("release_date", "2026-11-03"))
        .respond_with(json("listenbrainz/fresh_releases.json"))
        .expect(1)
        .mount(&lb)
        .await;
    let cache = Arc::new(MemoryCache::default());
    let relevance = Relevance::music_default();
    let old = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
    adapter(&mb, &lb)
        .with_cache(cache.clone())
        .with_today(old)
        .refresh_list(ListKind::FreshReleases, &relevance)
        .await
        .unwrap();
    adapter(&mb, &lb)
        .with_cache(cache.clone())
        .list(&ListQuery {
            kind: MediaKind::Album,
            list: ListKind::FreshReleases,
            page: 1,
            language: "en-US",
            relevance: &relevance,
            filter: None,
        })
        .await
        .unwrap();
}

const NINJA_TUNE: &str = "dc940013-b8a8-4362-a465-291026c04b42";
const TEXT_RECORDS: &str = "b6cda36e-510e-4bca-a655-3db6dd324d8e";

fn label(id: &str) -> CatalogRef {
    CatalogRef {
        kind: MediaKind::Label,
        id: id.into(),
    }
}

/// `GET /ws/2/release?label=<id>&offset=<offset>` as the label page asks.
fn label_browse(id: &str, offset: u64) -> wiremock::MockBuilder {
    ws("release")
        .and(query_param("label", id))
        .and(query_param("inc", "release-groups+artist-credits"))
        .and(query_param("limit", "100"))
        .and(query_param("offset", offset.to_string()))
}

#[tokio::test]
async fn search_finds_labels_when_asked_for_them() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws("label")
        .and(query_param("query", "Ninja Tune"))
        .and(query_param("limit", "25"))
        .and(query_param("offset", "0"))
        .respond_with(json("ws2/search_label_ninja_tune.json"))
        .expect(1)
        .mount(&mb)
        .await;
    let page = adapter(&mb, &lb)
        .search(&SearchQuery {
            text: "Ninja Tune",
            kinds: &[MediaKind::Label],
            page: 1,
            language: "en-US",
        })
        .await
        .unwrap();
    // Recorded live: 5 hits, trimmed to 3 (a second page exists).
    assert_eq!(
        titles(&page.items),
        ["Ninja Tune", "Ninja Tune XX", "Ninja Tune Production Music"]
    );
    let first = &page.items[0];
    assert_eq!(first.item, label(NINJA_TUNE));
    assert_eq!(first.overview, "London\u{2010}based label");
    assert_eq!(first.poster, None);
    // The search's facts travel with the entry (for the preview card).
    let facts = first.label.as_ref().unwrap();
    assert_eq!(facts.label_type.as_deref(), Some("Original Production"));
    assert_eq!(facts.country.as_deref(), Some("GB"));
    assert_eq!(facts.founded, Some(1990));
    assert_eq!((facts.dissolved, facts.ended), (None, false));
    assert_eq!(page.next, Some(2));
    assert_only_starr_identifies(&mb).await;
}

#[tokio::test]
async fn a_failed_label_search_keeps_the_artists_and_albums() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws("artist")
        .respond_with(json("ws2/search_artist_radiohead.json"))
        .expect(1)
        .mount(&mb)
        .await;
    ws("release-group")
        .respond_with(json("ws2/search_release_group_ok_computer.json"))
        .expect(1)
        .mount(&mb)
        .await;
    ws("label")
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&mb)
        .await;
    let page = adapter(&mb, &lb)
        .search(&SearchQuery {
            text: "ok computer",
            kinds: &[MediaKind::Artist, MediaKind::Album, MediaKind::Label],
            page: 1,
            language: "en-US",
        })
        .await
        .unwrap();
    // Labels are the extra: without them the page is what it was before.
    assert_eq!(
        titles(&page.items),
        [
            "Radiohead",
            "Radiohead Tribute Band",
            "OK Computer",
            "OK Computer OKNOTOK 1997 2017"
        ]
    );
    assert_eq!(page.next, Some(2));
}

#[tokio::test]
async fn a_big_label_reads_its_newest_releases_from_the_end() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws(&format!("label/{NINJA_TUNE}"))
        .respond_with(json("ws2/label_ninja_tune.json"))
        .expect(1)
        .mount(&mb)
        .await;
    // 2,328 releases: the first page only for the count, then the newest
    // two pages from the end.
    for (offset, file) in [
        (0, "ws2/browse_label_ninja_tune_offset0.json"),
        (2128, "ws2/browse_label_ninja_tune_offset2128.json"),
        (2228, "ws2/browse_label_ninja_tune_offset2228.json"),
    ] {
        label_browse(NINJA_TUNE, offset)
            .respond_with(json(file))
            .expect(1)
            .mount(&mb)
            .await;
    }
    let details = adapter(&mb, &lb)
        .details(&label(NINJA_TUNE), "en-US")
        .await
        .unwrap();
    assert_eq!(details.entry.item, label(NINJA_TUNE));
    assert_eq!(details.entry.title, "Ninja Tune");
    assert_eq!(details.entry.overview, "London\u{2010}based label");
    let facts = details.facts.label.as_ref().unwrap();
    assert_eq!(facts.label_type.as_deref(), Some("Original Production"));
    assert_eq!(facts.country.as_deref(), Some("GB"));
    assert_eq!(
        (facts.founded, facts.dissolved, facts.ended),
        (Some(1990), None, false)
    );
    let id = uuid::Uuid::parse_str(NINJA_TUNE).unwrap();
    assert_eq!(details.external_ids, [ExternalId::MbLabel(id)]);
    let albums: Vec<_> = details.albums().collect();
    let names = titles(&albums.iter().map(|a| (*a).clone()).collect::<Vec<_>>())
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    // The oldest page is not part of a big label's page.
    assert!(!names.iter().any(|n| n == "Paradise Blown"), "{names:?}");
    // Each release group once, though two releases of it are on the label.
    assert_eq!(names.iter().filter(|n| *n == "Radical Frame").count(), 1);
    assert_eq!(names.iter().filter(|n| *n == "WHODIS").count(), 1);
    // The release group's own credit, types and first release.
    let frame = albums.iter().find(|a| a.title == "Radical Frame").unwrap();
    let facts = frame.album.as_ref().unwrap();
    assert_eq!(facts.primary_type, Some(ReleaseType::Album));
    assert_eq!(facts.secondary_types, [] as [SecondaryType; 0]);
    assert!(facts.artist.is_some());
    assert_eq!(frame.release_date, NaiveDate::from_ymd_opt(2026, 9, 18));
    let sampler = albums
        .iter()
        .find(|a| a.album.as_ref().unwrap().artist_credit == "Various Artists")
        .unwrap();
    assert_eq!(
        sampler.album.as_ref().unwrap().artist,
        Some(starr_core::catalog::VARIOUS_ARTISTS)
    );
    // What the label page shows of it: the category's types, no secondary
    // types, no Various Artists, newest first.
    let shown: Vec<_> =
        starr_core::catalog::label_albums(&Relevance::music_default(), albums.into_iter().cloned());
    let shown: Vec<&str> = shown.iter().map(|a| a.title.as_str()).collect();
    assert_eq!(
        shown,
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
    assert_only_starr_identifies(&mb).await;
}

#[tokio::test]
async fn a_small_label_is_read_whole() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws(&format!("label/{TEXT_RECORDS}"))
        .respond_with(json("ws2/label_text_records.json"))
        .expect(1)
        .mount(&mb)
        .await;
    // 130 releases: the first page and the rest.
    for (offset, file) in [
        (0, "ws2/browse_label_text_records_offset0.json"),
        (100, "ws2/browse_label_text_records_offset100.json"),
    ] {
        label_browse(TEXT_RECORDS, offset)
            .respond_with(json(file))
            .expect(1)
            .mount(&mb)
            .await;
    }
    let details = adapter(&mb, &lb)
        .details(&label(TEXT_RECORDS), "en-US")
        .await
        .unwrap();
    // No disambiguation and no label code: empty, not missing.
    assert_eq!(details.entry.overview, "");
    let shown: Vec<_> =
        starr_core::catalog::label_albums(&Relevance::music_default(), details.albums().cloned());
    let shown: Vec<&str> = shown.iter().map(|a| a.title.as_str()).collect();
    assert_eq!(
        shown,
        ["Secret Life", "Untitled", "There Is Love in You", "Ringer"]
    );
}

#[tokio::test]
async fn a_label_that_is_no_mbid_is_not_found_without_a_request() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    let err = adapter(&mb, &lb)
        .details(&label("../etc"), "en-US")
        .await
        .unwrap_err();
    assert!(matches!(err, AdapterError::NotFound(_)), "{err:?}");
    assert!(mb.received_requests().await.unwrap().is_empty());
}

/// URL relations: one URL answers as one object, several as a list; both
/// read the same, with what each URL is linked to. Unknown single URLs are
/// a 404 and read as nothing. Never cached.
#[tokio::test]
async fn url_lookups_read_one_or_many_urls() {
    let mb = MockServer::start().await;
    let lb = MockServer::start().await;
    ws("url")
        .and(query_param("resource", "https://www.deezer.com/album/9000"))
        .and(query_param(
            "inc",
            "artist-rels+release-rels+release-group-rels",
        ))
        .respond_with(json("ws2/url_deezer_album_9000.json"))
        .mount(&mb)
        .await;
    ws("url")
        .and(query_param("resource", "https://www.deezer.com/album/1"))
        .respond_with(ResponseTemplate::new(404).set_body_string(r#"{"error":"Not Found"}"#))
        .mount(&mb)
        .await;
    let catalog = adapter(&mb, &lb);
    let one = catalog
        .url_links(&["https://www.deezer.com/album/9000".to_owned()])
        .await
        .unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].resource, "https://www.deezer.com/album/9000");
    assert_eq!(
        one[0]
            .releases
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        [OK_COMPUTER_RELEASE]
    );
    assert!(one[0].release_groups.is_empty() && one[0].artists.is_empty());
    let unknown = catalog
        .url_links(&["https://www.deezer.com/album/1".to_owned()])
        .await
        .unwrap();
    assert_eq!(unknown.len(), 0);
    assert_eq!(catalog.url_links(&[]).await.unwrap().len(), 0);

    // Several URLs: one request with every `resource`, answered as a list.
    let mb = MockServer::start().await;
    ws("url")
        .and(query_param("resource", "https://www.deezer.com/artist/399"))
        .respond_with(json("ws2/url_deezer_batch.json"))
        .mount(&mb)
        .await;
    let catalog = adapter(&mb, &lb);
    let asked = [
        "https://www.deezer.com/album/9000".to_owned(),
        "https://www.deezer.com/artist/399".to_owned(),
        "https://www.deezer.com/album/1".to_owned(),
    ];
    let many = catalog.url_links(&asked).await.unwrap();
    assert_eq!(many.len(), 2);
    assert_eq!(
        many[1]
            .artists
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        [RADIOHEAD]
    );
    let requests = mb.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let resources: Vec<String> = requests[0]
        .url
        .query_pairs()
        .filter(|(k, _)| k == "resource")
        .map(|(_, v)| v.into_owned())
        .collect();
    assert_eq!(resources, asked);
    // Again: asked again, nothing cached.
    catalog.url_links(&asked).await.unwrap();
    assert_eq!(mb.received_requests().await.unwrap().len(), 2);
    assert_only_starr_identifies(&mb).await;
}

/// A release's release group, by lookup.
#[tokio::test]
async fn the_release_group_of_a_release_is_a_lookup() {
    let mb = MockServer::start().await;
    let lb = MockServer::start().await;
    ws(&format!("release/{OK_COMPUTER_RELEASE}"))
        .and(query_param("inc", "release-groups"))
        .respond_with(json("ws2/release_ok_computer_release_group.json"))
        .mount(&mb)
        .await;
    let catalog = adapter(&mb, &lb);
    let group = catalog
        .release_group_of(uuid::Uuid::parse_str(OK_COMPUTER_RELEASE).unwrap())
        .await
        .unwrap();
    assert_eq!(group.to_string(), OK_COMPUTER);
}

/// Barcodes: one `OR`ed search (EAN-13 also as UPC-A), each barcode with
/// the release groups of its releases; leading zeros do not count.
#[tokio::test]
async fn barcodes_find_release_groups_in_one_search() {
    let mb = MockServer::start().await;
    let lb = MockServer::start().await;
    ws("release")
        .and(query_param(
            "query",
            "barcode:0724385522925 OR barcode:724385522925 OR barcode:0000000000017 OR barcode:000000000017 OR barcode:0000000000024 OR barcode:000000000024",
        ))
        .respond_with(json("ws2/search_release_barcode.json"))
        .mount(&mb)
        .await;
    let catalog = adapter(&mb, &lb);
    let found = catalog
        .barcode_release_groups(&[
            "0724385522925".to_owned(),
            "0000000000017".to_owned(),
            "0000000000024".to_owned(),
            "not a barcode".to_owned(),
        ])
        .await
        .unwrap();
    let groups =
        |code: &str| -> Vec<String> { found[code].iter().map(ToString::to_string).collect() };
    assert_eq!(groups("0724385522925"), [OK_COMPUTER]);
    assert_eq!(groups("0000000000017").len(), 2);
    assert_eq!(groups("0000000000024").len(), 0);
    assert!(!found.contains_key("not a barcode"));
    assert_eq!(mb.received_requests().await.unwrap().len(), 1);
}

/// A barcode search that `MusicBrainz` refuses fails (the caller goes on
/// without it).
#[tokio::test]
async fn a_refused_barcode_search_fails() {
    let mb = MockServer::start().await;
    let lb = MockServer::start().await;
    ws("release")
        .respond_with(ResponseTemplate::new(503))
        .mount(&mb)
        .await;
    let err = adapter(&mb, &lb)
        .barcode_release_groups(&["0724385522925".to_owned()])
        .await
        .unwrap_err();
    assert!(matches!(err, AdapterError::Throttled { .. }), "{err:?}");
}

/// An artist alone: one lookup, no discography read.
#[tokio::test]
async fn an_artist_alone_is_one_lookup() {
    let mb = MockServer::start().await;
    let lb = MockServer::start().await;
    ws(&format!("artist/{RADIOHEAD}"))
        .respond_with(json("ws2/artist_radiohead.json"))
        .mount(&mb)
        .await;
    let found = adapter(&mb, &lb)
        .artist_alone(&artist(RADIOHEAD))
        .await
        .unwrap();
    assert_eq!(found.entry.title, "Radiohead");
    assert_eq!(found.children.len(), 0);
    assert_eq!(
        found.external_ids,
        [ExternalId::MbArtist(
            uuid::Uuid::parse_str(RADIOHEAD).unwrap()
        )]
    );
    let paths: Vec<String> = mb
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.url.path().to_owned())
        .collect();
    assert_eq!(paths, [format!("/ws/2/artist/{RADIOHEAD}")]);
}

/// The answer's songs, not its order or score, name the album: a song's
/// recordings are one row that opens on the artist's own, earliest album,
/// then their single, then live albums and samplers; bootlegs never show.
/// Answered from the cache, in a compact form, the second time.
#[tokio::test]
async fn songs_open_on_the_artists_own_album_before_samplers() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    ws("recording")
        .and(query_param(
            "query",
            "((recording:\"harbor lights\" AND artist:\"placeholder band\") \
             OR (recording:\"placeholder band\" AND artist:\"harbor lights\")) \
             AND status:official AND primarytype:(album OR single OR ep)",
        ))
        .and(query_param("limit", "100"))
        .respond_with(json("ws2/search_recording_harbor_lights.json"))
        .expect(1)
        .mount(&mb)
        .await;
    let cache = Arc::new(MemoryCache::default());
    let a = adapter(&mb, &lb).with_cache(cache.clone());
    for _ in 0..2 {
        let songs = a.songs("harbor lights - placeholder band").await.unwrap();
        let rows: Vec<(&str, &str, Vec<&str>)> = songs
            .iter()
            .map(|s| (s.title.as_str(), s.artist.as_str(), titles(&s.releases)))
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "Harbor Lights",
                    "Placeholder Band feat. Guest",
                    vec![
                        "Night Harbor",
                        "Harbor Lights",
                        "Live at the Pier",
                        "Party Sampler"
                    ]
                ),
                ("Harbor Lights", "Cover Band", vec!["Covers"]),
            ]
        );
        let album = &songs[0].releases[0];
        assert_eq!(album.item.id, "00000000-0000-4000-8000-0000000000a1");
        assert_eq!(
            album.poster.as_deref(),
            Some("caa:00000000-0000-4000-8000-0000000000a1")
        );
        let facts = album.album.as_ref().unwrap();
        assert_eq!(facts.artist_credit, "Placeholder Band");
        // The earliest edition's count, not the later deluxe one's.
        assert_eq!(facts.track_count, Some(11));
    }
    assert_only_starr_identifies(&mb).await;
    let entries = cache.0.lock().unwrap();
    let (key, (body, ttl)) = entries.iter().next().unwrap();
    assert!(key.starts_with("songs:ws/2/recording?"), "{key}");
    assert_eq!(*ttl, starr_adapter_musicbrainz::SEARCH_CACHE.min_ttl);
    assert!(!String::from_utf8_lossy(body).contains("aliases"));
}

/// `MusicBrainz` cannot rank a title alone, so it is not asked for one.
#[tokio::test]
async fn a_single_word_asks_for_no_songs_and_failures_are_not_cached() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    let cache = Arc::new(MemoryCache::default());
    let a = adapter(&mb, &lb).with_cache(cache.clone());
    assert_eq!(a.songs("harbor").await.unwrap(), []);
    assert!(mb.received_requests().await.unwrap().is_empty());
    ws("recording")
        .respond_with(ResponseTemplate::new(503))
        .mount(&mb)
        .await;
    let err = a.songs("harbor lights").await.unwrap_err();
    assert!(matches!(err, AdapterError::Throttled { .. }), "{err:?}");
    assert!(cache.0.lock().unwrap().is_empty());
}

/// The path of the similar artists, as the cache keys them.
const SIMILAR: &str = "similar-artists/json";

/// Answer the similar artists of Radiohead and their popularity.
async fn mount_similar(lb: &MockServer, similar: ResponseTemplate, popularity: ResponseTemplate) {
    get("/similar-artists/json")
        .and(query_param("artist_mbids", RADIOHEAD))
        .respond_with(similar)
        .mount(lb)
        .await;
    Mock::given(method("POST"))
        .and(path("/1/popularity/artist"))
        .and(header("user-agent", USER_AGENT))
        .respond_with(popularity)
        .mount(lb)
        .await;
}

/// Lifetimes of the cached similar artists.
fn similar_lifetimes(cache: &MemoryCache) -> Vec<Duration> {
    let entries = cache.0.lock().unwrap();
    entries
        .iter()
        .filter(|(key, _)| key.starts_with(SIMILAR))
        .map(|(_, (_, ttl))| *ttl)
        .collect()
}

/// Similar artists cost two requests that carry artist MBIDs only; the
/// finished order is kept for 30 days. The artist itself and
/// special-purpose artists are neither shown nor asked about.
#[tokio::test]
async fn similar_artists_are_ordered_by_closeness_and_kept_a_month() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    mount_similar(
        &lb,
        json("listenbrainz/similar_artists.json"),
        json("listenbrainz/popularity_artist.json"),
    )
    .await;
    let cache = Arc::new(MemoryCache::default());
    let a = adapter(&mb, &lb).with_cache(cache.clone());
    for _ in 0..2 {
        let found = a.similar_artists(&artist(RADIOHEAD)).await.unwrap();
        assert_eq!(
            titles(&found),
            [
                "Close Neighbours",
                "Middle Ground",
                "Stadium Giants",
                "[re:lorem]",
                "Nobody Counted",
                "Zero Listeners",
            ]
        );
        assert_eq!(
            found[0].item,
            artist("a0000000-0000-4000-8000-000000000002")
        );
        assert_eq!(found[0].overview, "invented duo");
    }
    let requests = lb.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2, "the second read is cached");
    let query: Vec<String> = requests[0]
        .url
        .query_pairs()
        .map(|(name, _)| name.into_owned())
        .collect();
    assert_eq!(query, ["artist_mbids", "algorithm"]);
    let body: serde_json::Value = serde_json::from_slice(&requests[1].body).unwrap();
    let asked: Vec<String> = [1, 2, 3, 7, 8, 9]
        .iter()
        .map(|n| format!("a0000000-0000-4000-8000-00000000000{n}"))
        .collect();
    assert_eq!(body, serde_json::json!({ "artist_mbids": asked }));
    assert_only_starr_identifies(&lb).await;
    assert!(mb.received_requests().await.unwrap().is_empty());
    assert_eq!(similar_lifetimes(&cache), [Duration::from_hours(30 * 24)]);
}

#[tokio::test]
async fn at_most_twelve_similar_artists_are_kept() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    let id = |n: usize| format!("a0000000-0000-4000-8000-0000000000{n:02}");
    let similar: Vec<_> = (10..40)
        .map(|n| serde_json::json!({ "artist_mbid": id(n), "name": format!("A{n}"), "score": n }))
        .collect();
    let popularity: Vec<_> = (10..40)
        .map(|n| serde_json::json!({ "artist_mbid": id(n), "total_user_count": 100 }))
        .collect();
    mount_similar(
        &lb,
        ResponseTemplate::new(200).set_body_json(similar),
        ResponseTemplate::new(200).set_body_json(popularity),
    )
    .await;
    let found = adapter(&mb, &lb)
        .similar_artists(&artist(RADIOHEAD))
        .await
        .unwrap();
    assert_eq!(found.len(), 12);
    assert_eq!(found[0].title, "A39");
}

/// No similar artists is an answer, kept for a week; nothing is asked
/// about nobody.
#[tokio::test]
async fn no_similar_artists_are_kept_a_week() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    mount_similar(
        &lb,
        ResponseTemplate::new(200).set_body_string("[]"),
        ResponseTemplate::new(500),
    )
    .await;
    let cache = Arc::new(MemoryCache::default());
    let a = adapter(&mb, &lb).with_cache(cache.clone());
    for _ in 0..2 {
        assert_eq!(a.similar_artists(&artist(RADIOHEAD)).await.unwrap(), []);
    }
    assert_eq!(lb.received_requests().await.unwrap().len(), 1);
    assert_eq!(similar_lifetimes(&cache), [Duration::from_hours(7 * 24)]);
}

/// An outage, a changed format or a popularity answer without any count or
/// for only some of the artists fails and is not kept: the next page asks again.
#[tokio::test]
async fn failed_similar_artists_are_not_kept() {
    let similar = || json("listenbrainz/similar_artists.json");
    let text = |body: &str| ResponseTemplate::new(200).set_body_string(body);
    for (answer, popularity) in [
        (ResponseTemplate::new(500), text("[]")),
        (ResponseTemplate::new(404), text("[]")),
        (text("<html>moved</html>"), text("[]")),
        (text(r#"{"data": []}"#), text("[]")),
        (
            text(r#"[{"mbid": "x", "name": "Y", "score": 1}]"#),
            text("[]"),
        ),
        (
            text(r#"[{"artist_mbid": "x", "name": "Y", "score": 1}]"#),
            text("[]"),
        ),
        (similar(), ResponseTemplate::new(500)),
        (similar(), text("[]")),
        (similar(), text("{}")),
        // Only some of the artists asked about: the others would be ranked
        // as unknown.
        (
            similar(),
            text(
                r#"[{"artist_mbid": "a0000000-0000-4000-8000-000000000001", "total_user_count": 5}]"#,
            ),
        ),
    ] {
        let (mb, lb) = (MockServer::start().await, MockServer::start().await);
        mount_similar(&lb, answer, popularity).await;
        let cache = Arc::new(MemoryCache::default());
        let a = adapter(&mb, &lb).with_cache(cache.clone());
        let failed = a.similar_artists(&artist(RADIOHEAD)).await;
        assert!(
            matches!(failed, Err(ref e) if !matches!(e, AdapterError::NotFound(_))),
            "{failed:?}"
        );
        assert_eq!(similar_lifetimes(&cache), Vec::<Duration>::new());
    }
}

/// Similar artists are asked for by a valid artist MBID only, and not at
/// all while `ListenBrainz` pauses: the order would fail.
#[tokio::test]
async fn similar_artists_take_valid_artists_and_respect_a_pause() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    let labs = ServiceClient::public_with("labs", fast(), Url::parse(&lb.uri()).unwrap()).unwrap();
    let listens =
        ServiceClient::public_with("listenbrainz", fast(), Url::parse(&lb.uri()).unwrap()).unwrap();
    let a = MusicBrainz::new(mb_client(&mb.uri(), fast()))
        .with_listenbrainz(listens.clone())
        .with_listenbrainz_labs(labs);
    for bad in [album(OK_COMPUTER), artist("../artist")] {
        assert!(matches!(
            a.similar_artists(&bad).await,
            Err(AdapterError::NotFound(_))
        ));
    }
    listens.pause_for(Duration::from_secs(60));
    assert!(matches!(
        a.similar_artists(&artist(RADIOHEAD)).await,
        Err(AdapterError::Throttled { .. })
    ));
    assert!(lb.received_requests().await.unwrap().is_empty());
}

/// The search for the artists of a listening history: every artist of a name
/// with what tells them apart, asked for once a day; nothing of a failure is
/// quoted.
#[tokio::test]
async fn artists_named_come_with_what_tells_them_apart() {
    let (mb, lb) = (MockServer::start().await, MockServer::start().await);
    let answer = serde_json::json!({ "count": 3, "offset": 0, "artists": [
        { "id": RADIOHEAD, "name": "Blank/Page", "score": "100", "type": "Group",
          "country": "AT", "disambiguation": "Placeholder duo" },
        { "id": OK_COMPUTER, "name": "Blank Page", "score": 97, "disambiguation": "" },
        { "id": "not-a-uuid", "name": "Broken row", "score": 10 },
    ]});
    ws("artist")
        .and(query_param("query", "blank\\/page"))
        .and(query_param("limit", "100"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .expect(1)
        .mount(&mb)
        .await;
    let a = adapter(&mb, &lb).with_cache(Arc::new(MemoryCache::default()));
    assert_eq!(a.cached_artists_named("blank/page").await, None);
    let hits = a.artists_named("blank/page").await.unwrap();
    let shown: Vec<_> = hits
        .iter()
        .map(|hit| {
            let (kind, country) = (hit.kind.as_deref(), hit.country.as_deref());
            (
                &*hit.name,
                hit.score,
                hit.disambiguation.as_deref(),
                kind,
                country,
            )
        })
        .collect();
    let duo = (
        "Blank/Page",
        100,
        Some("Placeholder duo"),
        Some("Group"),
        Some("AT"),
    );
    assert_eq!(shown, [duo, ("Blank Page", 97, None, None, None)]);
    assert_eq!(a.artists_named("blank/page").await.unwrap(), hits);
    assert_eq!(a.cached_artists_named("blank/page").await, Some(hits));

    ws("artist")
        .and(query_param("query", "secret"))
        .respond_with(ResponseTemplate::new(400).set_body_string("cannot parse 'secret'"))
        .mount(&mb)
        .await;
    ws("artist")
        .and(query_param("query", "changed secret"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"found":"secret"}"#))
        .mount(&mb)
        .await;
    for name in ["secret", "changed secret"] {
        let err = a.artists_named(name).await.unwrap_err();
        assert!(!format!("{err:?}").contains("secret"), "{err:?}");
        assert_eq!(a.cached_artists_named(name).await, None);
    }
}

/// A page holds whole releases with up to 500 tracks together, so the next
/// one starts after as many as came, whatever the limit.
#[tokio::test]
async fn editions_are_read_page_by_page_and_no_further() {
    let server = MockServer::start().await;
    let credit = |id: &str| {
        serde_json::json!([{ "name": "Somebody", "joinphrase": " & ",
                             "artist": { "id": id, "name": "Some Body" } }])
    };
    let release = |n: u32| {
        serde_json::json!({
            "id": format!("00000000-0000-4000-a000-{n:012}"), "title": "Album",
            "status": null, "date": "", "country": null, "barcode": "",
            "release-group": { "id": OK_COMPUTER, "artist-credit": credit(RADIOHEAD) },
            "media": [
                { "position": 1, "format": "CD", "tracks": [
                    { "id": OK_COMPUTER_RELEASE, "position": 1, "title": "One", "length": null,
                      "recording": { "id": OK_COMPUTER }, "artist-credit": credit(OK_COMPUTER) },
                    { "id": OK_COMPUTER, "position": 2, "title": "Two", "length": 1000,
                      "artist-credit": credit(RADIOHEAD) }] },
                { "position": 2, "format": null }],
        })
    };
    let page = |releases: Vec<serde_json::Value>| {
        ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "release-count": 9, "release-offset": 0, "releases": releases }))
    };
    for (offset, releases) in [("0", vec![1, 2]), ("2", vec![3]), ("3", vec![4])] {
        Mock::given(path("/ws/2/release"))
            .and(query_param("release-group", OK_COMPUTER))
            .and(query_param(
                "inc",
                "recordings+artist-credits+media+release-groups",
            ))
            .and(query_param("offset", offset))
            .and(header("user-agent", USER_AGENT))
            .respond_with(page(releases.into_iter().map(release).collect()))
            .expect(1)
            .mount(&server)
            .await;
    }
    let mb = MusicBrainz::new(mb_client(&server.uri(), fast()));
    let found = mb
        .editions(OK_COMPUTER.parse().unwrap(), EDITION_PAGES)
        .await
        .unwrap();
    assert!(!found.complete, "nine there are");
    assert_eq!(found.editions.len(), 4);
    assert_eq!(found.artists[0].name, "Somebody");
    assert_eq!(found.artists[0].join, " & ");
    let first = &found.editions[0];
    assert_eq!(
        (&first.date, &first.status, &first.barcode),
        (&None, &None, &None)
    );
    let tracks = &first.media[0].tracks;
    assert_eq!(tracks[0].artists[0].id.to_string(), OK_COMPUTER);
    assert!(tracks[1].artists.is_empty(), "the album's");
    assert_eq!(
        (tracks[0].length_ms, tracks[1].length_ms),
        (None, Some(1000))
    );
    assert_eq!(first.media[1].tracks, []);
}

/// The pages can be of different days: with a release added in between, one
/// comes twice, and with one removed, another is skipped.
#[tokio::test]
async fn editions_of_a_list_that_changed_are_not_all_there() {
    for (first_count, last, complete) in [(3, 3, true), (3, 2, false), (4, 3, false)] {
        let server = MockServer::start().await;
        let release = |n: u32| {
            serde_json::json!({
                "id": format!("00000000-0000-4000-a000-{n:012}"), "title": "Album" })
        };
        for (offset, count, releases) in [("0", first_count, vec![1, 2]), ("2", 3, vec![last])] {
            let releases: Vec<_> = releases.into_iter().map(release).collect();
            Mock::given(path("/ws/2/release"))
                .and(query_param("offset", offset))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "release-count": count, "releases": releases })))
                .expect(1)
                .mount(&server)
                .await;
        }
        let mb = MusicBrainz::new(mb_client(&server.uri(), fast()));
        let album = OK_COMPUTER.parse().unwrap();
        let found = mb.editions(album, EDITION_PAGES).await.unwrap();
        assert_eq!(found.complete, complete);
    }
}
