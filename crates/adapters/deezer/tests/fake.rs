//! Deezer adapter against `wiremock` fakes serving the hand-written
//! fixtures in `fixtures/` (see its README). Starr's tests never call
//! Deezer.
//!
//! Every mock requires Starr's exact User-Agent, so a request without it
//! fails the test.
#![allow(clippy::unwrap_used, clippy::too_many_lines, clippy::type_complexity)]

use std::time::Duration;

use secrecy::SecretString;
use starr_adapter_deezer::images::DeezerImages;
use starr_adapter_deezer::{AUTH, DESCRIPTOR, Deezer, client_options};
use starr_adapter_kit::{ClientOptions, Endpoint, ServiceClient};
use starr_core::adapters::{AdapterError, Probe, RateLimit};
use starr_core::catalog::{
    Catalog, CatalogRef, ListKind, ListQuery, MediaKind, ReleaseType, Relevance, SearchQuery,
    SecondaryType,
};
use url::Url;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const USER_AGENT: &str = concat!(
    "Starr/",
    env!("CARGO_PKG_VERSION"),
    " ( https://github.com/bitoxo/starr )"
);
const COVER: &str = "deezer:cover:00112233445566778899aabbccddeeff";
const PICTURE: &str = "deezer:artist:0123456789abcdef0123456789abcdef";

const FAST: RateLimit = RateLimit {
    requests: 100,
    per: Duration::from_secs(1),
};

fn fixture(name: &str) -> String {
    let file = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{file}: {e}"))
}

/// Deezer answers JSON and sets bot-manager cookies on every answer.
fn json(name: &str) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("content-type", "application/json; charset=utf-8")
        .insert_header("set-cookie", "_abck=placeholder; Path=/; Secure")
        .set_body_string(fixture(name))
}

fn client(uri: &str) -> ServiceClient {
    ServiceClient::with_options(
        &DESCRIPTOR,
        Endpoint {
            base_url: Url::parse(uri).unwrap(),
            auth: AUTH,
            credential: SecretString::from(String::new()),
        },
        ClientOptions {
            rate_limit: FAST,
            ..client_options(100)
        },
    )
    .unwrap()
}

async fn mount(server: &MockServer, route: &str, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(route))
        .and(header("user-agent", USER_AGENT))
        .respond_with(response)
        .mount(server)
        .await;
}

async fn world() -> (MockServer, Deezer) {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/search/artist"))
        .and(header("user-agent", USER_AGENT))
        .and(query_param("q", "ok computer"))
        .and(query_param("index", "0"))
        .and(query_param("limit", "25"))
        .respond_with(json("search_artist_radiohead.json"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/search/album"))
        .and(header("user-agent", USER_AGENT))
        .and(query_param("q", "ok computer"))
        .and(query_param("index", "0"))
        .respond_with(json("search_album_ok_computer.json"))
        .mount(&server)
        .await;
    mount(&server, "/album/9000", json("album_9000.json")).await;
    mount(&server, "/album/302127", json("album_9000.json")).await;
    mount(&server, "/artist/399", json("artist_399.json")).await;
    Mock::given(method("GET"))
        .and(path("/artist/399/albums"))
        .and(header("user-agent", USER_AGENT))
        .and(query_param("limit", "100"))
        .respond_with(json("artist_399_albums.json"))
        .mount(&server)
        .await;
    let deezer = Deezer::new(client(&server.uri()));
    (server, deezer)
}

fn search(text: &str, page: u32) -> SearchQuery<'_> {
    SearchQuery {
        text,
        kinds: &[MediaKind::Artist, MediaKind::Album, MediaKind::Label],
        page,
        language: "en-US",
    }
}

fn album_ref(id: &str) -> CatalogRef {
    CatalogRef {
        kind: MediaKind::Album,
        id: id.to_owned(),
    }
}

#[tokio::test]
async fn search_finds_artists_then_albums_in_deezers_order() {
    let (server, deezer) = world().await;
    let page = deezer.search(&search("  ok computer ", 1)).await.unwrap();
    let found: Vec<(MediaKind, &str, &str)> = page
        .items
        .iter()
        .map(|e| (e.item.kind, e.item.id.as_str(), e.title.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (MediaKind::Artist, "deezer:399", "Radiohead"),
            (MediaKind::Artist, "deezer:7001", "Radiohead Tribute Band"),
            (
                MediaKind::Album,
                "deezer:9001",
                "OK Computer OKNOTOK 1997 2017"
            ),
            (MediaKind::Album, "deezer:9000", "OK Computer"),
        ]
    );
    // Pictures and covers are proxy references, never URLs; an artist
    // without a picture has none.
    assert_eq!(page.items[0].poster.as_deref(), Some(PICTURE));
    assert_eq!(page.items[1].poster, None);
    assert_eq!(page.items[3].poster.as_deref(), Some(COVER));
    let album = page.items[2].album.as_ref().unwrap();
    assert_eq!(album.artist_credit, "Radiohead");
    // No MBID: Deezer titles never name a MusicBrainz artist.
    assert_eq!(album.artist, None);
    assert_eq!(album.primary_type, Some(ReleaseType::Album));
    assert_eq!(album.secondary_types, [SecondaryType::Compilation]);
    // The album search has a next page.
    assert_eq!(page.next, Some(2));
    // One request per kind; labels are not searched on Deezer.
    let paths: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.url.path().to_owned())
        .collect();
    assert_eq!(paths.len(), 2, "{paths:?}");
    // Blank text and pages past the cap ask nobody.
    assert_eq!(deezer.search(&search(" ", 1)).await.unwrap().items.len(), 0);
    assert_eq!(
        deezer.search(&search("x", 21)).await.unwrap().items.len(),
        0
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_failing_kind_fails_the_whole_search() {
    let server = MockServer::start().await;
    mount(
        &server,
        "/search/artist",
        json("search_artist_radiohead.json"),
    )
    .await;
    mount(&server, "/search/album", ResponseTemplate::new(502)).await;
    let deezer = Deezer::new(client(&server.uri()));
    let err = deezer.search(&search("ok computer", 1)).await.unwrap_err();
    assert!(matches!(err, AdapterError::Transient(_)), "{err:?}");
}

#[tokio::test]
async fn a_slow_search_fails_in_time() {
    let server = MockServer::start().await;
    mount(
        &server,
        "/search/artist",
        json("search_artist_radiohead.json").set_delay(Duration::from_secs(30)),
    )
    .await;
    mount(
        &server,
        "/search/album",
        json("search_album_ok_computer.json"),
    )
    .await;
    let deezer = Deezer::new(client(&server.uri()));
    let started = std::time::Instant::now();
    let err = deezer.search(&search("ok computer", 1)).await.unwrap_err();
    assert!(matches!(err, AdapterError::Transient(_)), "{err:?}");
    assert!(started.elapsed() < Duration::from_secs(7));
}

#[tokio::test]
async fn an_album_has_its_tracklist_label_genres_and_artist() {
    let (_server, deezer) = world().await;
    let album = deezer.album(9000).await.unwrap();
    assert_eq!(
        album.artist,
        Some(CatalogRef {
            kind: MediaKind::Artist,
            id: "deezer:399".to_owned()
        })
    );
    // What maps it to MusicBrainz: its barcode and its main artists.
    assert_eq!(album.upc.as_deref(), Some("0000000000000"));
    assert_eq!(album.credited, [399]);
    let details = album.details;
    assert_eq!(details.entry.item, album_ref("deezer:9000"));
    assert_eq!(details.entry.title, "OK Computer");
    assert_eq!(
        details.entry.release_date,
        chrono::NaiveDate::from_ymd_opt(1997, 5, 21)
    );
    assert_eq!(details.entry.poster.as_deref(), Some(COVER));
    assert_eq!(details.external_ids.len(), 0);
    let names: Vec<&str> = details.genres.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["Rock", "Alternative"]);
    let facts = details.entry.album.unwrap();
    assert_eq!(facts.label.as_deref(), Some("Placeholder Records"));
    assert_eq!(facts.track_count, Some(3));
    let tracks: Vec<(u32, u32, &str, Option<u32>, Option<&str>)> = facts
        .tracks
        .iter()
        .map(|t| {
            (
                t.disc,
                t.position,
                t.title.as_str(),
                t.length_seconds,
                t.artist_credit.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        tracks,
        [
            (1, 1, "Track One", Some(284), None),
            (1, 2, "Track Two", Some(200), Some("Radiohead feat. Guest")),
            (1, 3, "Track Three", Some(136), None),
        ]
    );
    // The same through the catalog contract.
    let via_catalog = deezer
        .details(&album_ref("deezer:9000"), "en-US")
        .await
        .unwrap();
    assert_eq!(via_catalog.entry.title, "OK Computer");
}

#[tokio::test]
async fn an_artist_lists_their_albums() {
    let (_server, deezer) = world().await;
    let artist = deezer
        .details(
            &CatalogRef {
                kind: MediaKind::Artist,
                id: "deezer:399".to_owned(),
            },
            "en-US",
        )
        .await
        .unwrap();
    assert_eq!(artist.entry.title, "Radiohead");
    assert_eq!(artist.entry.poster.as_deref(), Some(PICTURE));
    let albums: Vec<(&str, Option<ReleaseType>, &str)> = artist
        .albums()
        .map(|a| {
            let facts = a.album.as_ref().unwrap();
            (
                a.item.id.as_str(),
                facts.primary_type,
                facts.artist_credit.as_str(),
            )
        })
        .collect();
    assert_eq!(
        albums,
        [
            ("deezer:9002", Some(ReleaseType::Single), "Radiohead"),
            ("deezer:9001", Some(ReleaseType::Album), "Radiohead"),
            ("deezer:9000", Some(ReleaseType::Album), "Radiohead"),
        ]
    );
}

/// An artist's picture alone: one request for the artist, none for their
/// albums; an artist without a picture (or unknown) has none.
#[tokio::test]
async fn an_artists_picture_is_read_alone() {
    let (server, deezer) = world().await;
    let picture = deezer.artist_picture(399).await.unwrap();
    assert_eq!(
        picture.as_deref(),
        PICTURE.strip_prefix("deezer:"),
        "a reference for the image proxy"
    );
    let asked: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.url.path().to_owned())
        .collect();
    assert_eq!(asked, ["/artist/399"]);

    mount(
        &server,
        "/artist/7",
        ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 7, "name": "Placeholder Artist",
            "picture_xl": "https://cdn-images.dzcdn.net/images/artist//1000x1000-000000-80-0-0.jpg",
        })),
    )
    .await;
    assert_eq!(deezer.artist_picture(7).await.unwrap(), None);
    mount(&server, "/artist/8", json("error_no_data.json")).await;
    assert!(matches!(
        deezer.artist_picture(8).await,
        Err(AdapterError::NotFound(_))
    ));
}

#[tokio::test]
async fn only_deezer_ids_of_artists_and_albums_are_asked_for() {
    let (server, deezer) = world().await;
    for item in [
        album_ref("9000"),
        album_ref("b1392450-e666-3926-a536-22c65f834433"),
        album_ref("deezer:09000"),
        CatalogRef {
            kind: MediaKind::Label,
            id: "deezer:9000".to_owned(),
        },
    ] {
        let err = deezer.details(&item, "en-US").await.unwrap_err();
        assert!(
            matches!(err, AdapterError::NotFound(_)),
            "{item:?}: {err:?}"
        );
    }
    assert!(server.received_requests().await.unwrap().is_empty());
    // No lists, nothing to configure.
    let relevance = Relevance::music_default();
    let list = deezer
        .list(&ListQuery {
            kind: MediaKind::Album,
            list: ListKind::Popular,
            page: 1,
            language: "en-US",
            relevance: &relevance,
            filter: None,
        })
        .await
        .unwrap();
    assert_eq!(list.items.len(), 0);
    assert_eq!(
        deezer.configuration().await.unwrap(),
        starr_core::catalog::CatalogConfiguration::default()
    );
}

#[tokio::test]
async fn error_bodies_with_status_200_map_to_the_taxonomy() {
    let server = MockServer::start().await;
    mount(&server, "/album/1", json("error_no_data.json")).await;
    mount(&server, "/album/2", json("error_other.json")).await;
    mount(
        &server,
        "/album/3",
        ResponseTemplate::new(403).set_body_string("<html>"),
    )
    .await;
    mount(&server, "/album/4", json("error_quota.json")).await;
    let deezer = Deezer::new(client(&server.uri()));
    let err = deezer.album(1).await.unwrap_err();
    assert!(matches!(err, AdapterError::NotFound(_)), "{err:?}");
    let err = deezer.album(2).await.unwrap_err();
    assert!(matches!(err, AdapterError::Transient(_)), "{err:?}");
    // The bot protection's refusal is no credential problem.
    let err = deezer.album(3).await.unwrap_err();
    assert!(
        matches!(&err, AdapterError::Rejected(m) if m.contains("refuses")),
        "{err:?}"
    );
    // The quota pauses every caller: the next call fails without a request.
    let err = deezer.album(4).await.unwrap_err();
    assert!(
        matches!(
            err,
            AdapterError::Throttled {
                retry_after: Some(_)
            }
        ),
        "{err:?}"
    );
    let before = server.received_requests().await.unwrap().len();
    let err = deezer.album(1).await.unwrap_err();
    assert!(matches!(err, AdapterError::Throttled { .. }), "{err:?}");
    assert_eq!(server.received_requests().await.unwrap().len(), before);
}

#[tokio::test]
async fn the_probe_reads_one_album_and_starr_sends_no_cookies() {
    let (server, deezer) = world().await;
    let report = deezer.probe().await.unwrap();
    assert_eq!(report.version.to_string(), "1.0.0.0");
    deezer.probe().await.unwrap();
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert_eq!(request.url.path(), "/album/302127");
        // The cookies Deezer set are never sent back.
        assert!(request.headers.get("cookie").is_none());
    }
    // Unknown id: the probe fails.
    let server = MockServer::start().await;
    mount(&server, "/album/302127", json("error_no_data.json")).await;
    let err = Deezer::new(client(&server.uri()))
        .probe()
        .await
        .unwrap_err();
    assert!(matches!(err, AdapterError::NotFound(_)), "{err:?}");
}

#[tokio::test]
async fn images_come_from_the_cdn_path_and_redirects_are_refused() {
    let cdn = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(
            "/images/cover/00112233445566778899aabbccddeeff/500x500-000000-80-0-0.jpg",
        ))
        .and(header("user-agent", USER_AGENT))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/jpeg")
                .set_body_bytes(vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 0]),
        )
        .mount(&cdn)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/images/artist/0123456789abcdef0123456789abcdef/250x250-000000-80-0-0.jpg",
        ))
        .respond_with(
            ResponseTemplate::new(302).insert_header("location", "https://elsewhere.example/x.jpg"),
        )
        .mount(&cdn)
        .await;
    let images = DeezerImages::with_base(Url::parse(&cdn.uri()).unwrap()).unwrap();
    let image = images
        .fetch("500", "cover:00112233445566778899aabbccddeeff")
        .await
        .unwrap();
    assert_eq!(image.body[..3], [0xFF, 0xD8, 0xFF]);
    let err = images
        .fetch("250", "artist:0123456789abcdef0123456789abcdef")
        .await
        .unwrap_err();
    assert!(matches!(err, AdapterError::Rejected(_)), "{err:?}");
    // Invalid references never leave Starr.
    let before = cdn.received_requests().await.unwrap().len();
    for (size, reference) in [
        ("1200", "cover:00112233445566778899aabbccddeeff"),
        ("500", "cover:../../x"),
        ("500", "playlist:00112233445566778899aabbccddeeff"),
    ] {
        assert!(images.fetch(size, reference).await.is_err());
    }
    assert_eq!(cdn.received_requests().await.unwrap().len(), before);
}

/// Requests without Starr's agent get nothing from the fakes: this proves
/// the adapter sends it (wiremock answers 404 to unmatched requests).
#[tokio::test]
async fn requests_carry_starrs_user_agent() {
    let server = MockServer::start().await;
    Mock::given(path("/album/9000"))
        .respond_with(move |request: &Request| {
            assert_eq!(
                request.headers.get("user-agent").unwrap().to_str().unwrap(),
                USER_AGENT
            );
            json("album_9000.json")
        })
        .mount(&server)
        .await;
    Deezer::new(client(&server.uri()))
        .album(9000)
        .await
        .unwrap();
}

/// The charts are one read of `chart/0/albums` (Deezer picks the country
/// by the asking IP), in chart order; an entry Starr cannot read is left
/// out, and a Deezer error fails the read.
#[tokio::test]
async fn the_charts_are_albums_in_chart_order() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/chart/0/albums"))
        .and(header("user-agent", USER_AGENT))
        .and(query_param("limit", "100"))
        .respond_with(json("chart_albums.json"))
        .mount(&server)
        .await;
    let deezer = Deezer::new(client(&server.uri()));
    let albums = deezer.chart_albums().await.unwrap();
    let found: Vec<(&str, &str, Option<ReleaseType>, &str, Option<&str>)> = albums
        .iter()
        .map(|a| {
            let facts = a.album.as_ref().unwrap();
            (
                a.item.id.as_str(),
                a.title.as_str(),
                facts.primary_type,
                facts.artist_credit.as_str(),
                a.poster.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            (
                "deezer:9010",
                "Placeholder Chart Album",
                Some(ReleaseType::Album),
                "Placeholder Artist",
                Some("deezer:cover:aabbccddeeff00112233445566778899"),
            ),
            (
                "deezer:9000",
                "OK Computer",
                Some(ReleaseType::Album),
                "Radiohead",
                Some(COVER),
            ),
            (
                "deezer:9011",
                "Placeholder EP",
                Some(ReleaseType::Ep),
                "Placeholder Artist",
                Some("deezer:cover:ffeeddccbbaa99887766554433221100"),
            ),
        ]
    );
    assert!(albums.iter().all(|a| a.item.kind == MediaKind::Album));

    let failing = MockServer::start().await;
    mount(&failing, "/chart/0/albums", json("error_other.json")).await;
    let err = Deezer::new(client(&failing.uri()))
        .chart_albums()
        .await
        .unwrap_err();
    assert!(matches!(err, AdapterError::Transient(_)), "{err:?}");
}

/// What an album's genres make it, for the charts' filter: one read of
/// the album; Deezer's Kids genre counts as audio drama, a rock album is
/// none of them, an album without a genre says so, and an unknown album
/// is not found.
#[tokio::test]
async fn an_albums_genres_say_what_kind_of_record_it_is() {
    let server = MockServer::start().await;
    mount(&server, "/album/9012", json("album_9012.json")).await;
    mount(&server, "/album/9000", json("album_9000.json")).await;
    mount(&server, "/album/1", json("error_no_data.json")).await;
    Mock::given(path("/album/9013"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 9013, "title": "Placeholder Story, Part 2", "record_type": "album",
            "genre_id": -1, "genres": { "data": [] }
        })))
        .mount(&server)
        .await;
    let deezer = Deezer::new(client(&server.uri()));
    let story = deezer.album_genres(9012).await.unwrap();
    assert!(story.has_genre);
    assert_eq!(story.kinds, [SecondaryType::AudioDrama]);
    let rock = deezer.album_genres(9000).await.unwrap();
    assert!(rock.has_genre);
    assert_eq!(rock.kinds, []);
    let unfiled = deezer.album_genres(9013).await.unwrap();
    assert!(!unfiled.has_genre);
    assert_eq!(unfiled.kinds, []);
    let err = deezer.album_genres(1).await.unwrap_err();
    assert!(matches!(err, AdapterError::NotFound(_)), "{err:?}");
}

/// The country the charts are of: Deezer's `infos` for the asking IP, as
/// its ISO code; an answer without a well-formed code names none, and a
/// Deezer error fails the read.
#[tokio::test]
async fn the_charts_country_is_the_asking_ips() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/infos"))
        .and(header("user-agent", USER_AGENT))
        .respond_with(json("infos.json"))
        .mount(&server)
        .await;
    let deezer = Deezer::new(client(&server.uri()));
    assert_eq!(deezer.country().await.unwrap().as_deref(), Some("CH"));

    let odd = MockServer::start().await;
    Mock::given(path("/infos"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "country_iso": "Switzerland", "open": true
        })))
        .mount(&odd)
        .await;
    assert_eq!(
        Deezer::new(client(&odd.uri())).country().await.unwrap(),
        None
    );

    let failing = MockServer::start().await;
    mount(&failing, "/infos", json("error_other.json")).await;
    let err = Deezer::new(client(&failing.uri()))
        .country()
        .await
        .unwrap_err();
    assert!(matches!(err, AdapterError::Transient(_)), "{err:?}");
}

/// A hit of `GET /search/track`: its album names neither artist nor type.
fn song(title: &str, artist: &str, album: u64, album_title: &str) -> serde_json::Value {
    serde_json::json!({
        "id": album * 10, "title": title, "rank": 1, "type": "track",
        "artist": { "id": 1, "name": artist, "type": "artist" },
        "album": { "id": album, "title": album_title, "type": "album",
                   "md5_image": "00112233445566778899aabbccddeeff" },
    })
}

async fn mount_songs(server: &MockServer, text: &str, hits: &[serde_json::Value]) {
    Mock::given(method("GET"))
        .and(path("/search/track"))
        .and(header("user-agent", USER_AGENT))
        .and(query_param("q", text))
        .and(query_param("limit", "25"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({ "data": hits, "total": hits.len() })),
        )
        .mount(server)
        .await;
}

async fn mount_album(server: &MockServer, id: u64, title: &str, artist: &str, kind: &str) {
    let body = serde_json::json!({
        "id": id, "title": title, "record_type": kind, "nb_tracks": 12,
        "md5_image": "00112233445566778899aabbccddeeff",
        "artist": { "id": 1, "name": artist },
    });
    mount(
        server,
        &format!("/album/{id}"),
        ResponseTemplate::new(200).set_body_json(body),
    )
    .await;
}

/// Each song as title, artist and its albums' ids, best first.
fn songs_of(hits: &[starr_core::catalog::SongHit]) -> Vec<(&str, &str, Vec<&str>)> {
    hits.iter()
        .map(|h| {
            let albums = h.releases.iter().map(|r| r.item.id.as_str()).collect();
            (h.title.as_str(), h.artist.as_str(), albums)
        })
        .collect()
}

async fn album_reads(server: &MockServer) -> usize {
    let requests = server.received_requests().await.unwrap();
    requests
        .iter()
        .filter(|r| r.url.path().starts_with("/album/"))
        .count()
}

/// Songs come in Deezer's order, one row each whatever the version; the
/// artist's own album goes before samplers (by artist or record type), and
/// only songs on several albums cost reads.
#[tokio::test]
async fn a_song_opens_on_the_artists_own_album_before_samplers() {
    let server = MockServer::start().await;
    mount_songs(
        &server,
        "harbor lights",
        &[
            song("Harbor Lights", "Placeholder Band", 1, "Party Sampler"),
            song("Harbor Lights", "Placeholder Band", 2, "Our Best"),
            song(
                "Harbor Lights (Live)",
                "PLACEHOLDER BAND",
                3,
                "Night Harbor",
            ),
            song("Harbor Lights", "Placeholder Band", 4, "Not Read"),
            song("Harbor Lights", "Cover Band", 5, "Covers"),
            serde_json::json!({ "id": 9, "title": "No album" }),
        ],
    )
    .await;
    mount_album(&server, 1, "Party Sampler", "Various Artists", "album").await;
    mount_album(&server, 2, "Our Best", "Placeholder Band", "compile").await;
    mount_album(&server, 3, "Night Harbor", "Placeholder Band", "album").await;
    let deezer = Deezer::new(client(&server.uri()));
    let hits = deezer.songs(" harbor lights ").await.unwrap();
    assert_eq!(
        songs_of(&hits),
        [
            (
                "Harbor Lights (Live)",
                "PLACEHOLDER BAND",
                vec!["deezer:3", "deezer:4", "deezer:1", "deezer:2"]
            ),
            ("Harbor Lights", "Cover Band", vec!["deezer:5"]),
        ]
    );
    let own = &hits[0].releases[0];
    assert_eq!(own.title, "Night Harbor");
    assert_eq!(own.item.kind, MediaKind::Album);
    assert_eq!(own.poster.as_deref(), Some(COVER));
    assert_eq!(own.album.as_ref().unwrap().track_count, Some(12));
    assert_eq!(album_reads(&server).await, 3);
    assert_eq!(deezer.songs("  ").await.unwrap(), []);
}

/// Albums that cannot be read leave Deezer's order; the reads and the rows
/// are capped.
#[tokio::test]
async fn song_search_survives_failed_album_reads_and_caps_them() {
    let server = MockServer::start().await;
    let hits: Vec<_> = (0..12_u64)
        .flat_map(|n| {
            let title = format!("Song {n}");
            [
                song(&title, "Placeholder Band", 100 + n, "First"),
                song(&title, "Placeholder Band", 200 + n, "Second"),
            ]
        })
        .collect();
    mount_songs(&server, "song", &hits).await;
    let found = Deezer::new(client(&server.uri()))
        .songs("song")
        .await
        .unwrap();
    assert_eq!(found.len(), starr_adapter_deezer::SONGS);
    assert_eq!(
        songs_of(&found)[0],
        (
            "Song 0",
            "Placeholder Band",
            vec!["deezer:100", "deezer:200"]
        )
    );
    assert_eq!(
        album_reads(&server).await,
        starr_adapter_deezer::SONG_ALBUM_READS
    );
}

/// Deezer's own errors (HTTP 200) fail the song search, so the caller can
/// ask elsewhere.
#[tokio::test]
async fn a_failing_song_search_says_so() {
    for (answer, throttled) in [("error_quota.json", true), ("error_other.json", false)] {
        let server = MockServer::start().await;
        mount(&server, "/search/track", json(answer)).await;
        let err = Deezer::new(client(&server.uri()))
            .songs("harbor")
            .await
            .unwrap_err();
        assert_eq!(
            matches!(err, AdapterError::Throttled { .. }),
            throttled,
            "{err:?}"
        );
    }
}
