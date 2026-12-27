//! The admin attention model: one list, one count, for the Inbox, its
//! badge, the title and the bell; approvals undone while nothing went to
//! the source.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::StatusCode;
use chrono::{DateTime, TimeDelta, Utc};
use common::media::{put, setup};
use common::services::delete;
use common::{get, post};
use serde_json::{Value, json};
use starr_db::requests::{Actor, EventTrigger};

fn refs(requests: &[(i64, i64)]) -> Value {
    json!({
        "requests": requests
            .iter()
            .map(|(id, member)| json!({ "id": id, "memberId": member }))
            .collect::<Vec<_>>()
    })
}

fn kinds(attention: &Value) -> Vec<String> {
    attention["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap().to_owned())
        .collect()
}

/// The one count: total, the section counters and the items agree.
fn assert_counts_agree(attention: &Value) {
    let items = attention["items"].as_array().unwrap();
    assert_eq!(attention["total"], items.len(), "{attention}");
    let sections = &attention["sections"];
    let sum: u64 = ["decide", "fix", "paused", "setup"]
        .iter()
        .map(|s| sections[s].as_u64().unwrap())
        .sum();
    assert_eq!(sum, items.len() as u64, "{attention}");
    for section in ["decide", "fix", "paused", "setup"] {
        let n = items.iter().filter(|i| i["section"] == section).count();
        assert_eq!(sections[section], n, "{section}: {attention}");
    }
}

/// Podcasts or audiobooks alone (nothing serves them yet) do not finish the
/// categories step; a category with requests does.
#[tokio::test]
async fn categories_step_needs_a_category_with_something_to_offer() {
    let env = common::services::env().await;
    let step = |body: &Value| {
        body["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "setup")
            .and_then(|i| {
                i["setup"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|s| s["step"] == "categories")
                    .cloned()
            })
            .unwrap()["done"]
            .clone()
    };
    // Audiobooks have no requests yet; podcasts do.
    for (category, done) in [("audiobooks", false), ("podcasts", true), ("movies", true)] {
        let res = env
            .send(common::Req::new(
                axum::http::Method::PATCH,
                &format!("/api/v1/categories/{category}"),
                Some(json!({ "enabled": true })),
            ))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        let attention = env.send(get("/api/v1/admin/attention")).await;
        assert_eq!(step(&attention.body), done, "{category}: {}", attention.raw);
    }
}

#[tokio::test]
async fn approvals_held_requests_and_setup_are_counted_once() {
    let s = setup().await;
    let attention = s.admin(get("/api/v1/admin/attention")).await;
    assert_eq!(attention.status, StatusCode::OK, "{}", attention.raw);
    // Services, categories and members are set up; two-step verification
    // for this admin is not.
    assert_eq!(kinds(&attention.body), vec!["setup"]);
    let steps = &attention.body["items"][0]["setup"];
    assert_eq!(
        steps,
        &json!([
            { "step": "services", "done": true },
            { "step": "categories", "done": true },
            { "step": "two_step", "done": false },
            { "step": "members", "done": true },
        ])
    );

    // Mia asks with approval; Radarr's writes are paused and Noah's
    // automatic request waits there.
    let mia = s.request_movie(&s.mia).await;
    let mia_id = mia.body["request"]["id"].as_i64().unwrap();
    s.admin(put(
        &format!("/api/v1/services/{}/writes-paused", s.radarr),
        json!({ "paused": true }),
    ))
    .await;
    s.request_seasons(&s.noah, &[1]).await;
    let noah = s.request_movie(&s.noah).await;
    assert_eq!(noah.status, StatusCode::CREATED, "{}", noah.raw);

    let attention = s.admin(get("/api/v1/admin/attention")).await;
    assert_counts_agree(&attention.body);
    assert_eq!(kinds(&attention.body), vec!["approval", "held", "setup"]);
    let approval = &attention.body["items"][0];
    assert_eq!(approval["id"], format!("approval:{mia_id}"));
    assert_eq!(approval["section"], "decide");
    assert_eq!(approval["request"]["title"], "Inception");
    assert_eq!(approval["redacted"], false);
    let held = &attention.body["items"][1];
    assert_eq!(held["id"], format!("held:{}", s.radarr));
    assert_eq!(held["section"], "paused");
    assert_eq!(held["writes"]["kind"], "source");
    assert_eq!(held["writes"]["serviceName"], "radarr");
    assert_eq!(held["writes"]["pausedBy"], common::ADMIN_USER);
    assert_eq!(held["writes"]["held"]["total"], 1);
    assert_eq!(held["writes"]["held"]["preview"][0]["title"], "Inception");
    assert_eq!(attention.body["sections"]["decide"], 1);
    assert_eq!(attention.body["sections"]["paused"], 1);

    // Members never see it.
    let res = s.as_member(&s.mia, get("/api/v1/admin/attention")).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);

    // Resumed with nothing held: the paused item is gone.
    s.admin(put(
        &format!("/api/v1/services/{}/writes-paused", s.radarr),
        json!({ "paused": false }),
    ))
    .await;
    let attention = s.admin(get("/api/v1/admin/attention")).await;
    assert_eq!(kinds(&attention.body), vec!["approval", "setup"]);
}

#[tokio::test]
async fn failed_and_stuck_downloads_and_closed_categories_need_a_fix() {
    let s = setup().await;
    s.request_movie(&s.noah).await;
    s.request_seasons(&s.noah, &[1, 2]).await;
    let pool = s.env.app.state.db.pool();
    let ids: Vec<(i64, Option<i64>)> =
        sqlx::query_as("SELECT a.id, c.season_number FROM acquisition a JOIN catalog_item c ON c.id = a.catalog_item_id ORDER BY a.id")
            .fetch_all(pool)
            .await
            .unwrap();
    let season = ids.iter().find(|(_, s)| s == &Some(1)).unwrap().0;
    let other = ids.iter().find(|(_, s)| s == &Some(2)).unwrap().0;
    sqlx::query(
        "UPDATE acquisition SET state = 'failed', last_error = 'Path not allowed' WHERE id = ?",
    )
    .bind(season)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE acquisition SET state = 'downloading', progress = 1.0,
             source_message = 'No files found are eligible for import' WHERE id = ?",
    )
    .bind(other)
    .execute(pool)
    .await
    .unwrap();
    let attention = s.admin(get("/api/v1/admin/attention")).await;
    assert_counts_agree(&attention.body);
    let fix: Vec<&Value> = attention.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["section"] == "fix")
        .collect();
    assert_eq!(fix.len(), 2, "{}", attention.raw);
    let failed = fix.iter().find(|i| i["kind"] == "failed").unwrap();
    assert_eq!(failed["id"], format!("failed:{season}"));
    assert_eq!(failed["acquisition"]["lastError"], "Path not allowed");
    let stuck = fix.iter().find(|i| i["kind"] == "stuck").unwrap();
    assert_eq!(stuck["id"], format!("stuck:{other}"));

    // Removing the movie source closes Movies and fails its download.
    let res = s
        .admin(delete(&format!("/api/v1/services/{}", s.radarr)))
        .await;
    assert!(res.status.is_success(), "{}", res.raw);
    let attention = s.admin(get("/api/v1/admin/attention")).await;
    assert_counts_agree(&attention.body);
    let closed: Vec<&Value> = attention.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == "category_closed")
        .collect();
    assert_eq!(closed.len(), 1, "{}", attention.raw);
    assert_eq!(closed[0]["id"], "category:movies");
    assert_eq!(closed[0]["category"]["category"], "movies");
    assert_eq!(closed[0]["category"]["sourceName"], Value::Null);
    assert_eq!(
        attention.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["kind"] == "failed")
            .count(),
        2
    );
}

#[tokio::test]
async fn approvals_held_at_a_paused_source_can_be_undone() {
    let s = setup().await;
    s.admin(put(
        &format!("/api/v1/services/{}/writes-paused", s.radarr),
        json!({ "paused": true }),
    ))
    .await;
    let mia = s.request_movie(&s.mia).await;
    let id = mia.body["request"]["id"].as_i64().unwrap();
    let res = s
        .admin(post(
            "/api/v1/admin/approvals/approve",
            refs(&[(id, s.mia.id)]),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["decided"], json!([id]));
    // The toast says it waits: "Approved: Inception – held until radarr
    // resumes", with Undo.
    assert_eq!(res.body["undoable"], true);
    assert_eq!(
        res.body["held"],
        json!([{ "requestId": id, "source": "radarr" }])
    );

    let res = s
        .admin(post(
            "/api/v1/admin/approvals/undo",
            refs(&[(id, s.mia.id)]),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["decided"], json!([id]));
    let attention = s.admin(get("/api/v1/admin/attention")).await;
    assert!(kinds(&attention.body).contains(&"approval".to_owned()));
    let mine = s.as_member(&s.mia, get("/api/v1/requests")).await;
    assert_eq!(mine.body[0]["state"], "pending_approval");
    let notes = s.as_member(&s.mia, get("/api/v1/notifications")).await;
    assert!(
        notes.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n["kind"] != "request_approved"),
        "{}",
        notes.raw
    );
    let audit = s.env.app.state.db.recent_audit(5).await.unwrap();
    assert_eq!(audit[0].action, "requests.approve_undone");
}

#[tokio::test]
async fn approvals_that_go_out_cannot_be_undone_and_rejections_never() {
    let s = setup().await;
    let mia = s.request_movie(&s.mia).await;
    let id = mia.body["request"]["id"].as_i64().unwrap();
    let res = s
        .admin(post(
            "/api/v1/admin/approvals/approve",
            refs(&[(id, s.mia.id)]),
        ))
        .await;
    assert_eq!(res.body["undoable"], false, "{}", res.raw);
    assert_eq!(res.body["held"], json!([]));
    let res = s
        .admin(post(
            "/api/v1/admin/approvals/undo",
            refs(&[(id, s.mia.id)]),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "requests.undo_too_late");
    let mine = s.as_member(&s.mia, get("/api/v1/requests")).await;
    assert_eq!(mine.body[0]["state"], "approved");

    // A rejection has nothing to undo.
    let series = s.request_seasons(&s.mia, &[1]).await;
    let sid = series.body["request"]["id"].as_i64().unwrap();
    let res = s
        .admin(post(
            "/api/v1/admin/approvals/reject",
            json!({ "requests": [{ "id": sid, "memberId": s.mia.id }], "reason": "Not now" }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["undoable"], false);
    let res = s
        .admin(post(
            "/api/v1/admin/approvals/undo",
            refs(&[(sid, s.mia.id)]),
        ))
        .await;
    assert_eq!(res.code(), "requests.undo_too_late");
    // Members cannot undo.
    let res = s
        .as_member(
            &s.mia,
            post("/api/v1/admin/approvals/undo", refs(&[(id, s.mia.id)])),
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

/// A service that does not work is listed with the reason until a check
/// passes again; one that is only busy is not.
#[tokio::test]
async fn a_failing_service_is_listed_until_it_works_again() {
    let s = setup().await;
    let set = async |error: Option<&str>| {
        sqlx::query(
            "UPDATE service_instance SET last_error = ?1,
                 failing_since = iif(?1 IS NULL, NULL, '2026-11-01T10:00:00.000Z')
             WHERE id = ?2",
        )
        .bind(error)
        .bind(s.radarr)
        .execute(s.env.app.state.db.pool())
        .await
        .unwrap();
        s.admin(get("/api/v1/admin/attention")).await
    };

    let attention = set(Some("transient")).await;
    assert_counts_agree(&attention.body);
    assert_eq!(kinds(&attention.body), vec!["service_failing", "setup"]);
    let item = &attention.body["items"][0];
    assert_eq!(item["id"], format!("service:{}", s.radarr));
    assert_eq!(item["section"], "fix");
    assert_eq!(item["redacted"], false);
    assert_eq!(item["since"], "2026-11-01T10:00:00Z");
    assert_eq!(
        item["service"],
        json!({ "serviceId": s.radarr, "serviceName": "radarr", "error": "transient", "waiting": 0 })
    );
    let service = s
        .admin(get(&format!("/api/v1/services/{}", s.radarr)))
        .await;
    assert_eq!(service.body["failingSince"], "2026-11-01T10:00:00Z");

    // Busy since November: something is wrong.
    assert_eq!(
        kinds(&set(Some("throttled")).await.body),
        vec!["service_failing", "setup"]
    );
    let busy = async |capabilities: Option<&str>| {
        sqlx::query("UPDATE service_instance SET failing_since = ?, capabilities = ? WHERE id = ?")
            .bind(s.env.app.state.clock.now().to_rfc3339())
            .bind(capabilities)
            .bind(s.radarr)
            .execute(s.env.app.state.db.pool())
            .await
            .unwrap();
        kinds(&s.admin(get("/api/v1/admin/attention")).await.body)
    };
    assert_eq!(busy(Some("[\"requests\"]")).await, vec!["setup"]);
    // Its key was refused before it got busy: still not usable.
    assert_eq!(busy(None).await, vec!["service_failing", "setup"]);

    assert_eq!(kinds(&set(None).await.body), vec!["setup"]);
}

/// A request that could not be handed to its source says when Starr tries
/// again, to admins with the reason; the failing service says how many wait.
#[tokio::test]
async fn a_request_the_source_did_not_take_yet_says_that_starr_tries_again() {
    let s = setup().await;
    s.request_movie(&s.noah).await;
    let db = &s.env.app.state.db;
    let id = db.list_acquisitions(None, None).await.unwrap()[0].id;
    let now = s.env.app.clock.now();
    let next = now + TimeDelta::minutes(8);
    let reason = "transient failure: connection refused";
    assert!(
        db.record_submit_failure(
            id,
            "transient",
            reason,
            Some(next),
            Actor {
                trigger: EventTrigger::System,
                name: "requests.submit",
            },
            now
        )
        .await
        .unwrap()
    );
    let step = |item: &Value| {
        item["journey"]["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["status"] == "current")
            .cloned()
            .unwrap()
    };

    let list = s.admin(get("/api/v1/admin/requests")).await;
    let current = step(&list.body[0]["items"][0]);
    assert_eq!(current["note"], "trying_again", "{}", list.raw);
    assert_eq!(current["detail"], reason);
    let at: DateTime<Utc> = current["nextAt"].as_str().unwrap().parse().unwrap();
    assert_eq!(at, next);

    // The member: that it takes longer, not where or why.
    let mine = s.as_member(&s.noah, get("/api/v1/requests")).await;
    let current = step(&mine.body[0]["items"][0]);
    assert_eq!(current["note"], "trying_again", "{}", mine.raw);
    assert_eq!(current["detail"], Value::Null);
    assert_eq!(current["nextAt"], Value::Null);
    assert!(!mine.raw.contains("refused") && !mine.raw.contains("radarr"));

    sqlx::query("UPDATE service_instance SET last_error = 'transient' WHERE id = ?")
        .bind(s.radarr)
        .execute(db.pool())
        .await
        .unwrap();
    let attention = s.admin(get("/api/v1/admin/attention")).await;
    assert_eq!(kinds(&attention.body), vec!["service_failing", "setup"]);
    assert_eq!(attention.body["items"][0]["service"]["waiting"], 1);

    // Requests are counted: two for the same movie are two, one for two
    // seasons is one; an album waiting for metadata is none.
    let mia = s.request_movie(&s.mia).await;
    let mia = mia.body["request"]["id"].as_i64().unwrap();
    s.admin(post(
        "/api/v1/admin/approvals/approve",
        refs(&[(mia, s.mia.id)]),
    ))
    .await;
    assert_eq!(db.requests_waiting_for(s.radarr).await.unwrap(), 2);
    s.request_seasons(&s.noah, &[1, 2]).await;
    let (sonarr,): (i64,) =
        sqlx::query_as("SELECT id FROM service_instance WHERE adapter_type = 'sonarr'")
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!(db.requests_waiting_for(sonarr).await.unwrap(), 1);
    sqlx::query("UPDATE acquisition SET metadata_wait_since = ? WHERE service_instance_id = ?")
        .bind(now.to_rfc3339())
        .bind(sonarr)
        .execute(db.pool())
        .await
        .unwrap();
    assert_eq!(db.requests_waiting_for(sonarr).await.unwrap(), 0);

    // Paused: it waits for the admin instead, and says so there.
    s.admin(put(
        &format!("/api/v1/services/{}/writes-paused", s.radarr),
        json!({ "paused": true }),
    ))
    .await;
    let attention = s.admin(get("/api/v1/admin/attention")).await;
    assert_eq!(
        kinds(&attention.body),
        vec!["service_failing", "held", "setup"]
    );
    assert_eq!(attention.body["items"][0]["service"]["waiting"], 0);
}

/// While no service is connected at all, the checklist asks for one; a
/// category without a source is not listed beside it.
#[tokio::test]
async fn a_category_without_a_source_waits_for_the_first_service() {
    let env = common::services::env().await;
    let res = env
        .send(common::Req::new(
            axum::http::Method::PATCH,
            "/api/v1/categories/movies",
            Some(json!({ "enabled": true })),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let attention = env.send(get("/api/v1/admin/attention")).await;
    assert_eq!(kinds(&attention.body), vec!["setup"], "{}", attention.raw);

    // With a first service, the category that was never set up is listed.
    common::media::service(&env, "radarr", "http://127.0.0.1:9", "key").await;
    let attention = env.send(get("/api/v1/admin/attention")).await;
    assert_eq!(
        kinds(&attention.body),
        vec!["category_closed", "setup"],
        "{}",
        attention.raw
    );
}

/// Services nobody has checked for over an hour are one item for all of
/// them, until they are checked again. It names none.
#[tokio::test]
async fn overdue_checks_are_one_item_beside_failing_services() {
    let s = setup().await;
    let pool = s.env.app.state.db.pool();
    let now = s.env.app.clock.now();
    let checked = async |ago: TimeDelta| {
        sqlx::query("UPDATE service_instance SET last_check_at = ?")
            .bind((now - ago).to_rfc3339())
            .execute(pool)
            .await
            .unwrap();
        s.admin(get("/api/v1/admin/attention")).await
    };
    let hour = TimeDelta::hours(1);
    let second = TimeDelta::seconds(1);

    assert_eq!(kinds(&checked(TimeDelta::zero()).await.body), vec!["setup"]);
    assert_eq!(kinds(&checked(hour).await.body), vec!["setup"]);

    let late = checked(hour + second).await;
    assert_counts_agree(&late.body);
    assert_eq!(kinds(&late.body), vec!["checks_overdue", "setup"]);
    let item = &late.body["items"][0];
    assert_eq!(item["id"], "checks-overdue");
    assert_eq!(item["section"], "fix");
    assert_eq!(item["redacted"], false);
    assert_eq!(item["service"], Value::Null);
    let since: DateTime<Utc> = item["since"].as_str().unwrap().parse().unwrap();
    assert_eq!(since, now - hour - second);

    // What was known to be broken stays listed.
    sqlx::query("UPDATE service_instance SET last_error = 'transient' WHERE id = ?")
        .bind(s.radarr)
        .execute(pool)
        .await
        .unwrap();
    let mut both = kinds(&checked(hour + second).await.body);
    both.sort_unstable();
    assert_eq!(both, vec!["checks_overdue", "service_failing", "setup"]);
    let back = checked(TimeDelta::zero()).await;
    assert_eq!(kinds(&back.body), vec!["service_failing", "setup"]);

    // Never checked: counts from when it was added or changed.
    for (ago, expected) in [
        (hour, vec!["setup"]),
        (hour + second, vec!["checks_overdue", "setup"]),
    ] {
        sqlx::query(
            "UPDATE service_instance SET last_check_at = NULL, last_error = NULL, updated_at = ?",
        )
        .bind((now - ago).to_rfc3339())
        .execute(pool)
        .await
        .unwrap();
        let attention = s.admin(get("/api/v1/admin/attention")).await;
        assert_eq!(kinds(&attention.body), expected);
    }
}

#[tokio::test]
async fn without_services_no_check_is_overdue() {
    let env = common::services::env().await;
    env.app.clock.advance(TimeDelta::hours(2));
    let attention = env.send(get("/api/v1/admin/attention")).await;
    assert_eq!(attention.status, StatusCode::OK, "{}", attention.raw);
    assert_eq!(kinds(&attention.body), vec!["setup"]);
}
