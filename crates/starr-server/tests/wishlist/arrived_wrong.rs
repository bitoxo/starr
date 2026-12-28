//! An admin hears that the album is another one only when it is there. The
//! request is open again, and the wrong files, which the music server still
//! shows, do not end it a second time.

use super::interface::as_service;
use super::rotation::{Program, wanted};
use super::*;
use chrono::{TimeDelta, Utc};

/// Tracks, as many as any edition has.
const ALL: u32 = 40;
/// No order.
const NONE: [i64; 0] = [];
const TOLD: &str = "request_available";

impl Setup {
    /// The app's clock stands still, the worker's does not.
    pub fn catch_up(&self) {
        let clock = &self.m.env.app.clock;
        clock.advance(Utc::now() - clock.now());
    }

    pub async fn is_wrong(&self, order: i64) {
        self.catch_up();
        let res = self.wrong_album(order).await;
        assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    }

    async fn delivers(&self, program: &Program, order: i64) {
        self.catch_up();
        self.says(program, order, "delivered").await;
    }

    /// The server scans other files in the album's place, and Starr reads it.
    async fn replaced(&self) {
        self.navidrome.state().replace(OK_COMPUTER);
        self.scan(&[]).await;
    }

    async fn again(&self, program: &Program) -> Value {
        let page = self.wanted(&program.key, None).await;
        page["orders"][0]["again"]["reason"].clone()
    }
}

/// [`wanted`], with 12 tracks as [`matching::CLEAR`].
async fn waiting() -> Setup {
    let (s, _) = wanted().await;
    s.counted().await;
    s
}

#[tokio::test]
async fn an_album_recognised_by_its_ids_is_wanted_again() {
    let (s, order) = wanted().await;
    s.listed(&s.m.mia, OK_COMPUTER).await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    assert_eq!(s.has(&first).await, [order]);
    s.delivers(&first, order).await;
    s.scan(&[(OK_COMPUTER, ALL)]).await;
    for who in [&s.m.mia, &s.noah] {
        assert_eq!(s.state(who).await, "available");
        assert_eq!(s.told(who, TOLD).await, 1);
    }
    // Nobody has it any more, as after the next look at the services.
    assert_eq!(s.has(&first).await, NONE);

    s.is_wrong(order).await;
    assert_eq!(s.has(&first).await, [order]);
    assert_eq!(s.again(&first).await, "wrong_album");
    assert_eq!(s.has(&second).await, NONE);
    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["state"], "submitted");
    assert_eq!(entry["marked"], Value::Null);

    // The server still shows the wrong files, however often Starr looks,
    // and after "Try again" too.
    s.scan(&[]).await;
    assert_eq!(s.retry(order).await.status, StatusCode::OK);
    s.scan(&[]).await;
    for who in [&s.m.mia, &s.noah] {
        assert_eq!(s.state(who).await, "submitted");
        assert_ne!(s.album_page(who, OK_COMPUTER).await["status"], "available");
    }
    let page = s.wanted(&first.key, None).await;
    assert_eq!(page["orders"][0]["tracksOnServer"], 0, "{page}");

    // Other files, but the server shows them only once it has scanned.
    s.delivers(&first, order).await;
    for _ in 0..2 {
        s.scan(&[]).await;
        assert_eq!(s.state(&s.noah).await, "submitted", "not scanned since");
        assert_ne!(
            s.album_page(&s.noah, OK_COMPUTER).await["status"],
            "available"
        );
    }
    s.replaced().await;
    for who in [&s.m.mia, &s.noah] {
        assert_eq!(s.state(who).await, "available");
        assert_eq!(s.told(who, TOLD).await, 1, "once, not twice");
    }
    let id = s.my_requests(&s.noah).await[0]["id"].as_i64().unwrap();
    let detail = s.admin(get(&format!("/api/v1/admin/requests/{id}"))).await;
    assert!(detail.raw.contains("is the wrong album"), "{}", detail.raw);
    let mine = s.as_member(&s.noah, get("/api/v1/requests")).await;
    assert!(!mine.raw.contains("wrong album"), "{}", mine.raw);
}

/// Files as long as the wrong ones, or the same again: nothing tells them
/// apart. The admin hears of it and has the last word.
#[tokio::test]
async fn files_like_the_wrong_ones_wait_for_the_admin() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    s.scan(&[(OK_COMPUTER, ALL)]).await;
    s.is_wrong(order).await;
    s.delivers(&first, order).await;
    s.scan(&[]).await;
    let notice = "albums_not_recognised";
    assert!(s.inbox(notice).await.is_none());
    s.m.env.app.clock.advance(TimeDelta::minutes(61));
    s.sql("UPDATE service_instance SET library_read_at = '9999-12-31T00:00:00.000Z'")
        .await;
    assert!(s.inbox(notice).await.is_some());
    assert_eq!(s.state(&s.noah).await, "submitted");
    assert_eq!(s.mark("OK Computer").await.status, StatusCode::NO_CONTENT);
    s.scan(&[]).await;
    assert_eq!(s.state(&s.noah).await, "available");
}

/// The server scans fast, and Starr reads it before the word comes that the
/// files are in place. What it showed long before that is no news.
#[tokio::test]
async fn files_seen_just_before_the_word_that_they_are_there_count() {
    let ago = [
        (
            "UPDATE inventory SET files_since =
                 strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-9 minutes')",
            "available",
        ),
        (
            "UPDATE inventory SET files_since =
                 strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-11 minutes')",
            "submitted",
        ),
    ];
    for (seen, state) in ago {
        let (s, order) = wanted().await;
        let first = s.adapter("First").await;
        s.scan(&[(OK_COMPUTER, ALL)]).await;
        s.is_wrong(order).await;
        s.replaced().await;
        assert_eq!(s.state(&s.noah).await, "submitted", "no word yet");
        s.sql("UPDATE acquisition_sorting SET wrong_since = '2026-01-01T00:00:00.000Z'")
            .await;
        s.sql(seen).await;
        s.delivers(&first, order).await;
        s.scan(&[]).await;
        assert_eq!(s.state(&s.noah).await, state, "{seen}");
    }
}

/// The server lost the wrong files and shows them again: still the wrong ones.
#[tokio::test]
async fn the_wrong_files_back_on_the_server_are_still_wrong() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    s.scan(&[(OK_COMPUTER, ALL)]).await;
    s.is_wrong(order).await;
    s.navidrome.state().lose(OK_COMPUTER);
    for _ in 0..2 {
        s.sql("UPDATE inventory SET last_seen = '2026-01-01T00:00:00.000Z'")
            .await;
        s.scan(&[]).await;
    }
    s.delivers(&first, order).await;
    s.scan(&[(OK_COMPUTER, ALL)]).await;
    assert_eq!(s.state(&s.noah).await, "submitted");
    s.replaced().await;
    assert_eq!(s.state(&s.noah).await, "available");
}

#[tokio::test]
async fn the_second_time_the_next_service_gets_it() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    for next in [&first, &second] {
        assert_eq!(s.has(&first).await, [order]);
        s.delivers(&first, order).await;
        s.scan(&[(OK_COMPUTER, ALL)]).await;
        s.replaced().await;
        assert_eq!(s.state(&s.noah).await, "available");
        assert_eq!(s.has(&first).await, NONE);
        s.is_wrong(order).await;
        assert_eq!(s.has(next).await, [order]);
    }
}

/// What came after the wrong album stays counted, whoever loads the rest.
#[tokio::test]
async fn a_part_of_the_right_album_stays() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    s.scan(&[(OK_COMPUTER, ALL)]).await;
    s.is_wrong(order).await;
    assert_eq!(s.has(&first).await, [order]);
    s.delivers(&first, order).await;
    s.scan(&[(OK_COMPUTER, 5)]).await;
    assert_eq!(s.state(&s.noah).await, "partially_available");
    assert_eq!(s.retry(order).await.status, StatusCode::OK);
    s.says(&first, order, "searching").await;
    s.scan(&[]).await;
    assert_eq!(s.state(&s.noah).await, "partially_available");
    let page = s.wanted(&first.key, None).await;
    assert_eq!(page["orders"][0]["tracksOnServer"], 5, "{page}");
}

#[tokio::test]
async fn a_match_by_name_is_taken_back_with_it() {
    let s = waiting().await;
    s.put_on_server(&[matching::CLEAR]);
    s.read(1).await;
    assert_eq!(s.state(&s.noah).await, "available");
    s.is_wrong(s.order("OK Computer").await).await;
    s.read(2).await;
    s.run("acquisitions.sync").await;
    let entry = s.entry("OK Computer").await;
    assert_eq!(
        (&entry["state"], &entry["matched"], &entry["marked"]),
        (&json!("submitted"), &Value::Null, &Value::Null)
    );
}

#[tokio::test]
async fn a_mark_by_hand_is_taken_back_with_it() {
    let s = waiting().await;
    s.mark("OK Computer").await;
    let order = s.order("OK Computer").await;
    s.is_wrong(order).await;
    let entry = s.entry("OK Computer").await;
    assert_eq!(
        (&entry["state"], &entry["marked"]),
        (&json!("submitted"), &Value::Null)
    );
    // What looks like it on the server may be the wrong one: Starr asks.
    s.put_on_server(&[matching::CLEAR]);
    s.read(1).await;
    assert_eq!(s.state(&s.noah).await, "submitted");
    assert_eq!(s.asked().await.len(), 1);

    // The admin's word that it is there after all stands.
    s.scan(&[(OK_COMPUTER, ALL)]).await;
    assert_eq!(s.state(&s.noah).await, "submitted");
    assert_eq!(s.mark("OK Computer").await.status, StatusCode::NO_CONTENT);
    s.scan(&[]).await;
    assert_eq!(s.state(&s.noah).await, "available");
}

/// Files without an ID that look like the album may still be the wrong ones,
/// also once others were delivered.
#[tokio::test]
async fn after_a_wrong_album_starr_asks_about_files_without_an_id() {
    let s = waiting().await;
    s.mark("OK Computer").await;
    let order = s.order("OK Computer").await;
    s.is_wrong(order).await;
    let first = s.adapter("First").await;
    s.delivers(&first, order).await;
    s.put_on_server(&[matching::CLEAR]);
    s.read(1).await;
    assert_eq!(s.state(&s.noah).await, "submitted");
    assert_eq!(s.asked().await.len(), 1);
}

/// Also for whoever asks for it next: the wrong files are still there.
#[tokio::test]
async fn starr_still_asks_about_them_when_it_is_requested_again() {
    let s = waiting().await;
    s.mark("OK Computer").await;
    s.is_wrong(s.order("OK Computer").await).await;
    let id = s.my_requests(&s.noah).await[0]["id"].clone();
    let body = json!({ "requests": [{ "id": id, "memberId": s.noah.id }], "reason": "no" });
    let res = s.admin(post("/api/v1/admin/requests/revoke", body)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    s.catch_up();
    s.listed(&s.m.mia, OK_COMPUTER).await;
    s.put_on_server(&[matching::CLEAR]);
    s.read(1).await;
    assert_eq!(s.state(&s.m.mia).await, "submitted");
    assert_eq!(s.asked().await.len(), 1);
}

#[tokio::test]
async fn the_sorter_asks_about_the_wrong_files_whoever_brought_them() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let sorter = s.sorter().await;
    let sorts = async || {
        for status in ["sorting", "sorted"] {
            s.catch_up();
            s.says(&sorter, order, status).await;
        }
        s.replaced().await;
    };
    s.navidrome
        .state()
        .scan(OK_COMPUTER, "Album", Some(OK_COMPUTER), ALL);
    assert_eq!(s.has(&first).await, [order]);
    s.delivers(&first, order).await;
    sorts().await;
    assert_eq!(s.state(&s.noah).await, "available");
    s.is_wrong(order).await;
    assert_eq!(s.again(&first).await, "wrong_album");

    // Now the admin brings files, and those are wrong too.
    s.catch_up();
    let path = format!("{}/{order}/status", interface::WANTED);
    let own = post(&path, json!({ "status": "sorting" }));
    let res = s.send(as_service(own, &sorter.key)).await;
    assert_eq!(res.body["order"], "open", "{}", res.raw);
    s.scan(&[]).await;
    assert_eq!(s.state(&s.noah).await, "submitted", "not sorted yet");
    sorts().await;
    assert_eq!(s.state(&s.noah).await, "available");
    assert_eq!(s.has(&first).await, NONE);
    s.is_wrong(order).await;
    assert_eq!(s.has(&first).await, [order]);
    assert_eq!(s.again(&first).await, Value::Null, "not its mistake");

    // Whoever is to blame, the sorter does not take what is there for right.
    s.delivers(&first, order).await;
    assert_eq!(s.again(&sorter).await, "wrong_album");
    sorts().await;
    assert_eq!(s.state(&s.noah).await, "available");
}

#[tokio::test]
async fn only_an_album_of_the_wishlist_that_somebody_wants() {
    let (s, order) = wanted().await;
    s.scan(&[(OK_COMPUTER, ALL)]).await;
    s.sql("UPDATE request_item SET decision = 'cancelled', ended_at = decided_at")
        .await;
    assert_eq!(s.wrong_album(order).await.code(), "acquisitions.not_found");
    s.sql("UPDATE request_item SET decision = 'approved', ended_at = NULL")
        .await;
    s.sql("UPDATE service_instance SET adapter_type = 'lidarr' WHERE adapter_type = 'wishlist'")
        .await;
    assert_eq!(s.wrong_album(order).await.code(), "acquisitions.not_found");
}
