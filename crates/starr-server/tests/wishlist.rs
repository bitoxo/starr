//! Music without Lidarr, end to end: the wishlist as the source of music.
//! Approved albums stand on it until the music server (a fake Navidrome) has
//! them; Starr sends nothing anywhere for them. Two members on every rule.
//! `MusicBrainz`, Navidrome and Lidarr are local fakes; nothing real is
//! contacted.
#![allow(clippy::unwrap_used)]

mod common;

#[path = "wishlist/answers.rs"]
mod answers;
#[path = "wishlist/arrived_wrong.rs"]
mod arrived_wrong;
#[path = "wishlist/as_requests.rs"]
mod as_requests;
#[path = "wishlist/by_hand.rs"]
mod by_hand;
#[path = "wishlist/decisions.rs"]
mod decisions;
#[path = "wishlist/edition.rs"]
mod edition;
#[path = "wishlist/exchanges.rs"]
mod exchanges;
#[path = "wishlist/feedback.rs"]
mod feedback;
#[path = "wishlist/interface.rs"]
mod interface;
#[path = "wishlist/leaving.rs"]
mod leaving;
#[path = "wishlist/matching.rs"]
mod matching;
#[path = "wishlist/moves.rs"]
mod moves;
#[path = "wishlist/old_files.rs"]
mod old_files;
#[path = "wishlist/other_edition.rs"]
mod other_edition;
#[path = "wishlist/questions.rs"]
mod questions;
#[path = "wishlist/rotation.rs"]
mod rotation;
#[path = "wishlist/scans.rs"]
mod scans;
#[path = "wishlist/sorting.rs"]
mod sorting;
#[path = "wishlist/taking_back.rs"]
mod taking_back;

use axum::http::StatusCode;
use common::lidarr::{MOON_SHAPED_POOL, OK_COMPUTER, RADIOHEAD, fake_lidarr};
use common::media::{Member, member, put};
use common::music::{Music, music};
use common::navidrome::{FakeNavidrome, ND_PASSWORD, ND_USER, fake_navidrome};
use common::services::{API_KEY, delete, patch};
use common::{TestResponse, get, post};
use serde_json::{Value, json};
use wiremock::MockServer;

const WISHLIST: &str = "/api/v1/categories/music/source/wishlist";

struct Setup {
    m: Music,
    noah: Member,
    navidrome: FakeNavidrome,
    navidrome_id: i64,
    navidrome_role: i64,
    _server: MockServer,
}

impl Setup {
    async fn admin(&self, req: common::Req) -> TestResponse {
        self.m.admin(req).await
    }

    async fn as_member(&self, who: &Member, req: common::Req) -> TestResponse {
        req.cookie(&who.cookie).send(&self.m.env.app).await
    }

    async fn request(&self, who: &Member, albums: &[&str]) -> TestResponse {
        self.as_member(
            who,
            post(
                "/api/v1/requests",
                json!({ "kind": "artist", "titleId": RADIOHEAD, "albums": albums }),
            ),
        )
        .await
    }

    async fn run(&self, kind: &str) {
        let res = self
            .admin(post(&format!("/api/v1/jobs/{kind}/trigger"), json!({})))
            .await;
        assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
        self.m.env.drain().await;
    }

    async fn approve(&self, request: i64, member: i64) {
        let res = self
            .admin(post(
                "/api/v1/admin/approvals/approve",
                json!({ "requests": [{ "id": request, "memberId": member }] }),
            ))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }

    async fn my_requests(&self, who: &Member) -> Value {
        self.as_member(who, get("/api/v1/requests")).await.body
    }

    async fn wishlist(&self) -> Vec<Value> {
        let res = self.admin(get("/api/v1/admin/wishlist")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body.as_array().unwrap().clone()
    }

    /// The music server scanned these albums, and Starr read it.
    async fn scan(&self, albums: &[(&str, u32)]) {
        for (id, songs) in albums {
            self.navidrome.state().scan(id, "Album", Some(id), *songs);
        }
        self.run("inventory.sync").await;
        self.run("acquisitions.sync").await;
    }

    async fn kinds(&self, who: &Member) -> Vec<String> {
        let res = self.as_member(who, get("/api/v1/notifications")).await;
        res.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["kind"].as_str().unwrap().to_owned())
            .collect()
    }

    async fn music(&self) -> Value {
        self.admin(get("/api/v1/categories"))
            .await
            .body
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["category"] == "music")
            .unwrap()
            .clone()
    }

    async fn count(&self, sql: &'static str) -> i64 {
        let (n,): (i64,) = sqlx::query_as(sql)
            .fetch_one(self.m.env.app.state.db.pool())
            .await
            .unwrap();
        n
    }

    /// A Lidarr (fake) as a service, not yet the source.
    async fn add_lidarr(&self, url: &str) -> i64 {
        let res = self
            .admin(post(
                "/api/v1/services",
                json!({ "adapterType": "lidarr", "name": "Lidarr", "baseUrl": url, "apiKey": API_KEY }),
            ))
            .await;
        assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
        self.m.env.drain().await;
        res.body["service"]["id"].as_i64().unwrap()
    }

    async fn lidarr_as_source(&self, id: i64) {
        let res = self
            .admin(put(
                "/api/v1/categories/music/source",
                json!({ "serviceId": id }),
            ))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        self.m.env.drain().await;
        let res = self
            .admin(put(
                "/api/v1/categories/music/source/settings",
                json!({ "qualityProfileId": 2, "metadataProfileId": 1, "rootFolderPath": "/music" }),
            ))
            .await;
        assert_eq!(res.body["requestsReady"], true, "{}", res.raw);
    }
}

/// `MusicBrainz` as the catalog and Navidrome (fake) as the music server.
/// No source, and never a Lidarr. Mia requests with approval, Noah
/// automatically.
async fn without_source() -> Setup {
    without_source_in(music(Some(json!({}))).await).await
}

async fn without_source_in(m: Music) -> Setup {
    let (navidrome, server) = fake_navidrome().await;
    let res = m
        .admin(post(
            "/api/v1/services",
            json!({ "adapterType": "navidrome", "name": "Navidrome", "baseUrl": server.uri(),
                    "username": ND_USER, "password": ND_PASSWORD }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    let navidrome_id = res.body["service"]["id"].as_i64().unwrap();
    let res = m
        .admin(post(
            "/api/v1/categories/music/roles",
            json!({ "kind": "consume", "serviceId": navidrome_id }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let navidrome_role = res.body["consumers"][0]["id"].as_i64().unwrap();
    m.env.drain().await;
    let noah = member(
        &m.env,
        "noah",
        json!([{ "category": "music", "enabled": true, "requestMode": "auto" }]),
    )
    .await;
    Setup {
        m,
        noah,
        navidrome,
        navidrome_id,
        navidrome_role,
        _server: server,
    }
}

/// [`without_source`] with the wishlist chosen.
async fn setup() -> Setup {
    with_wishlist(without_source().await).await
}

async fn with_wishlist(s: Setup) -> Setup {
    let res = s.admin(put(WISHLIST, json!({}))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    s
}

fn steps(item: &Value) -> Vec<(&str, &str)> {
    item["journey"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["step"].as_str().unwrap(), s["status"].as_str().unwrap()))
        .collect()
}

#[tokio::test]
async fn music_is_set_up_without_ever_having_a_lidarr() {
    let s = without_source().await;
    assert_eq!(s.music().await["requestsReady"], false);
    let res = s.admin(put(WISHLIST, json!({}))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    // Ready at once: no quality profile, folder or metadata profile.
    assert_eq!(res.body["requestsReady"], true, "{}", res.raw);
    assert_eq!(res.body["source"]["adapterType"], "wishlist");
    assert_eq!(
        res.body["source"]["settings"]["qualityProfileId"],
        Value::Null
    );
    let artist = s
        .as_member(&s.m.mia, get(&format!("/api/v1/artists/{RADIOHEAD}")))
        .await;
    assert_eq!(artist.body["requestable"], true, "{}", artist.raw);
    // Choosing it again changes nothing.
    let again = s.admin(put(WISHLIST, json!({}))).await;
    assert_eq!(again.body["source"], res.body["source"]);

    // It is a choice, not a service: nowhere offered, listed, checked or
    // reachable as one.
    let types = s.admin(get("/api/v1/service-types")).await;
    assert!(!types.raw.contains("wishlist"), "{}", types.raw);
    let services = s.admin(get("/api/v1/services")).await;
    assert!(!services.raw.contains("wishlist"), "{}", services.raw);
    let id = res.body["source"]["serviceId"].as_i64().unwrap();
    for req in [
        get(&format!("/api/v1/services/{id}")),
        get(&format!("/api/v1/services/{id}/source-lists")),
        post(&format!("/api/v1/services/{id}/check"), json!({})),
        patch(&format!("/api/v1/services/{id}"), json!({ "name": "Mine" })),
        put(
            &format!("/api/v1/services/{id}/writes-paused"),
            json!({ "paused": true }),
        ),
        delete(&format!("/api/v1/services/{id}")),
    ] {
        let res = s.admin(req).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    }
    let res = s
        .admin(post(
            "/api/v1/services",
            json!({ "adapterType": "wishlist", "name": "List", "baseUrl": "http://list.invalid" }),
        ))
        .await;
    assert_eq!(res.code(), "validation.adapter_type");
    let res = s
        .admin(put(
            "/api/v1/categories/music/source/settings",
            json!({ "qualityProfileId": 1 }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);

    s.run("services.check").await;
    assert_eq!(
        s.count("SELECT count(*) FROM job WHERE kind = 'sources.lists'")
            .await,
        0
    );
    let attention = s.admin(get("/api/v1/admin/attention")).await;
    assert_eq!(attention.body["wishlist"], true);
    for kind in [
        "category_closed",
        "service_failing",
        "writes_paused",
        "held",
        "checks_overdue",
    ] {
        assert!(!attention.raw.contains(kind), "{kind}: {}", attention.raw);
    }
}

#[tokio::test]
async fn the_wishlist_needs_a_music_server() {
    let m = music(Some(json!({}))).await;
    let res = m.admin(put(WISHLIST, json!({}))).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "categories.wishlist_needs_music_server");
    let (rows,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM service_instance WHERE adapter_type = 'wishlist'")
            .fetch_one(m.env.app.state.db.pool())
            .await
            .unwrap();
    assert_eq!(rows, 0);
    // For music only.
    let res = m
        .admin(put("/api/v1/categories/movies/source/wishlist", json!({})))
        .await;
    assert_eq!(res.code(), "categories.adapter_unsuited");

    // The last music server stays while the wishlist is chosen.
    let s = setup().await;
    let role = format!("/api/v1/categories/music/roles/{}", s.navidrome_role);
    let service = format!("/api/v1/services/{}", s.navidrome_id);
    for path in [&role, &service] {
        let res = s.admin(delete(path)).await;
        assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
        assert_eq!(res.code(), "categories.wishlist_needs_music_server");
    }
    assert_eq!(s.music().await["consumers"].as_array().unwrap().len(), 1);
    // Without the wishlist it can go.
    let source = s.music().await["source"]["id"].as_i64().unwrap();
    let res = s
        .admin(delete(&format!(
            "/api/v1/categories/music/roles/{source}?confirm=true"
        )))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(
        s.count("SELECT count(*) FROM service_instance WHERE adapter_type = 'wishlist'")
            .await,
        0,
        "nothing stood on it: its row goes with the choice"
    );
    let res = s.admin(delete(&role)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // one story, request to available
async fn an_approved_album_is_on_the_list_until_the_music_server_has_it() {
    let s = setup().await;
    // From the album's page, whose details count its tracks.
    let res = s
        .as_member(
            &s.m.mia,
            post(
                "/api/v1/requests",
                json!({ "kind": "album", "titleId": OK_COMPUTER }),
            ),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let id = res.body["request"]["id"].as_i64().unwrap();
    // Waiting for approval, it already promises no search or download.
    assert_eq!(
        steps(&res.body["request"]["items"][0]),
        [
            ("awaiting_approval", "current"),
            ("coming", "upcoming"),
            ("ready", "upcoming")
        ]
    );
    assert_eq!(s.wishlist().await.len(), 0);
    s.approve(id, s.m.mia.id).await;
    // On the list from the approval on, not only after a job ran.
    assert_eq!(s.wishlist().await.len(), 1);
    s.m.env.drain().await;

    let mine = s.my_requests(&s.m.mia).await;
    assert_eq!(mine[0]["state"], "submitted", "{mine}");
    assert_eq!(
        steps(&mine[0]["items"][0]),
        [
            ("requested", "done"),
            ("coming", "current"),
            ("ready", "upcoming")
        ]
    );
    let album = s
        .as_member(&s.m.mia, get(&format!("/api/v1/albums/{OK_COMPUTER}")))
        .await;
    assert_eq!(album.body["status"], "requested", "{}", album.raw);

    let list = s.wishlist().await;
    assert_eq!(list.len(), 1);
    let entry = &list[0];
    assert_eq!(entry["artist"], "Radiohead");
    assert_eq!(entry["title"], "OK Computer");
    assert_eq!(entry["primaryType"], "album");
    assert_eq!(entry["released"], true);
    assert!(entry["releaseDate"].as_str().unwrap().starts_with("1997"));
    assert_eq!(entry["state"], "submitted");
    assert_eq!(
        entry["musicbrainzUrl"],
        format!("https://musicbrainz.org/release-group/{OK_COMPUTER}")
    );
    assert_eq!(
        entry["requests"],
        json!([{ "id": id, "member": { "id": s.m.mia.id, "username": "mia", "displayName": "mia" } }])
    );
    // It is no download.
    let downloads = s.admin(get("/api/v1/admin/acquisitions")).await;
    assert_eq!(downloads.body, json!([]));
    let forbidden = s.as_member(&s.m.mia, get("/api/v1/admin/wishlist")).await;
    assert_eq!(forbidden.status, StatusCode::FORBIDDEN);

    // Noah asks too: one entry, two names.
    let res = s.request(&s.noah, &[OK_COMPUTER]).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    s.m.env.drain().await;
    let list = s.wishlist().await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["requests"].as_array().unwrap().len(), 2);

    // Some of its tracks, then all of them.
    s.scan(&[(OK_COMPUTER, 5)]).await;
    let mine = s.my_requests(&s.m.mia).await;
    assert_eq!(mine[0]["items"][0]["state"], "partially_available");
    assert_eq!(
        steps(&mine[0]["items"][0]),
        [
            ("requested", "done"),
            ("coming", "done"),
            ("ready", "current")
        ]
    );
    assert_eq!(s.wishlist().await[0]["state"], "partially_available");

    s.scan(&[(OK_COMPUTER, 14)]).await;
    for who in [&s.m.mia, &s.noah] {
        let mine = s.my_requests(who).await;
        assert_eq!(mine[0]["state"], "available", "{mine}");
        assert_eq!(
            steps(&mine[0]["items"][0]).last().unwrap(),
            &("ready", "done")
        );
        let kinds = s.kinds(who).await;
        assert!(kinds.contains(&"request_available".to_owned()), "{kinds:?}");
    }
    assert_eq!(s.wishlist().await.len(), 0, "it has arrived");

    // Gone from the server again, as with any source.
    s.navidrome.state().lose(OK_COMPUTER);
    s.run("inventory.sync").await;
    for sql in [
        "UPDATE inventory SET last_seen = '2026-01-01T00:00:00.000Z'",
        "UPDATE acquisition SET synced_at = '2026-01-01T00:00:00.000Z'",
    ] {
        sqlx::query(sql)
            .execute(s.m.env.app.state.db.pool())
            .await
            .unwrap();
    }
    s.run("inventory.sync").await;
    s.run("acquisitions.sync").await;
    let mine = s.my_requests(&s.m.mia).await;
    assert_eq!(mine[0]["items"][0]["state"], "removed", "{mine}");
}

/// The album reached the server between the request and its approval: done
/// with the approval, without waiting for the next sync.
#[tokio::test]
async fn an_album_that_is_there_already_is_done_at_once() {
    let s = setup().await;
    let res = s.request(&s.m.mia, &[OK_COMPUTER]).await;
    let id = res.body["request"]["id"].as_i64().unwrap();
    s.scan(&[(OK_COMPUTER, 14)]).await;
    // No sync by schedule in between.
    sqlx::query("DELETE FROM job WHERE kind = 'acquisitions.sync'")
        .execute(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    s.approve(id, s.m.mia.id).await;
    s.m.env.drain().await;
    let mine = s.my_requests(&s.m.mia).await;
    assert_eq!(mine[0]["state"], "available", "{mine}");
    assert_eq!(s.wishlist().await.len(), 0);
}

#[tokio::test]
async fn withdrawn_albums_leave_the_list() {
    let s = setup().await;
    s.request(&s.noah, &[OK_COMPUTER, MOON_SHAPED_POOL]).await;
    s.m.env.drain().await;
    let list = s.wishlist().await;
    assert_eq!(list.len(), 2);
    let id = s.my_requests(&s.noah).await[0]["id"].as_i64().unwrap();
    // The member cancels.
    let res = s
        .as_member(
            &s.noah,
            post(&format!("/api/v1/requests/{id}/cancel"), json!({})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(s.wishlist().await.len(), 0, "at once, before any job");

    // An admin revokes, with a reason the member reads.
    let res = s.request(&s.noah, &[OK_COMPUTER]).await;
    let id = res.body["request"]["id"].as_i64().unwrap();
    s.m.env.drain().await;
    assert_eq!(s.wishlist().await.len(), 1);
    let res = s
        .admin(post(
            "/api/v1/admin/requests/revoke",
            json!({ "requests": [{ "id": id, "memberId": s.noah.id }], "reason": "not to be had" }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(s.wishlist().await.len(), 0);
    let mine = s.my_requests(&s.noah).await;
    let revoked = mine.as_array().unwrap().iter().find(|r| r["id"] == id);
    assert_eq!(revoked.unwrap()["revokeReason"], "not to be had");
    // Nothing is left to stop.
    assert_eq!(
        s.count("SELECT count(*) FROM acquisition WHERE stop_requested_at IS NOT NULL")
            .await,
        0
    );
}

#[tokio::test]
async fn over_the_quota_an_album_waits_before_it_is_listed() {
    let s = setup().await;
    let res = s
        .admin(put(
            "/api/v1/categories/music/quota",
            json!({ "quota": { "limit": 1, "days": 7 } }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    s.request(&s.noah, &[OK_COMPUTER]).await;
    let res = s.request(&s.noah, &[MOON_SHAPED_POOL]).await;
    assert_eq!(
        res.body["request"]["state"], "pending_approval",
        "{}",
        res.raw
    );
    s.m.env.drain().await;
    let titles: Vec<Value> = s
        .wishlist()
        .await
        .iter()
        .map(|e| e["title"].clone())
        .collect();
    assert_eq!(titles, ["OK Computer"]);
}

/// An album that is not out yet stands on the list like any other and is
/// told apart by its date.
#[tokio::test]
async fn an_album_that_is_not_out_yet_waits_on_the_list() {
    let s = setup().await;
    s.request(&s.noah, &[OK_COMPUTER, MOON_SHAPED_POOL]).await;
    sqlx::query(
        "UPDATE catalog_item SET metadata = json_set(metadata, '$.releaseDate', '2031-05-09')
         WHERE title = 'OK Computer'",
    )
    .execute(s.m.env.app.state.db.pool())
    .await
    .unwrap();
    s.m.env.drain().await;
    s.run("acquisitions.sync").await;
    let list = s.wishlist().await;
    let released = |title: &str| {
        list.iter()
            .find(|e| e["title"] == title)
            .map(|e| e["released"].clone())
    };
    assert_eq!(released("OK Computer"), Some(json!(false)));
    assert_eq!(released("A Moon Shaped Pool"), Some(json!(true)));
    assert!(list.iter().all(|e| e["state"] == "submitted"), "{list:?}");
    // Members read when it comes out, and nothing about the other.
    let mine = s.my_requests(&s.noah).await;
    let coming = |i: usize| mine[0]["items"][i]["journey"]["steps"][1].clone();
    assert_eq!(coming(0)["step"], "coming");
    assert_eq!(coming(0)["note"], "not_out_yet", "{mine}");
    assert_eq!(coming(0)["release"], "2031-05-09");
    assert_eq!(coming(1)["note"], Value::Null);
}

/// Weeks on the list are no failed search: nobody is told that nothing was
/// found, that Starr keeps looking or that something stopped looking.
#[tokio::test]
async fn an_album_long_on_the_list_is_not_reported_as_not_found() {
    let s = setup().await;
    let res = s.request(&s.noah, &[OK_COMPUTER]).await;
    let id = res.body["request"]["id"].as_i64().unwrap();
    s.m.env.drain().await;
    sqlx::query(
        "UPDATE acquisition SET submitted_at = '2025-01-01T00:00:00.000Z',
             created_at = '2025-01-01T00:00:00.000Z'",
    )
    .execute(s.m.env.app.state.db.pool())
    .await
    .unwrap();
    s.run("acquisitions.sync").await;
    let detail = s.admin(get(&format!("/api/v1/admin/requests/{id}"))).await;
    let mine = s.my_requests(&s.noah).await;
    for (item, step) in [
        (&detail.body["request"]["items"][0], "listed"),
        (&mine[0]["items"][0], "coming"),
    ] {
        let steps = item["journey"]["steps"].as_array().unwrap();
        assert!(steps.iter().any(|s| s["step"] == step), "{item}");
        for step in steps {
            assert!(
                step["note"].is_null() && step["notFound"].is_null(),
                "{step}"
            );
        }
    }
    let attention = s.admin(get("/api/v1/admin/attention")).await;
    assert!(
        !attention.raw.contains("albums_not_found"),
        "{}",
        attention.raw
    );
    let downloads = s.admin(get("/api/v1/admin/acquisitions")).await;
    assert_eq!(downloads.body, json!([]));
}

/// Open requests stay with the source they were approved for; new ones go to
/// the new one. Both ways.
#[tokio::test]
async fn switching_the_source_moves_no_open_request() {
    let s = setup().await;
    let (lidarr, server) = fake_lidarr().await;
    let lidarr_id = s.add_lidarr(&server.uri()).await;
    s.request(&s.noah, &[OK_COMPUTER]).await;
    s.m.env.drain().await;

    let preview = s
        .admin(get(&format!(
            "/api/v1/categories/music/source-switch?serviceId={lidarr_id}"
        )))
        .await;
    assert_eq!(
        preview.body["affectedRequests"].as_array().unwrap().len(),
        1
    );
    s.lidarr_as_source(lidarr_id).await;
    s.request(&s.noah, &[MOON_SHAPED_POOL]).await;
    s.m.env.drain().await;
    let added = lidarr.state().writes_to("POST", "/api/v1/album");
    assert_eq!(added.len(), 1);
    assert_eq!(added[0]["foreignAlbumId"], MOON_SHAPED_POOL);
    // The first one still stands on the list, and the page stays reachable.
    let list = s.wishlist().await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["title"], "OK Computer");
    let attention = s.admin(get("/api/v1/admin/attention")).await;
    assert_eq!(attention.body["wishlist"], true);

    // Back to the wishlist: Lidarr's settings are kept, its open request
    // finishes there. The first attempt names that and changes nothing.
    let res = s.admin(put(WISHLIST, json!({}))).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "categories.confirm_required");
    assert_eq!(
        res.body["effects"],
        json!([
            { "kind": "openRequestsFinish", "count": 1 },
            { "kind": "settingsKept", "category": "music" }
        ])
    );
    assert_eq!(s.music().await["source"]["adapterType"], "lidarr");
    let res = s
        .admin(put(&format!("{WISHLIST}?confirm=true"), json!({})))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(
        s.count("SELECT count(*) FROM service_instance WHERE adapter_type = 'wishlist'")
            .await,
        1,
        "the same list as before"
    );
    assert_eq!(s.wishlist().await.len(), 1);

    // Both finish where they are.
    lidarr.state().complete(MOON_SHAPED_POOL, 11);
    s.scan(&[(OK_COMPUTER, 14), (MOON_SHAPED_POOL, 11)]).await;
    let mine = s.my_requests(&s.noah).await;
    assert!(
        mine.as_array()
            .unwrap()
            .iter()
            .all(|r| r["state"] == "available"),
        "{mine}"
    );
    assert_eq!(lidarr.state().forbidden, Vec::<String>::new());
}

/// The admin's request detail names no search or download either, and the
/// journey says whom it concerns: this one goes by the wishlist.
#[tokio::test]
async fn admins_see_the_list_instead_of_a_search() {
    let s = setup().await;
    let res = s.request(&s.noah, &[OK_COMPUTER]).await;
    let id = res.body["request"]["id"].as_i64().unwrap();
    s.m.env.drain().await;
    let detail = s.admin(get(&format!("/api/v1/admin/requests/{id}"))).await;
    let item = &detail.body["request"]["items"][0];
    assert_eq!(item["journey"]["wishlist"], true, "{}", detail.raw);
    assert_eq!(
        steps(item)[2..],
        [("listed", "current"), ("ready", "upcoming")]
    );
    // Members read no name of it.
    let mine = s.my_requests(&s.noah).await.to_string();
    assert!(!mine.contains("Starr wishlist"), "{mine}");
}

/// Taking the choice back with albums on the list: they stay on it, the
/// admin still finds them, and choosing it again goes on with the same list.
#[tokio::test]
async fn albums_stay_on_the_list_when_the_choice_is_taken_back() {
    let s = setup().await;
    let res = s.request(&s.noah, &[OK_COMPUTER]).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    s.m.env.drain().await;
    let role = s.music().await["source"]["id"].as_i64().unwrap();
    let path = format!("/api/v1/categories/music/roles/{role}");
    let asked = s.admin(delete(&path)).await;
    assert_eq!(asked.code(), "categories.confirm_required", "{}", asked.raw);
    let res = s.admin(delete(&format!("{path}?confirm=true"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["source"], Value::Null);
    assert_eq!(s.wishlist().await.len(), 1);
    let attention = s.admin(get("/api/v1/admin/attention")).await;
    assert_eq!(attention.body["wishlist"], true);

    let res = s.admin(put(WISHLIST, json!({}))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(
        s.count("SELECT count(*) FROM service_instance WHERE adapter_type = 'wishlist'")
            .await,
        1
    );
    s.scan(&[(OK_COMPUTER, 14)]).await;
    assert_eq!(s.my_requests(&s.noah).await[0]["state"], "available");
}
