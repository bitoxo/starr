//! The admin's list of requests by title: one row however many members
//! asked, four views with numbers that count everything, and nothing of a
//! private title while it is locked.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::StatusCode;
use common::media::{Setup, setup};
use common::post;
use common::privacy::privacy;
use serde_json::{Value, json};

const TITLES: &str = "/api/v1/admin/requests/titles";

async fn titles(s: &Setup, body: Value) -> Value {
    let res = s.admin(post(TITLES, body)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    res.body
}

fn counts(list: &Value) -> [u64; 4] {
    ["needsYou", "onTheWay", "there", "all"].map(|view| list["counts"][view].as_u64().unwrap())
}

fn names(list: &Value) -> Vec<&str> {
    let titles = list["titles"].as_array().unwrap().iter();
    titles
        .map(|t| t["requests"][0]["request"]["title"].as_str().unwrap())
        .collect()
}

fn members(title: &Value) -> Vec<&str> {
    let requests = title["requests"].as_array().unwrap().iter();
    requests
        .map(|r| r["request"]["member"]["username"].as_str().unwrap())
        .collect()
}

async fn sql(s: &Setup, sql: &'static str) {
    sqlx::query(sql)
        .execute(s.env.app.state.db.pool())
        .await
        .unwrap();
}

#[tokio::test]
async fn a_title_is_one_row_with_all_its_members() {
    let s = setup().await;
    let empty = titles(&s, json!({})).await;
    assert_eq!(empty["view"], "on_the_way", "nothing needs the admin");
    assert_eq!(counts(&empty), [0; 4]);

    let mia = s.request_movie(&s.mia).await.body["request"]["id"].clone();
    let noah = s.request_movie(&s.noah).await.body["request"]["id"].clone();
    let list = titles(&s, json!({})).await;
    assert_eq!(list["view"], "needs_you", "Mia's waits for the admin");
    assert_eq!(counts(&list), [1, 0, 0, 1]);
    assert_eq!(list["titles"].as_array().unwrap().len(), 1);
    assert_eq!(members(&list["titles"][0]), ["noah", "mia"], "newest first");
    let needs = |request: usize| {
        let request = &list["titles"][0]["requests"][request]["request"];
        request["items"][0]["needs"].clone()
    };
    assert_eq!((needs(0), needs(1)), (Value::Null, json!("approval")));
    // What put it there: Mia's item, not Noah's.
    let because = &list["titles"][0]["because"];
    let waiting = &list["titles"][0]["requests"][1]["request"];
    assert_eq!(waiting["id"], mia);
    assert_eq!(*because, json!([waiting["items"][0]["id"]]));

    let reject = json!({ "requests": [{ "id": mia, "memberId": s.mia.id }], "reason": "no" });
    let res = s
        .admin(post("/api/v1/admin/approvals/reject", reject))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    // A declined one is only under "All".
    let list = titles(&s, json!({})).await;
    assert_eq!(list["view"], "on_the_way");
    assert_eq!(counts(&list), [0, 1, 0, 1]);
    assert_eq!(members(&list["titles"][0]), ["noah"]);
    let all = titles(&s, json!({ "view": "all" })).await;
    assert_eq!(members(&all["titles"][0]), ["noah", "mia"]);

    let revoke = json!({ "requests": [{ "id": noah, "memberId": s.noah.id }], "reason": "no" });
    let res = s.admin(post("/api/v1/admin/requests/revoke", revoke)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(counts(&titles(&s, json!({})).await), [0, 0, 0, 1]);
}

#[tokio::test]
async fn seasons_of_a_series_are_one_row_that_says_the_most_urgent() {
    let s = setup().await;
    s.request_seasons(&s.noah, &[1]).await;
    sql(&s, "UPDATE acquisition SET state = 'available'").await;
    assert_eq!(counts(&titles(&s, json!({})).await), [0, 0, 1, 1]);
    s.request_seasons(&s.noah, &[2]).await;
    let list = titles(&s, json!({})).await;
    assert_eq!(counts(&list), [0, 1, 0, 1]);
    assert_eq!(list["titles"][0]["because"].as_array().unwrap().len(), 1);
    sql(
        &s,
        "UPDATE acquisition SET state = 'failed', last_error = 'x' WHERE state = 'pending'",
    )
    .await;
    assert_eq!(counts(&titles(&s, json!({})).await), [1, 0, 0, 1]);
}

/// The numbers, the search and the order are of everything, also of what is
/// not sent.
#[tokio::test]
async fn numbers_count_what_is_beyond_the_page() {
    let s = setup().await;
    s.request_movie(&s.noah).await;
    for statement in [
        "INSERT INTO catalog_item (kind, title, created_at, updated_at)
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 700)
         SELECT 'movie', 'Filler ' || printf('%03d', i), '2099-01-01T00:00:00.000Z',
                '2099-01-01T00:00:00.000Z' FROM n",
        "INSERT INTO request (member_id, catalog_item_id, category, state, created_at, updated_at)
         SELECT r.member_id, c.id, 'movies', 'pending_approval', '2099-01-01T00:00:00.000Z',
                '2099-01-01T00:00:00.000Z'
         FROM catalog_item c, request r WHERE c.title LIKE 'Filler %'",
        "INSERT INTO request_item (request_id, member_id, catalog_item_id, decision)
         SELECT id, member_id, catalog_item_id, 'pending_approval' FROM request
         WHERE state = 'pending_approval'",
    ] {
        sql(&s, statement).await;
    }
    let list = titles(&s, json!({ "limit": 50 })).await;
    assert_eq!(counts(&list), [700, 1, 0, 701]);
    assert_eq!(list["titles"].as_array().unwrap().len(), 50);
    // The oldest is found.
    let found = titles(&s, json!({ "view": "all", "search": " INCEPT " })).await;
    assert_eq!(counts(&found), [0, 1, 0, 1]);
    assert_eq!(names(&found), ["Inception"]);
    let by_member = titles(&s, json!({ "view": "all", "search": "noah", "limit": 1 })).await;
    assert_eq!(counts(&by_member)[3], 701);
    let sorted = json!({ "view": "all", "sort": "title", "descending": true, "limit": 701 });
    let sorted = titles(&s, sorted).await;
    assert_eq!(names(&sorted)[0], "Inception");
    assert_eq!(names(&sorted)[1], "Filler 700");
    let nobody = titles(&s, json!({ "memberId": s.mia.id })).await;
    assert_eq!(counts(&nobody), [0; 4]);
    let waiting = titles(&s, json!({ "view": "all", "state": "pending_approval" })).await;
    assert_eq!(counts(&waiting), [700, 0, 0, 700]);
    for limit in [0, 5_001] {
        let res = s.admin(post(TITLES, json!({ "limit": limit }))).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
    }
}

#[tokio::test]
async fn a_locked_private_title_is_neither_grouped_nor_found() {
    let p = privacy().await;
    let all = json!({ "view": "all", "category": "adult" });
    let locked = p.admin(post(TITLES, all.clone())).await;
    assert_eq!(locked.status, StatusCode::OK, "{}", locked.raw);
    // Two members asked for the same: a shared row would say so.
    assert_eq!(locked.body["counts"]["all"], 2, "{}", locked.raw);
    for title in locked.body["titles"].as_array().unwrap() {
        assert_eq!(members(title), [""]);
        assert_eq!(title["requests"][0]["request"]["redacted"], true);
        let id = &title["requests"][0]["request"]["id"];
        assert_eq!(title["key"], format!("request:{id}"));
    }
    // That a download is stuck is told, but not with what.
    sqlx::query("UPDATE acquisition SET state = 'submitted' WHERE category = 'adult'")
        .execute(p.setup.env.app.state.db.pool())
        .await
        .unwrap();
    let stuck = p.admin(post(TITLES, all.clone())).await;
    let titles = stuck.body["titles"].as_array().unwrap().iter();
    let items: Vec<_> = titles
        .map(|t| &t["requests"][0]["request"]["items"][0])
        .filter(|i| i["needs"] == "check_source")
        .collect();
    assert_eq!(items.len(), 1, "{}", stuck.raw);
    assert_eq!(items[0]["sourceMessage"], Value::Null);
    assert!(!stuck.raw.contains("Message M"), "{}", stuck.raw);
    // Neither a word nor the member leads to them.
    for filter in [
        json!({ "search": "ada" }),
        json!({ "memberId": p.ada.id }),
        json!({ "search": "a" }),
    ] {
        let mut body = all.clone();
        for (key, value) in filter.as_object().unwrap() {
            body[key] = value.clone();
        }
        let res = p.admin(post(TITLES, body)).await;
        assert_eq!(res.body["counts"]["all"], 0, "{filter}: {}", res.raw);
    }
    assert_eq!(p.set_unlocked(&p.ops, true).await.status, StatusCode::OK);
    let open = p.ops(post(TITLES, all)).await;
    assert_eq!(open.body["counts"]["all"], 1, "{}", open.raw);
    assert_eq!(
        open.body["titles"][0]["requests"].as_array().unwrap().len(),
        2
    );
}

#[tokio::test]
async fn an_opened_request_names_the_others_for_its_title() {
    let s = setup().await;
    let mia = s.request_movie(&s.mia).await.body["request"]["id"]
        .as_i64()
        .unwrap();
    let noah = s.request_movie(&s.noah).await.body["request"]["id"].clone();
    s.request_seasons(&s.noah, &[1]).await;
    let detail = s
        .admin(common::get(&format!("/api/v1/admin/requests/{mia}")))
        .await;
    let others = detail.body["others"].as_array().unwrap();
    assert_eq!(others.len(), 1, "{}", detail.raw);
    assert_eq!(others[0]["id"], noah);
    assert_eq!(others[0]["member"]["username"], "noah");

    let p = privacy().await;
    let detail = p
        .admin(common::get(&format!(
            "/api/v1/admin/requests/{}",
            p.ada_request
        )))
        .await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.raw);
    assert_eq!(detail.body["others"], json!([]));
}

#[tokio::test]
async fn a_title_needs_the_admin_while_it_is_stuck_or_held() {
    let s = setup().await;
    s.request_movie(&s.noah).await;
    // The view that has it, and what it says is needed.
    let now = async || {
        let list = titles(&s, json!({ "view": "all" })).await;
        let item = &list["titles"][0]["requests"][0]["request"]["items"][0];
        // Always there: the page takes an absent one for an older answer.
        assert!(item.as_object().unwrap().contains_key("needs"), "{item}");
        (counts(&list), item["needs"].clone())
    };
    for (change, expected, needs) in [
        (
            "UPDATE acquisition SET state = 'submitted', source_message = 'no files'",
            [1, 0, 0, 1],
            json!("check_source"),
        ),
        (
            "UPDATE acquisition SET source_message = NULL",
            [0, 1, 0, 1],
            Value::Null,
        ),
        // Somebody wants it again: it is about to start over.
        (
            "UPDATE acquisition SET state = 'cancelled'",
            [0, 1, 0, 1],
            Value::Null,
        ),
        (
            "UPDATE acquisition SET state = 'partially_available'",
            [0, 0, 1, 1],
            Value::Null,
        ),
        (
            "UPDATE acquisition SET state = 'failed', last_error = 'no'",
            [1, 0, 0, 1],
            json!("submit_again"),
        ),
    ] {
        sql(&s, change).await;
        assert_eq!(now().await, (expected, needs), "{change}");
    }
    let path = format!("/api/v1/services/{}/writes-paused", s.radarr);
    let res = s
        .admin(common::media::put(&path, json!({ "paused": true })))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    sql(&s, "UPDATE acquisition SET state = 'pending'").await;
    assert_eq!(now().await, ([1, 0, 0, 1], json!("resume_writes")));
}

/// A state picks seasons; what the request has besides is still told.
#[tokio::test]
async fn a_row_names_what_a_filter_left_out_of_the_request() {
    let s = setup().await;
    s.request_seasons(&s.noah, &[1, 2]).await;
    sql(
        &s,
        "UPDATE acquisition SET state = 'available'
         WHERE id = (SELECT MIN(id) FROM acquisition)",
    )
    .await;
    let list = titles(&s, json!({ "view": "all", "state": "available" })).await;
    let request = &list["titles"][0]["requests"][0];
    assert_eq!(request["request"]["items"].as_array().unwrap().len(), 1);
    let others = request["otherItems"].as_array().unwrap();
    assert_eq!(others.len(), 1, "{list}");
    assert_eq!(others[0]["album"], Value::Null);
    assert_eq!(others[0]["pending"], false);
}
