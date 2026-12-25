//! Many artists followed at once: `follows.record` and `follows.check` work
//! through them in short runs that go on where the last one stopped, and no
//! report says who is followed. `MusicBrainz` and Lidarr are local fakes with
//! invented artists.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::StatusCode;
use chrono::{TimeDelta, Utc};
use common::heard_artists::{World, mbid, world};
use common::post;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::path_regex;
use wiremock::{Mock, Request, Respond, ResponseTemplate};

/// Every name starts so.
const SECRET: &str = "Secretartist";

/// A `MusicBrainz` that knows every artist: [`SECRET`] and the ID's last
/// digits, with an album of yesterday. What it was asked for is noted.
#[derive(Clone, Default)]
struct Everyone {
    down: Arc<AtomicBool>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Everyone {
    /// How often it was asked about artist `n`.
    fn asked_about(&self, n: u8) -> usize {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|url| url.contains(&mbid(n))).count()
    }
}

impl Respond for Everyone {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let url = request.url.as_str().to_owned();
        let at = url.find("00000000-0000-4000-8000-").unwrap();
        let id = url[at..at + 36].to_owned();
        self.asked.lock().unwrap().push(url);
        let name = format!("{SECRET} {}", &id[34..]);
        if self.down.load(Ordering::SeqCst) {
            return ResponseTemplate::new(503).set_body_string(format!("no answer for {name}"));
        }
        if request.url.path().contains("/artist/") {
            return match &id[34..] {
                "0e" => ResponseTemplate::new(404),
                "0f" => ResponseTemplate::new(400).set_body_string(format!("refused {name}")),
                _ => ResponseTemplate::new(200)
                    .set_body_json(json!({ "id": id, "name": name, "type": "Person" })),
            };
        }
        let yesterday = (Utc::now() - TimeDelta::days(1)).format("%Y-%m-%d");
        let album = id.replace("-4000-", "-4001-");
        ResponseTemplate::new(200).set_body_json(json!({
            "count": 1, "offset": 0, "release-groups": [{
                "id": album, "title": format!("{name} Album"),
                "first-release-date": yesterday.to_string(),
                "primary-type": "Album", "secondary-types": [], "disambiguation": "",
            }],
        }))
    }
}

/// [`world`] with [`Everyone`], and jobs that go on after each follow.
async fn crowd() -> (World, Everyone) {
    let mut w = world().await;
    let everyone = Everyone::default();
    Mock::given(path_regex("^/ws/2/(artist/|release-group)"))
        .respond_with(everyone.clone())
        .with_priority(1)
        .mount(&w.m.mb)
        .await;
    w.m.env.follow_runs_of(Duration::ZERO);
    (w, everyone)
}

/// Mia follows these artists at once.
async fn follow(w: &World, artists: &[u8]) {
    for n in artists {
        let name = format!("{SECRET} {n:02x}");
        w.heard(&w.m.mia, &name, 200 - i64::from(*n), Some(*n))
            .await;
    }
    let ids: Vec<String> = artists.iter().map(|n| mbid(*n)).collect();
    let res = w.follow(&w.m.mia, &ids).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["created"], artists.len(), "{}", res.raw);
}

/// State and report (or error) of the runs of `kind`.
async fn runs(w: &World, kind: &str) -> Vec<(String, Value)> {
    let rows: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT state, coalesce(report, error) FROM run WHERE kind = ? ORDER BY id")
            .bind(kind)
            .fetch_all(w.m.env.app.state.db.pool())
            .await
            .unwrap();
    rows.into_iter()
        .map(|(state, text)| {
            let text = text.unwrap_or_default();
            let report = serde_json::from_str(&text).unwrap_or(Value::String(text));
            (state, report)
        })
        .collect()
}

async fn count(w: &World, sql: &'static str) -> i64 {
    let (n,): (i64,) = sqlx::query_as(sql)
        .fetch_one(w.m.env.app.state.db.pool())
        .await
        .unwrap();
    n
}

fn sum(runs: &[(String, Value)], counter: &str) -> i64 {
    runs.iter()
        .map(|(_, r)| r["counters"][counter].as_i64().unwrap())
        .sum()
}

#[tokio::test]
async fn many_follows_are_worked_through_in_short_runs_that_let_other_jobs_in() {
    let (w, everyone) = crowd().await;
    let artists: Vec<u8> = (1..=8).collect();
    follow(&w, &artists).await;
    let none = CancellationToken::new();
    for _ in 0..2 {
        assert!(w.m.env.worker.tick(&none).await.unwrap());
    }
    // An admin asks for something meanwhile.
    let res =
        w.m.admin(post("/api/v1/jobs/system.noop/trigger", json!({})))
            .await;
    assert!(res.status.is_success(), "{}", res.raw);
    w.m.env.drain().await;

    for kind in ["follows.record", "follows.check"] {
        let runs = runs(&w, kind).await;
        assert!(runs.len() > 3, "{kind}: {} runs", runs.len());
        assert!(runs.iter().all(|(state, _)| state == "succeeded"));
        assert!(
            runs.iter().all(|(_, r)| r["total"].as_i64().unwrap() <= 1),
            "{kind}: one follow a run"
        );
    }
    // Whichever job comes first to an artist reads them for both.
    let unread = "SELECT count(*) FROM catalog_item WHERE kind = 'artist' AND metadata IS NULL";
    assert_eq!(count(&w, unread).await, 0);
    assert_eq!(sum(&runs(&w, "follows.check").await, "follows_checked"), 8);
    let after_noop = count(
        &w,
        "SELECT count(*) FROM run WHERE kind IN ('follows.record', 'follows.check')
         AND id > (SELECT max(id) FROM run WHERE kind = 'system.noop')",
    );
    assert!(after_noop.await > 8, "the admin's job did not wait for all");

    // Nothing is left, nothing was asked for or read twice.
    let left = "SELECT count(*) FROM job WHERE kind IN ('follows.record', 'follows.check')";
    assert_eq!(count(&w, left).await, 0);
    let unchecked = "SELECT count(*) FROM follow WHERE checked_at IS NULL";
    assert_eq!(count(&w, unchecked).await, 0);
    assert_eq!(count(&w, "SELECT count(*) FROM request").await, 8);
    assert_eq!(count(&w, "SELECT count(*) FROM request_item").await, 8);
    let kept = "SELECT count(*) FROM artist_release_read";
    assert_eq!(count(&w, kept).await, 8);
    for n in artists {
        assert_eq!(everyone.asked_about(n), 2, "artist {n}: lookup and albums");
    }
}

#[tokio::test]
async fn albums_kept_for_known_artists_go_on_in_the_next_run_too() {
    let (w, _) = crowd().await;
    follow(&w, &[1, 2, 3, 4]).await;
    w.m.env.drain().await;
    // As after an upgrade from a release that kept none.
    sqlx::query("DELETE FROM artist_release_read")
        .execute(w.m.env.app.state.db.pool())
        .await
        .unwrap();
    let before = runs(&w, "follows.record").await.len();
    w.m.admin(post("/api/v1/jobs/follows.record/trigger", json!({})))
        .await;
    w.m.env.drain().await;
    let runs = runs(&w, "follows.record").await;
    assert_eq!(sum(&runs[before..], "recent_albums_kept"), 4);
    assert!(runs.len() - before >= 4, "one artist a run");
}

/// While the catalog is down each new follow is tried once, not over and
/// over: it is due again an hour later.
#[tokio::test]
async fn an_outage_ends_the_runs_and_costs_what_was_done_nothing() {
    let (w, everyone) = crowd().await;
    let artists: Vec<u8> = (1..=8).collect();
    follow(&w, &artists).await;
    let none = CancellationToken::new();
    // Two short runs of each.
    for _ in 0..4 {
        assert!(w.m.env.worker.tick(&none).await.unwrap());
    }
    let done = count(
        &w,
        "SELECT count(*) FROM follow WHERE checked_at IS NOT NULL",
    )
    .await;
    assert!((1..8).contains(&done), "{done} checked");
    everyone.down.store(true, Ordering::SeqCst);
    w.m.env.drain().await;

    let checks = runs(&w, "follows.check").await;
    assert_eq!(sum(&checks, "follows_checked"), 8, "each looked at once");
    let left = "SELECT count(*) FROM follow WHERE checked_at IS NULL";
    assert!(count(&w, left).await > 0, "tried again within the hour");
    let queued = "SELECT count(*) FROM job WHERE kind = 'follows.check' AND run_after <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";
    assert_eq!(count(&w, queued).await, 0);
    // The run that failed was the first attempt, whatever went before.
    let attempts = "SELECT attempts FROM job WHERE kind = 'follows.record'";
    assert_eq!(count(&w, attempts).await, 1);

    // It answers again: the rest is done, and only that.
    everyone.down.store(false, Ordering::SeqCst);
    sqlx::query("UPDATE job SET run_after = '2000-01-01T00:00:00.000Z'")
        .execute(w.m.env.app.state.db.pool())
        .await
        .unwrap();
    w.m.admin(post("/api/v1/jobs/follows.check/trigger", json!({})))
        .await;
    w.m.env.drain().await;
    assert_eq!(count(&w, left).await, 0);
    assert_eq!(count(&w, "SELECT count(*) FROM request_item").await, 8);
    let kept = "SELECT count(*) FROM artist_release_read";
    assert_eq!(count(&w, kept).await, 8);
}

/// A refused artist stays on the list of what is to be read: the runs after
/// it must pass it over, or they would go on forever.
#[tokio::test]
async fn an_artist_the_catalog_refuses_is_tried_once_while_the_others_go_on() {
    let (w, _) = crowd().await;
    follow(&w, &[0x0f]).await;
    follow(&w, &[1, 2, 3]).await;
    w.m.env.drain().await;

    let records = runs(&w, "follows.record").await;
    assert!(records.len() > 1, "one run did it all: {records:?}");
    // The others are recorded, by `follows.check` where that came first.
    assert!(sum(&records, "recorded") > 0, "{records:?}");
    let unread = "SELECT count(*) FROM follow WHERE checked_at IS NULL";
    assert_eq!(count(&w, unread).await, 0);
    let items: Vec<&Value> = records
        .iter()
        .flat_map(|(_, r)| r["items"].as_array().into_iter().flatten())
        .collect();
    assert_eq!(items.len(), 1, "{items:?}");
    let target = items[0]["target"].as_str().unwrap();
    assert!(target.starts_with("artist #"), "{target}");
}

/// Who a member follows is close to a list of what they like, and admins
/// read the reports: they count, and point to a follow by its ID.
#[tokio::test]
async fn reports_say_how_many_and_never_who() {
    let (w, everyone) = crowd().await;
    // 0x0e is unknown to the catalog, 0x0f refused.
    follow(&w, &[1, 2, 0x0e, 0x0f]).await;
    w.m.env.drain().await;
    everyone.down.store(true, Ordering::SeqCst);
    follow(&w, &[3]).await;
    w.m.env.drain().await;

    let (refused,): (i64,) =
        sqlx::query_as("SELECT f.id FROM follow f JOIN catalog_item c ON c.id = f.catalog_item_id WHERE c.title LIKE '% 0f'")
            .fetch_one(w.m.env.app.state.db.pool())
            .await
            .unwrap();
    let checks = runs(&w, "follows.check").await;
    let items: Vec<&Value> = checks
        .iter()
        .flat_map(|(_, r)| r["items"].as_array().into_iter().flatten())
        .collect();
    let item = items
        .iter()
        .find(|i| i["target"] == format!("[music] follow #{refused}"))
        .unwrap();
    assert_eq!(item["outcome"], "failed");
    assert_eq!(item["code"], "rejected");
    assert!(
        items.iter().all(|i| i["outcome"] != "succeeded"),
        "what went well is only counted: {items:?}"
    );
    for kind in ["follows.check", "follows.record"] {
        for (_, report) in runs(&w, kind).await {
            let text = report.to_string();
            assert!(!text.contains(SECRET), "{kind}: {text}");
            assert!(!text.contains("0000-4000-8000"), "{kind}: an MBID: {text}");
            assert!(!text.contains("mia"), "{kind}: {text}");
        }
    }
}
