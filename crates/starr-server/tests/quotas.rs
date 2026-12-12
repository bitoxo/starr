//! Request quotas, admin settings: the category default
//! (`PUT /api/v1/categories/{category}/quota`) and the member's override
//! (`PUT /api/v1/members/{id}/quotas/{category}`), both shown where admins
//! read them (category settings, member detail).
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use chrono::TimeDelta;
use common::{Req, TestApp, get, post, setup_admin, test_app};
use serde_json::{Value, json};

fn put(path: &str, body: Value) -> Req {
    Req::new(Method::PUT, path, Some(body))
}

fn delete(path: &str, body: Value) -> Req {
    Req::new(Method::DELETE, path, Some(body))
}

/// A member who set their password (so deleting them retires them).
async fn member(app: &TestApp, admin: &str, username: &str) -> (i64, String) {
    let res = post(
        "/api/v1/members",
        json!({ "username": username, "email": format!("{username}@example.org") }),
    )
    .cookie(admin)
    .send(app)
    .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let id = res.body["member"]["id"].as_i64().unwrap();
    let token = res.body["setPasswordLink"]["url"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap()
        .to_owned();
    let res = post(
        &format!("/api/v1/password-tokens/{token}"),
        json!({ "password": "member password 1" }),
    )
    .send(app)
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    (id, res.session_cookie().unwrap())
}

async fn category(app: &TestApp, admin: &str, name: &str) -> Value {
    let list = get("/api/v1/categories").cookie(admin).send(app).await;
    list.body
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category"] == name)
        .unwrap()
        .clone()
}

/// The member detail's quota entry for `name`.
fn quota_of<'a>(detail: &'a Value, name: &str) -> &'a Value {
    detail["quotas"]
        .as_array()
        .unwrap()
        .iter()
        .find(|q| q["category"] == name)
        .unwrap()
}

#[tokio::test]
async fn admins_set_and_clear_the_category_default() {
    let app = test_app().await;
    let admin = setup_admin(&app).await;
    assert_eq!(
        category(&app, &admin, "movies").await["quota"],
        Value::Null,
        "unlimited until set"
    );

    let res = put(
        "/api/v1/categories/movies/quota",
        json!({ "quota": { "limit": 5, "days": 7 } }),
    )
    .cookie(&admin)
    .send(&app)
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["quota"], json!({ "limit": 5, "days": 7 }));
    assert_eq!(
        category(&app, &admin, "movies").await["quota"],
        json!({ "limit": 5, "days": 7 })
    );
    assert_eq!(category(&app, &admin, "series").await["quota"], Value::Null);
    // Setting a quota is not switching the category on or off.
    let (updated,): (String,) =
        sqlx::query_as("SELECT updated_at FROM category WHERE name = 'movies'")
            .fetch_one(app.state.db.pool())
            .await
            .unwrap();

    app.clock.advance(TimeDelta::hours(1));
    let res = put("/api/v1/categories/movies/quota", json!({ "quota": null }))
        .cookie(&admin)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["quota"], Value::Null);
    let (after,): (String,) =
        sqlx::query_as("SELECT updated_at FROM category WHERE name = 'movies'")
            .fetch_one(app.state.db.pool())
            .await
            .unwrap();
    assert_eq!(after, updated);

    // An empty body is refused instead of clearing the quota.
    put(
        "/api/v1/categories/movies/quota",
        json!({ "quota": { "limit": 5, "days": 7 } }),
    )
    .cookie(&admin)
    .send(&app)
    .await;
    let res = put("/api/v1/categories/movies/quota", json!({}))
        .cookie(&admin)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
    assert_eq!(
        category(&app, &admin, "movies").await["quota"],
        json!({ "limit": 5, "days": 7 })
    );

    assert_eq!(
        audits(&app, "categories.quota").await,
        [
            json!({ "mode": "limited", "quota": { "limit": 5, "days": 7 } }),
            json!({ "mode": "unlimited", "quota": null }),
            json!({ "mode": "limited", "quota": { "limit": 5, "days": 7 } }),
        ]
    );
}

/// The details of every audit entry with `action`, oldest first.
async fn audits(app: &TestApp, action: &str) -> Vec<Value> {
    let rows: Vec<(String,)> =
        sqlx::query_as("SELECT details FROM audit_log WHERE action = ? ORDER BY id")
            .bind(action)
            .fetch_all(app.state.db.pool())
            .await
            .unwrap();
    rows.into_iter()
        .map(|(d,)| serde_json::from_str(&d).unwrap())
        .collect()
}

#[tokio::test]
async fn the_category_default_is_validated() {
    let app = test_app().await;
    let admin = setup_admin(&app).await;
    for quota in [
        json!({ "limit": 0, "days": 7 }),
        json!({ "limit": 1000, "days": 7 }),
        json!({ "limit": 5, "days": 0 }),
        json!({ "limit": 5, "days": 366 }),
        json!({ "limit": -1, "days": 7 }),
        json!({ "limit": 5, "days": 100_000 }),
    ] {
        let res = put(
            "/api/v1/categories/movies/quota",
            json!({ "quota": quota.clone() }),
        )
        .cookie(&admin)
        .send(&app)
        .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{quota}");
        assert_eq!(res.code(), "validation.quota", "{quota}");
    }
    // The edges are fine.
    for quota in [
        json!({ "limit": 1, "days": 1 }),
        json!({ "limit": 999, "days": 365 }),
    ] {
        let res = put(
            "/api/v1/categories/podcasts/quota",
            json!({ "quota": quota }),
        )
        .cookie(&admin)
        .send(&app)
        .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }
    // Audiobooks have no requests, so no quota.
    let res = put(
        "/api/v1/categories/audiobooks/quota",
        json!({ "quota": { "limit": 5, "days": 7 } }),
    )
    .cookie(&admin)
    .send(&app)
    .await;
    assert_eq!(res.code(), "categories.no_request_flow");
    let res = put(
        "/api/v1/categories/comics/quota",
        json!({ "quota": { "limit": 5, "days": 7 } }),
    )
    .cookie(&admin)
    .send(&app)
    .await;
    assert_eq!(res.code(), "categories.not_found");
}

#[tokio::test]
async fn admins_override_the_default_per_member() {
    let app = test_app().await;
    let admin = setup_admin(&app).await;
    let (mia, _) = member(&app, &admin, "mia").await;
    let (noah, _) = member(&app, &admin, "noah").await;
    put(
        "/api/v1/categories/movies/quota",
        json!({ "quota": { "limit": 5, "days": 7 } }),
    )
    .cookie(&admin)
    .send(&app)
    .await;

    let detail = get(&format!("/api/v1/members/{mia}"))
        .cookie(&admin)
        .send(&app)
        .await;
    let categories: Vec<&str> = detail.body["quotas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|q| q["category"].as_str().unwrap())
        .collect();
    assert_eq!(
        categories,
        ["movies", "series", "music", "adult", "podcasts"],
        "every category with requests, no audiobooks"
    );
    assert_eq!(
        *quota_of(&detail.body, "movies"),
        json!({
            "category": "movies",
            "mode": "inherit",
            "quota": null,
            "categoryDefault": { "limit": 5, "days": 7 },
            "used": 0,
            "nextFreeAt": null,
        })
    );

    let path = format!("/api/v1/members/{mia}/quotas/movies");
    let res = put(&path, json!({ "mode": "unlimited" }))
        .cookie(&admin)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(quota_of(&res.body, "movies")["mode"], "unlimited");
    assert_eq!(quota_of(&res.body, "movies")["quota"], Value::Null);

    let res = put(
        &path,
        json!({ "mode": "limited", "quota": { "limit": 2, "days": 30 } }),
    )
    .cookie(&admin)
    .send(&app)
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(quota_of(&res.body, "movies")["mode"], "limited");
    assert_eq!(
        quota_of(&res.body, "movies")["quota"],
        json!({ "limit": 2, "days": 30 })
    );
    // Other categories and members are untouched.
    assert_eq!(quota_of(&res.body, "series")["mode"], "inherit");
    let other = get(&format!("/api/v1/members/{noah}"))
        .cookie(&admin)
        .send(&app)
        .await;
    assert_eq!(quota_of(&other.body, "movies")["mode"], "inherit");

    // Saving entitlements keeps the override.
    let res = put(
        &format!("/api/v1/members/{mia}/entitlements"),
        json!({ "entitlements": [{ "category": "movies", "enabled": true, "requestMode": "auto" }] }),
    )
    .cookie(&admin)
    .send(&app)
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let detail = get(&format!("/api/v1/members/{mia}"))
        .cookie(&admin)
        .send(&app)
        .await;
    assert_eq!(quota_of(&detail.body, "movies")["mode"], "limited");

    let res = put(&path, json!({ "mode": "inherit" }))
        .cookie(&admin)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(quota_of(&res.body, "movies")["mode"], "inherit");

    assert_eq!(
        audits(&app, "member.quota_updated").await,
        [
            json!({ "category": "movies", "mode": "unlimited", "quota": null }),
            json!({ "category": "movies", "mode": "limited", "quota": { "limit": 2, "days": 30 } }),
            json!({ "category": "movies", "mode": "inherit", "quota": null }),
        ]
    );
}

#[tokio::test]
async fn the_member_override_is_validated() {
    let app = test_app().await;
    let admin = setup_admin(&app).await;
    let (mia, _) = member(&app, &admin, "mia").await;
    let path = format!("/api/v1/members/{mia}/quotas/movies");
    for body in [
        json!({ "mode": "limited" }),
        json!({ "mode": "limited", "quota": null }),
        json!({ "mode": "limited", "quota": { "limit": 0, "days": 7 } }),
        json!({ "mode": "limited", "quota": { "limit": 5, "days": 366 } }),
        json!({ "mode": "unlimited", "quota": { "limit": 5, "days": 7 } }),
        json!({ "mode": "inherit", "quota": { "limit": 5, "days": 7 } }),
    ] {
        let res = put(&path, body.clone()).cookie(&admin).send(&app).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(res.code(), "validation.quota", "{body}");
    }
    let res = put(
        &format!("/api/v1/members/{mia}/quotas/audiobooks"),
        json!({ "mode": "unlimited" }),
    )
    .cookie(&admin)
    .send(&app)
    .await;
    assert_eq!(res.code(), "categories.no_request_flow");
    let res = put(
        &format!("/api/v1/members/{mia}/quotas/comics"),
        json!({ "mode": "unlimited" }),
    )
    .cookie(&admin)
    .send(&app)
    .await;
    assert_eq!(res.code(), "categories.not_found");
}

#[tokio::test]
async fn unknown_and_retired_members_get_no_override() {
    let app = test_app().await;
    let admin = setup_admin(&app).await;
    let res = put(
        "/api/v1/members/9999/quotas/movies",
        json!({ "mode": "unlimited" }),
    )
    .cookie(&admin)
    .send(&app)
    .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert_eq!(res.code(), "member.not_found");

    let (mia, _) = member(&app, &admin, "mia").await;
    let res = delete(
        &format!("/api/v1/members/{mia}"),
        json!({ "username": "mia" }),
    )
    .cookie(&admin)
    .send(&app)
    .await;
    assert_eq!(res.body["outcome"], "scheduled", "{}", res.raw);
    let res = put(
        &format!("/api/v1/members/{mia}/quotas/movies"),
        json!({ "mode": "unlimited" }),
    )
    .cookie(&admin)
    .send(&app)
    .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "member.retired");
}

#[tokio::test]
async fn quota_settings_are_admin_only() {
    let app = test_app().await;
    let admin = setup_admin(&app).await;
    let (mia, cookie) = member(&app, &admin, "mia").await;
    for req in [
        put(
            "/api/v1/categories/movies/quota",
            json!({ "quota": { "limit": 5, "days": 7 } }),
        ),
        put(
            &format!("/api/v1/members/{mia}/quotas/movies"),
            json!({ "mode": "unlimited" }),
        ),
    ] {
        let res = req.cookie(&cookie).send(&app).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);
    }
    assert_eq!(category(&app, &admin, "movies").await["quota"], Value::Null);
}

/// The member's own allowance (`GET /api/v1/me/quotas`): every category
/// they may request in that has a quota, with their usage and, at the
/// limit, when the next unit is free. Unlimited categories are left out.
#[tokio::test]
async fn members_see_their_own_allowance() {
    use chrono::{DateTime, Utc};
    use common::media::setup;
    use starr_core::members::Category;
    use starr_core::quotas::{Quota, QuotaOverride};

    let s = setup().await;
    let db = &s.env.app.state.db;
    let now = s.env.app.clock.now();
    let allowance = || get("/api/v1/me/quotas");

    let res = s.as_member(&s.noah, allowance()).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body, json!({ "quotas": [] }), "nothing limited yet");

    db.set_category_quota(Category::Series, Quota::new(2, 7))
        .await
        .unwrap();
    db.set_member_quota(
        s.noah.id,
        Category::Movies,
        QuotaOverride::Limited(Quota::new(1, 30).unwrap()),
        now,
    )
    .await
    .unwrap();
    // Music has a default, but neither member may request music.
    db.set_category_quota(Category::Music, Quota::new(3, 7))
        .await
        .unwrap();

    let res = s.request_seasons(&s.noah, &[1, 2]).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);

    let res = s.as_member(&s.noah, allowance()).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let quotas = res.body["quotas"].as_array().unwrap();
    assert_eq!(
        quotas[0],
        json!({
            "category": "movies", "limit": 1, "days": 30, "used": 0,
            "nextFreeAt": null, "requestMode": "auto",
        })
    );
    let series = &quotas[1];
    assert_eq!(
        (
            &series["category"],
            &series["limit"],
            &series["days"],
            &series["used"],
            &series["requestMode"]
        ),
        (
            &json!("series"),
            &json!(2),
            &json!(7),
            &json!(2),
            &json!("auto")
        ),
        "{}",
        res.raw
    );
    let next: DateTime<Utc> = series["nextFreeAt"].as_str().unwrap().parse().unwrap();
    assert_eq!(next, now + TimeDelta::days(7));
    assert_eq!(quotas.len(), 2, "{}", res.raw);

    // Mia sees her own usage, not Noah's, and her request mode.
    let res = s.as_member(&s.mia, allowance()).await;
    assert_eq!(
        res.body,
        json!({ "quotas": [{
            "category": "series", "limit": 2, "days": 7, "used": 0,
            "nextFreeAt": null, "requestMode": "approval",
        }] })
    );

    // An unlimited override takes the category out.
    db.set_member_quota(s.noah.id, Category::Series, QuotaOverride::Unlimited, now)
        .await
        .unwrap();
    let res = s.as_member(&s.noah, allowance()).await;
    let categories: Vec<&Value> = res.body["quotas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|q| &q["category"])
        .collect();
    assert_eq!(categories, [&json!("movies")]);

    // A category switched off takes no requests: no allowance either.
    db.set_category_enabled(Category::Movies, false, now)
        .await
        .unwrap();
    let res = s.as_member(&s.noah, allowance()).await;
    assert_eq!(res.body, json!({ "quotas": [] }), "{}", res.raw);

    // Members only: admins have no requests of their own.
    let res = s.admin(get("/api/v1/me/quotas")).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);
    let res = get("/api/v1/me/quotas").send(&s.env.app).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{}", res.raw);
}
