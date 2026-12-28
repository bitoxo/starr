//! An admin gives Lidarr up without losing the artists it watches: Starr
//! lists them and follows the chosen ones for a member, for new releases only.
//! Lidarr and `MusicBrainz` are local fakes with invented artists.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::StatusCode;
use chrono::{TimeDelta, Utc};
use common::heard_artists::{World, mbid, world};
use common::media::{Member, member, put, service};
use common::services::{API_KEY, patch};
use common::{TestResponse, get, post};
use serde_json::{Value, json};
use wiremock::matchers::{header, path, path_regex};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const VARIOUS_ARTISTS: &str = "89ad4ac3-39f7-470e-963a-56509c546377";

/// A `MusicBrainz` that knows every artist, each with an album of ten years
/// ago, of yesterday, of today and announced for next month.
#[derive(Clone, Default)]
struct Catalog(Arc<Mutex<Vec<String>>>);

impl Respond for Catalog {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let url = request.url.as_str().to_owned();
        let at = url.find("00000000-0000-4000-8000-").unwrap();
        let id = url[at..at + 36].to_owned();
        self.0.lock().unwrap().push(url);
        if request.url.path().contains("/artist/") {
            return ResponseTemplate::new(200)
                .set_body_json(json!({ "id": id, "name": "Example", "type": "Group" }));
        }
        let album = |n: u8, title: &str, days: i64| {
            let released = (Utc::now() + TimeDelta::days(days)).format("%Y-%m-%d");
            json!({
                "id": id.replace("-4000-", &format!("-4{n:03}-")), "title": title,
                "first-release-date": released.to_string(),
                "primary-type": "Album", "secondary-types": [], "disambiguation": "",
            })
        };
        ResponseTemplate::new(200).set_body_json(json!({
            "count": 4, "offset": 0, "release-groups": [
                album(1, "Old", -3650), album(2, "Yesterday", -1), album(3, "Today", 0),
                album(4, "Announced", 30),
            ],
        }))
    }
}

fn artist(name: &str, mbid: &str, monitored: bool, new: &str) -> Value {
    json!({ "id": 1, "artistName": name, "foreignArtistId": mbid, "monitored": monitored,
        "monitorNewItems": new })
}

/// [`world`] and a Lidarr that is about to go, with `artists`.
struct Leaving {
    w: World,
    lidarr: MockServer,
    id: i64,
    catalog: Catalog,
}

async fn leaving(artists: Vec<Value>) -> Leaving {
    let w = world().await;
    let catalog = Catalog::default();
    Mock::given(path_regex("^/ws/2/(artist/|release-group)"))
        .respond_with(catalog.clone())
        .with_priority(1)
        .mount(&w.m.mb)
        .await;
    let lidarr = MockServer::start().await;
    Mock::given(path("/api/v1/artist"))
        .and(header("X-Api-Key", API_KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(artists))
        .mount(&lidarr)
        .await;
    let body = json!({ "adapterType": "lidarr", "name": "Old Lidarr", "baseUrl": lidarr.uri(),
        "apiKey": API_KEY });
    let res = w.m.admin(post("/api/v1/services", body)).await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    let id = res.body["service"]["id"].as_i64().unwrap();
    w.m.env.drain().await;
    Leaving {
        w,
        lidarr,
        id,
        catalog,
    }
}

impl Leaving {
    fn at(&self, rest: &str) -> String {
        format!("/api/v1/services/{}/watched-artists{rest}", self.id)
    }

    async fn list(&self) -> Value {
        let res = self.w.m.admin(get(&self.at(""))).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        assert!(!res.raw.contains(API_KEY));
        res.body
    }

    async fn read(&self) -> Value {
        let res = self.w.m.admin(post(&self.at("/refresh"), json!({}))).await;
        assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
        assert!(res.body["jobId"].is_i64(), "{}", res.raw);
        self.w.m.env.drain().await;
        self.list().await
    }

    async fn follow(&self, member: i64, mbids: &[&str]) -> TestResponse {
        let body = json!({ "memberId": member, "mbids": mbids });
        self.w.m.admin(post(&self.at("/follows"), body)).await
    }

    async fn count(&self, sql: &'static str) -> i64 {
        let (n,): (i64,) = sqlx::query_as(sql)
            .fetch_one(self.w.m.env.app.state.db.pool())
            .await
            .unwrap();
        n
    }
}

/// Name, followers and obstacle of each listed artist.
fn lines(list: &Value) -> Vec<(String, i64, String)> {
    let artists = list["artists"].as_array().unwrap();
    artists
        .iter()
        .map(|a| {
            (
                a["name"].as_str().unwrap().to_owned(),
                a["followers"].as_i64().unwrap(),
                a["obstacle"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

fn line(name: &str, followers: i64, obstacle: &str) -> (String, i64, String) {
    (name.to_owned(), followers, obstacle.to_owned())
}

#[tokio::test]
async fn an_admin_sees_whom_lidarr_watches_and_who_follows_them_already() {
    let l = leaving(vec![
        artist("The Second", &mbid(2), true, "new"),
        artist("a first", &mbid(1), true, "all"),
        artist("Requested Only", &mbid(3), true, "none"),
        artist("Switched Off", &mbid(4), false, "all"),
        artist("Without ID", "", true, "all"),
        artist("Various Artists", VARIOUS_ARTISTS, true, "all"),
    ])
    .await;
    let before = l.list().await;
    assert_eq!(before["artists"], json!([]));
    assert!(before["fetchedAt"].is_null(), "not read yet");

    for who in [&l.w.m.mia, &l.w.noah] {
        let body = json!({ "kind": "artist", "titleId": mbid(1), "name": "a first" });
        let res = l.w.send(who, post("/api/v1/follows", body)).await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    }
    let list = l.read().await;
    assert_eq!(
        lines(&list),
        [
            line("a first", 2, ""),
            line("The Second", 0, ""),
            line("Various Artists", 0, "variousArtists"),
            line("Without ID", 0, "noMusicbrainzId"),
        ]
    );
    assert_eq!(list["artists"][0]["mbid"], mbid(1));
    assert!(list["artists"][3]["mbid"].is_null());
    assert!(list["fetchedAt"].is_string() && list["error"].is_null());

    // A suspended member's follow asks for nothing: it does not count.
    let suspend = format!("/api/v1/members/{}/suspend", l.w.noah.id);
    l.w.m.admin(post(&suspend, json!({}))).await;
    assert_eq!(lines(&l.list().await)[0], line("a first", 1, ""));

    // One request for all of them, and nothing was written.
    let requests = l.lidarr.received_requests().await.unwrap();
    let asked: Vec<&str> = requests.iter().map(|r| r.url.path()).collect();
    assert_eq!(asked.iter().filter(|p| **p == "/api/v1/artist").count(), 1);
    assert!(requests.iter().all(|r| r.method.as_str() == "GET"));
}

#[tokio::test]
async fn followed_from_now_on_without_the_back_catalogue() {
    let l = leaving(vec![
        artist("Example One", &mbid(1), true, "all"),
        artist("Example Two", &mbid(2), true, "all"),
        artist("Example Three", &mbid(3), true, "all"),
        artist("Various Artists", VARIOUS_ARTISTS, true, "all"),
    ])
    .await;
    l.read().await;
    let noah = l.w.noah.id;
    let (one, two, four) = (mbid(1), mbid(2), mbid(4));
    let res = l.follow(noah, &[&two]).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);

    let chosen = [&one, &two, &one, &four, VARIOUS_ARTISTS, "nobody"].map(|s| s as &str);
    let res = l.follow(noah, &chosen).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(
        res.body["results"],
        json!([
            { "mbid": one, "outcome": "followed", "obstacle": null },
            { "mbid": two, "outcome": "alreadyFollowing", "obstacle": null },
            { "mbid": four, "outcome": "notPossible", "obstacle": "notListed" },
            { "mbid": VARIOUS_ARTISTS, "outcome": "notPossible", "obstacle": "variousArtists" },
            { "mbid": "nobody", "outcome": "notPossible", "obstacle": "notListed" },
        ])
    );
    // Not while the admin waits.
    assert!(l.catalog.0.lock().unwrap().is_empty(), "no catalog read");

    let follows = l.w.send(&l.w.noah, get("/api/v1/follows")).await.body;
    let follows = follows.as_array().unwrap();
    assert_eq!(follows.len(), 2);
    let yesterday = (Utc::now() - TimeDelta::days(1)).format("%Y-%m-%d");
    for follow in follows {
        assert_eq!(follow["knownThrough"], yesterday.to_string(), "{follow}");
    }
    let mias = l.w.send(&l.w.m.mia, get("/api/v1/follows")).await.body;
    assert_eq!(mias, json!([]));

    // The jobs ask for what is out today or announced, for nothing older.
    l.w.m.env.drain().await;
    let requests = l.w.send(&l.w.noah, get("/api/v1/requests")).await;
    for new in ["Today", "Announced"] {
        assert!(requests.raw.contains(new), "{new}: {}", requests.raw);
    }
    for old in ["Old", "Yesterday"] {
        assert!(!requests.raw.contains(old), "{old}: {}", requests.raw);
    }
    assert_eq!(l.count("SELECT count(*) FROM request_item").await, 4);

    // Again: nothing changes, and nothing is noted.
    let res = l.follow(noah, &[&one, &two]).await;
    assert_eq!(res.body["results"][0]["outcome"], "alreadyFollowing");
    assert_eq!(l.count("SELECT count(*) FROM follow").await, 2);

    // The audit log says who, for whom and how many, but not which.
    let audited: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT actor_kind, target, details FROM audit_log
         WHERE action = 'follow.create_watched' ORDER BY id",
    )
    .fetch_all(l.w.m.env.app.state.db.pool())
    .await
    .unwrap();
    assert_eq!(audited.len(), 2, "{audited:?}");
    for (kind, target, details) in audited {
        assert_eq!((kind.as_str(), target.as_str()), ("admin", "noah"));
        let details: Value = serde_json::from_str(&details).unwrap();
        assert_eq!(
            details,
            json!({ "service": "Old Lidarr", "artistsFollowed": 1 })
        );
    }
}

#[tokio::test]
async fn many_artists_are_read_in_the_background_one_after_the_other() {
    let artists = (1..=40).map(|n| artist(&format!("Example {n}"), &mbid(n), true, "all"));
    let mut l = leaving(artists.collect()).await;
    l.read().await;
    l.w.m.env.follow_runs_of(Duration::ZERO);
    let ids: Vec<String> = (1..=40).map(mbid).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let res = l.follow(l.w.noah.id, &ids).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(l.count("SELECT count(*) FROM follow").await, 40);
    assert!(l.catalog.0.lock().unwrap().is_empty());
    let queued = "SELECT count(*) FROM job WHERE kind IN ('follows.record', 'follows.check')";
    assert_eq!(l.count(queued).await, 2, "one job of each for all");
    assert!(lines(&l.list().await).iter().all(|(_, n, _)| *n == 1));

    l.w.m.env.drain().await;
    let unchecked = "SELECT count(*) FROM follow WHERE checked_at IS NULL";
    assert_eq!(l.count(unchecked).await, 0);
    let runs = "SELECT count(*) FROM run WHERE kind = 'follows.check'";
    assert!(l.count(runs).await >= 40, "one artist a run");
    // Lookup and discography, once each for both jobs.
    assert_eq!(l.catalog.0.lock().unwrap().len(), 80);
}

#[tokio::test]
async fn one_that_cannot_be_stored_does_not_stop_the_others() {
    let artists = (1..=3).map(|n| artist(&format!("Example {n}"), &mbid(n), true, "all"));
    let l = leaving(artists.collect()).await;
    l.read().await;
    sqlx::query(
        "CREATE TRIGGER full BEFORE INSERT ON catalog_item WHEN NEW.title = 'Example 2'
         BEGIN SELECT RAISE(ABORT, 'full'); END",
    )
    .execute(l.w.m.env.app.state.db.pool())
    .await
    .unwrap();
    let (one, two, three) = (mbid(1), mbid(2), mbid(3));
    let res = l.follow(l.w.noah.id, &[&one, &two, &three]).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(
        res.body["results"],
        json!([
            { "mbid": one, "outcome": "followed", "obstacle": null },
            { "mbid": two, "outcome": "notPossible", "obstacle": "notStored" },
            { "mbid": three, "outcome": "followed", "obstacle": null },
        ])
    );
}

/// `who` may not have artists followed for them: `code`, and nothing happens.
async fn refused(l: &Leaving, who: i64, status: StatusCode, code: &str) {
    let res = l.follow(who, &[&mbid(1)]).await;
    assert_eq!((res.status, res.code()), (status, code), "{}", res.raw);
    assert_eq!(l.count("SELECT count(*) FROM follow").await, 0);
}

#[tokio::test]
async fn only_for_active_members_with_music_and_while_music_takes_requests() {
    let l = leaving(vec![artist("Example", &mbid(1), true, "all")]).await;
    l.read().await;
    let movies = json!([{ "category": "movies", "enabled": true, "requestMode": "auto" }]);
    let ben: Member = member(&l.w.m.env, "ben", movies).await;
    let unprocessable = StatusCode::UNPROCESSABLE_ENTITY;
    refused(&l, ben.id, unprocessable, "requests.not_entitled").await;
    refused(&l, 999, StatusCode::NOT_FOUND, "member.not_found").await;

    let noah = l.w.noah.id;
    let suspend = format!("/api/v1/members/{noah}/suspend");
    l.w.m.admin(post(&suspend, json!({}))).await;
    refused(&l, noah, StatusCode::CONFLICT, "member.not_active").await;

    sqlx::query("UPDATE category SET enabled = 0 WHERE name = 'music'")
        .execute(l.w.m.env.app.state.db.pool())
        .await
        .unwrap();
    let mia = l.w.m.mia.id;
    refused(&l, mia, StatusCode::CONFLICT, "requests.category_not_ready").await;
}

#[tokio::test]
async fn only_admins_and_only_for_a_lidarr() {
    let l = leaving(vec![artist("Example", &mbid(1), true, "all")]).await;
    let follow = json!({ "memberId": l.w.m.mia.id, "mbids": [mbid(1)] });
    let all = |base: &str| {
        [
            get(base),
            post(&format!("{base}/refresh"), json!({})),
            post(&format!("{base}/follows"), follow.clone()),
            put(&format!("{base}/settled"), json!({ "settled": true })),
        ]
    };
    for req in all(&l.at("")) {
        let res = l.w.send(&l.w.m.mia, req).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);
    }
    for req in all(&l.at("")) {
        let res = req.send(&l.w.m.env.app).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{}", res.raw);
    }
    for req in all("/api/v1/services/999/watched-artists") {
        let res = l.w.m.admin(req).await;
        assert_eq!(res.code(), "services.not_found");
    }
    let radarr = service(&l.w.m.env, "radarr", &l.lidarr.uri(), API_KEY).await;
    for req in all(&format!("/api/v1/services/{radarr}/watched-artists")) {
        let res = l.w.m.admin(req).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(res.code(), "services.watches_no_artists");
    }
}

#[tokio::test]
async fn a_failed_read_keeps_the_list_and_says_why_without_the_key() {
    let mut l = leaving(vec![artist("Example", &mbid(1), true, "all")]).await;
    l.read().await;
    Mock::given(path("/api/v1/artist"))
        .respond_with(ResponseTemplate::new(401).set_body_string(format!("bad key {API_KEY}")))
        .with_priority(1)
        .mount(&l.lidarr)
        .await;
    let list = l.read().await;
    assert_eq!(lines(&list), [line("Example", 0, "")]);
    assert_eq!(list["error"], "credentials_invalid");
    let reports: Vec<(String,)> =
        sqlx::query_as("SELECT coalesce(report, error) FROM run WHERE kind = 'sources.lists'")
            .fetch_all(l.w.m.env.app.state.db.pool())
            .await
            .unwrap();
    for (report,) in reports {
        assert!(!report.contains(API_KEY), "{report}");
        assert!(!report.contains("Example"), "counted, not named: {report}");
    }

    // Another address may be another Lidarr: its list is not read yet.
    let other = MockServer::start().await;
    Mock::given(path("/api/v1/system/status"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "appName": "Lidarr", "version": "3.1.6.5079" })),
        )
        .mount(&other)
        .await;
    let body = json!({ "baseUrl": other.uri(), "apiKey": API_KEY });
    l.w.m.env.elevate().await;
    let res =
        l.w.m
            .admin(patch(&format!("/api/v1/services/{}", l.id), body))
            .await;
    assert!(res.status.is_success(), "{}", res.raw);
    l.w.m.env.drain().await;
    assert_eq!(l.list().await["artists"], json!([]));
}
