//! Announcements: only admins send, see and take them back, members read
//! only what was sent to them, and the private category is no audience.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::media::{Setup, member, put, setup};
use common::services::patch;
use common::{Req, TestResponse, elevate_in_place, get, post};
use serde_json::{Value, json};

const PATH: &str = "/api/v1/admin/announcements";

fn announcement(key: &str) -> Value {
    json!({
        "key": key,
        "title": "Down on Sunday",
        "text": "From 10 to 12.\nThen everything works again.",
        "audience": { "kind": "everybody" },
    })
}

/// [`announcement`] with `field` set to `value`.
fn with(field: &str, value: Value) -> Value {
    let mut body = announcement("key-with");
    body[field] = value;
    body
}

async fn send(s: &Setup, body: Value) -> TestResponse {
    s.admin(post(PATH, body)).await
}

async fn email_server(s: &Setup) {
    elevate_in_place(&s.env.app, &s.env.admin).await;
    let res = s
        .admin(post(
            "/api/v1/admin/notification-channels",
            json!({
                "kind": "email", "name": "mail",
                "email": { "host": "smtp.example.org", "port": 25, "security": "none",
                           "fromAddress": "starr@example.org" },
            }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
}

#[tokio::test]
async fn an_admin_sends_one_and_members_read_it() {
    let s = setup().await;
    let sent = send(&s, with("link", json!("https://status.example.org"))).await;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.raw);
    assert_eq!(sent.body["recipients"], 2);
    assert_eq!(sent.body["emails"], 0);
    assert_eq!(sent.body["sentBy"], "root");
    let id = sent.body["id"].as_i64().unwrap();
    let text = json!({
        "id": id,
        "title": "Down on Sunday",
        "text": "From 10 to 12.\nThen everything works again.",
        "link": "https://status.example.org/",
    });

    let bell = s.as_member(&s.mia, get("/api/v1/notifications")).await;
    assert_eq!(bell.body["unread"], 1);
    assert_eq!(bell.body["items"][0]["kind"], "announcement");
    assert_eq!(bell.body["items"][0]["title"], "Down on Sunday");
    assert_eq!(bell.body["items"][0]["announcement"], text);
    let strip = s.as_member(&s.mia, get("/api/v1/me/announcement")).await;
    assert_eq!(strip.body["announcement"], text);
    // Members do not learn which admin wrote it.
    assert!(!bell.raw.contains("root") && !strip.raw.contains("root"));

    let closed = Req::new(
        Method::PUT,
        &format!("/api/v1/me/announcement/{id}/dismissed"),
        None,
    );
    let closed = s.as_member(&s.mia, closed).await;
    assert_eq!(closed.status, StatusCode::NO_CONTENT, "{}", closed.raw);
    let strip = s.as_member(&s.mia, get("/api/v1/me/announcement")).await;
    assert_eq!(strip.body["announcement"], Value::Null);
    let bell = s.as_member(&s.mia, get("/api/v1/notifications")).await;
    assert_eq!(bell.body["unread"], 0);
    assert_eq!(bell.body["items"].as_array().unwrap().len(), 1);
    let theirs = s.as_member(&s.noah, get("/api/v1/me/announcement")).await;
    assert_eq!(theirs.body["announcement"]["id"], id);

    // Nothing of it in the admins' own bell.
    let admins = s.admin(get("/api/v1/admin/notifications")).await;
    assert_eq!(admins.body["items"], json!([]));

    let taken = s
        .admin(post(&format!("{PATH}/{id}/take-back"), json!({})))
        .await;
    assert_eq!(taken.status, StatusCode::OK, "{}", taken.raw);
    assert_eq!(taken.body["takenBackBy"], "root");
    for path in ["/api/v1/notifications", "/api/v1/me/announcement"] {
        for who in [&s.mia, &s.noah] {
            let res = s.as_member(who, get(path)).await;
            assert!(!res.raw.contains("Down on Sunday"), "{path}: {}", res.raw);
        }
    }
    let list = s.admin(get(PATH)).await;
    assert_eq!(list.body[0]["title"], "Down on Sunday");
    assert_eq!(list.body[0]["takenBackBy"], "root");

    let log = s.env.app.state.db.recent_audit(10).await.unwrap();
    let actions: Vec<&str> = log.iter().map(|e| e.action.as_str()).collect();
    assert!(actions.contains(&"announcement.sent"), "{actions:?}");
    assert!(actions.contains(&"announcement.taken_back"), "{actions:?}");
}

#[tokio::test]
async fn members_reach_only_what_was_sent_to_them() {
    let s = setup().await;
    let picked = with(
        "audience",
        json!({ "kind": "members", "members": [s.mia.id] }),
    );
    let sent = send(&s, picked).await;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.raw);
    assert_eq!(sent.body["members"][0]["username"], "mia");
    let id = sent.body["id"].as_i64().unwrap();
    let bell = s.as_member(&s.noah, get("/api/v1/notifications")).await;
    assert_eq!(bell.body["items"], json!([]));
    let strip = s.as_member(&s.noah, get("/api/v1/me/announcement")).await;
    assert_eq!(strip.body["announcement"], Value::Null);
    // As if it did not exist.
    for id in [id, 999] {
        let path = format!("/api/v1/me/announcement/{id}/dismissed");
        let res = s
            .as_member(&s.noah, Req::new(Method::PUT, &path, None))
            .await;
        assert_eq!(res.status, StatusCode::NOT_FOUND);
        assert_eq!(res.code(), "announcements.not_found");
    }

    for req in [
        get(PATH),
        post(PATH, announcement("m")),
        post(&format!("{PATH}/reach"), json!({ "kind": "everybody" })),
        post(&format!("{PATH}/{id}/take-back"), json!({})),
    ] {
        assert_eq!(s.as_member(&s.mia, req).await.status, StatusCode::FORBIDDEN);
    }
    // A foreign page cannot make an admin's browser send one.
    let foreign = post(PATH, announcement("f")).origin(Some("https://evil.example"));
    let foreign = s.admin(foreign).await;
    assert_eq!(foreign.status, StatusCode::FORBIDDEN);
    assert_eq!(foreign.code(), "auth.origin_mismatch");
    // And admin sessions have no strip.
    let admin = s.admin(get("/api/v1/me/announcement")).await;
    assert_eq!(admin.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_same_press_sends_once() {
    let s = setup().await;
    let first = send(&s, announcement("key-1")).await;
    assert_eq!(first.status, StatusCode::CREATED);
    let again = send(&s, announcement("key-1")).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.raw);
    assert_eq!(again.body, first.body);
    let mut other = announcement("key-1");
    other["text"] = json!("Something else");
    let other = send(&s, other).await;
    assert_eq!(other.status, StatusCode::CONFLICT);
    assert_eq!(other.code(), "announcements.already_sent");
    let bell = s.as_member(&s.mia, get("/api/v1/notifications")).await;
    assert_eq!(bell.body["unread"], 1);
}

#[tokio::test]
async fn what_cannot_be_sent_is_refused() {
    let s = setup().await;
    for (field, value, code) in [
        ("title", json!(" \n\u{0} "), "announcements.title"),
        ("title", json!("x".repeat(81)), "announcements.title"),
        ("text", json!("\n"), "announcements.text"),
        ("text", json!("x".repeat(1001)), "announcements.text"),
        ("link", json!("javascript:alert(1)"), "announcements.link"),
        ("link", json!("ftp://example.org/"), "announcements.link"),
        ("link", json!("example.org"), "announcements.link"),
        (
            "link",
            json!("https://bank.example@evil.example/"),
            "announcements.link",
        ),
        (
            "link",
            json!(format!("https://example.org/{}", "x".repeat(2000))),
            "announcements.link",
        ),
        ("endsAt", json!("2020-01-01T00:00:00Z"), "announcements.end"),
        ("endsAt", json!("2099-01-01T00:00:00Z"), "announcements.end"),
        ("key", json!(""), "announcements.key"),
        ("key", json!("x".repeat(101)), "announcements.key"),
        (
            "audience",
            json!({ "kind": "categories", "categories": [] }),
            "announcements.audience",
        ),
        (
            "audience",
            json!({ "kind": "categories", "categories": ["movies", "adult"] }),
            "announcements.audience",
        ),
        (
            "audience",
            json!({ "kind": "members", "members": [] }),
            "announcements.audience",
        ),
    ] {
        let res = send(&s, with(field, value.clone())).await;
        assert_eq!(
            res.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{field}: {value}: {}",
            res.raw
        );
        assert_eq!(res.code(), code, "{field}: {value}");
    }
    let private = json!({ "kind": "categories", "categories": ["adult"] });
    let reach = s.admin(post(&format!("{PATH}/reach"), private)).await;
    assert_eq!(reach.code(), "announcements.audience");

    // Audiobooks are off, so nobody has them.
    let nobody = json!({ "kind": "categories", "categories": ["audiobooks"] });
    let nobody = send(&s, with("audience", nobody)).await;
    assert_eq!(nobody.status, StatusCode::CONFLICT);
    assert_eq!(nobody.code(), "announcements.nobody");
    let mail = send(&s, with("byEmail", json!(true))).await;
    assert_eq!(mail.status, StatusCode::CONFLICT);
    assert_eq!(mail.code(), "announcements.no_email_server");
    assert_eq!(s.admin(get(PATH)).await.body, json!([]));
    let gone = s
        .admin(post(&format!("{PATH}/7/take-back"), json!({})))
        .await;
    assert_eq!(gone.code(), "announcements.not_found");
}

#[tokio::test]
async fn the_reach_counts_people_emails_and_languages() {
    let s = setup().await;
    let everybody = json!({ "kind": "everybody" });
    let path = format!("{PATH}/reach");
    let reach = s.admin(post(&path, everybody.clone())).await;
    assert_eq!(
        reach.body,
        json!({ "recipients": 2, "emails": 2, "emailAvailable": false, "severalLanguages": false })
    );
    email_server(&s).await;
    let german = patch("/api/v1/me", json!({ "language": "de" }));
    let german = s.as_member(&s.mia, german).await;
    assert_eq!(german.status, StatusCode::OK, "{}", german.raw);
    let prefs = put(
        "/api/v1/me/notification-preferences",
        json!({ "email": [], "announcements": false }),
    );
    let prefs = s.as_member(&s.noah, prefs).await;
    assert_eq!(prefs.body["email"], json!([]), "switched off");
    let reach = s.admin(post(&path, everybody)).await;
    assert_eq!(
        reach.body,
        json!({ "recipients": 2, "emails": 1, "emailAvailable": true, "severalLanguages": true })
    );

    let sent = send(&s, with("byEmail", json!(true))).await;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.raw);
    assert_eq!(sent.body["emails"], 1);
    let (jobs,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM job WHERE kind = 'notifications.deliver'")
            .fetch_one(s.env.app.state.db.pool())
            .await
            .unwrap();
    assert_eq!(jobs, 1, "emails do not wait for the schedule");
}

#[tokio::test]
async fn a_category_reaches_its_members_and_who_comes_later() {
    let s = setup().await;
    let movies = json!({ "kind": "categories", "categories": ["movies"] });
    let sent = send(&s, with("audience", movies)).await;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.raw);
    let allowed = json!([{ "category": "movies", "enabled": true, "requestMode": "auto" }]);
    let zoe = member(&s.env, "zoe", allowed).await;
    let ben = member(&s.env, "ben", json!([])).await;
    let strip = s.as_member(&zoe, get("/api/v1/me/announcement")).await;
    assert_eq!(strip.body["announcement"]["title"], "Down on Sunday");
    let bell = s.as_member(&zoe, get("/api/v1/notifications")).await;
    assert_eq!(bell.body["items"], json!([]));
    let strip = s.as_member(&ben, get("/api/v1/me/announcement")).await;
    assert_eq!(strip.body["announcement"], Value::Null);
}

/// A tab from before the update sends the kinds it knows: that says
/// nothing about announcements.
#[tokio::test]
async fn only_saying_so_switches_the_emails_off() {
    let s = setup().await;
    let save = async |body: Value| {
        let path = "/api/v1/me/notification-preferences";
        let res = s.as_member(&s.mia, put(path, body)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body["email"].clone()
    };
    let known = json!({ "email": ["request_approved"] });
    let both = json!(["announcement", "request_approved"]);
    assert_eq!(save(known.clone()).await, both);
    let off = json!({ "email": ["request_approved"], "announcements": false });
    assert_eq!(save(off).await, json!(["request_approved"]));
    assert_eq!(save(known).await, json!(["request_approved"]));
    let on = json!({ "email": ["announcement"], "announcements": true });
    assert_eq!(save(on).await, json!(["announcement"]));
}
