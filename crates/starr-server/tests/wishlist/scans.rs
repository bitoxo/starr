//! Once an album's files are in place, Starr has the music server scan,
//! waits for the end and reads its albums: the album arrives, or is not
//! recognised, without anybody touching the server.

use super::*;
use chrono::{DateTime, TimeDelta, Utc};
use common::elevate_in_place;

impl Setup {
    /// Has the schedule something to do for the scans?
    pub async fn scan_is_due(&self) -> bool {
        let now = Utc::now();
        let servers = self.m.env.app.state.db.server_scans(now).await.unwrap();
        servers
            .iter()
            .any(|s| s.due_at().is_some_and(|at| at <= now))
    }

    /// The schedule: a scan if one is due, and the looks until it has ended.
    pub async fn tick(&self) {
        if self.scan_is_due().await {
            self.run("library.scan").await;
        }
        self.follow().await;
    }

    /// The looks at a scan that was asked for, until it has ended.
    async fn follow(&self) {
        while self.scans().await["stage"] == "running" {
            self.sql("UPDATE library_scan SET look_at = asked_at").await;
            self.run("library.scan").await;
        }
    }

    /// Delivered `ago`, with the files where only a scan finds them.
    async fn delivered(&self, key: &str, album: &str, title: &str, tracks: u32, ago: TimeDelta) {
        self.waits(album).await;
        let id = self.order(title).await;
        self.brings(key, id, album, tracks, ago).await;
    }

    async fn brings(&self, key: &str, id: i64, album: &str, tracks: u32, ago: TimeDelta) {
        self.reported(key, id, json!({ "status": "delivered" }), "open")
            .await;
        sqlx::query("UPDATE acquisition_delivery SET delivered_at = ? WHERE acquisition_id = ?")
            .bind(
                (Utc::now() - ago)
                    .format("%Y-%m-%dT%H:%M:%S%.3fZ")
                    .to_string(),
            )
            .bind(id)
            .execute(self.m.env.app.state.db.pool())
            .await
            .unwrap();
        self.navidrome
            .state()
            .scans
            .files
            .push((album.to_owned(), tracks));
    }

    pub fn started(&self) -> u32 {
        self.navidrome.state().scans.started
    }

    /// Time goes by for the scans, not for the albums.
    pub async fn later(&self, minutes: i64) {
        self.navidrome
            .state()
            .scans
            .age(TimeDelta::minutes(minutes));
        for column in ["asked_at", "look_at"] {
            let sql = format!(
                "UPDATE library_scan SET {column} = strftime('%Y-%m-%dT%H:%M:%fZ', {column}, \
                 '-{minutes} minutes')"
            );
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .execute(self.m.env.app.state.db.pool())
                .await
                .unwrap();
        }
    }

    async fn scans(&self) -> Value {
        self.music().await["consumers"][0]["scans"].clone()
    }

    async fn check_now(&self) -> Value {
        let path = format!("/api/v1/services/{}/library-check", self.navidrome_id);
        let res = self.admin(post(&path, json!({}))).await;
        assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
        res.body
    }

    pub async fn switch(&self, on: bool) {
        let path = format!("/api/v1/services/{}/library-scans", self.navidrome_id);
        let res = self.admin(put(&path, json!({ "on": on }))).await;
        assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    }
}

async fn setup() -> (Setup, String) {
    let s = interface::setup().await;
    s.run("inventory.sync").await;
    let key = s.new_key().await;
    (s, key)
}

const TWO_MINUTES: TimeDelta = TimeDelta::minutes(2);

#[tokio::test]
async fn an_album_arrives_without_anybody_touching_the_server() {
    let (s, key) = setup().await;
    s.navidrome.state().scans.takes = 3;
    s.delivered(&key, OK_COMPUTER, "OK Computer", 14, TimeDelta::zero())
        .await;
    // More albums may follow in a moment.
    assert!(!s.scan_is_due().await);
    s.date_back("acquisition_delivery", "delivered_at", TWO_MINUTES)
        .await;
    s.tick().await;

    assert_eq!(s.started(), 1);
    assert_eq!(s.journey(&s.noah).await["state"], "available");
    assert!(!s.scan_is_due().await);
    assert_eq!(s.scans().await["error"], Value::Null);
}

#[tokio::test]
async fn albums_that_come_one_after_the_other_share_a_scan() {
    let (s, key) = setup().await;
    s.delivered(&key, OK_COMPUTER, "OK Computer", 14, TimeDelta::zero())
        .await;
    s.delivered(
        &key,
        MOON_SHAPED_POOL,
        "A Moon Shaped Pool",
        11,
        TimeDelta::zero(),
    )
    .await;
    // The minute of the first is over.
    s.sql(
        "UPDATE acquisition_delivery
         SET delivered_at = strftime('%Y-%m-%dT%H:%M:%fZ', delivered_at, '-2 minutes')
         WHERE acquisition_id = (SELECT min(acquisition_id) FROM acquisition_delivery)",
    )
    .await;
    s.tick().await;
    assert_eq!(s.started(), 1);
    assert_eq!(s.wishlist().await.len(), 0);
}

#[tokio::test]
async fn the_next_scan_waits_five_minutes() {
    let (s, key) = setup().await;
    s.delivered(&key, OK_COMPUTER, "OK Computer", 14, TWO_MINUTES)
        .await;
    s.tick().await;
    s.delivered(
        &key,
        MOON_SHAPED_POOL,
        "A Moon Shaped Pool",
        11,
        TimeDelta::zero(),
    )
    .await;
    s.later(3).await;
    s.date_back("library_scan", "settled_at", TimeDelta::minutes(3))
        .await;
    s.date_back("acquisition_delivery", "delivered_at", TWO_MINUTES)
        .await;
    assert!(!s.scan_is_due().await);
    s.later(3).await;
    s.tick().await;
    assert_eq!(s.started(), 2);
    assert_eq!(s.wishlist().await.len(), 0);
}

#[tokio::test]
async fn an_album_a_scan_did_not_find_is_not_recognised_at_once() {
    let (s, key) = setup().await;
    s.delivered(&key, OK_COMPUTER, "OK Computer", 14, TWO_MINUTES)
        .await;
    s.navidrome.state().scans.files.clear();
    assert_eq!(s.entry("OK Computer").await["notRecognised"], false);
    let note = async || s.journey(&s.noah).await["journey"]["steps"][1]["note"].clone();
    assert_eq!(note().await, Value::Null);
    s.tick().await;

    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["notRecognised"], true, "{entry}");
    // The member reads that it takes longer, in the list and on its page.
    assert_eq!(note().await, "takes_longer");
    let page = s
        .as_member(&s.noah, get(&format!("/api/v1/albums/{OK_COMPUTER}")))
        .await;
    let coming = &page.body["journeys"][0]["journey"]["steps"][1];
    assert_eq!(coming["note"], "takes_longer", "{}", page.raw);
    assert!(entry["scannedAt"].is_string(), "{entry}");
    assert_eq!(s.inbox("albums_not_recognised").await.unwrap()["count"], 1);
    // The same files are no reason for another scan.
    s.later(60).await;
    assert!(!s.scan_is_due().await);
}

#[tokio::test]
async fn a_scan_that_runs_already_is_left_to_end_and_proves_nothing() {
    let (s, key) = setup().await;
    s.delivered(&key, OK_COMPUTER, "OK Computer", 14, TWO_MINUTES)
        .await;
    {
        // It began before the files were there and does not find them.
        let mut navidrome = s.navidrome.state();
        let files = std::mem::take(&mut navidrome.scans.files);
        navidrome.scans.takes = 1;
        navidrome.begin_scan(Utc::now() - TimeDelta::minutes(30));
        navidrome.scans.files = files;
    }
    s.tick().await;
    assert_eq!(s.started(), 0);
    assert_eq!(s.entry("OK Computer").await["notRecognised"], false);
    assert!(!s.scan_is_due().await);

    s.later(1).await;
    s.tick().await;
    assert_eq!(s.started(), 1);
    assert_eq!(s.journey(&s.noah).await["state"], "available");
}

#[tokio::test]
async fn a_scan_the_server_did_since_is_as_good() {
    let (s, key) = setup().await;
    s.delivered(&key, OK_COMPUTER, "OK Computer", 14, TimeDelta::minutes(20))
        .await;
    s.navidrome
        .state()
        .begin_scan(Utc::now() - TimeDelta::minutes(10));
    s.tick().await;
    assert_eq!(s.started(), 0);
    assert_eq!(s.journey(&s.noah).await["state"], "available");
}

#[tokio::test]
async fn a_scan_does_not_hold_up_other_jobs_and_is_not_started_twice() {
    let (s, key) = setup().await;
    s.navidrome.state().scans.takes = 5;
    s.delivered(&key, OK_COMPUTER, "OK Computer", 14, TWO_MINUTES)
        .await;
    let began = std::time::Instant::now();
    s.run("library.scan").await;
    assert!(began.elapsed().as_secs() < 5);
    // Still running: the next look is a few seconds away.
    assert_eq!(s.scans().await["stage"], "running");
    assert!(!s.scan_is_due().await);
    s.follow().await;
    assert_eq!(s.started(), 1);
    assert_eq!(s.journey(&s.noah).await["state"], "available");
}

#[tokio::test]
async fn a_server_that_refuses_leaves_everything_as_without_scans() {
    let (s, key) = setup().await;
    s.navidrome.state().scans.refusal = Some(50);
    s.delivered(&key, OK_COMPUTER, "OK Computer", 14, TWO_MINUTES)
        .await;
    s.tick().await;
    assert_eq!(s.scans().await["error"], "rejected");
    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["notRecognised"], false, "{entry}");
    // Not every ten seconds.
    assert!(!s.scan_is_due().await);
    s.later(6).await;
    assert!(s.scan_is_due().await);

    // Its hour is over, and somebody else told Navidrome nothing.
    s.date_back("acquisition_delivery", "delivered_at", TimeDelta::hours(2))
        .await;
    s.run("inventory.sync").await;
    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["notRecognised"], true, "{entry}");
    assert_eq!(entry["scannedAt"], Value::Null, "{entry}");
    // After a day nobody asks any more.
    s.date_back("acquisition_delivery", "delivered_at", TimeDelta::hours(25))
        .await;
    s.later(9000).await;
    assert!(!s.scan_is_due().await);
}

#[tokio::test]
async fn a_scan_that_breaks_off_proves_nothing_and_is_tried_again() {
    let (s, key) = setup().await;
    s.navidrome.state().scans.breaks = true;
    s.delivered(&key, OK_COMPUTER, "OK Computer", 14, TWO_MINUTES)
        .await;
    s.navidrome.state().scans.files.clear();
    s.tick().await;
    assert_eq!(s.scans().await["error"], "scan_failed");
    assert_eq!(s.entry("OK Computer").await["notRecognised"], false);
    s.later(6).await;
    s.navidrome.state().scans.breaks = false;
    s.tick().await;
    assert_eq!(s.started(), 2);
    assert_eq!(s.entry("OK Computer").await["notRecognised"], true);
}

#[tokio::test]
async fn no_scans_while_switched_off_or_paused() {
    let (s, key) = setup().await;
    assert_eq!(s.scans().await["on"], true);
    s.delivered(&key, OK_COMPUTER, "OK Computer", 14, TWO_MINUTES)
        .await;
    elevate_in_place(&s.m.env.app, &s.m.env.admin).await;
    for _ in 0..2 {
        s.switch(false).await;
    }
    assert_eq!(s.scans().await["on"], false);
    assert!(!s.scan_is_due().await);
    // "Check now" reads only.
    let check = s.check_now().await;
    assert_eq!(check["scanAt"], Value::Null);
    s.m.env.drain().await;
    s.switch(true).await;
    assert_eq!(
        s.count("SELECT count(*) FROM audit_log WHERE action LIKE 'services.scans_%'")
            .await,
        2
    );
    assert!(s.scan_is_due().await);

    let paused = format!("/api/v1/services/{}/writes-paused", s.navidrome_id);
    let res = s.admin(put(&paused, json!({ "paused": true }))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(s.scans().await["paused"], true);
    assert!(!s.scan_is_due().await);
    s.check_now().await;
    s.m.env.drain().await;
    assert_eq!(s.started(), 0);
    assert_eq!(s.entry("OK Computer").await["notRecognised"], false);
}

#[tokio::test]
async fn check_now_scans_and_reads_but_not_twice_in_five_minutes() {
    let (s, _) = setup().await;
    s.waits(OK_COMPUTER).await;
    let file = |id: &str, n| (id.to_owned(), n);
    s.navidrome.state().scans.files = vec![file(OK_COMPUTER, 14)];
    let check = s.check_now().await;
    assert_eq!(check["scanAt"], Value::Null);
    s.m.env.drain().await;
    s.follow().await;
    assert_eq!(s.started(), 1);
    assert_eq!(s.journey(&s.noah).await["state"], "available");
    assert_eq!(s.scans().await["stage"], "idle");

    // Reads at once; the scan follows.
    let check = s.check_now().await;
    let at: DateTime<Utc> = check["scanAt"].as_str().unwrap().parse().unwrap();
    let minutes = (at - Utc::now()).num_minutes();
    assert!((3..=5).contains(&minutes), "{minutes}");
    s.m.env.drain().await;
    assert_eq!(s.started(), 1);
    assert_eq!(s.scans().await["stage"], "wanted");
    s.later(6).await;
    s.tick().await;
    assert_eq!(s.started(), 2);
    assert_eq!(s.scans().await["stage"], "idle");
}

#[tokio::test]
async fn an_admin_who_waits_is_told_that_the_server_refuses() {
    let (s, _) = setup().await;
    s.navidrome.state().scans.refusal = Some(50);
    s.navidrome.state().requests.clear();
    s.check_now().await;
    s.m.env.drain().await;
    let scans = s.scans().await;
    assert_eq!(
        (&scans["error"], &scans["stage"]),
        (&json!("rejected"), &json!("idle"))
    );
    // The albums as they are.
    let requests = s.navidrome.state().requests.clone();
    assert!(
        requests.contains(&"GET /api/album".to_owned()),
        "{requests:?}"
    );
}

#[tokio::test]
async fn with_lidarr_starr_starts_no_scans() {
    let (s, key) = setup().await;
    let (_, lidarr) = fake_lidarr().await;
    let id = s.add_lidarr(&lidarr.uri()).await;
    s.delivered(&key, OK_COMPUTER, "OK Computer", 14, TWO_MINUTES)
        .await;
    s.lidarr_as_source(id).await;
    assert_eq!(s.scans().await, Value::Null);
    assert!(!s.scan_is_due().await);
    s.check_now().await;
    s.m.env.drain().await;
    assert_eq!(s.started(), 0);
    let path = format!("/api/v1/services/{}/library-scans", s.navidrome_id);
    let res = s.admin(put(&path, json!({ "on": false }))).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
}

/// Nothing tells the new files apart from the wrong ones, but the server has
/// scanned since they are in place.
#[tokio::test]
async fn after_a_wrong_album_a_scan_tells_that_the_server_shows_the_new_files() {
    let (s, key) = setup().await;
    s.waits(OK_COMPUTER).await;
    let id = s.order("OK Computer").await;
    s.scan(&[(OK_COMPUTER, 14)]).await;
    assert_eq!(s.journey(&s.noah).await["state"], "available");
    s.is_wrong(id).await;
    s.brings(&key, id, OK_COMPUTER, 14, TimeDelta::zero()).await;
    s.scan(&[]).await;
    assert_eq!(s.journey(&s.noah).await["state"], "submitted", "only read");
    s.date_back("acquisition_delivery", "delivered_at", TWO_MINUTES)
        .await;
    s.tick().await;
    assert_eq!(s.started(), 1);
    assert_eq!(s.journey(&s.noah).await["state"], "available");
}

/// The wrong files are gone, as the page says to do, and the new ones have no
/// tags: the server lists neither.
#[tokio::test]
async fn a_wrong_album_that_a_scan_no_longer_lists_does_not_count() {
    let (s, key) = setup().await;
    s.waits(OK_COMPUTER).await;
    let id = s.order("OK Computer").await;
    s.scan(&[(OK_COMPUTER, 14)]).await;
    s.is_wrong(id).await;
    s.navidrome.state().lose(OK_COMPUTER);
    s.brings(&key, id, OK_COMPUTER, 14, TimeDelta::zero()).await;
    s.navidrome.state().scans.files.clear();
    s.date_back("acquisition_delivery", "delivered_at", TWO_MINUTES)
        .await;
    s.tick().await;
    assert_eq!(s.started(), 1);
    assert_eq!(s.journey(&s.noah).await["state"], "submitted");
}

/// Reading the albums and comparing them are two jobs.
#[tokio::test]
async fn an_album_that_was_just_read_is_not_called_unrecognised() {
    let (s, key) = setup().await;
    s.delivered(&key, OK_COMPUTER, "OK Computer", 14, TWO_MINUTES)
        .await;
    s.tick().await;
    // As between the two.
    s.sql("UPDATE acquisition SET state = 'submitted'").await;
    let id = s.order("OK Computer").await;
    s.brings(&key, id, OK_COMPUTER, 14, TWO_MINUTES).await;
    s.sql("UPDATE library_scan SET judged_at = NULL").await;
    let entry = s.entry("OK Computer").await;
    assert!(entry["deliveredAt"].is_string(), "{entry}");
    assert_eq!(entry["notRecognised"], false, "{entry}");
    s.run("acquisitions.sync").await;
    assert_eq!(s.journey(&s.noah).await["state"], "available");
}

#[tokio::test]
async fn check_now_asks_a_server_again_that_refused_for_hours() {
    let (s, key) = setup().await;
    s.navidrome.state().scans.refusal = Some(50);
    s.delivered(&key, OK_COMPUTER, "OK Computer", 14, TimeDelta::hours(10))
        .await;
    s.tick().await;
    s.navidrome.state().scans.refusal = None;
    s.later(60).await;
    assert!(!s.scan_is_due().await, "rarely by itself");
    s.check_now().await;
    s.m.env.drain().await;
    s.follow().await;
    assert_eq!(s.started(), 1);
    assert_eq!(s.journey(&s.noah).await["state"], "available");
}

/// Files put there by hand: nothing but the wish asks for the scan.
#[tokio::test]
async fn a_refused_check_is_tried_again_for_a_day() {
    let (s, _) = setup().await;
    s.waits(OK_COMPUTER).await;
    s.navidrome.state().scans.refusal = Some(50);
    s.check_now().await;
    s.m.env.drain().await;
    assert_eq!(s.scans().await["error"], "rejected");
    assert!(!s.scan_is_due().await);
    s.later(6).await;
    assert!(s.scan_is_due().await);
    s.date_back("library_scan", "wanted_at", TimeDelta::hours(25))
        .await;
    s.tick().await;
    s.later(9000).await;
    assert!(!s.scan_is_due().await);
    assert_eq!(s.scans().await["error"], Value::Null, "nobody tries");
}

#[tokio::test]
async fn a_second_check_during_a_scan_gets_a_scan_of_its_own() {
    let (s, _) = setup().await;
    s.waits(OK_COMPUTER).await;
    s.navidrome.state().scans.takes = 3;
    s.check_now().await;
    s.m.env.drain().await;
    assert_eq!(s.scans().await["stage"], "running");
    let check = s.check_now().await;
    assert!(check["scanAt"].is_string(), "{check}");
    s.follow().await;
    assert_eq!(s.scans().await["stage"], "wanted");
    s.later(6).await;
    s.tick().await;
    assert_eq!(s.started(), 2);
    assert_eq!(s.scans().await["stage"], "idle");
}

/// A scan of the server's own may take hours.
#[tokio::test]
async fn check_now_reads_at_once_while_the_server_scans_by_itself() {
    let (s, _) = setup().await;
    s.waits(OK_COMPUTER).await;
    s.navidrome
        .state()
        .scan(OK_COMPUTER, "Album", Some(OK_COMPUTER), 14);
    s.navidrome.state().scans.takes = 100;
    s.navidrome
        .state()
        .begin_scan(Utc::now() - TimeDelta::minutes(30));
    s.check_now().await;
    s.m.env.drain().await;
    assert_eq!(s.started(), 0);
    assert_eq!(s.journey(&s.noah).await["state"], "available");
}

/// The admin picks other libraries while a run reads the ones before.
#[tokio::test]
async fn what_a_run_proved_of_other_libraries_is_not_kept() {
    let (s, key) = setup().await;
    s.delivered(&key, OK_COMPUTER, "OK Computer", 14, TWO_MINUTES)
        .await;
    s.navidrome.state().scans.files.clear();
    s.tick().await;
    let db = &s.m.env.app.state.db;
    let before = db.server_scans(Utc::now()).await.unwrap().remove(0);
    assert!(before.progress.covered_at.is_some());
    let role = s.music().await["consumers"][0]["id"].clone();
    let path = format!("/api/v1/categories/music/roles/{role}/libraries");
    let res = s.admin(put(&path, json!({ "libraryIds": ["1"] }))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    db.store_scan_progress(s.navidrome_id, &before.progress, None)
        .await
        .unwrap();
    let after = db.server_scans(Utc::now()).await.unwrap().remove(0);
    assert_eq!(after.progress.covered_at, None);
    assert_eq!(s.entry("OK Computer").await["notRecognised"], false);
}

#[tokio::test]
async fn members_have_no_say_in_scans() {
    let (s, _) = setup().await;
    let of = |path: &str| format!("/api/v1/services/{}/{path}", s.navidrome_id);
    let requests = [
        put(&of("library-scans"), json!({ "on": false })),
        post(&of("library-check"), json!({})),
    ];
    for req in requests {
        let res = s.as_member(&s.noah, req).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);
    }
    assert_eq!(s.scans().await["on"], true);
}

/// The one that was not scanned may have the album.
#[tokio::test]
async fn an_album_is_unrecognised_only_once_every_server_has_scanned() {
    let (s, key) = setup().await;
    let (second, _server) = matching::second_server(&s).await;
    second.state().scans.refusal = Some(50);
    s.delivered(&key, OK_COMPUTER, "OK Computer", 14, TWO_MINUTES)
        .await;
    s.navidrome.state().scans.files.clear();
    s.tick().await;
    assert_eq!((s.started(), second.state().scans.started), (1, 0));
    assert_eq!(s.entry("OK Computer").await["notRecognised"], false);

    second.state().scans.refusal = None;
    s.later(6).await;
    s.tick().await;
    assert_eq!((s.started(), second.state().scans.started), (1, 1));
    assert_eq!(s.entry("OK Computer").await["notRecognised"], true);
}

/// The server showed the album before Starr had asked for a scan.
#[tokio::test]
async fn an_album_that_is_there_already_still_gets_its_scan() {
    let (s, key) = setup().await;
    s.waits(OK_COMPUTER).await;
    let id = s.order("OK Computer").await;
    s.reported(&key, id, json!({ "status": "delivered" }), "open")
        .await;
    s.scan(&[(OK_COMPUTER, 40)]).await;
    assert_eq!(s.journey(&s.noah).await["state"], "available");
    assert!(!s.scan_is_due().await, "more albums may follow");
    s.date_back("acquisition_had", "brought_at", TWO_MINUTES)
        .await;
    s.tick().await;
    assert_eq!(s.started(), 1);
    s.later(60).await;
    assert!(!s.scan_is_due().await);
}
