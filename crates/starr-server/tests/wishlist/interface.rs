//! A service the admin runs, reading the wishlist and reporting back over
//! HTTP. Whatever it reports, an album arrives only when the music server
//! has it.

use std::collections::BTreeSet;

use super::*;
use crate::common::music::music_at_wall_clock;
use crate::common::{Req, elevate_in_place};
use axum::http::Method;

const WANTED: &str = "/api/v1/acquisition/wanted";
const KEY: &str = "/api/v1/admin/acquisition-key";
const UNAUTHENTICATED: &str = "auth.unauthenticated";
/// No order.
const NONE: [i64; 0] = [];

/// The wishlist at the wall clock: the journeys read it.
pub async fn setup() -> Setup {
    let m = music_at_wall_clock(Some(json!({}))).await;
    with_wishlist(without_source_in(m).await).await
}

/// As a program sends it: no cookie, no origin.
fn as_service(req: Req, key: &str) -> Req {
    req.origin(None)
        .header("authorization", &format!("Bearer {key}"))
}

fn status_path(id: i64) -> String {
    format!("{WANTED}/{id}/status")
}

impl Setup {
    pub async fn new_key(&self) -> String {
        elevate_in_place(&self.m.env.app, &self.m.env.admin).await;
        let res = self.admin(post(KEY, json!({}))).await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
        res.body["key"].as_str().unwrap().to_owned()
    }

    async fn send(&self, req: Req) -> TestResponse {
        req.send(&self.m.env.app).await
    }

    pub async fn wanted(&self, key: &str, since: Option<&str>) -> Value {
        let path = since.map_or_else(|| WANTED.to_owned(), |s| format!("{WANTED}?since={s}"));
        let res = self.send(as_service(get(&path), key)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    }

    async fn report(&self, key: &str, id: i64, body: Value) -> TestResponse {
        self.send(as_service(post(&status_path(id), body), key))
            .await
    }

    /// Reports and expects the order to stand at `order`.
    pub async fn reported(&self, key: &str, id: i64, body: Value, order: &str) {
        let res = self.report(key, id, body).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        assert_eq!(res.body, json!({ "order": order }));
    }

    /// Everything stored about requests and acquisitions.
    async fn stored(&self) -> Vec<(String,)> {
        sqlx::query_as(
            "SELECT json_array(a.state, a.progress, a.source_message, a.last_error,
                               a.available_at, a.updated_at, i.decision, i.ended_at, r.state,
                               r.updated_at, (SELECT count(*) FROM request_event))
             FROM acquisition a JOIN request_item i ON i.acquisition_id = a.id
             JOIN request r ON r.id = i.request_id",
        )
        .fetch_all(self.m.env.app.state.db.pool())
        .await
        .unwrap()
    }

    pub async fn journey(&self, who: &Member) -> Value {
        self.my_requests(who).await[0]["items"][0].clone()
    }
}

pub fn ids(page: &Value) -> Vec<i64> {
    let orders = page["orders"].as_array().unwrap();
    orders.iter().map(|o| o["id"].as_i64().unwrap()).collect()
}

fn titles(page: &Value) -> Vec<&str> {
    let orders = page["orders"].as_array().unwrap();
    orders
        .iter()
        .map(|o| o["title"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn an_admin_manages_the_one_key() {
    let s = setup().await;
    let info = async || s.admin(get(KEY)).await.body;
    assert_eq!(info().await, json!({ "key": null }));

    // Opening Starr to a program needs a fresh login.
    let res = s.admin(post(KEY, json!({}))).await;
    assert_eq!(res.code(), "auth.elevation_required");
    let first = s.new_key().await;
    assert!(first.len() >= 43, "256 bits");
    let shown = s.admin(get(KEY)).await;
    assert!(shown.body["key"]["createdAt"].is_string(), "{}", shown.raw);
    assert_eq!(shown.body["key"]["lastUsedAt"], Value::Null);
    assert!(!shown.raw.contains(&first), "shown only once");
    // Only its hash is kept.
    let (hash,): (Vec<u8>,) = sqlx::query_as("SELECT key_hash FROM acquisition_key")
        .fetch_one(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    assert_eq!(
        hash,
        starr_server::auth::crypto::hash_token(&first).as_slice()
    );

    s.wanted(&first, None).await;
    assert!(info().await["key"]["lastUsedAt"].is_string());

    // A new key replaces it at once.
    let second = s.new_key().await;
    let res = s.send(as_service(get(WANTED), &first)).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    assert_eq!(info().await["key"]["lastUsedAt"], Value::Null);
    s.wanted(&second, None).await;

    // Revoked, none works. Revoking again changes nothing.
    for _ in 0..2 {
        let res = s.admin(delete(KEY)).await;
        assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    }
    let res = s.send(as_service(get(WANTED), &second)).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    assert_eq!(info().await, json!({ "key": null }));
    for (action, times) in [("created", 1), ("replaced", 1), ("revoked", 1)] {
        let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM audit_log WHERE action = ?")
            .bind(format!("acquisition_key.{action}"))
            .fetch_one(s.m.env.app.state.db.pool())
            .await
            .unwrap();
        assert_eq!(n, times, "{action}");
    }

    // Admins only.
    for method in [Method::GET, Method::POST, Method::DELETE] {
        let res = s.as_member(&s.noah, Req::new(method, KEY, None)).await;
        assert_eq!(res.code(), "auth.forbidden");
    }
}

#[tokio::test]
async fn the_key_and_sessions_never_work_in_each_others_place() {
    let s = setup().await;
    let id = s.listed(&s.noah, OK_COMPUTER).await;
    let key = s.new_key().await;
    let order = ids(&s.wanted(&key, None).await)[0];
    let body = || json!({ "status": "accepted" });

    // No key, a wrong one, one that is not a Bearer key, or a session.
    let calls = || [get(WANTED), post(&status_path(order), body())];
    for req in calls() {
        assert_eq!(s.send(req.origin(None)).await.code(), UNAUTHENTICATED);
    }
    for req in calls() {
        assert_eq!(
            s.send(as_service(req, "wrong")).await.code(),
            UNAUTHENTICATED
        );
    }
    for req in calls() {
        let req = req.header("authorization", &format!("Token {key}"));
        assert_eq!(s.send(req).await.code(), UNAUTHENTICATED);
    }
    for req in calls() {
        let res = s.admin(req).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED);
        assert_eq!(res.code(), UNAUTHENTICATED);
    }
    for req in calls() {
        assert_eq!(s.as_member(&s.noah, req).await.code(), UNAUTHENTICATED);
    }
    // Not as a cookie or in the address either.
    let req = get(WANTED).cookie(&format!("starr_session={key}"));
    assert_eq!(s.send(req).await.code(), UNAUTHENTICATED);
    let req = get(&format!("{WANTED}?key={key}"));
    assert_eq!(s.send(req).await.code(), UNAUTHENTICATED);

    let head = || Req::new(Method::HEAD, WANTED, None);
    let res = s.send(head()).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    let res = s.send(as_service(head(), &key)).await;
    assert_eq!(res.status, StatusCode::OK);

    // And the key opens nothing else.
    for path in [
        KEY,
        "/api/v1/admin/wishlist",
        "/api/v1/auth/me",
        "/api/v1/requests",
        "/api/v1/acquisition/wanted/",
        "/api/openapi.json",
    ] {
        let res = s.send(as_service(get(path), &key)).await;
        assert_eq!(res.code(), UNAUTHENTICATED, "{path}");
    }
    let revoke = post(
        "/api/v1/admin/requests/revoke",
        json!({ "requests": [{ "id": id, "memberId": s.noah.id }], "reason": "no" }),
    )
    .header("authorization", &format!("Bearer {key}"));
    assert_eq!(s.send(revoke).await.code(), UNAUTHENTICATED);
}

#[tokio::test]
async fn the_list_names_albums_and_nobody() {
    let s = setup().await;
    s.listed(&s.m.mia, OK_COMPUTER).await;
    s.listed(&s.noah, OK_COMPUTER).await;
    let key = s.new_key().await;
    let page = s.wanted(&key, None).await;
    assert_eq!(page["version"], 1);
    assert_eq!(page["more"], false);
    let id = s.entry("OK Computer").await["id"].as_i64().unwrap();
    assert_eq!(
        page["orders"],
        json!([{
            "id": id,
            "releaseGroup": OK_COMPUTER,
            "artist": "Radiohead",
            "title": "OK Computer",
            "primaryType": "album",
            "secondaryTypes": [],
            "releaseDate": "1997-05-21",
            "releaseDatePrecision": null,
            "barcodes": [],
            "released": true,
            "tracksOnServer": 0,
        }])
    );
    let raw = page.to_string();
    for private in ["mia", "noah", "member", "request"] {
        assert!(!raw.contains(private), "{private}: {raw}");
    }
}

#[tokio::test]
async fn a_poller_that_continues_misses_nothing() {
    let s = setup().await;
    let key = s.new_key().await;
    let empty = s.wanted(&key, None).await;
    assert_eq!(ids(&empty), NONE);
    let start = empty["next"].as_str().unwrap().to_owned();

    s.listed(&s.noah, OK_COMPUTER).await;
    let first = s.wanted(&key, Some(&start)).await;
    assert_eq!(titles(&first), ["OK Computer"]);
    let next = first["next"].as_str().unwrap().to_owned();
    // Asking again from the same place gives the same answer.
    assert_eq!(s.wanted(&key, Some(&start)).await, first);
    let nothing = s.wanted(&key, Some(&next)).await;
    assert_eq!(ids(&nothing), NONE);
    assert_eq!(nothing["next"], next.as_str());

    // Only what is new since; without a position everything.
    s.listed(&s.noah, MOON_SHAPED_POOL).await;
    let second = s.wanted(&key, Some(&next)).await;
    assert_eq!(titles(&second), ["A Moon Shaped Pool"]);
    let next = second["next"].as_str().unwrap().to_owned();
    assert_eq!(ids(&s.wanted(&key, None).await).len(), 2);

    // Arrived by an admin's word it is gone; taken back it comes again,
    // under the same ID.
    let id = ids(&first)[0];
    assert_eq!(s.mark("OK Computer").await.status, StatusCode::NO_CONTENT);
    assert_eq!(titles(&s.wanted(&key, None).await), ["A Moon Shaped Pool"]);
    s.reported(&key, id, json!({ "status": "searching" }), "arrived")
        .await;
    assert_eq!(s.unmark("OK Computer").await.status, StatusCode::NO_CONTENT);
    assert_eq!(ids(&s.wanted(&key, Some(&next)).await), [id]);

    // A position from the future (a backup was restored): from the start.
    assert_eq!(ids(&s.wanted(&key, Some("99999")).await).len(), 2);
    for bad in ["x", "-1", "1.5", "99999999999999999999"] {
        let req = as_service(get(&format!("{WANTED}?since={bad}")), &key);
        let res = s.send(req).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert_eq!(res.code(), "acquisition.since_invalid", "{bad}");
    }
}

#[tokio::test]
async fn a_long_list_comes_in_pages() {
    let s = setup().await;
    s.listed(&s.noah, OK_COMPUTER).await;
    s.listed(&s.noah, MOON_SHAPED_POOL).await;
    // 149 more of the first.
    for statement in [
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 149)
         INSERT INTO catalog_item (id, kind, parent_id, title, created_at, updated_at)
         SELECT 10000 + i, 'album', c.parent_id, 'Album ' || i, c.created_at, c.updated_at
         FROM n, catalog_item c WHERE c.title = 'OK Computer'",
        "INSERT INTO acquisition (id, catalog_item_id, category, service_instance_id, state,
                                  created_at, updated_at, quality_profile_id, root_folder_path)
         SELECT c.id, c.id, 'music', a.service_instance_id, 'submitted', a.created_at,
                a.updated_at, a.quality_profile_id, a.root_folder_path
         FROM catalog_item c, acquisition a JOIN catalog_item o ON o.id = a.catalog_item_id
         WHERE c.id > 10000 AND o.title = 'OK Computer'",
        "INSERT INTO request_item (request_id, member_id, catalog_item_id, decision, acquisition_id)
         SELECT i.request_id, i.member_id, a.catalog_item_id, 'approved', a.id
         FROM acquisition a, request_item i JOIN catalog_item o ON o.id = i.catalog_item_id
         WHERE a.id > 10000 AND o.title = 'OK Computer'",
    ] {
        s.sql(statement).await;
    }
    let key = s.new_key().await;
    let first = s.wanted(&key, None).await;
    assert_eq!((ids(&first).len(), &first["more"]), (100, &json!(true)));
    let rest = s.wanted(&key, first["next"].as_str()).await;
    assert_eq!((ids(&rest).len(), &rest["more"]), (51, &json!(false)));
    let all: BTreeSet<i64> = ids(&first).into_iter().chain(ids(&rest)).collect();
    assert_eq!(all.len(), 151);
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // one story, from the first report to the music server
async fn members_see_progress_and_only_the_music_server_ends_it() {
    let s = setup().await;
    s.listed(&s.noah, OK_COMPUTER).await;
    let key = s.new_key().await;
    let id = ids(&s.wanted(&key, None).await)[0];
    let done = [("requested", "done"), ("approved_automatically", "done")];
    let ahead = [("arriving", "upcoming"), ("ready", "upcoming")];
    let text = "<b>source 7</b>\nis\u{202e} slow";
    for (report, expected) in [
        (
            json!({ "status": "accepted", "message": text }),
            vec![("listed", "current"), ("ready", "upcoming")],
        ),
        (
            json!({ "status": "searching", "message": text }),
            [&[("searching", "current")][..], &ahead].concat(),
        ),
        (
            json!({ "status": "downloading", "progress": 0.6, "message": text }),
            [&[("downloading", "current")][..], &ahead].concat(),
        ),
        (
            json!({ "status": "importing", "message": text }),
            [&[("importing", "current")][..], &ahead].concat(),
        ),
        (
            json!({ "status": "delivered", "message": text }),
            vec![
                ("getting_it", "done"),
                ("arriving", "current"),
                ("ready", "upcoming"),
            ],
        ),
        (
            json!({ "status": "not_found", "message": text }),
            [&[("searching", "current")][..], &ahead].concat(),
        ),
        (
            json!({ "status": "failed", "message": text }),
            vec![("listed", "current"), ("ready", "upcoming")],
        ),
        // Backwards, and twice the same: the last word counts.
        (
            json!({ "status": "downloading", "progress": 0.2, "message": text }),
            [&[("downloading", "current")][..], &ahead].concat(),
        ),
        (
            json!({ "status": "downloading", "progress": 0.2, "message": text }),
            [&[("downloading", "current")][..], &ahead].concat(),
        ),
    ] {
        let status = report["status"].clone();
        let before = s.stored().await;
        s.reported(&key, id, report, "open").await;
        assert_eq!(s.stored().await, before, "{status}");
        let mine = s.as_member(&s.noah, get("/api/v1/requests")).await;
        // Nothing but the display changed.
        assert_eq!(mine.body[0]["state"], "submitted", "{status}");
        let item = &mine.body[0]["items"][0];
        assert_eq!(steps(item)[..2], done, "{status}");
        assert_eq!(steps(item)[2..], expected, "{status}");
        for hidden in ["source 7", "\"reported\":{", "service"] {
            assert!(
                !mine.raw.contains(hidden),
                "{status}, {hidden}: {}",
                mine.raw
            );
        }
        // Admins read the state and the text as one line of plain text.
        let entry = s.entry("OK Computer").await;
        assert_eq!(entry["state"], "submitted");
        assert_eq!(entry["report"]["status"], status);
        assert_eq!(entry["report"]["message"], "<b>source 7</b> is slow");
        assert!(entry["report"]["at"].is_string());
        let request = mine.body[0]["id"].as_i64().unwrap();
        let detail = s
            .admin(get(&format!("/api/v1/admin/requests/{request}")))
            .await;
        let steps = detail.body["request"]["items"][0]["journey"]["steps"]
            .as_array()
            .unwrap();
        let live = steps
            .iter()
            .find(|s| s["status"] == "current" || s["status"] == "warning")
            .unwrap();
        assert_eq!(live["reported"]["status"], status, "{}", detail.raw);
        assert_eq!(live["detail"], "<b>source 7</b> is slow");
    }
    assert_eq!(s.entry("OK Computer").await["report"]["progress"], 0.2);
    assert_eq!(s.kinds(&s.noah).await, Vec::<String>::new());

    s.scan(&[(OK_COMPUTER, 40)]).await;
    assert_eq!(s.journey(&s.noah).await["state"], "available");
    assert_eq!(ids(&s.wanted(&key, None).await), NONE);
    // Too late to matter.
    s.reported(&key, id, json!({ "status": "failed" }), "arrived")
        .await;
    assert_eq!(s.journey(&s.noah).await["state"], "available");
    assert_eq!(s.count("SELECT count(*) FROM acquisition_offer").await, 0);
}

#[tokio::test]
async fn a_withdrawn_order_says_so_and_others_do_not_exist() {
    let s = setup().await;
    s.listed(&s.m.mia, OK_COMPUTER).await;
    let request = s.listed(&s.noah, OK_COMPUTER).await;
    let key = s.new_key().await;
    let id = ids(&s.wanted(&key, None).await)[0];
    let searching = || json!({ "status": "searching" });
    let cancel = |id: i64| post(&format!("/api/v1/requests/{id}/cancel"), json!({}));
    // One of two members gives up: still wanted.
    let res = s.as_member(&s.noah, cancel(request)).await;
    assert!(res.status.is_success(), "{}", res.raw);
    s.reported(&key, id, searching(), "open").await;
    let mia = s.my_requests(&s.m.mia).await[0]["id"].as_i64().unwrap();
    let res = s.as_member(&s.m.mia, cancel(mia)).await;
    assert!(res.status.is_success(), "{}", res.raw);
    for _ in 0..2 {
        s.reported(&key, id, searching(), "withdrawn").await;
    }
    assert_eq!(ids(&s.wanted(&key, None).await), NONE);

    // An unknown one, one of another category and one at another source
    // read the same.
    for statement in [
        "INSERT INTO catalog_item (id, kind, title, created_at, updated_at)
         SELECT 777, 'movie', 'Movie', created_at, updated_at FROM acquisition",
        "INSERT INTO acquisition (id, catalog_item_id, category, service_instance_id, state,
                                  created_at, updated_at, quality_profile_id, root_folder_path)
         SELECT 777, 777, 'movies', a.service_instance_id, 'submitted', a.created_at, a.updated_at,
                a.quality_profile_id, a.root_folder_path FROM acquisition a",
        "INSERT INTO request_item (request_id, member_id, catalog_item_id, decision, acquisition_id)
         SELECT id, member_id, 777, 'approved', 777 FROM request LIMIT 1",
    ] {
        s.sql(statement).await;
    }
    assert_eq!(ids(&s.wanted(&key, None).await), NONE);
    let unknown = s.report(&key, 4711, searching()).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    assert_eq!(unknown.code(), "acquisition.order_not_found");
    assert_eq!(s.report(&key, 777, searching()).await.raw, unknown.raw);
    for odd in ["x", "-1", "99999999999999999999"] {
        let path = format!("{WANTED}/{odd}/status");
        let res = s.send(as_service(post(&path, searching()), &key)).await;
        assert_eq!((res.status, res.raw), (unknown.status, unknown.raw.clone()));
    }

    // Wanted again: the same order, offered anew.
    s.listed(&s.noah, OK_COMPUTER).await;
    assert_eq!(ids(&s.wanted(&key, None).await), [id]);
}

#[tokio::test]
async fn an_unusable_report_changes_nothing() {
    let s = setup().await;
    s.listed(&s.noah, OK_COMPUTER).await;
    let key = s.new_key().await;
    let id = ids(&s.wanted(&key, None).await)[0];
    for (body, code) in [
        (json!({}), "acquisition.report_invalid"),
        (
            json!({ "status": "finished" }),
            "acquisition.report_invalid",
        ),
        (
            json!({ "status": "searching", "url": "x" }),
            "acquisition.report_invalid",
        ),
        (
            json!({ "status": "downloading", "progress": 60 }),
            "acquisition.progress_invalid",
        ),
        (
            json!({ "status": "failed", "message": "x".repeat(201) }),
            "acquisition.message_too_long",
        ),
    ] {
        let res = s.report(&key, id, body).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
        assert_eq!(res.code(), code);
    }
    let huge = json!({ "status": "failed", "message": "x".repeat(20_000) });
    let res = s.report(&key, id, huge).await;
    assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", res.raw);
    assert_eq!(res.code(), "acquisition.report_too_large");
    assert_eq!(s.entry("OK Computer").await["report"], Value::Null);
}

#[tokio::test]
async fn after_a_day_without_news_an_order_is_open_again() {
    let s = setup().await;
    s.listed(&s.noah, OK_COMPUTER).await;
    let key = s.new_key().await;
    let page = s.wanted(&key, None).await;
    let next = page["next"].as_str().unwrap().to_owned();
    let id = ids(&page)[0];
    s.reported(&key, id, json!({ "status": "delivered" }), "open")
        .await;
    let back = |hours| {
        let at = chrono::Utc::now() - chrono::TimeDelta::hours(hours);
        sqlx::query("UPDATE acquisition_offer SET reported_at = ?")
            .bind(at.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
            .execute(s.m.env.app.state.db.pool())
    };
    back(23).await.unwrap();
    assert_eq!(ids(&s.wanted(&key, Some(&next)).await), NONE);
    assert_eq!(steps(&s.journey(&s.noah).await)[3], ("arriving", "current"));

    back(25).await.unwrap();
    // No longer shown, whether or not the service ever comes back.
    assert_eq!(steps(&s.journey(&s.noah).await)[2], ("listed", "current"));
    assert_eq!(s.entry("OK Computer").await["report"], Value::Null);
    assert_eq!(ids(&s.wanted(&key, Some(&next)).await), [id]);
}

#[tokio::test]
async fn after_going_back_to_lidarr_the_key_serves_what_is_left() {
    let s = setup().await;
    s.listed(&s.noah, OK_COMPUTER).await;
    let key = s.new_key().await;
    let (_, lidarr) = fake_lidarr().await;
    let service = s.add_lidarr(&lidarr.uri()).await;
    s.lidarr_as_source(service).await;
    s.listed(&s.noah, MOON_SHAPED_POOL).await;
    let page = s.wanted(&key, None).await;
    assert_eq!(titles(&page), ["OK Computer"]);
    s.reported(&key, ids(&page)[0], json!({ "status": "accepted" }), "open")
        .await;
    // Lidarr's own order is none of the service's business.
    let (theirs,): (i64,) = sqlx::query_as(
        "SELECT a.id FROM acquisition a JOIN catalog_item c ON c.id = a.catalog_item_id
         WHERE c.title = 'A Moon Shaped Pool'",
    )
    .fetch_one(s.m.env.app.state.db.pool())
    .await
    .unwrap();
    let res = s
        .report(&key, theirs, json!({ "status": "accepted" }))
        .await;
    assert_eq!(res.code(), "acquisition.order_not_found");

    // The rest moves along: no longer wanted from the service.
    s.move_all().await;
    s.reported(
        &key,
        ids(&page)[0],
        json!({ "status": "searching" }),
        "withdrawn",
    )
    .await;
    assert_eq!(ids(&s.wanted(&key, None).await), NONE);
}

#[test]
fn a_generated_client_sends_the_position_in_the_query() {
    let doc: Value = serde_json::from_str(&starr_server::openapi_json()).unwrap();
    let since = &doc["paths"][WANTED]["get"]["parameters"][0];
    assert_eq!(
        (&since["name"], &since["in"]),
        (&json!("since"), &json!("query"))
    );
    assert_ne!(since["required"], true);
}

#[tokio::test]
async fn polling_too_fast_is_slowed_down_and_wrong_keys_first() {
    let s = setup().await;
    let key = s.new_key().await;
    let until_refused = async |key: &str| {
        let mut n = 0;
        loop {
            let res = s.send(as_service(get(WANTED), key)).await;
            if res.status == StatusCode::TOO_MANY_REQUESTS {
                assert_eq!(res.code(), "acquisition.too_many_requests");
                let wait: u32 = res.headers["retry-after"]
                    .to_str()
                    .unwrap()
                    .parse()
                    .unwrap();
                assert!((1..=60).contains(&wait));
                return n;
            }
            n += 1;
            assert!(n < 1000, "no limit");
        }
    };
    assert_eq!(until_refused("wrong").await, 30);
    // Someone guessing never locks the service out.
    assert_eq!(until_refused(&key).await, 120);
    let res = s.report(&key, 1, json!({ "status": "accepted" })).await;
    assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS);
    s.m.env.app.clock.advance(chrono::TimeDelta::minutes(1));
    s.wanted(&key, None).await;
}
