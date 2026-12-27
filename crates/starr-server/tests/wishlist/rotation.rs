//! Several services: one has an album at a time, in the admin's order, and
//! what they delivered goes through the sorter if there is one.

use super::interface::{SERVICES, WANTED, as_service, ids};
use super::*;
use chrono::TimeDelta;
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, ResponseTemplate};

/// No order.
const NONE: [i64; 0] = [];

/// A service with its key.
struct Program {
    id: i64,
    key: String,
}

impl Setup {
    async fn adapter(&self, name: &str) -> Program {
        let (id, key) = self.new_service(name, "adapter").await;
        Program { id, key }
    }

    async fn sorter(&self) -> Program {
        let (id, key) = self.new_service("Sorter", "sorter").await;
        Program { id, key }
    }

    async fn has(&self, program: &Program) -> Vec<i64> {
        ids(&self.wanted(&program.key, None).await)
    }

    async fn says(&self, program: &Program, order: i64, status: &str) {
        let body = json!({ "status": status });
        self.reported(&program.key, order, body, "open").await;
    }

    /// Not its order (any more).
    async fn too_late(&self, program: &Program, order: i64) {
        let body = json!({ "status": "downloading" });
        self.reported(&program.key, order, body, "withdrawn").await;
    }

    fn pass(&self, time: TimeDelta) {
        self.m.env.app.clock.advance(time);
    }

    async fn whereabouts(&self, title: &str) -> Value {
        self.entry(title).await["whereabouts"].clone()
    }

    async fn at(&self, station: &str, service: Option<&str>, next_step: Option<&str>) {
        let at = self.whereabouts("OK Computer").await;
        assert_eq!(
            (&at["station"], &at["service"], &at["nextStep"]),
            (&json!(station), &json!(service), &json!(next_step)),
            "{at}"
        );
    }

    async fn retry(&self, order: i64) -> TestResponse {
        let path = format!("/api/v1/admin/acquisitions/{order}/retry");
        self.admin(post(&path, json!({}))).await
    }

    async fn wrong_album(&self, order: i64) -> TestResponse {
        let path = format!("/api/v1/admin/acquisitions/{order}/wrong-album");
        self.admin(post(&path, json!({}))).await
    }
}

fn day() -> TimeDelta {
    TimeDelta::hours(24) + TimeDelta::minutes(1)
}

/// OK Computer is wanted by Noah; its order.
async fn wanted() -> (Setup, i64) {
    let s = interface::setup().await;
    s.waits(OK_COMPUTER).await;
    let order = s.order("OK Computer").await;
    (s, order)
}

#[tokio::test]
async fn an_album_goes_from_one_service_to_the_next_and_then_rests() {
    let (s, order) = wanted().await;
    s.at("wanted", None, Some("bring_files")).await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    // Two at once: one of them has it.
    let (a, b) = tokio::join!(s.has(&first), s.has(&second));
    assert_eq!((a, b), (vec![order], NONE.to_vec()));
    s.at("wanted", Some("First"), None).await;
    s.too_late(&second, order).await;

    s.says(&first, order, "searching").await;
    s.at("fetching", Some("First"), None).await;
    s.says(&first, order, "not_found").await;
    s.at("wanted", Some("Second"), None).await;
    s.too_late(&first, order).await;
    assert_eq!(s.has(&first).await, NONE);
    assert_eq!(s.has(&second).await, [order]);
    s.says(&second, order, "unavailable").await;

    // One of them looked: not found, and searched again on the days on
    // which any album is.
    s.at("not_found", None, Some("bring_files")).await;
    let at = s.whereabouts("OK Computer").await;
    let next_try = at["nextTryAt"]
        .as_str()
        .unwrap()
        .parse::<chrono::DateTime<chrono::Utc>>()
        .unwrap();
    let days = (next_try - s.m.env.app.clock.now()).num_days();
    // On the list for nine days: fourteen after it came on.
    assert_eq!(days, 5, "{at}");
    assert_eq!(
        (s.has(&first).await, s.has(&second).await),
        (vec![], vec![])
    );
    s.pass(TimeDelta::days(5) + TimeDelta::minutes(1));
    assert_eq!(s.has(&first).await, [order]);
    for program in [&first, &second] {
        s.says(program, order, "unavailable").await;
    }
    s.at("unavailable", None, Some("bring_files")).await;
    assert_eq!(s.journey(&s.noah).await["state"], "submitted");
}

#[tokio::test]
async fn silence_passes_an_album_on_and_news_keeps_it() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    // Never fetched by the first, which is switched off.
    assert_eq!(s.has(&second).await, NONE);
    s.pass(TimeDelta::hours(23));
    assert_eq!(s.has(&second).await, NONE);
    s.pass(TimeDelta::hours(2));
    assert_eq!(s.has(&second).await, [order]);
    s.too_late(&first, order).await;

    // News within a day keeps it, however long it takes.
    for _ in 0..3 {
        s.pass(TimeDelta::hours(23));
        s.says(&second, order, "downloading").await;
    }
    // Then silence: nobody found anything out, so the first has it again.
    s.pass(day());
    s.too_late(&second, order).await;
    assert_eq!(s.has(&first).await, [order]);

    // Delivered, it stays: only the music server or an admin says more.
    s.says(&first, order, "delivered").await;
    s.pass(TimeDelta::days(3));
    assert_eq!(
        (s.has(&first).await, s.has(&second).await),
        (vec![], vec![])
    );
    s.at("waiting_for_server", Some("First"), None).await;
    s.says(&first, order, "delivered").await;
}

#[tokio::test]
async fn the_sync_passes_on_what_a_switched_off_service_has() {
    let (s, order) = wanted().await;
    s.adapter("First").await;
    let second = s.adapter("Second").await;
    s.date_back("acquisition_offer", "offered_at", day()).await;
    s.run("acquisitions.sync").await;
    let holder = s.count("SELECT service_id FROM acquisition_offer").await;
    assert_eq!(holder, second.id);
    assert_eq!(s.has(&second).await, [order]);
}

#[tokio::test]
async fn an_admin_changes_the_services_while_they_work() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;

    // Paused: what it has not begun goes on, what it has begun it finishes.
    s.change(first.id, json!({ "paused": true })).await;
    assert_eq!(s.has(&second).await, [order]);
    s.says(&second, order, "downloading").await;
    s.change(second.id, json!({ "paused": true })).await;
    assert_eq!(s.has(&second).await, [order]);
    s.says(&second, order, "not_found").await;
    // Nobody is left who takes it.
    s.at("wanted", None, Some("bring_files")).await;
    s.change(second.id, json!({ "paused": false })).await;
    // The second had it, and now everybody who takes albums has.
    s.at("not_found", None, Some("bring_files")).await;
    s.change(first.id, json!({ "paused": false })).await;
    assert_eq!(s.has(&first).await, [order]);

    // Another order takes nothing away.
    s.says(&first, order, "searching").await;
    let ids = json!({ "ids": [second.id, first.id] });
    let res = s.admin(put(&format!("{SERVICES}/order"), ids)).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    assert_eq!(s.has(&first).await, [order]);

    // Removed while loading: the next one, and here there is one that was
    // added since.
    let third = s.adapter("Third").await;
    let path = format!("{SERVICES}/{}", first.id);
    assert_eq!(s.admin(delete(&path)).await.status, StatusCode::NO_CONTENT);
    let late = post(
        &format!("{WANTED}/{order}/status"),
        json!({ "status": "delivered" }),
    );
    let res = s.send(as_service(late, &first.key)).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    assert_eq!(s.has(&third).await, [order]);

    // An added one gets at once what rests.
    s.says(&third, order, "not_found").await;
    let fourth = s.adapter("Fourth").await;
    assert_eq!(s.has(&fourth).await, [order]);
    // A removed one that delivered leaves the files behind.
    s.says(&fourth, order, "delivered").await;
    let path = format!("{SERVICES}/{}", fourth.id);
    assert_eq!(s.admin(delete(&path)).await.status, StatusCode::NO_CONTENT);
    s.at("waiting_for_server", None, None).await;
}

#[tokio::test]
async fn an_album_is_offered_from_its_date_on() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let later = (chrono::Utc::now() + TimeDelta::days(3)).date_naive();
    sqlx::query(
        "UPDATE catalog_item SET metadata = json_set(metadata, '$.releaseDate', ?)
         WHERE title = 'OK Computer'",
    )
    .bind(later.to_string())
    .execute(s.m.env.app.state.db.pool())
    .await
    .unwrap();
    s.sql("DELETE FROM acquisition_offer").await;
    assert_eq!(s.has(&first).await, NONE);
    s.at("not_out_yet", None, None).await;
    s.pass(TimeDelta::days(3));
    assert_eq!(s.has(&first).await, [order]);

    s.sql("UPDATE catalog_item SET metadata = json_remove(metadata, '$.releaseDate')")
        .await;
    s.sql("DELETE FROM acquisition_offer").await;
    assert_eq!(s.has(&first).await, [order], "no date, no waiting");
}

#[tokio::test]
async fn a_part_of_an_album_goes_to_the_next_service_a_day_later() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    s.has(&first).await;
    s.says(&first, order, "delivered").await;
    s.scan(&[(OK_COMPUTER, 5)]).await;
    s.at("partly_there", Some("First"), Some("bring_the_rest"))
        .await;
    assert_eq!(s.has(&second).await, NONE);
    s.pass(day());
    let page = s.wanted(&second.key, None).await;
    assert_eq!(ids(&page), [order]);
    assert_eq!(page["orders"][0]["tracksOnServer"], 5);
    s.says(&second, order, "not_found").await;
    s.at("partly_there", None, Some("bring_the_rest")).await;
}

#[tokio::test]
async fn an_admin_starts_an_album_over() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    for program in [&first, &second] {
        s.has(program).await;
        s.says(program, order, "not_found").await;
    }
    let res = s.retry(order).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(s.has(&first).await, [order]);
    // Also while the second loads.
    s.says(&first, order, "not_found").await;
    s.says(&second, order, "downloading").await;
    assert_eq!(s.retry(order).await.status, StatusCode::OK);
    s.too_late(&second, order).await;
    assert_eq!(s.has(&first).await, [order]);

    assert_eq!(s.retry(4711).await.code(), "acquisitions.not_found");
    s.scan(&[(OK_COMPUTER, 40)]).await;
    assert_eq!(s.retry(order).await.code(), "acquisitions.not_failed");
}

#[tokio::test]
async fn a_wrong_album_goes_back_once_and_then_on() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    s.has(&first).await;
    let res = s.wrong_album(order).await;
    assert_eq!(res.code(), "acquisitions.nothing_delivered");
    s.says(&first, order, "delivered").await;
    assert_eq!(s.wrong_album(order).await.status, StatusCode::NO_CONTENT);
    let page = s.wanted(&first.key, None).await;
    assert_eq!(
        (&page["orders"][0]["id"], &page["orders"][0]["again"]),
        (
            &json!(order),
            &json!({ "reason": "wrong_album", "message": null })
        )
    );
    s.at("wanted", Some("First"), None).await;
    assert_eq!(s.entry("OK Computer").await["deliveredAt"], Value::Null);

    s.says(&first, order, "delivered").await;
    assert_eq!(s.wrong_album(order).await.status, StatusCode::NO_CONTENT);
    let page = s.wanted(&second.key, None).await;
    assert_eq!(ids(&page), [order]);
    assert_eq!(page["orders"][0]["again"], Value::Null, "not its mistake");
    assert_eq!(s.wrong_album(4711).await.code(), "acquisitions.not_found");
}

#[tokio::test]
async fn a_sorter_gets_what_was_delivered_and_nothing_else() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let sorter = s.sorter().await;
    let start = s.wanted(&sorter.key, None).await;
    assert_eq!(ids(&start), NONE);
    let body = json!({ "status": "sorting" });
    s.reported(&sorter.key, order, body, "withdrawn").await;

    s.has(&first).await;
    s.says(&first, order, "delivered").await;
    s.at("sorting", Some("Sorter"), None).await;
    // It said so, and then it is not its business any more.
    let again = json!({ "status": "delivered" });
    s.reported(&first.key, order, again, "withdrawn").await;
    let page = s.wanted(&sorter.key, start["next"].as_str()).await;
    assert_eq!(ids(&page), [order]);
    assert_eq!(page["orders"][0]["status"], "delivered");
    assert_eq!(s.entry("OK Computer").await["deliveredAt"], Value::Null);
    // However long it takes.
    s.pass(TimeDelta::days(3));
    assert_eq!(s.has(&sorter).await, [order]);

    let unclear = json!({ "status": "unclear", "message": "two editions fit" });
    let res = s.report(&sorter.key, order, unclear.clone()).await;
    assert_eq!(res.code(), "acquisition.code_invalid");
    let mut unclear = unclear;
    unclear["code"] = json!("several_editions");
    s.reported(&sorter.key, order, unclear, "open").await;
    s.at("unclear", Some("Sorter"), Some("choose")).await;
    let report = s.entry("OK Computer").await["report"].clone();
    assert_eq!(
        (&report["code"], &report["message"]),
        (&json!("several_editions"), &json!("two editions fit"))
    );

    s.says(&sorter, order, "sorted").await;
    s.at("waiting_for_server", Some("Sorter"), None).await;
    assert_eq!(s.has(&sorter).await, NONE);
    assert!(s.entry("OK Computer").await["deliveredAt"].is_string());
    // Still nothing but the music server ends it.
    assert_eq!(s.journey(&s.noah).await["state"], "submitted");
    s.scan(&[(OK_COMPUTER, 40)]).await;
    assert_eq!(s.journey(&s.noah).await["state"], "available");
}

#[tokio::test]
async fn a_sorter_sends_files_back() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    let sorter = s.sorter().await;
    let back = |code: &str| json!({ "status": "returned", "code": code, "message": "2 missing" });
    s.has(&first).await;
    s.says(&first, order, "delivered").await;
    let res = s.report(&sorter.key, order, back("ugly")).await;
    assert_eq!(res.code(), "acquisition.code_invalid");
    s.reported(&sorter.key, order, back("incomplete"), "open")
        .await;
    let page = s.wanted(&first.key, None).await;
    assert_eq!(
        page["orders"][0]["again"],
        json!({ "reason": "incomplete", "message": "2 missing" })
    );
    let late = json!({ "status": "sorting" });
    s.reported(&sorter.key, order, late, "withdrawn").await;
    s.says(&first, order, "delivered").await;
    s.reported(&sorter.key, order, back("incomplete"), "open")
        .await;
    assert_eq!(s.has(&second).await, [order]);
}

#[tokio::test]
async fn a_sorter_comes_and_goes() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    s.has(&first).await;
    s.says(&first, order, "delivered").await;
    let sorter = s.sorter().await;
    assert_eq!(s.has(&sorter).await, [order]);
    s.change(sorter.id, json!({ "paused": true })).await;
    assert_eq!(s.has(&sorter).await, NONE, "not begun");
    s.at("sorting", Some("Sorter"), None).await;
    let path = format!("{SERVICES}/{}", sorter.id);
    assert_eq!(s.admin(delete(&path)).await.status, StatusCode::NO_CONTENT);
    s.at("waiting_for_server", Some("First"), None).await;
}

#[tokio::test]
async fn the_rest_of_an_album_goes_through_the_sorter_too() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let sorter = s.sorter().await;
    s.scan(&[(OK_COMPUTER, 5)]).await;
    assert_eq!(s.has(&first).await, [order]);
    s.says(&first, order, "delivered").await;
    assert_eq!(s.has(&sorter).await, [order]);
}

#[tokio::test]
async fn a_part_waits_for_the_sorter_and_then_goes_on() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    let sorter = s.sorter().await;
    s.scan(&[(OK_COMPUTER, 5)]).await;
    s.says(&first, order, "delivered").await;
    s.pass(day());
    assert_eq!(s.has(&second).await, NONE);
    assert_eq!(s.has(&sorter).await, [order], "however long it takes");
    s.says(&sorter, order, "sorted").await;
    s.pass(day());
    assert_eq!(s.has(&second).await, [order], "still a part");
}

#[tokio::test]
async fn saying_wrong_album_twice_changes_nothing_more() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    s.scan(&[(OK_COMPUTER, 5)]).await;
    s.says(&first, order, "delivered").await;
    s.pass(day());
    assert_eq!(s.has(&second).await, [order]);
    assert_eq!(s.wrong_album(order).await.status, StatusCode::NO_CONTENT);
    assert_eq!(s.has(&first).await, [order]);
    let again = s.wrong_album(order).await;
    assert_eq!(again.code(), "acquisitions.nothing_delivered");
    assert_eq!(s.has(&first).await, [order]);
}

#[tokio::test]
async fn a_wrong_part_takes_nothing_from_who_loads_the_rest() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    s.scan(&[(OK_COMPUTER, 5)]).await;
    s.says(&first, order, "delivered").await;
    s.pass(day());
    s.says(&second, order, "downloading").await;
    assert_eq!(s.wrong_album(order).await.status, StatusCode::NO_CONTENT);
    s.says(&second, order, "downloading").await;
    s.change(first.id, json!({ "paused": true })).await;
    assert_eq!(s.wrong_album(order).await.status, StatusCode::NO_CONTENT);
    s.says(&second, order, "downloading").await;
    s.change(first.id, json!({ "paused": false })).await;
    s.says(&second, order, "not_found").await;
    s.retry(order).await;
    assert_eq!(s.has(&first).await, [order]);
}

#[tokio::test]
async fn a_pause_does_not_make_an_album_rest_longer() {
    let (s, order) = wanted().await;
    let only = s.adapter("Only").await;
    s.says(&only, order, "not_found").await;
    s.pass(TimeDelta::days(4));
    s.change(only.id, json!({ "paused": true })).await;
    s.at("wanted", None, Some("bring_files")).await;
    s.change(only.id, json!({ "paused": false })).await;
    assert_eq!(s.has(&only).await, NONE, "its day has not come");
    s.change(only.id, json!({ "paused": true })).await;
    s.pass(TimeDelta::days(3));
    s.change(only.id, json!({ "paused": false })).await;
    assert_eq!(s.has(&only).await, [order]);
}

#[tokio::test]
async fn a_resumed_sorter_misses_nothing() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let sorter = s.sorter().await;
    s.waits(MOON_SHAPED_POOL).await;
    let begun = s.order("A Moon Shaped Pool").await;
    s.says(&first, order, "delivered").await;
    s.says(&first, begun, "delivered").await;
    s.says(&sorter, begun, "sorting").await;
    s.change(sorter.id, json!({ "paused": true })).await;
    let page = s.wanted(&sorter.key, None).await;
    assert_eq!(ids(&page), [begun]);
    s.change(sorter.id, json!({ "paused": false })).await;
    let page = s.wanted(&sorter.key, page["next"].as_str()).await;
    assert_eq!(ids(&page), [order]);
}

#[tokio::test]
async fn a_removed_sorter_leaves_what_it_sorted() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let sorter = s.sorter().await;
    s.waits(MOON_SHAPED_POOL).await;
    let begun = s.order("A Moon Shaped Pool").await;
    s.says(&first, order, "delivered").await;
    s.says(&first, begun, "delivered").await;
    s.says(&sorter, order, "sorted").await;
    s.says(&sorter, begun, "sorting").await;
    let path = format!("{SERVICES}/{}", sorter.id);
    assert_eq!(s.admin(delete(&path)).await.status, StatusCode::NO_CONTENT);
    s.at("waiting_for_server", None, None).await;
    assert_eq!(s.has(&first).await, NONE);
    let (_, key) = s.new_service("Another sorter", "sorter").await;
    assert_eq!(ids(&s.wanted(&key, None).await), [begun]);
    s.pass(TimeDelta::days(3));
    let check = Some("check_server");
    s.at("waiting_for_server", None, check).await;
}

#[tokio::test]
async fn files_sent_back_to_a_paused_service_go_to_the_next() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    let sorter = s.sorter().await;
    s.says(&first, order, "delivered").await;
    s.change(first.id, json!({ "paused": true })).await;
    let back = json!({ "status": "returned", "code": "incomplete" });
    s.reported(&sorter.key, order, back, "open").await;
    assert_eq!(s.has(&second).await, [order]);
}

#[tokio::test]
async fn a_service_can_need_the_admin_while_nothing_is_wanted() {
    let s = interface::setup().await;
    let first = s.adapter("First").await;
    let hello = json!({ "state": "attention", "message": "login expired" });
    let req = post("/api/v1/acquisition/hello", hello);
    let res = s.send(as_service(req, &first.key)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let inbox = s.admin(get("/api/v1/admin/attention")).await;
    assert!(inbox.raw.contains("login expired"), "{}", inbox.raw);
}

#[tokio::test]
async fn a_restored_backup_gives_everything_out_again() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let next = s.wanted(&first.key, None).await["next"].clone();
    s.says(&first, order, "downloading").await;
    // As it was before anybody had anything.
    s.sql("DELETE FROM acquisition_offer").await;
    s.sql("DELETE FROM sqlite_sequence WHERE name = 'acquisition_offer'")
        .await;
    s.listed(&s.noah, MOON_SHAPED_POOL).await;
    let page = s.wanted(&first.key, Some("7")).await;
    assert_eq!(ids(&page).len(), 2, "from {next}");
    s.says(&first, order, "delivered").await;
}

#[tokio::test]
async fn each_key_has_limits_of_its_own() {
    let s = interface::setup().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    for _ in 0..120 {
        s.has(&first).await;
    }
    let res = s.send(as_service(get(WANTED), &first.key)).await;
    assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS);
    s.has(&second).await;
}

#[tokio::test]
async fn every_service_has_an_inbox_item_of_its_own() {
    let (s, order) = wanted().await;
    s.waits(MOON_SHAPED_POOL).await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    s.has(&first).await;
    let hello = json!({ "state": "attention", "message": "login expired" });
    let req = post("/api/v1/acquisition/hello", hello);
    assert_eq!(
        s.send(as_service(req, &second.key)).await.status,
        StatusCode::OK
    );
    let items = async || {
        let res = s.admin(get("/api/v1/admin/attention")).await;
        let items = res.body["items"].as_array().unwrap().clone();
        items
            .into_iter()
            .filter(|i| i["ownService"].is_string())
            .map(|i| json!([i["kind"], i["ownService"], i["count"], i["message"]]))
            .collect::<Vec<_>>()
    };
    let second_needs = json!(["own_service_failed", "Second", null, "login expired"]);
    assert_eq!(items().await, std::slice::from_ref(&second_needs));
    let failed = json!({ "status": "failed", "message": "disk full" });
    s.reported(&first.key, order, failed, "open").await;
    let first_failed = json!(["own_service_failed", "First", 1, "disk full"]);
    assert_eq!(items().await, [first_failed, second_needs]);

    // Silent, each on its own; a paused one is meant to be.
    s.pass(day());
    let silent = |name| json!(["own_service_silent", name, 2, null]);
    assert_eq!(items().await, [silent("First"), silent("Second")]);
    s.change(second.id, json!({ "paused": true })).await;
    assert_eq!(items().await, [silent("First")]);
}

#[tokio::test]
async fn a_request_row_says_where_its_album_is() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let res = s.request(&s.m.mia, &[MOON_SHAPED_POOL]).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let rows = async || {
        let list = s.admin(get("/api/v1/admin/requests")).await.body;
        let mut rows: Vec<Value> = list
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|r| r["items"].as_array().unwrap())
            .map(|i| i["whereabouts"].clone())
            .collect();
        rows.sort_by_key(|w| w["station"].to_string());
        rows
    };
    let waiting = json!({ "station": "waiting_for_approval", "service": null,
                          "nextStep": "approve", "nextTryAt": null });
    let with_first = json!({ "station": "wanted", "service": "First",
                             "nextStep": null, "nextTryAt": null });
    assert_eq!(rows().await, [waiting.clone(), with_first]);
    s.has(&first).await;
    s.says(&first, order, "delivered").await;
    s.scan(&[(OK_COMPUTER, 40)]).await;
    let there = json!({ "station": "there", "service": null,
                        "nextStep": null, "nextTryAt": null });
    assert_eq!(rows().await, [there, waiting]);
    // Members read nothing of it.
    let mine = s.as_member(&s.noah, get("/api/v1/requests")).await;
    assert!(!mine.raw.contains("whereabouts") && !mine.raw.contains("First"));
}

#[tokio::test]
async fn the_wished_quality_reaches_every_service() {
    let (s, _) = wanted().await;
    let first = s.adapter("First").await;
    let path = format!("{SERVICES}/quality");
    assert_eq!(s.admin(get(&path)).await.body, json!({ "quality": "best" }));
    let res = s.admin(put(&path, json!({ "quality": "lossless" }))).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let page = s.wanted(&first.key, None).await;
    assert_eq!(page["orders"][0]["quality"], "lossless");
}

#[tokio::test]
async fn the_holder_reads_the_editions_of_an_album() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    let credit = json!([{ "name": "Radiohead", "joinphrase": "",
                          "artist": { "id": RADIOHEAD, "name": "Radiohead" } }]);
    let release = |id: u32, status: &str, tracks: u32| {
        let tracks: Vec<Value> = (1..=tracks)
            .map(|n| {
                json!({ "id": format!("00000000-0000-4000-8000-{n:012}"), "position": n,
                        "title": format!("Track {n}"), "length": 200_000,
                        "artist-credit": credit,
                        "recording": { "id": format!("00000000-0000-4000-9000-{n:012}") } })
            })
            .collect();
        json!({ "id": format!("00000000-0000-4000-a000-{id:012}"), "title": "OK Computer",
                "status": status, "date": "1997-06-16", "country": "GB",
                "barcode": "724385522925",
                "release-group": { "id": OK_COMPUTER, "artist-credit": credit },
                "media": [{ "position": 1, "format": "CD", "tracks": tracks }] })
    };
    Mock::given(path("/ws/2/release"))
        .and(query_param("release-group", OK_COMPUTER))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "release-count": 2, "release-offset": 0,
            "releases": [release(1, "Bootleg", 40), release(2, "Official", 40)],
        })))
        .expect(1)
        .with_priority(1)
        .mount(&s.m.mb)
        .await;
    let path = format!("{WANTED}/{order}");
    let ask = |program: &Program| s.send(as_service(get(&path), &program.key));
    s.has(&first).await;
    let res = ask(&first).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["order"]["id"], order);
    assert_eq!(res.body["editionsComplete"], true);
    assert_eq!(res.body["artists"][0]["id"], RADIOHEAD);
    let best = &res.body["editions"][0];
    assert_eq!(
        (&best["status"], &best["tracks"], &best["barcode"]),
        (&json!("Official"), &json!(40), &json!("724385522925"))
    );
    assert_eq!(
        best["media"][0]["tracks"][0],
        json!({ "id": "00000000-0000-4000-8000-000000000001",
                "recording": "00000000-0000-4000-9000-000000000001",
                "position": 1, "title": "Track 1", "lengthMs": 200_000, "artists": [] })
    );

    // Whoever does not have it learns nothing, and reads are limited, also
    // from the cache.
    assert_eq!(ask(&second).await.code(), "acquisition.order_not_found");
    for _ in 0..9 {
        assert_eq!(ask(&first).await.status, StatusCode::OK);
    }
    let res = ask(&first).await;
    assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(res.code(), "acquisition.too_many_requests");
}
