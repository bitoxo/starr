//! What an admin learns while a service of theirs brings albums: Starr
//! looks at the music server soon after "delivered", and the Inbox says
//! once what went wrong, what was not recognised and that nobody calls any
//! more.

use super::interface::ids;
use super::*;
use chrono::{DateTime, TimeDelta, Utc};

fn stored(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

impl Setup {
    /// Set `column` of every row of `table` to `ago` before now.
    pub async fn date_back(&self, table: &str, column: &str, ago: TimeDelta) {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} SET {column} = ? WHERE {column} IS NOT NULL"
        )))
        .bind(stored(Utc::now() - ago))
        .execute(self.m.env.app.state.db.pool())
        .await
        .unwrap();
    }

    /// Requested by Noah long before the clock of the server stood still:
    /// what happens to it now comes after it was put on the list.
    pub async fn waits(&self, album: &str) {
        self.listed(&self.noah, album).await;
        self.date_back("acquisition", "submitted_at", TimeDelta::days(9))
            .await;
    }

    /// In how many minutes the libraries are read next, unless that is only
    /// the hourly schedule.
    async fn next_read(&self) -> Option<i64> {
        let row: Option<(DateTime<Utc>,)> =
            sqlx::query_as("SELECT run_after FROM job WHERE kind = 'inventory.sync'")
                .fetch_optional(self.m.env.app.state.db.pool())
                .await
                .unwrap();
        row.map(|(at,)| ((at - Utc::now()).num_seconds().max(0) + 30) / 60)
            .filter(|minutes| *minutes <= 5)
    }

    async fn no_read_planned(&self) {
        self.sql("DELETE FROM job WHERE kind = 'inventory.sync'")
            .await;
    }

    pub async fn inbox(&self, kind: &str) -> Option<Value> {
        let res = self.admin(get("/api/v1/admin/attention")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        let items = res.body["items"].as_array().unwrap();
        let mut of_kind = items.iter().filter(|i| i["kind"] == kind);
        let item = of_kind.next().cloned();
        assert!(of_kind.next().is_none(), "one item: {}", res.raw);
        if let Some(item) = &item {
            assert_eq!(item["section"], "fix");
        }
        item
    }

    pub async fn order(&self, title: &str) -> i64 {
        self.entry(title).await["id"].as_i64().unwrap()
    }
}

const DELIVERED: &str = "albums_not_recognised";
const FAILED: &str = "own_service_failed";
const SILENT: &str = "own_service_silent";

#[tokio::test]
async fn delivered_files_are_looked_for_right_away() {
    let s = interface::setup().await;
    s.waits(OK_COMPUTER).await;
    s.run("inventory.sync").await;
    let key = s.new_key().await;
    let id = s.order("OK Computer").await;
    s.no_read_planned().await;

    // Other news is no reason to read a whole library.
    s.reported(&key, id, json!({ "status": "importing" }), "open")
        .await;
    assert_eq!(s.next_read().await, None);

    // Read a moment ago: five minutes later, however often it is said.
    for _ in 0..2 {
        s.reported(&key, id, json!({ "status": "delivered" }), "open")
            .await;
        assert_eq!(s.next_read().await, Some(5));
    }

    // Long ago: at once, and the album is there for its member.
    s.no_read_planned().await;
    s.date_back("run", "started_at", TimeDelta::minutes(10))
        .await;
    s.navidrome
        .state()
        .scan(OK_COMPUTER, "Album", Some(OK_COMPUTER), 40);
    s.reported(&key, id, json!({ "status": "delivered" }), "open")
        .await;
    assert_eq!(s.next_read().await, Some(0));
    s.m.env.drain().await;
    assert_eq!(s.journey(&s.noah).await["state"], "available");
    assert!(
        s.kinds(&s.noah)
            .await
            .contains(&"request_available".to_owned())
    );
}

#[tokio::test]
async fn starr_keeps_looking_for_an_hour_and_no_longer() {
    let s = interface::setup().await;
    s.waits(OK_COMPUTER).await;
    let key = s.new_key().await;
    let id = s.order("OK Computer").await;
    s.reported(&key, id, json!({ "status": "delivered" }), "open")
        .await;
    s.m.env.drain().await;
    // The music server had not scanned it yet: every check asks again.
    s.no_read_planned().await;
    s.run("acquisitions.sync").await;
    assert_eq!(s.next_read().await, Some(5));

    // An hour later the hourly schedule is enough, even if it is said again.
    s.no_read_planned().await;
    s.date_back(
        "acquisition_delivery",
        "delivered_at",
        TimeDelta::minutes(61),
    )
    .await;
    s.reported(&key, id, json!({ "status": "delivered" }), "open")
        .await;
    s.run("acquisitions.sync").await;
    assert_eq!(s.next_read().await, None);

    // New files start a new hour.
    s.reported(&key, id, json!({ "status": "downloading" }), "open")
        .await;
    s.reported(&key, id, json!({ "status": "delivered" }), "open")
        .await;
    assert!(s.next_read().await.is_some());
}

#[tokio::test]
async fn delivered_albums_nobody_recognises_are_named_once() {
    let s = interface::setup().await;
    s.waits(OK_COMPUTER).await;
    s.waits(MOON_SHAPED_POOL).await;
    let key = s.new_key().await;
    let orders = ids(&s.wanted(&key, None).await);
    for id in &orders {
        s.reported(&key, *id, json!({ "status": "delivered" }), "open")
            .await;
    }
    s.m.env.drain().await;
    s.date_back(
        "acquisition_delivery",
        "delivered_at",
        TimeDelta::minutes(58),
    )
    .await;
    assert_eq!(s.inbox(DELIVERED).await, None);
    assert_eq!(s.entry("OK Computer").await["notRecognised"], false);

    s.date_back(
        "acquisition_delivery",
        "delivered_at",
        TimeDelta::minutes(61),
    )
    .await;
    let item = s.inbox(DELIVERED).await.unwrap();
    assert_eq!(item["count"], 2, "{item}");
    assert!(item["since"].is_string());
    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["notRecognised"], true);
    assert!(
        s.picked("attention")
            .await
            .1
            .contains(&"OK Computer".to_owned())
    );
    assert!(entry["deliveredAt"].is_string());

    // Nobody has looked since: nothing to say about them yet.
    s.date_back("service_instance", "library_read_at", TimeDelta::hours(2))
        .await;
    assert_eq!(s.inbox(DELIVERED).await, None);
    s.date_back("service_instance", "library_read_at", TimeDelta::zero())
        .await;

    // The report runs out, the service takes the album on again and finds
    // its files in place: the hint stays all along.
    s.date_back("acquisition_offer", "reported_at", TimeDelta::hours(25))
        .await;
    s.date_back("acquisition_delivery", "delivered_at", TimeDelta::hours(25))
        .await;
    assert_eq!(s.inbox(DELIVERED).await.unwrap()["count"], 2);
    assert_eq!(ids(&s.wanted(&key, None).await).len(), 0, "done with them");
    assert_eq!(s.inbox(DELIVERED).await.unwrap()["count"], 2);
    for status in ["accepted", "delivered"] {
        s.reported(&key, orders[0], json!({ "status": status }), "open")
            .await;
        assert_eq!(s.inbox(DELIVERED).await.unwrap()["count"], 2, "{status}");
    }
    // Working on it anew it is not.
    s.reported(&key, orders[0], json!({ "status": "downloading" }), "open")
        .await;
    assert_eq!(s.inbox(DELIVERED).await.unwrap()["count"], 1);

    // Half an album was recognised; what is missing is another matter.
    s.scan(&[(OK_COMPUTER, 5), (MOON_SHAPED_POOL, 5)]).await;
    assert_eq!(s.inbox(DELIVERED).await, None);
}

#[tokio::test]
async fn an_album_asked_for_anew_does_not_carry_an_old_delivery() {
    let s = interface::setup().await;
    let request = s.listed(&s.noah, OK_COMPUTER).await;
    let key = s.new_key().await;
    let id = s.order("OK Computer").await;
    s.reported(&key, id, json!({ "status": "delivered" }), "open")
        .await;
    s.date_back("acquisition_delivery", "delivered_at", TimeDelta::days(3))
        .await;
    s.date_back("acquisition_offer", "reported_at", TimeDelta::days(3))
        .await;
    let cancel = post(&format!("/api/v1/requests/{request}/cancel"), json!({}));
    let res = s.as_member(&s.noah, cancel).await;
    assert!(res.status.is_success(), "{}", res.raw);
    s.listed(&s.noah, OK_COMPUTER).await;
    s.run("inventory.sync").await;
    assert_eq!(s.order("OK Computer").await, id);
    assert_eq!(s.inbox(DELIVERED).await, None);
    assert_eq!(s.entry("OK Computer").await["deliveredAt"], Value::Null);
}

#[tokio::test]
async fn failures_of_the_service_are_one_item_with_its_latest_words() {
    let s = interface::setup().await;
    s.waits(OK_COMPUTER).await;
    s.waits(MOON_SHAPED_POOL).await;
    let key = s.new_key().await;
    let [first, second] = ids(&s.wanted(&key, None).await)[..] else {
        panic!("two albums");
    };
    let failed = |text: &str| json!({ "status": "failed", "message": text });
    assert_eq!(s.inbox(FAILED).await, None);
    s.reported(&key, first, failed("disk full"), "open").await;
    s.date_back("acquisition_offer", "reported_at", TimeDelta::minutes(61))
        .await;
    s.reported(&key, second, failed("login expired"), "open")
        .await;
    let item = s.inbox(FAILED).await.unwrap();
    assert_eq!(item["count"], 2, "{item}");
    assert_eq!(item["ownService"], "Service");
    assert_eq!(item["message"], "login expired");
    // Private to admins like the list itself.
    let res = s.as_member(&s.noah, get("/api/v1/admin/attention")).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);

    s.reported(&key, second, json!({ "status": "searching" }), "open")
        .await;
    let item = s.inbox(FAILED).await.unwrap();
    assert_eq!(
        (&item["count"], &item["message"]),
        (&json!(1), &json!("disk full"))
    );
    // Without news for a day it counts as open again.
    s.date_back("acquisition_offer", "reported_at", TimeDelta::hours(25))
        .await;
    assert_eq!(s.inbox(FAILED).await, None);
}

#[tokio::test]
async fn a_service_gone_silent_is_told_once_while_albums_wait() {
    let s = interface::setup().await;
    s.waits(OK_COMPUTER).await;
    s.waits(MOON_SHAPED_POOL).await;
    // A minute more: the clock of the server stands still.
    let day = TimeDelta::hours(24) + TimeDelta::minutes(1);
    let key = s.new_key().await;
    s.date_back("acquisition_service", "created_at", TimeDelta::days(9))
        .await;
    assert_eq!(s.inbox(SILENT).await, None, "never used");

    s.wanted(&key, None).await;
    s.date_back(
        "acquisition_service",
        "last_used_at",
        day - TimeDelta::minutes(3),
    )
    .await;
    assert_eq!(s.inbox(SILENT).await, None);
    s.date_back("acquisition_service", "last_used_at", day)
        .await;
    let item = s.inbox(SILENT).await.unwrap();
    assert_eq!(item["count"], 2, "{item}");
    assert!(item["since"].is_string());

    // It calls again, or nothing waits for it, or it has no key any more.
    s.wanted(&key, None).await;
    assert_eq!(s.inbox(SILENT).await, None);
    s.date_back("acquisition_service", "last_used_at", day)
        .await;
    for title in ["OK Computer", "A Moon Shaped Pool"] {
        assert_eq!(s.mark(title).await.status, StatusCode::NO_CONTENT);
    }
    assert_eq!(s.inbox(SILENT).await, None);
    assert_eq!(s.unmark("OK Computer").await.status, StatusCode::NO_CONTENT);
    assert_eq!(s.inbox(SILENT).await.unwrap()["count"], 1);
    let services = s.admin(get(interface::SERVICES)).await.body;
    let path = format!("{}/{}", interface::SERVICES, services[0]["id"]);
    let res = s.admin(delete(&path)).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert_eq!(s.inbox(SILENT).await, None);
}

#[tokio::test]
async fn an_admin_has_the_music_server_read_and_sees_when_it_was() {
    let s = interface::setup().await;
    s.sql("UPDATE service_instance SET library_read_at = NULL")
        .await;
    let read_at = async || s.music().await["consumers"][0]["libraryReadAt"].clone();
    assert_eq!(read_at().await, Value::Null);
    s.waits(OK_COMPUTER).await;
    s.navidrome
        .state()
        .scan(OK_COMPUTER, "Album", Some(OK_COMPUTER), 40);
    let res = s
        .admin(post(
            &format!(
                "/api/v1/jobs/inventory.sync/trigger?instanceId={}",
                s.navidrome_id
            ),
            json!({}),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    s.m.env.drain().await;
    assert!(read_at().await.is_string());
    // The album is gone from the list without waiting for the next check.
    assert_eq!(s.wishlist().await.len(), 0);
}

#[tokio::test]
async fn the_service_learns_what_is_there_already_and_what_is_not_out() {
    let s = interface::setup().await;
    s.waits(OK_COMPUTER).await;
    let key = s.new_key().await;
    let order = async || s.wanted(&key, None).await["orders"][0].clone();
    let first = order().await;
    assert_eq!(
        (&first["tracksOnServer"], &first["released"]),
        (&json!(0), &json!(true))
    );
    s.scan(&[(OK_COMPUTER, 5)]).await;
    assert_eq!(order().await["tracksOnServer"], 5);
    let tomorrow = (Utc::now() + TimeDelta::days(1)).date_naive();
    sqlx::query(
        "UPDATE catalog_item SET metadata = json_set(metadata, '$.releaseDate', ?)
                 WHERE kind = 'album'",
    )
    .bind(tomorrow.to_string())
    .execute(s.m.env.app.state.db.pool())
    .await
    .unwrap();
    assert_eq!(order().await["released"], false);
}
