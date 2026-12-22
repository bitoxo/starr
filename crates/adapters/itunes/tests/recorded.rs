//! iTunes adapter against `wiremock` fakes replaying `fixtures/recorded/`:
//! answers of the public iTunes Search API and Apple's marketing RSS
//! charts, recorded 2026-12-08 (see `fixtures/README.md`). Starr's tests
//! never call Apple.
//!
//! Every mock requires Starr's exact User-Agent, so a request without it
//! fails the test.
#![allow(clippy::unwrap_used, clippy::too_many_lines)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use secrecy::SecretString;
use starr_adapter_itunes::artwork::{ArtworkCdn, cache_stem};
use starr_adapter_itunes::{
    AUTH, CHART_CACHE, DESCRIPTOR, DETAILS_CACHE, ITunes, SEARCH_CACHE, charts_client,
    client_options,
};
use starr_adapter_kit::{ClientOptions, Endpoint, ResponseCache, ServiceClient};
use starr_core::adapters::{AdapterError, Probe, RateLimit};
use starr_core::catalog::{
    Catalog, CatalogRef, ExternalId, ListKind, ListQuery, MediaKind, Relevance, SearchQuery,
};
use url::Url;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const USER_AGENT: &str = concat!(
    "Starr/",
    env!("CARGO_PKG_VERSION"),
    " ( https://github.com/bitoxo/starr )"
);

/// Fast enough that functional tests do not wait; the real budget is
/// tested on its own below.
const FAST: RateLimit = RateLimit {
    requests: 100,
    per: Duration::from_secs(1),
};

fn fixture(name: &str) -> String {
    let file = format!("{}/fixtures/recorded/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{file}: {e}"))
}

/// Apple answers the Search API as `text/javascript`.
fn recorded(name: &str) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("content-type", "text/javascript; charset=utf-8")
        .set_body_string(fixture(name))
}

fn options(rate_limit: RateLimit) -> ClientOptions {
    ClientOptions {
        rate_limit,
        ..client_options(100)
    }
}

fn client(uri: &str, options: ClientOptions) -> ServiceClient {
    ServiceClient::with_options(
        &DESCRIPTOR,
        Endpoint {
            base_url: Url::parse(uri).unwrap(),
            auth: AUTH,
            // The directory takes no credential.
            credential: SecretString::from(String::new()),
        },
        options,
    )
    .unwrap()
}

#[derive(Debug, Default)]
struct MemoryCache(Mutex<HashMap<String, (Vec<u8>, Duration)>>);

impl ResponseCache for MemoryCache {
    fn get<'a>(&'a self, key: &'a str) -> starr_adapter_kit::BoxFuture<'a, Option<Vec<u8>>> {
        let hit = self.0.lock().unwrap().get(key).map(|(b, _)| b.clone());
        Box::pin(async move { hit })
    }

    fn put<'a>(
        &'a self,
        key: &'a str,
        body: &'a [u8],
        ttl: Duration,
    ) -> starr_adapter_kit::BoxFuture<'a, ()> {
        self.0
            .lock()
            .unwrap()
            .insert(key.to_owned(), (body.to_vec(), ttl));
        Box::pin(async {})
    }
}

impl MemoryCache {
    fn ttls(&self) -> Vec<Duration> {
        self.0.lock().unwrap().values().map(|(_, t)| *t).collect()
    }
}

struct World {
    apple: MockServer,
    itunes: ITunes,
    cache: Arc<MemoryCache>,
}

async fn world() -> World {
    let apple = MockServer::start().await;
    let cache = Arc::new(MemoryCache::default());
    let itunes = ITunes::new(client(&apple.uri(), options(FAST)))
        .with_charts(charts_client(Url::parse(&apple.uri()).unwrap(), 100).unwrap())
        .with_cache(cache.clone());
    World {
        apple,
        itunes,
        cache,
    }
}

fn search(text: &str) -> SearchQuery<'_> {
    SearchQuery {
        text,
        kinds: &[MediaKind::Podcast],
        page: 1,
        language: "en-US",
    }
}

fn top(relevance: &Relevance, page: u32) -> ListQuery<'_> {
    ListQuery {
        kind: MediaKind::Podcast,
        list: ListKind::Popular,
        page,
        language: "en-US",
        relevance,
        filter: None,
    }
}

async fn requests(server: &MockServer) -> usize {
    server.received_requests().await.unwrap().len()
}

#[tokio::test]
async fn search_reads_podcasts_of_the_storefront() {
    let w = world().await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .and(header("user-agent", USER_AGENT))
        .and(query_param("term", "history"))
        .and(query_param("media", "podcast"))
        .and(query_param("entity", "podcast"))
        .and(query_param("country", "us"))
        .and(query_param("limit", "25"))
        .respond_with(recorded("search_history_us.json"))
        .expect(1)
        .mount(&w.apple)
        .await;

    let page = w.itunes.search(&search(" history ")).await.unwrap();
    assert_eq!(page.items.len(), 25);
    assert_eq!(page.next, None);
    let first = &page.items[0];
    assert_eq!(first.item.kind, MediaKind::Podcast);
    assert_eq!(first.item.id, "1291579828");
    assert_eq!(first.title, "History That Doesn't Suck");
    assert_eq!(
        first.release_date,
        chrono::NaiveDate::from_ymd_opt(2026, 12, 7)
    );
    assert_eq!(
        first.poster.as_deref(),
        Some(
            "itunes:is1-ssl~Podcasts221~v4~73~50~1f~73501fd7-de66-cdfe-d316-334eae92b855~mza_17847109988024788034.jpg"
        )
    );
    // "Podcasts" (26) itself is never a genre.
    assert_eq!(first.genre_ids, [1487, 1304]);
    let facts = first.podcast.as_ref().unwrap();
    assert_eq!(facts.author, "Prof. Greg Jackson");
    assert_eq!(facts.genres, ["History", "Education"]);
    assert_eq!(facts.episode_count, Some(240));
    assert!(!facts.explicit);
    assert_eq!(
        facts.store_url.as_deref(),
        Some("https://podcasts.apple.com/us/podcast/history-that-doesnt-suck/id1291579828")
    );
    // The feed only as its key, matching inventory's.
    assert_eq!(
        facts.feed_hash,
        starr_adapter_kit::feed_hash(
            "https://rss.amperwave.net/v2/feed/audacynetwork/e69da14a26973f1dc761432876205254"
        )
    );
    assert!(page.items.iter().all(|e| e.poster.is_some()));

    // Cached for an hour: the same search again asks nothing.
    w.itunes.search(&search("history")).await.unwrap();
    assert_eq!(w.cache.ttls(), [SEARCH_CACHE.max_ttl]);
}

#[tokio::test]
async fn search_follows_the_category_country_and_skips_other_kinds() {
    let w = world().await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .and(query_param("country", "de"))
        .respond_with(recorded("search_history_us.json"))
        .expect(1)
        .mount(&w.apple)
        .await;
    let de = w.itunes.clone().with_country("DE");
    assert_eq!(de.search(&search("history")).await.unwrap().items.len(), 25);
    // Blank text, later pages, other kinds: nothing is asked.
    for query in [
        search("  "),
        SearchQuery {
            page: 2,
            ..search("history")
        },
        SearchQuery {
            kinds: &[MediaKind::Album],
            ..search("history")
        },
    ] {
        assert_eq!(de.search(&query).await.unwrap().items.len(), 0);
    }
}

#[tokio::test]
async fn an_unknown_country_is_refused_by_apple() {
    let w = world().await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .respond_with(
            ResponseTemplate::new(400).set_body_string(fixture("search_unknown_country.json")),
        )
        .mount(&w.apple)
        .await;
    let err = w
        .itunes
        .clone()
        .with_country("xx")
        .search(&search("history"))
        .await
        .unwrap_err();
    assert!(matches!(err, AdapterError::Rejected(_)), "{err:?}");
    // Errors are not cached.
    assert_eq!(w.cache.ttls().len(), 0);
}

#[tokio::test]
async fn details_are_the_podcast_of_the_lookup_with_its_keys() {
    let w = world().await;
    Mock::given(method("GET"))
        .and(path("/lookup"))
        .and(header("user-agent", USER_AGENT))
        .and(query_param("id", "1451109634"))
        .and(query_param("country", "us"))
        .respond_with(recorded("lookup_podcast_1451109634.json"))
        .expect(1)
        .mount(&w.apple)
        .await;
    let item = CatalogRef {
        kind: MediaKind::Podcast,
        id: "1451109634".to_owned(),
    };
    let details = w.itunes.details(&item, "en-US").await.unwrap();
    assert_eq!(details.entry.title, "Throughline");
    let feed = starr_adapter_kit::feed_hash("https://feeds.npr.org/510333/podcast.xml").unwrap();
    assert_eq!(
        details.external_ids,
        [
            ExternalId::ItunesPodcast(1_451_109_634),
            ExternalId::PodcastFeed(feed.clone())
        ]
    );
    let facts = details.entry.podcast.as_ref().unwrap();
    assert_eq!(facts.author, "NPR");
    assert_eq!(facts.episode_count, Some(521));
    assert_eq!(facts.feed_hash.as_deref(), Some(feed.as_str()));
    assert_eq!(
        facts.store_url.as_deref(),
        Some("https://podcasts.apple.com/us/podcast/throughline/id1451109634")
    );
    assert!(details.genres.iter().all(|g| g.name != "Podcasts"));
    // Cached for a day.
    w.itunes.details(&item, "en-US").await.unwrap();
    assert_eq!(w.cache.ttls(), [DETAILS_CACHE.max_ttl]);
}

#[tokio::test]
async fn a_lookup_of_anything_but_that_podcast_is_not_found() {
    let w = world().await;
    Mock::given(method("GET"))
        .and(path("/lookup"))
        .and(query_param("id", "125443881"))
        .respond_with(recorded("lookup_artist_125443881.json"))
        .mount(&w.apple)
        .await;
    Mock::given(method("GET"))
        .and(path("/lookup"))
        .and(query_param("id", "1"))
        .respond_with(recorded("lookup_unknown.json"))
        .mount(&w.apple)
        .await;
    for id in ["125443881", "1"] {
        let err = w
            .itunes
            .details(
                &CatalogRef {
                    kind: MediaKind::Podcast,
                    id: id.to_owned(),
                },
                "en-US",
            )
            .await
            .unwrap_err();
        assert!(matches!(err, AdapterError::NotFound(_)), "{id}: {err:?}");
    }
    let before = requests(&w.apple).await;
    // Not an id at all: refused before asking.
    let err = w
        .itunes
        .details(
            &CatalogRef {
                kind: MediaKind::Podcast,
                id: "01451109634".to_owned(),
            },
            "en-US",
        )
        .await
        .unwrap_err();
    assert!(matches!(err, AdapterError::NotFound(_)));
    assert_eq!(requests(&w.apple).await, before);
}

#[tokio::test]
async fn top_podcasts_are_the_chart_of_the_country_paged_from_one_answer() {
    let w = world().await;
    Mock::given(method("GET"))
        .and(path("/api/v2/us/podcasts/top/100/podcasts.json"))
        .and(header("user-agent", USER_AGENT))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/json")
                .set_body_string(fixture("charts_top_us.json")),
        )
        .expect(1)
        .mount(&w.apple)
        .await;
    let us = Relevance::podcast_default();
    let first = w.itunes.list(&top(&us, 1)).await.unwrap();
    assert_eq!(first.items.len(), 25);
    assert_eq!(first.next, Some(2));
    let daily = &first.items[0];
    assert_eq!(daily.item.id, "1200361736");
    assert_eq!(daily.title, "The Daily");
    assert!(
        daily
            .poster
            .as_deref()
            .is_some_and(|p| p.starts_with("itunes:is1-ssl~Podcasts"))
    );
    let facts = daily.podcast.as_ref().unwrap();
    assert_eq!(facts.author, "The New York Times");
    assert_eq!(facts.genres, ["News"]);
    assert_eq!(facts.feed_hash, None);
    assert_eq!(
        facts.store_url.as_deref(),
        Some("https://podcasts.apple.com/us/podcast/the-daily/id1200361736")
    );
    // Apple's charts spell the rating "Explict": those podcasts are explicit.
    let explicit = |id: &str| {
        first
            .items
            .iter()
            .find(|e| e.item.id == id)
            .and_then(|e| e.podcast.as_ref())
            .map(|f| f.explicit)
    };
    assert_eq!(explicit("1521578868"), Some(true));
    assert_eq!(explicit("1200361736"), Some(false));
    let second = w.itunes.list(&top(&us, 2)).await.unwrap();
    assert_eq!(second.items.len(), 7);
    assert_eq!(second.next, None);
    assert_eq!(w.itunes.list(&top(&us, 3)).await.unwrap().items.len(), 0);
    // One request for every page, cached six hours.
    assert_eq!(w.cache.ttls(), [CHART_CACHE.max_ttl]);
}

#[tokio::test]
async fn the_chart_follows_the_relevance_and_serves_nothing_else() {
    let w = world().await;
    Mock::given(method("GET"))
        .and(path("/api/v2/de/podcasts/top/100/podcasts.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(fixture("charts_top_us.json")))
        .expect(1)
        .mount(&w.apple)
        .await;
    let de = Relevance {
        country: Some("DE".to_owned()),
        ..Relevance::default()
    };
    assert_eq!(w.itunes.list(&top(&de, 1)).await.unwrap().items.len(), 25);
    for list in [ListKind::Trending, ListKind::TopRated, ListKind::New] {
        let query = ListQuery {
            list,
            ..top(&de, 1)
        };
        assert_eq!(w.itunes.list(&query).await.unwrap().items.len(), 0);
    }
    let albums = ListQuery {
        kind: MediaKind::Album,
        ..top(&de, 1)
    };
    assert_eq!(w.itunes.list(&albums).await.unwrap().items.len(), 0);
    // A broken relevance never reaches Apple.
    let bad = Relevance {
        country: Some("../x".to_owned()),
        ..Relevance::default()
    };
    assert!(w.itunes.list(&top(&bad, 1)).await.is_err());
}

#[tokio::test]
async fn a_failing_chart_is_an_error_not_an_empty_lane() {
    let w = world().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&w.apple)
        .await;
    assert!(
        w.itunes
            .list(&top(&Relevance::podcast_default(), 1))
            .await
            .is_err()
    );
    assert_eq!(w.cache.ttls().len(), 0);
}

#[tokio::test]
async fn the_probe_looks_up_a_podcast_without_the_cache() {
    let w = world().await;
    Mock::given(method("GET"))
        .and(path("/lookup"))
        .and(query_param("id", "1200361736"))
        .respond_with(recorded("lookup_unknown.json"))
        .expect(2)
        .mount(&w.apple)
        .await;
    w.itunes.probe().await.unwrap();
    w.itunes.probe().await.unwrap();
    assert_eq!(w.cache.ttls().len(), 0);
}

/// No request above the budget and no burst: a second distinct search
/// within three seconds waits for its turn instead of reaching Apple.
#[tokio::test]
async fn no_request_goes_out_above_the_budget() {
    let apple = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .respond_with(recorded("lookup_unknown.json"))
        .mount(&apple)
        .await;
    let itunes = ITunes::new(client(&apple.uri(), client_options(100)));
    itunes.search(&search("term 0")).await.unwrap();
    assert_eq!(requests(&apple).await, 1);
    let late =
        tokio::time::timeout(Duration::from_millis(500), itunes.search(&search("term 1"))).await;
    assert!(late.is_err(), "the second search went out at once");
    assert_eq!(requests(&apple).await, 1);
}

#[tokio::test]
async fn artwork_comes_from_the_cdn_path_of_a_valid_reference_only() {
    let cdn_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(
            "/image/thumb/Podcasts221/v4/da/c1/8e/dac18e58-b4c2-525a-2322-b4ec96ee5008/mza_3318470252564262999.jpg/500x500bb.jpg",
        ))
        .and(header("user-agent", USER_AGENT))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/jpeg")
                .set_body_bytes(b"\xff\xd8\xff".to_vec()),
        )
        .expect(1)
        .mount(&cdn_server)
        .await;
    let cdn = ArtworkCdn::with_base(Url::parse(&cdn_server.uri()).unwrap());
    let reference = "is1-ssl~Podcasts221~v4~da~c1~8e~dac18e58-b4c2-525a-2322-b4ec96ee5008~mza_3318470252564262999.jpg";
    let image = cdn.fetch("500", reference).await.unwrap();
    assert_eq!(image.content_type.as_deref(), Some("image/jpeg"));
    assert_eq!(cache_stem(reference).len(), 64);
    // Refused without a request.
    for (size, bad) in [
        ("500", "is1-ssl~..~etc"),
        ("500", "evil.example~a.jpg"),
        ("w500", reference),
    ] {
        assert!(cdn.fetch(size, bad).await.is_err(), "{size} {bad}");
    }
    assert_eq!(requests(&cdn_server).await, 1);
}

#[tokio::test]
async fn subscribing_reads_the_feed_fresh_and_never_caches_or_quotes_it() {
    let w = world().await;
    Mock::given(method("GET"))
        .and(path("/lookup"))
        .and(header("user-agent", USER_AGENT))
        .and(query_param("id", "1451109634"))
        .and(query_param("country", "us"))
        .respond_with(recorded("lookup_podcast_1451109634.json"))
        .expect(2)
        .mount(&w.apple)
        .await;
    let feed = w.itunes.podcast_feed(1_451_109_634).await.unwrap();
    assert_eq!(feed.title, "Throughline");
    assert_eq!(feed.author.as_deref(), Some("NPR"));
    assert_eq!(
        feed.feed_url.expose(),
        "https://feeds.npr.org/510333/podcast.xml"
    );
    // Only artwork on Apple's CDN over https goes to Audiobookshelf.
    let image = feed.image_url.as_deref().unwrap();
    assert!(
        image.starts_with("https://is1-ssl.mzstatic.com/image/thumb/"),
        "{image}"
    );
    // The URL never shows in Debug output, and nothing is cached.
    assert!(!format!("{feed:?}").contains("feeds.npr.org"));
    w.itunes.podcast_feed(1_451_109_634).await.unwrap();
    assert_eq!(w.cache.ttls(), [] as [Duration; 0]);
}

#[tokio::test]
async fn a_lookup_that_does_not_parse_never_quotes_the_feed() {
    let w = world().await;
    Mock::given(method("GET"))
        .and(path("/lookup"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"results":[{"kind":"podcast","collectionId":"x","feedUrl":"https://f.example/s3cret/x.xml"}]}"#,
        ))
        .mount(&w.apple)
        .await;
    let err = w.itunes.podcast_feed(7).await.unwrap_err();
    assert!(!format!("{err:?}").contains("s3cret"), "{err:?}");
    // A podcast without a feed cannot be subscribed.
    let w = world().await;
    Mock::given(method("GET"))
        .and(path("/lookup"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"results":[{"kind":"podcast","collectionId":7,"collectionName":"Show"}]}"#,
        ))
        .mount(&w.apple)
        .await;
    assert!(matches!(
        w.itunes.podcast_feed(7).await,
        Err(AdapterError::NotFound(_))
    ));
}
