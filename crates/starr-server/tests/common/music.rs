//! The music catalog as tests use it: `MusicBrainz` and `ListenBrainz` fakes
//! serving the adapter's hand-written fixtures (answering Starr's agent
//! only) and an app with `MusicBrainz` as the music catalog. Nothing real is
//! contacted.
#![allow(clippy::type_complexity)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use starr_adapter_kit::ServiceClient;
use starr_secrets::CatalogTokenKey;
use starr_server::app;
use starr_worker::catalog::CatalogAccess;
use wiremock::matchers::{header, path, query_param, query_param_contains};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::media::{Member, member, put};
use super::services::{Env, env, patch, wall_clock_env};
use super::{TestResponse, post};

pub fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../adapters/musicbrainz/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// `MusicBrainz`'s release-group search over an artist's discography
/// (`arid:<mbid>`), as the artist page's default view asks it: the
/// release groups of the `primarytype:` names asked for (any without one),
/// without those of an excluded `secondarytype:` (`*`: any), paged by
/// `limit` and `offset`. Answers in the search shape.
pub struct DiscographySearch(pub Vec<Value>);

impl DiscographySearch {
    /// The release groups of the adapter's browse fixtures (Radiohead).
    pub fn radiohead() -> Self {
        let mut groups = Vec::new();
        for file in [
            "ws2/browse_radiohead_offset0.json",
            "ws2/browse_radiohead_offset100.json",
        ] {
            let page: Value = serde_json::from_str(&fixture(file)).unwrap();
            groups.extend(page["release-groups"].as_array().unwrap().iter().cloned());
        }
        Self(groups)
    }
}

impl Respond for DiscographySearch {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let param = |name: &str| {
            request
                .url
                .query_pairs()
                .find(|(k, _)| k == name)
                .map_or_else(String::new, |(_, v)| v.into_owned())
        };
        let query = param("query");
        let primary: Vec<String> = query
            .split("primarytype:")
            .skip(1)
            .map(|rest| {
                rest.chars()
                    .take_while(char::is_ascii_alphabetic)
                    .collect::<String>()
            })
            .collect();
        let any_secondary = query.contains("NOT secondarytype:*");
        let excluded: Vec<String> = query
            .split("NOT secondarytype:\"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next().map(str::to_owned))
            .collect();
        let found: Vec<&Value> = self
            .0
            .iter()
            .filter(|rg| {
                let kind = rg["primary-type"].as_str().unwrap_or("").to_lowercase();
                primary.is_empty() || primary.contains(&kind)
            })
            .filter(|rg| {
                let secondary: Vec<String> = rg["secondary-types"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|t| t.as_str().map(str::to_lowercase))
                    .collect();
                (!any_secondary || secondary.is_empty())
                    && !secondary.iter().any(|s| excluded.contains(s))
            })
            .collect();
        let offset: usize = param("offset").parse().unwrap_or(0);
        let limit: usize = param("limit").parse().unwrap_or(25);
        let page: Vec<&Value> = found.iter().skip(offset).take(limit).copied().collect();
        ResponseTemplate::new(200).set_body_json(json!({
            "count": found.len(),
            "offset": offset,
            "release-groups": page,
        }))
    }
}

/// Answer the default view's search on `server` from `search`, ahead of
/// the browse mocks (it matches by `query`). A later mount with a lower
/// `priority` number replaces the fake's own (priority 2).
pub async fn mount_discography_search(
    server: &MockServer,
    search: DiscographySearch,
    priority: u8,
) {
    Mock::given(path("/ws/2/release-group"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .and(query_param_contains("query", "arid:"))
        .respond_with(search)
        .with_priority(priority)
        .mount(server)
        .await;
}

/// `MusicBrainz`: only requests with Starr's agent get answers.
pub async fn fake_musicbrainz() -> MockServer {
    let server = MockServer::start().await;
    let routes: [(&str, Option<(&str, &str)>, &str); 6] = [
        ("/ws/2/artist", None, "ws2/search_artist_radiohead.json"),
        (
            "/ws/2/release-group",
            Some(("query", "ok computer")),
            "ws2/search_release_group_ok_computer.json",
        ),
        (
            "/ws/2/artist/a74b1b7f-71a5-4011-9441-d0b5e4122711",
            None,
            "ws2/artist_radiohead.json",
        ),
        (
            "/ws/2/release-group/b1392450-e666-3926-a536-22c65f834433",
            None,
            "ws2/release_group_ok_computer.json",
        ),
        (
            "/ws/2/release/0b6b4ba0-d36f-47bd-b4ea-6a5b91842d29",
            None,
            "ws2/release_ok_computer_media.json",
        ),
        (
            "/ws/2/release-group",
            Some(("offset", "0")),
            "ws2/browse_radiohead_offset0.json",
        ),
    ];
    for (route, param, file) in routes {
        let mut mock =
            Mock::given(path(route)).and(header("user-agent", starr_adapter_kit::USER_AGENT));
        if let Some((name, value)) = param {
            mock = mock.and(query_param(name, value));
        }
        mock.respond_with(ResponseTemplate::new(200).set_body_string(fixture(file)))
            .mount(&server)
            .await;
    }
    mount_discography_search(&server, DiscographySearch::radiohead(), 2).await;
    mount_labels(&server).await;
    // Genre lanes: any genre's search.
    Mock::given(path("/ws/2/release-group"))
        .and(wiremock::matchers::query_param_contains("query", "tag:"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(fixture("ws2/search_release_group_genre_rock.json")),
        )
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(path("/ws/2/release-group"))
        .and(query_param("offset", "100"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(fixture("ws2/browse_radiohead_offset100.json")),
        )
        .mount(&server)
        .await;
    server
}

/// Ninja Tune, a big label (2,328 releases: the first page and the newest
/// two), as recorded in the adapter's fixtures; other label searches find
/// nothing.
pub const NINJA_TUNE: &str = "dc940013-b8a8-4362-a465-291026c04b42";

async fn mount_labels(server: &MockServer) {
    let ok = |file: &str| ResponseTemplate::new(200).set_body_string(fixture(file));
    Mock::given(path("/ws/2/label"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .and(query_param("query", "Ninja Tune"))
        .respond_with(ok("ws2/search_label_ninja_tune.json"))
        .with_priority(1)
        .mount(server)
        .await;
    Mock::given(path("/ws/2/label"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "count": 0, "offset": 0, "labels": [] })),
        )
        .with_priority(2)
        .mount(server)
        .await;
    // No album is called "Ninja Tune".
    Mock::given(path("/ws/2/release-group"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .and(query_param("query", "Ninja Tune"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "count": 0, "offset": 0, "release-groups": [] })),
        )
        .with_priority(1)
        .mount(server)
        .await;
    Mock::given(path(format!("/ws/2/label/{NINJA_TUNE}")))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(ok("ws2/label_ninja_tune.json"))
        .mount(server)
        .await;
    for offset in [0, 2128, 2228] {
        Mock::given(path("/ws/2/release"))
            .and(header("user-agent", starr_adapter_kit::USER_AGENT))
            .and(query_param("label", NINJA_TUNE))
            .and(query_param("offset", offset.to_string()))
            .respond_with(ok(&format!(
                "ws2/browse_label_ninja_tune_offset{offset}.json"
            )))
            .mount(server)
            .await;
    }
}

pub async fn fake_listenbrainz() -> MockServer {
    let server = MockServer::start().await;
    // The artist page's listens.
    Mock::given(path(
        "/1/popularity/top-release-groups-for-artist/a74b1b7f-71a5-4011-9441-d0b5e4122711",
    ))
    .and(header("user-agent", starr_adapter_kit::USER_AGENT))
    .respond_with(
        ResponseTemplate::new(200)
            .set_body_string(fixture("listenbrainz/top_release_groups_radiohead.json")),
    )
    .mount(&server)
    .await;
    // The artist page's similar artists and their listeners.
    Mock::given(path("/similar-artists/json"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(fixture("listenbrainz/similar_artists.json")),
        )
        .mount(&server)
        .await;
    Mock::given(path("/1/popularity/artist"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(fixture("listenbrainz/popularity_artist.json")),
        )
        .mount(&server)
        .await;
    // Genre lanes are ranked by listens.
    Mock::given(path("/1/popularity/release-group"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(fixture("listenbrainz/popularity_release_group_rock.json")),
        )
        .mount(&server)
        .await;
    Mock::given(path("/1/stats/sitewide/release-groups"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(fixture("listenbrainz/sitewide_release_groups_week.json")),
        )
        .mount(&server)
        .await;
    Mock::given(path("/1/explore/fresh-releases/"))
        .and(header("user-agent", starr_adapter_kit::USER_AGENT))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(fixture("listenbrainz/fresh_releases.json")),
        )
        .mount(&server)
        .await;
    server
}

pub struct Music {
    pub env: Env,
    pub mia: Member,
    pub catalog_role: i64,
    pub mb: MockServer,
    pub lb: MockServer,
}

impl Music {
    pub async fn admin(&self, req: super::Req) -> TestResponse {
        self.env.send(req).await
    }

    pub async fn mia(&self, req: super::Req) -> TestResponse {
        req.cookie(&self.mia.cookie).send(&self.env.app).await
    }
}

/// `MusicBrainz` connected (no key), assigned to music as catalog, music on;
/// Mia is entitled to music only. With `relevance` saved, Discover is ready.
pub async fn music(relevance: Option<Value>) -> Music {
    music_in(env().await, relevance).await
}

/// [`music`] with the app's clock at the wall clock, for tests where the
/// worker (which reads the wall clock, e.g. for a follow's recent albums)
/// and the web side must agree on today.
pub async fn music_at_wall_clock(relevance: Option<Value>) -> Music {
    music_in(wall_clock_env().await, relevance).await
}

async fn music_in(mut env: Env, relevance: Option<Value>) -> Music {
    let mb = fake_musicbrainz().await;
    let lb = fake_listenbrainz().await;
    // This process reads lists from the ListenBrainz fake, at the budget of a
    // MusicBrainz mirror: a list refresh reads fifteen, one per second at the
    // public budget (which `starr-worker` tests).
    let base = url::Url::parse(&lb.uri()).unwrap();
    let options = starr_adapter_musicbrainz::service_options(&base, 100);
    let access = CatalogAccess::new(CatalogTokenKey::generate()).with_listenbrainz_client(
        ServiceClient::public_with("listenbrainz", options, base).unwrap(),
    );
    let access = Arc::new(access);
    env.app.state = env.app.state.clone().with_catalog(Arc::clone(&access));
    // The worker reads the catalog too (`follows.check`), as in one process.
    env.worker_catalog(access);
    env.app.router = app(env.app.state.clone());
    let res = env
        .send(post(
            "/api/v1/services",
            json!({ "adapterType": "musicbrainz", "name": "MusicBrainz", "baseUrl": mb.uri() }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    let id = res.body["service"]["id"].as_i64().unwrap();
    let res = env
        .send(post(
            "/api/v1/categories/music/roles",
            json!({ "kind": "catalog", "serviceId": id }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let catalog_role = res.body["catalogs"][0]["id"].as_i64().unwrap();
    let res = env
        .send(patch(
            "/api/v1/categories/music",
            json!({ "enabled": true }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    if let Some(relevance) = relevance {
        let res = env
            .send(put(
                &format!("/api/v1/categories/music/roles/{catalog_role}/relevance"),
                relevance,
            ))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }
    let mia = member(
        &env,
        "mia",
        json!([{ "category": "music", "enabled": true, "requestMode": "approval" }]),
    )
    .await;
    Music {
        env,
        mia,
        catalog_role,
        mb,
        lb,
    }
}
