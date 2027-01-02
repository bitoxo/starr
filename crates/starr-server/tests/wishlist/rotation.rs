//! Several services: one has an album at a time, in the admin's order, and
//! what they delivered goes through the sorter if there is one.

use super::interface::{SERVICES, WANTED, as_service, ids};
use super::*;
use chrono::TimeDelta;
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, ResponseTemplate};

/// No order.
const NONE: [i64; 0] = [];
const NO_ITEMS: [Value; 0] = [];
const OPEN: &str = "/api/v1/acquisition/open";

/// A service with its key.
pub struct Program {
    pub id: i64,
    pub key: String,
}

impl Setup {
    pub async fn adapter(&self, name: &str) -> Program {
        let (id, key) = self.new_service(name, "adapter").await;
        Program { id, key }
    }

    pub async fn sorter(&self) -> Program {
        let (id, key) = self.new_service("Sorter", "sorter").await;
        Program { id, key }
    }

    pub async fn has(&self, program: &Program) -> Vec<i64> {
        ids(&self.wanted(&program.key, None).await)
    }

    pub async fn says(&self, program: &Program, order: i64, status: &str) {
        let body = json!({ "status": status });
        self.reported(&program.key, order, body, "open").await;
    }

    /// What the only title waits for an admin for, in the view that has it.
    pub async fn view(&self) -> (&'static str, Value) {
        let path = "/api/v1/admin/requests/titles";
        let res = self.admin(common::post(path, json!({}))).await;
        let has = |view: &&str| res.body["counts"][view] == 1;
        let views = ["needsYou", "onTheWay", "there"];
        let item = &res.body["titles"][0]["requests"][0]["request"]["items"][0];
        let view = views.into_iter().find(has).unwrap_or("none");
        (view, item["needs"].clone())
    }

    /// Not its order (any more).
    async fn too_late(&self, program: &Program, order: i64) {
        let body = json!({ "status": "downloading" });
        self.reported(&program.key, order, body, "withdrawn").await;
    }

    async fn remove(&self, program: &Program) {
        let path = format!("{SERVICES}/{}", program.id);
        let res = self.admin(delete(&path)).await;
        assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    }

    /// What the Inbox says of the services: kind, name, count and message.
    async fn own_items(&self) -> Vec<Value> {
        let res = self.admin(get("/api/v1/admin/attention")).await;
        let items = res.body["items"].as_array().unwrap().clone();
        items
            .into_iter()
            .filter(|i| i["ownService"].is_string())
            .map(|i| json!([i["kind"], i["ownService"], i["count"], i["message"]]))
            .collect()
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

    pub async fn retry(&self, order: i64) -> TestResponse {
        let path = format!("/api/v1/admin/acquisitions/{order}/retry");
        self.admin(post(&path, json!({}))).await
    }

    pub async fn wrong_album(&self, order: i64) -> TestResponse {
        let path = format!("/api/v1/admin/acquisitions/{order}/wrong-album");
        self.admin(post(&path, json!({}))).await
    }
}

fn day() -> TimeDelta {
    TimeDelta::hours(24) + TimeDelta::minutes(1)
}

/// OK Computer is wanted by Noah; its order.
pub async fn wanted() -> (Setup, i64) {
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
    assert_eq!(s.has(&first).await, [order]);
    s.too_late(&second, order).await;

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
    assert_eq!(s.wrong_album(order).await.status, StatusCode::OK);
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
    assert_eq!(s.wrong_album(order).await.status, StatusCode::OK);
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
    assert_eq!(s.view().await, ("needsYou", json!("answer")));
    let report = s.entry("OK Computer").await["report"].clone();
    assert_eq!(
        (&report["code"], &report["message"]),
        (&json!("several_editions"), &json!("two editions fit"))
    );
    let note = async || s.journey(&s.noah).await["journey"]["steps"][1]["note"].clone();
    assert_eq!(note().await, "takes_longer");

    s.says(&sorter, order, "sorted").await;
    s.at("waiting_for_server", Some("Sorter"), None).await;
    assert_eq!(s.view().await, ("onTheWay", Value::Null));
    assert_eq!(note().await, Value::Null);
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
    let late = json!({ "status": "sorted" });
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
    s.at("sorting", Some("Sorter"), Some("resume_sorter")).await;
    assert_eq!(s.view().await, ("needsYou", json!("resume_sorter")));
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
    assert_eq!(s.wrong_album(order).await.status, StatusCode::OK);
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
    assert_eq!(s.wrong_album(order).await.status, StatusCode::OK);
    s.says(&second, order, "downloading").await;
    s.change(first.id, json!({ "paused": true })).await;
    assert_eq!(s.wrong_album(order).await.status, StatusCode::OK);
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
    assert_eq!(s.view().await, ("needsYou", json!("check_server")));
}

/// Who waits for whom after a problem: a service tries again by itself, the
/// sorter does not.
#[tokio::test]
async fn only_what_the_sorter_cannot_sort_waits_for_the_admin() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    s.has(&first).await;
    s.says(&first, order, "failed").await;
    assert_eq!(s.view().await, ("onTheWay", Value::Null));
    s.says(&first, order, "delivered").await;
    let sorter = s.sorter().await;
    assert_eq!(s.has(&sorter).await, [order]);
    let rejected = json!({ "status": "rejected", "code": "other" });
    s.reported(&sorter.key, order, rejected, "open").await;
    assert_eq!(s.view().await, ("needsYou", json!("answer")));
}

/// The Inbox has no question about it either.
#[tokio::test]
async fn without_a_finished_folder_there_is_nothing_to_answer() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    s.says(&first, order, "delivered").await;
    let sorter = s.sorter().await;
    let rejected = json!({ "status": "rejected", "code": "no_files" });
    s.reported(&sorter.key, order, rejected, "open").await;
    assert_eq!(s.view().await, ("needsYou", json!("check_folder")));
    assert_eq!(s.questions().await, [Value::Null; 0]);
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

/// The status of every stored request and acquisition is what it was.
#[tokio::test]
async fn no_report_of_any_service_changes_a_request() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let before = s.stored().await;
    s.says(&first, order, "unavailable").await;
    assert_eq!(s.stored().await, before);
    s.retry(order).await;
    let before = s.stored().await;
    let sorter = s.sorter().await;
    s.says(&first, order, "delivered").await;
    for report in [
        json!({ "status": "sorting" }),
        json!({ "status": "unclear", "code": "several_editions" }),
        json!({ "status": "rejected", "code": "broken_file" }),
        json!({ "status": "returned", "code": "wrong_album" }),
    ] {
        s.reported(&sorter.key, order, report, "open").await;
        assert_eq!(s.stored().await, before);
    }
    s.says(&first, order, "delivered").await;
    s.says(&sorter, order, "sorted").await;
    assert_eq!(s.stored().await, before);
}

#[tokio::test]
async fn files_come_back_although_their_service_was_removed() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    let sorter = s.sorter().await;
    s.says(&first, order, "delivered").await;
    s.remove(&first).await;
    s.says(&sorter, order, "sorting").await;
    let back = json!({ "status": "returned", "code": "incomplete" });
    s.reported(&sorter.key, order, back, "open").await;
    assert_eq!(
        (s.has(&second).await, s.has(&sorter).await),
        (vec![order], vec![])
    );

    // The same by an admin, with a sorter and without one.
    let third = s.adapter("Third").await;
    s.says(&second, order, "delivered").await;
    s.remove(&second).await;
    assert_eq!(s.wrong_album(order).await.status, StatusCode::OK);
    assert_eq!(
        (s.has(&third).await, s.has(&sorter).await),
        (vec![order], vec![])
    );
    s.remove(&sorter).await;
    let fourth = s.adapter("Fourth").await;
    s.says(&third, order, "delivered").await;
    s.remove(&third).await;
    assert_eq!(s.wrong_album(order).await.status, StatusCode::OK);
    assert_eq!(s.has(&fourth).await, [order]);
}

/// The first brought a part, the second the files the admin complains
/// about, and was removed.
#[tokio::test]
async fn nobody_is_blamed_for_the_files_of_another() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    let third = s.adapter("Third").await;
    s.scan(&[(OK_COMPUTER, 5)]).await;
    s.says(&first, order, "delivered").await;
    s.pass(day());
    s.says(&second, order, "delivered").await;
    s.remove(&second).await;
    assert_eq!(s.wrong_album(order).await.status, StatusCode::OK);
    assert_eq!(
        (s.has(&first).await, s.has(&third).await),
        (vec![], vec![order])
    );
}

#[tokio::test]
async fn an_album_wanted_again_starts_anew() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    s.says(&first, order, "not_found").await;
    s.says(&second, order, "delivered").await;
    // Withdrawn and requested again before any service called.
    s.sql(
        "UPDATE acquisition SET submitted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+1 second')",
    )
    .await;
    s.pass(TimeDelta::seconds(2));
    assert_eq!(s.has(&first).await, [order]);
    s.at("wanted", Some("First"), None).await;
}

#[tokio::test]
async fn a_report_after_a_day_of_silence_still_counts() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    s.says(&first, order, "downloading").await;
    s.pass(TimeDelta::hours(24));
    s.says(&first, order, "downloading").await;
    s.pass(TimeDelta::hours(30));
    s.says(&first, order, "delivered").await;
    s.at("waiting_for_server", Some("First"), None).await;
    assert_eq!(s.has(&second).await, NONE);

    // Unless another has it by now.
    s.retry(order).await;
    s.says(&first, order, "downloading").await;
    s.pass(TimeDelta::hours(24));
    assert_eq!(s.has(&second).await, [order]);
    s.too_late(&first, order).await;

    // Nor while the album rests: nobody has it.
    s.retry(order).await;
    s.says(&first, order, "not_found").await;
    s.says(&second, order, "downloading").await;
    s.pass(TimeDelta::hours(25));
    assert_eq!(s.has(&first).await, NONE);
    s.too_late(&first, order).await;
    s.says(&second, order, "delivered").await;
    s.at("waiting_for_server", Some("Second"), None).await;
}

#[tokio::test]
async fn a_part_seen_late_has_its_day_too() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    s.says(&first, order, "delivered").await;
    s.date_back("acquisition_offer", "reported_at", TimeDelta::days(3))
        .await;
    s.scan(&[(OK_COMPUTER, 5)]).await;
    assert_eq!(s.has(&second).await, NONE);
    s.pass(TimeDelta::hours(23));
    // To say the same again brings no new files.
    s.says(&first, order, "delivered").await;
    assert_eq!(s.has(&second).await, NONE);
    s.pass(TimeDelta::hours(2));
    assert_eq!(s.has(&second).await, [order]);
}

#[tokio::test]
async fn a_clock_set_back_loses_nothing() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    s.sql("UPDATE acquisition SET submitted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')")
        .await;
    s.pass(TimeDelta::hours(-5));
    let page = s.wanted(&first.key, None).await;
    assert_eq!(ids(&page), [order]);
    let page = s.wanted(&first.key, page["next"].as_str()).await;
    assert_eq!(ids(&page), NONE, "the same as before");
    s.says(&first, order, "downloading").await;
    s.at("fetching", Some("First"), None).await;
    s.pass(TimeDelta::minutes(1));
    s.says(&first, order, "not_found").await;
    s.pass(TimeDelta::minutes(1));
    assert_eq!(s.has(&second).await, [order]);
    s.says(&second, order, "delivered").await;
    s.at("waiting_for_server", Some("Second"), None).await;
    let dated = "SELECT count(*) FROM acquisition_delivery d JOIN acquisition a
                 ON a.id = d.acquisition_id WHERE d.delivered_at >= a.submitted_at";
    assert_eq!(s.count(dated).await, 1);
}

/// Approved, but not on the list yet: what a service began then would be
/// from before it was wanted.
#[tokio::test]
async fn an_album_is_given_out_once_it_stands_on_the_list() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    s.sql("UPDATE acquisition SET state = 'pending', submitted_at = NULL")
        .await;
    assert_eq!(s.has(&first).await, NONE);
    s.sql(
        "UPDATE acquisition SET state = 'submitted',
             submitted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
    )
    .await;
    assert_eq!(s.has(&first).await, [order]);
}

#[tokio::test]
async fn only_a_service_that_had_an_order_learns_what_became_of_it() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    let sorter = s.sorter().await;
    let report = async |program: &Program, status: &str| {
        let res = s
            .report(&program.key, order, json!({ "status": status }))
            .await;
        if res.status == StatusCode::OK {
            res.body["order"].as_str().unwrap().to_owned()
        } else {
            res.code().to_owned()
        }
    };
    let unknown = "acquisition.order_not_found";
    assert_eq!(report(&second, "searching").await, unknown);
    assert_eq!(report(&sorter, "sorted").await, unknown);
    s.says(&first, order, "delivered").await;
    s.scan(&[(OK_COMPUTER, 40)]).await;
    assert_eq!(report(&first, "searching").await, "arrived");
    // It has files to sort, and is done with them then.
    assert_eq!(report(&sorter, "sorting").await, "open");
    assert_eq!(report(&sorter, "sorted").await, "open");
    assert_eq!(report(&sorter, "sorted").await, "arrived");
    assert_eq!(report(&second, "searching").await, unknown);
}

#[tokio::test]
async fn a_service_does_not_use_up_the_editions_of_the_others() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let sorter = s.sorter().await;
    let look = async |program: &Program| {
        let req = get(&format!("{WANTED}/{order}"));
        s.send(as_service(req, &program.key)).await.status
    };
    let limited = StatusCode::TOO_MANY_REQUESTS;
    for _ in 0..5 {
        assert_ne!(look(&first).await, limited);
    }
    assert_eq!(look(&first).await, limited);
    s.says(&first, order, "delivered").await;
    for _ in 0..5 {
        assert_ne!(look(&sorter).await, limited);
    }
    // All of the ten are used; being refused costs a third one nothing.
    s.retry(order).await;
    s.change(first.id, json!({ "paused": true })).await;
    let second = s.adapter("Second").await;
    assert_eq!(s.has(&second).await, [order]);
    s.pass(TimeDelta::seconds(30));
    for _ in 0..6 {
        assert_eq!(look(&second).await, limited);
    }
    s.pass(TimeDelta::seconds(31));
    assert_ne!(look(&second).await, limited);
}

/// The admin's own files, in the folder of the order: the sorter takes the
/// album over from an adapter that has nothing yet.
#[tokio::test]
async fn a_sorter_takes_files_for_an_album_nobody_brought() {
    let (s, order) = wanted().await;
    let sorter = s.sorter().await;
    let open = async |program: &Program| {
        let res = s.send(as_service(get(OPEN), &program.key)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    };
    // Without any adapter.
    let all = json!({ "version": 2, "ids": [order], "abandoned": [] });
    assert_eq!(open(&sorter).await, all);
    assert_eq!(s.has(&sorter).await, NONE);
    s.says(&sorter, order, "sorting").await;
    s.at("sorting", Some("Sorter"), None).await;
    assert_eq!(s.has(&sorter).await, [order]);
    assert_eq!(open(&sorter).await["ids"], json!([order]), "its own");
    // Not what was wanted: nobody else brought it.
    let back = json!({ "status": "returned", "code": "wrong_album" });
    s.reported(&sorter.key, order, back, "open").await;
    s.at("wanted", None, Some("bring_files")).await;

    let first = s.adapter("First").await;
    let res = s.send(as_service(get(OPEN), &first.key)).await;
    assert_eq!(res.code(), "auth.forbidden");
    for status in ["", "accepted", "searching"] {
        s.retry(order).await;
        if !status.is_empty() {
            s.says(&first, order, status).await;
        }
        assert_eq!(open(&sorter).await["ids"], json!([order]), "{status}");
        s.says(&sorter, order, "sorting").await;
        s.too_late(&first, order).await;
    }
    // Resting.
    s.retry(order).await;
    s.says(&first, order, "not_found").await;
    s.says(&sorter, order, "sorting").await;
    // Files are on their way from the adapter: not in the same folder.
    s.retry(order).await;
    s.says(&first, order, "downloading").await;
    assert_eq!(open(&sorter).await["ids"], json!([]));
    let sorting = json!({ "status": "sorting" });
    s.reported(&sorter.key, order, sorting.clone(), "withdrawn")
        .await;
    assert_eq!(s.has(&first).await, [order]);
    // The sorter is removed: whose turn it was goes on.
    s.retry(order).await;
    s.says(&first, order, "searching").await;
    s.says(&sorter, order, "sorting").await;
    s.remove(&sorter).await;
    assert_eq!(s.has(&first).await, [order]);
    // What was sorted is not for another one.
    let sorter = s.sorter().await;
    s.says(&first, order, "delivered").await;
    s.says(&sorter, order, "sorted").await;
    // The sorter itself may add what was missing.
    assert_eq!(open(&sorter).await["ids"], json!([order]));
    s.remove(&sorter).await;
    let sorter = s.sorter().await;
    assert_eq!(open(&sorter).await["ids"], json!([]));
    // A paused sorter takes nothing new.
    s.retry(order).await;
    s.change(sorter.id, json!({ "paused": true })).await;
    assert_eq!(open(&sorter).await["ids"], json!([]));
    let req = post(&format!("{WANTED}/{order}/status"), sorting);
    let res = s.send(as_service(req, &sorter.key)).await;
    assert_eq!(res.code(), "acquisition.order_not_found", "never had it");
}

/// What the sorter may clear: folders of an adapter that nobody has now.
#[tokio::test]
async fn only_what_an_adapter_left_behind_is_abandoned() {
    let s = interface::setup().await;
    let first = s.adapter("First").await;
    let sorter = s.sorter().await;
    s.pass(TimeDelta::minutes(1));
    s.waits(OK_COMPUTER).await;
    let order = s.order("OK Computer").await;
    let left = async |sorter: &Program| {
        let res = s.send(as_service(get(OPEN), &sorter.key)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body["abandoned"].clone()
    };
    let (nothing, it) = (json!([]), json!([order]));

    // On its way to an adapter, loading, and passed on to the next one.
    assert_eq!(left(&sorter).await, nothing);
    s.says(&first, order, "downloading").await;
    assert_eq!(left(&sorter).await, nothing);
    let second = s.adapter("Second").await;
    s.pass(day());
    assert_eq!(s.has(&second).await, [order]);
    assert_eq!(left(&sorter).await, nothing);
    // It rests, but the first one may only be asleep: its news still count.
    s.says(&second, order, "not_found").await;
    assert_eq!(left(&sorter).await, nothing);
    s.says(&first, order, "downloading").await;
    s.says(&first, order, "not_found").await;
    // Both are done with it.
    assert_eq!(left(&sorter).await, it);
    s.change(sorter.id, json!({ "paused": true })).await;
    assert_eq!(left(&sorter).await, nothing);
    s.change(sorter.id, json!({ "paused": false })).await;

    // Started over, and revoked while it loads.
    s.retry(order).await;
    assert_eq!(left(&sorter).await, nothing);
    s.says(&first, order, "downloading").await;
    s.sql("UPDATE acquisition SET state = 'cancelled'").await;
    assert_eq!(left(&sorter).await, it);
    s.too_late(&first, order).await;
    // Approved again: before it is on the list, and after.
    s.sql("UPDATE acquisition SET state = 'pending'").await;
    assert_eq!(left(&sorter).await, nothing);
    s.sql("UPDATE acquisition SET state = 'submitted'").await;
    assert_eq!(left(&sorter).await, nothing);
    assert_eq!(s.has(&first).await, [order]);
    // The first is silent for a day, then the album comes another way.
    s.says(&first, order, "downloading").await;
    s.pass(day());
    assert_eq!(s.has(&second).await, [order]);
    s.sql("UPDATE acquisition SET state = 'available'").await;
    assert_eq!(left(&sorter).await, it);

    // A new sorter knows nothing of the time before it.
    s.remove(&sorter).await;
    s.pass(TimeDelta::minutes(1));
    let sorter = s.sorter().await;
    assert_eq!(left(&sorter).await, nothing);
}

/// An adapter that never said it loads may not have written a thing: what
/// lies in the folder can be the admin's, or from another installation.
#[tokio::test]
async fn an_order_nobody_loaded_is_not_abandoned() {
    for status in ["", "accepted", "searching", "not_found", "unavailable"] {
        let s = interface::setup().await;
        let gone = s.adapter("Gone").await;
        let first = s.adapter("First").await;
        let sorter = s.sorter().await;
        s.pass(TimeDelta::minutes(1));
        s.waits(OK_COMPUTER).await;
        let order = s.order("OK Computer").await;
        // One that loaded, and was removed since, is no evidence any more.
        s.says(&gone, order, "downloading").await;
        s.says(&gone, order, "not_found").await;
        assert_eq!(s.has(&first).await, [order]);
        s.remove(&gone).await;
        if !status.is_empty() {
            s.says(&first, order, status).await;
        }
        for cancelled in [false, true] {
            if cancelled {
                s.sql("UPDATE acquisition SET state = 'cancelled'").await;
            }
            let res = s.send(as_service(get(OPEN), &sorter.key)).await;
            assert_eq!(res.body["abandoned"], json!([]), "{status} {cancelled}");
        }
    }
}

/// What a sorter had is not left over: it left it there on purpose, or the
/// admin was asked about it and sent nothing back.
#[tokio::test]
async fn what_a_sorter_had_is_not_abandoned_by_itself() {
    for status in ["", "sorting", "unclear", "rejected", "sorted"] {
        let s = interface::setup().await;
        let first = s.adapter("First").await;
        let sorter = s.sorter().await;
        s.pass(TimeDelta::minutes(1));
        s.waits(OK_COMPUTER).await;
        let order = s.order("OK Computer").await;
        s.says(&first, order, "downloading").await;
        s.says(&first, order, "delivered").await;
        match status {
            "" => {}
            "unclear" | "rejected" => {
                let body = json!({ "status": status, "code": "too_little" });
                s.reported(&sorter.key, order, body, "open").await;
            }
            status => s.says(&sorter, order, status).await,
        }
        for state in ["submitted", "cancelled", "available"] {
            let sql = match state {
                "submitted" => "UPDATE acquisition SET state = 'submitted'",
                "cancelled" => "UPDATE acquisition SET state = 'cancelled'",
                _ => "UPDATE acquisition SET state = 'available'",
            };
            s.sql(sql).await;
            let res = s.send(as_service(get(OPEN), &sorter.key)).await;
            assert_eq!(res.body["abandoned"], json!([]), "{status} {state}");
        }
    }
}

/// Who holds something up is in the Inbox, also one that never called.
#[tokio::test]
async fn the_inbox_names_who_never_called_and_a_paused_sorter() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let sorter = s.sorter().await;
    assert_eq!(s.own_items().await, NO_ITEMS);
    s.pass(day());
    let item = |kind: &str, name: &str, count: u32| json!([kind, name, count, null]);
    let first_silent = item("own_service_silent", "First", 1);
    assert_eq!(s.own_items().await, std::slice::from_ref(&first_silent));
    s.says(&first, order, "delivered").await;
    let sorter_silent = item("own_service_silent", "Sorter", 1);
    assert_eq!(s.own_items().await, [sorter_silent]);

    s.change(sorter.id, json!({ "paused": true })).await;
    let paused = item("own_service_paused", "Sorter", 1);
    assert_eq!(s.own_items().await, [paused]);
    s.at("sorting", Some("Sorter"), Some("resume_sorter")).await;
    // It may finish what it began, and still ask for the admin.
    s.says(&sorter, order, "sorting").await;
    assert_eq!(s.own_items().await, NO_ITEMS);
    s.at("sorting", Some("Sorter"), None).await;
    let unclear = json!({ "status": "unclear", "code": "several_editions" });
    s.reported(&sorter.key, order, unclear, "open").await;
    assert_eq!(
        s.own_items().await,
        NO_ITEMS,
        "the album asks, not the sorter"
    );
    assert_eq!(s.questions().await.len(), 1);
    s.change(sorter.id, json!({ "paused": false })).await;
    s.says(&sorter, order, "sorted").await;
    s.change(sorter.id, json!({ "paused": true })).await;
    assert_eq!(s.own_items().await, NO_ITEMS, "nothing waits for it");
}

/// The sorter calls twice a minute: minutes without a call say that it is
/// off. An adapter calls as often as its author likes.
#[tokio::test]
async fn a_sorter_that_stopped_is_told_after_minutes() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let sorter = s.sorter().await;
    s.says(&first, order, "delivered").await;
    s.says(&sorter, order, "sorting").await;
    let states = async || {
        let list = s.admin(get(interface::SERVICES)).await.body;
        [&list[0], &list[1]].map(|one| one["state"].as_str().unwrap().to_owned())
    };
    // As long as the longest pause of a sorter that Starr did not answer.
    s.pass(TimeDelta::minutes(9));
    assert_eq!(states().await, ["connected", "connected"]);
    assert_eq!(s.own_items().await, NO_ITEMS);
    s.pass(TimeDelta::minutes(1));
    assert_eq!(states().await, ["connected", "silent"]);
    let silent = json!(["own_service_silent", "Sorter", 1, null]);
    assert_eq!(s.own_items().await, [silent]);

    s.says(&sorter, order, "sorted").await;
    assert_eq!(states().await, ["connected", "connected"]);
    s.pass(TimeDelta::minutes(10));
    assert_eq!(s.own_items().await, NO_ITEMS, "nothing waits for it");
}

/// While Starr was off nobody could call it.
#[tokio::test]
async fn a_sorter_has_time_to_call_after_a_start_of_starr() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let sorter = s.sorter().await;
    s.says(&first, order, "delivered").await;
    s.says(&sorter, order, "sorting").await;
    s.date_back("acquisition_service", "last_used_at", TimeDelta::hours(3))
        .await;
    assert_eq!(s.own_items().await, NO_ITEMS);
    s.pass(TimeDelta::minutes(10));
    let silent = json!(["own_service_silent", "Sorter", 1, null]);
    assert_eq!(s.own_items().await, [silent]);
}

/// What the Inbox counts, Requests finds under "Needs attention".
#[tokio::test]
async fn the_list_marks_what_the_inbox_sends_the_admin_for() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let sorter = s.sorter().await;
    let marked = async || !s.picked("attention").await.0.is_empty();
    assert!(!marked().await);
    s.says(&first, order, "failed").await;
    assert!(marked().await);
    s.says(&first, order, "delivered").await;
    assert!(!marked().await);
    for status in ["unclear", "rejected"] {
        let stuck = json!({ "status": status, "code": "no_editions" });
        s.reported(&sorter.key, order, stuck, "open").await;
        assert_eq!(s.questions().await.len(), 1, "{status}");
        assert!(marked().await, "{status}");
    }
    // What no answer helps with, both call the same.
    for (code, need) in [
        ("no_editions", "add_edition"),
        ("library_unreadable", "check_music_file"),
        ("name_taken", "rename_file"),
        ("not_all_fit", "answer"),
    ] {
        let stuck = json!({ "status": "rejected", "code": code });
        s.reported(&sorter.key, order, stuck, "open").await;
        assert_eq!(s.view().await, ("needsYou", json!(need)), "{code}");
        let asked = &s.questions().await[0]["albumQuestion"];
        assert_eq!(asked["needs"], need, "{code}");
    }
    // Arrived by the admin's word: nothing is left to do.
    assert_eq!(s.mark("OK Computer").await.status, StatusCode::NO_CONTENT);
    assert_eq!(s.own_items().await, NO_ITEMS);
    assert_eq!(s.questions().await, NO_ITEMS);
    assert!(!marked().await);
}

#[tokio::test]
async fn a_silent_service_is_named_for_parts_too() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let second = s.adapter("Second").await;
    s.scan(&[(OK_COMPUTER, 5)]).await;
    s.says(&first, order, "delivered").await;
    s.has(&second).await;
    s.pass(day());
    s.has(&first).await;
    let silent = json!(["own_service_silent", "Second", 1, null]);
    assert_eq!(s.own_items().await, [silent]);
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

    // The restored counter may have passed the position a service kept
    // from the time after the backup: the whole list, which it reads at the
    // start and twice a day, still has everything.
    s.sql("UPDATE acquisition_offer SET seq = seq + 10").await;
    s.sql("UPDATE sqlite_sequence SET seq = 20 WHERE name = 'acquisition_offer'")
        .await;
    let page = s.wanted(&first.key, Some("19")).await;
    assert_eq!(ids(&page), NONE);
    assert_eq!(s.has(&first).await.len(), 1);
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
    let items = async || s.own_items().await;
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
    for _ in 0..4 {
        assert_eq!(ask(&first).await.status, StatusCode::OK);
    }
    let res = ask(&first).await;
    assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(res.code(), "acquisition.too_many_requests");
}
