//! Several answers at once, which wait for ten seconds so that they can be
//! undone; old files that stay; and a delivery that is tried once more.
#![cfg(unix)]

use super::decisions::asks;
use super::interface::ids;
use super::old_files::second;
use super::rotation::wanted;
use super::sorting::{FIRST, Shop, bring, right, shop};
use super::*;
use chrono::TimeDelta;

const ANSWERS: &str = "/api/v1/admin/sorting/answers";
const TAKEN: &str = "taken";

impl Setup {
    async fn answer(&self, answers: Value) -> Value {
        let res = self
            .admin(post(ANSWERS, json!({ "answers": answers })))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    }

    async fn undo(&self, reply: &Value) -> TestResponse {
        let id = reply["undo"]["id"].as_str().unwrap();
        self.admin(delete(&format!("{ANSWERS}/{id}"))).await
    }

    fn seconds_pass(&self, seconds: i64) {
        self.m.env.app.clock.advance(TimeDelta::seconds(seconds));
    }

    async fn sort_again(&self, body: Value) -> Value {
        let res = self.admin(post("/api/v1/admin/sorting/retry", body)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body["albums"].clone()
    }
}

fn results(reply: &Value) -> Vec<&str> {
    let results = reply["results"].as_array().unwrap().iter();
    results.map(|one| one["result"].as_str().unwrap()).collect()
}

fn take(question: &Value) -> Value {
    json!({ "answer": "take", "acquisitionId": question["acquisitionId"],
            "question": question["answer"]["question"], "edition": FIRST })
}

fn again(question: &Value) -> Value {
    json!({ "answer": "again", "acquisitionId": question["acquisitionId"],
            "delivery": question["delivery"] })
}

fn keep_old(question: &Value) -> Value {
    json!({ "answer": "keep_old", "acquisitionId": question["acquisitionId"],
            "question": question["answer"]["question"] })
}

impl Shop {
    /// Old files of nobody knows what are in the way of a delivery.
    async fn old_in_the_way(&mut self) -> Value {
        self.unknown_files();
        self.deliver(4, right).await;
        self.rounds().await;
        self.asked().await
    }

    /// Nothing says any more that an admin is waited for.
    async fn is_quiet(&self) {
        self.not_asked().await;
        assert_eq!(self.s.calls().await, 0);
        assert_eq!(self.s.picked("attention").await.1, [""; 0]);
        let res = self.sorting().await;
        assert_eq!(res.body["question"], Value::Null, "{}", res.raw);
    }
}

/// Two albums the sorter asks about: their questions, and the keys of the
/// adapter and the sorter.
async fn two_questions() -> (Setup, [Value; 2], [String; 2]) {
    let (s, order) = wanted().await;
    s.waits(MOON_SHAPED_POOL).await;
    let second = s.order("A Moon Shaped Pool").await;
    let adapter = s.adapter("First").await;
    let sorter = s.sorter().await;
    s.has(&adapter).await;
    for id in [order, second] {
        s.says(&adapter, id, "delivered").await;
        let body = json!({ "status": "unclear", "code": "not_all_fit", "findings": asks("x") });
        s.reported(&sorter.key, id, body, "open").await;
    }
    let asked = s.questions().await;
    let [first, second] = &asked[..] else {
        panic!("two questions: {asked:?}");
    };
    let questions = [first, second].map(|item| item["albumQuestion"].clone());
    (s, questions, [adapter.key, sorter.key])
}

#[tokio::test]
async fn several_answers_wait_for_ten_seconds_and_then_count() {
    let (s, [first, second], [adapter, sorter]) = Box::pin(two_questions()).await;
    let unknown = json!({ "answer": "again", "acquisitionId": 9999, "delivery": 1 });
    let mut foreign = take(&first);
    foreign["edition"] = json!("00000000-0000-4000-a000-000000000009");
    let before = s.attention().await;
    let orders = s.wanted(&sorter, None).await;

    let reply = s
        .answer(json!([foreign, unknown, take(&first), again(&second)]))
        .await;
    assert_eq!(
        results(&reply),
        ["impossible", "outdated", TAKEN, TAKEN],
        "{reply}"
    );
    assert_eq!(
        reply["results"][0]["code"], "sorting.edition_not_offered",
        "{reply}"
    );
    assert_eq!(reply["results"][1]["acquisitionId"], 9999);
    assert_eq!(reply["undo"]["seconds"], 10);

    // Nobody is asked, and nobody works on it yet.
    s.seconds_pass(9);
    assert_eq!(s.calls().await, 0);
    assert_eq!(s.picked("attention").await.1, [""; 0]);
    assert_eq!(s.wanted(&sorter, None).await, orders);
    assert_eq!(ids(&s.wanted(&adapter, None).await), [0; 0]);

    let res = s.undo(&reply).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    assert_eq!(s.attention().await, before);

    // Answered again: a second later than it could be undone, it counts.
    let reply = s.answer(json!([take(&first), again(&second)])).await;
    assert_eq!(results(&reply), [TAKEN, TAKEN]);
    s.seconds_pass(10);
    let res = s.undo(&reply).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "sorting.too_late");
    let page = s.wanted(&sorter, None).await;
    assert_eq!(ids(&page), [first["acquisitionId"].as_i64().unwrap()]);
    assert_eq!(page["orders"][0]["decision"]["edition"], FIRST, "{page}");
    let given = ids(&s.wanted(&adapter, None).await);
    assert_eq!(given, [second["acquisitionId"].as_i64().unwrap()]);
    assert_eq!(s.calls().await, 0);

    // Who it was, as with every answer.
    let log = s.m.env.app.state.db.recent_audit(10).await.unwrap();
    for action in ["sorting.choose_edition", "acquisition.wrong_album"] {
        let entry = log.iter().find(|entry| entry.action == action).unwrap();
        assert_eq!(entry.actor_name.as_deref(), Some("root"));
        assert!(entry.target.is_some());
    }
}

/// Nobody has to call for it: reading the request is enough.
#[tokio::test]
async fn an_answer_stands_in_the_history_once_it_counts() {
    let mut shop = shop(1).await;
    shop.own_half();
    shop.rounds().await;
    let asked = shop.asked().await;
    let reply = shop.s.answer(json!([take(&asked)])).await;
    assert_eq!(results(&reply), [TAKEN]);
    shop.is_quiet().await;
    assert_eq!(shop.decisions().await, json!([]));
    shop.rounds().await;
    assert_eq!(shop.album(), [""; 0], "the sorter does not know of it");
    shop.is_quiet().await;
    shop.s.seconds_pass(10);
    let chose = shop.decisions().await[0].clone();
    assert_eq!(chose["kind"], "admin_chose");
    assert_eq!(chose["by"], "root");
    assert_eq!(chose["edition"]["date"], "1997-06-16", "{chose}");
    shop.rounds().await;
    assert_eq!(shop.album().len(), 2);
}

/// The list of requests counts what the Inbox counts.
#[tokio::test]
async fn an_answered_album_waits_for_nobody_in_the_list() {
    let mut shop = shop(1).await;
    shop.own_half();
    shop.rounds().await;
    let asked = shop.asked().await;
    let needs_you = ("needsYou", json!("answer"));
    assert_eq!(shop.s.view().await, needs_you);

    let reply = shop.s.answer(json!([take(&asked)])).await;
    assert_eq!(results(&reply), [TAKEN]);
    assert_eq!(shop.s.view().await, ("onTheWay", Value::Null));
    let res = shop.s.undo(&reply).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    assert_eq!(shop.s.view().await, needs_you);

    let reply = shop.s.answer(json!([take(&asked)])).await;
    assert_eq!(results(&reply), [TAKEN]);
    shop.s.seconds_pass(10);
    assert_eq!(shop.s.view().await, ("onTheWay", Value::Null));
    // Reading the list was enough for it to count.
    let log = shop.s.m.env.app.state.db.recent_audit(5).await.unwrap();
    assert!(log.iter().any(|e| e.action == "sorting.choose_edition"));
}

#[tokio::test]
async fn an_answer_to_an_earlier_question_does_nothing() {
    let (s, [first, second], [adapter, sorter]) = Box::pin(two_questions()).await;
    let reply = s.answer(json!([take(&first), again(&second)])).await;
    assert_eq!(results(&reply), [TAKEN, TAKEN]);
    // Other files meanwhile: that is asked at once.
    for asked in [&first, &second] {
        let body = json!({ "status": "unclear", "code": "too_little", "findings": asks("y") });
        let id = asked["acquisitionId"].as_i64().unwrap();
        s.reported(&sorter, id, body, "open").await;
    }
    let now = s.questions().await;
    assert_eq!(now.len(), 2, "{now:?}");
    s.seconds_pass(10);
    assert_eq!(s.questions().await, now);
    let page = s.wanted(&sorter, None).await;
    for order in page["orders"].as_array().unwrap() {
        assert!(order["decision"].is_null(), "{page}");
    }
    assert_eq!(ids(&s.wanted(&adapter, None).await), [0; 0]);
}

/// Who answers first is heard, whichever way the other one says it.
#[tokio::test]
async fn two_admins_do_not_answer_the_same_question() {
    let (s, [first, second], _) = Box::pin(two_questions()).await;
    let (one, other) = tokio::join!(
        s.answer(json!([take(&first), again(&second)])),
        s.answer(json!([again(&first), take(&second)])),
    );
    let mut all = [results(&one), results(&other)];
    all.sort_unstable();
    assert_eq!(all, [["outdated"; 2], [TAKEN; 2]]);
    let late = if one["undo"].is_null() { &one } else { &other };
    assert_eq!(late["undo"], Value::Null);

    let path = |what: &str| {
        format!(
            "/api/v1/admin/acquisitions/{}/{what}",
            first["acquisitionId"]
        )
    };
    let question = &first["answer"]["question"];
    let body = json!({ "question": question, "edition": FIRST });
    let res = s.admin(put(&path("sorting/edition"), body)).await;
    assert_eq!(res.code(), "sorting.outdated", "{}", res.raw);
    let body = json!({ "question": question });
    let res = s.admin(post(&path("sorting/replace"), body)).await;
    assert_eq!(res.code(), "sorting.outdated", "{}", res.raw);
    for body in [json!({ "delivery": first["delivery"] }), json!({})] {
        let res = s.admin(post(&path("wrong-album"), body)).await;
        assert_eq!(res.code(), "acquisitions.outdated", "{}", res.raw);
    }
}

/// The worker carries an answer out if nobody else calls.
#[tokio::test]
async fn an_answer_counts_without_any_call() {
    let (s, [first, _], _) = Box::pin(two_questions()).await;
    s.answer(json!([take(&first)])).await;
    let db = &s.m.env.app.state.db;
    let chosen = async || {
        let log = db.recent_audit(10).await.unwrap();
        log.iter().any(|e| e.action == "sorting.choose_edition")
    };
    let clock = &s.m.env.app.clock;
    db.give_out_orders(clock.now()).await.unwrap();
    assert!(!chosen().await);
    s.seconds_pass(10);
    db.give_out_orders(clock.now()).await.unwrap();
    assert!(chosen().await);
}

/// What another admin does meanwhile stands.
#[tokio::test]
async fn nothing_comes_of_an_answer_about_an_album_that_arrived_meanwhile() {
    let (s, [first, _], [adapter, _]) = Box::pin(two_questions()).await;
    s.answer(json!([again(&first)])).await;
    let path = format!("/api/v1/admin/wishlist/{}/arrived", first["acquisitionId"]);
    let res = s.admin(post(&path, json!({}))).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    s.seconds_pass(10);
    assert_eq!(ids(&s.wanted(&adapter, None).await), [0; 0]);
    let log = s.m.env.app.state.db.recent_audit(10).await.unwrap();
    assert!(log.iter().all(|e| e.action != "acquisition.wrong_album"));
}

#[tokio::test]
async fn answers_nobody_can_read_are_refused() {
    let (s, [first, _], _) = Box::pin(two_questions()).await;
    let replace = json!({ "answer": "replace", "acquisitionId": 1, "question": "x" });
    let mut odd = take(&first);
    odd["edition"] = json!("no id");
    for answers in [
        json!([]),
        json!([replace]),
        json!([take(&first), odd]),
        vec![again(&first); 201].into(),
    ] {
        let res = s.admin(post(ANSWERS, json!({ "answers": answers }))).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
        assert_eq!(res.code(), "sorting.answers_invalid");
    }
    assert_eq!(s.questions().await.len(), 2);
    for path in [ANSWERS, "/api/v1/admin/sorting/retry"] {
        let res = s.as_member(&s.noah, post(path, json!({}))).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);
    }
}

#[tokio::test]
async fn old_files_stay_and_the_album_is_there() {
    let mut shop = shop(1).await;
    let asked = shop.old_in_the_way().await;
    let before = shop.content();
    let reply = shop.s.answer(json!([keep_old(&asked)])).await;
    assert_eq!(results(&reply), [TAKEN], "{reply}");
    shop.is_quiet().await;
    assert_eq!(shop.at_noah().await, "submitted");
    assert_eq!(shop.answered().await, "keep_old");
    assert_eq!(shop.s.undo(&reply).await.status, StatusCode::NO_CONTENT);
    assert_eq!(shop.asked().await, asked);
    assert_eq!(shop.answered().await, Value::Null);

    shop.s.answer(json!([keep_old(&asked)])).await;
    shop.s.seconds_pass(10);
    shop.is_quiet_once_it_counts().await;
    assert_eq!(shop.at_noah().await, "available");
    assert_eq!(shop.answered().await, Value::Null);
    assert_eq!(shop.s.words().await, [json!("marked"), json!("kept")]);
    // Not called a wrong album.
    assert_eq!(shop.said().await, json!([]));
    let decided = shop.decisions().await;
    assert_eq!(decided.as_array().unwrap().len(), 1, "{decided}");
    assert_eq!(decided[0]["kind"], "admin_kept_old");
    assert_eq!(decided[0]["by"], "root");
    assert_eq!(decided[0]["old"]["count"], 2);
    let detail = shop.detail().await;
    assert_eq!(detail["request"].get("decided"), None, "{detail}");
    assert_eq!(detail["deliveries"][0]["refused"], Value::Null);

    // The new ones go out of the way, and nobody brings others.
    shop.restarted().await;
    assert_eq!(shop.aside().len(), 1);
    assert!(!shop.incoming().exists());
    assert_eq!(shop.content(), before);
    let wanted = shop.s.wanted(&shop.adapter, None).await;
    assert_eq!(ids(&wanted), [0; 0]);
    // The server has only a part of it: the admin's word stands.
    shop.s.scan(&[(OK_COMPUTER, 2)]).await;
    assert_eq!(shop.at_noah().await, "available");
    let told = shop.s.kinds(&shop.s.noah).await;
    let told = told.iter().filter(|kind| *kind == "request_available");
    assert_eq!(told.count(), 1);

    // It can be taken back, and then the same files are welcome.
    shop.says_ok("wrong-album", json!({})).await;
    assert_eq!(shop.at_noah().await, "submitted");
    let wanted = shop.s.wanted(&shop.adapter, None).await;
    assert_eq!(ids(&wanted), [shop.order]);
}

/// Another word since says nothing of old files.
#[tokio::test]
async fn an_album_marked_later_is_not_there_because_old_files_stayed() {
    let mut shop = shop(1).await;
    let asked = shop.old_in_the_way().await;
    shop.s.answer(json!([keep_old(&asked)])).await;
    shop.s.seconds_pass(10);
    shop.is_quiet_once_it_counts().await;
    assert_eq!(shop.s.words().await, [json!("marked"), json!("kept")]);
    shop.says_ok("wrong-album", json!({})).await;
    shop.s.seconds_pass(1);
    let res = shop.s.mark("OK Computer").await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    assert_eq!(shop.s.by_word().await, "marked");
}

/// What came later and went back leaves the old files where they are; what was
/// sorted or put back since does not.
#[tokio::test]
async fn old_files_stay_until_others_are_sorted() {
    let mut shop = shop(1).await;
    let asked = shop.old_in_the_way().await;
    shop.s.answer(json!([keep_old(&asked)])).await;
    shop.s.seconds_pass(10);
    shop.is_quiet_once_it_counts().await;
    let db = shop.s.m.env.app.state.db.clone();
    let later = |sql: &'static str| sqlx::query(sql).bind(shop.order).execute(db.pool());
    later(
        "INSERT INTO sorter_decision (acquisition_id, delivery, kind, detail, at)
         VALUES (?, 99, 'damaged', '{}', '2999-01-01T00:00:00.000Z')",
    )
    .await
    .unwrap();
    assert_eq!(shop.s.words().await[1], "kept");
    later(
        "INSERT INTO sorter_correction
             (id, acquisition_id, kind, by_name, at, state, moved_at)
         VALUES ('back', ?, 'put_back', 'lena', '2999-01-01T00:00:00.000Z', 'done',
                 '2999-01-01T00:00:00.000Z')",
    )
    .await
    .unwrap();
    assert_eq!(shop.s.words().await[1], "marked");
    sqlx::query("DELETE FROM sorter_correction")
        .execute(db.pool())
        .await
        .unwrap();
    assert_eq!(shop.s.words().await[1], "kept");
    later(
        "INSERT INTO sorter_delivery
             (acquisition_id, delivery, service, brought_at, delivered, at, place)
         SELECT acquisition_id, 99, 'First', brought_at, delivered,
                '2999-01-01T00:00:00.000Z', 'music'
         FROM sorter_delivery WHERE acquisition_id = ? LIMIT 1",
    )
    .await
    .unwrap();
    assert_eq!(shop.s.words().await[1], "marked");
}

impl Shop {
    /// What the list of requests says an admin answered.
    async fn answered(&self) -> Value {
        self.detail().await["request"]["items"][0]["answered"].clone()
    }

    async fn is_quiet_once_it_counts(&self) {
        self.not_asked().await;
        assert_eq!(self.s.calls().await, 0);
        assert_eq!(self.sorting().await.status, StatusCode::NOT_FOUND);
    }
}

/// What the admin put there is the admin's: nobody puts it away.
#[tokio::test]
async fn own_files_that_are_not_needed_stay_where_they_are() {
    let mut shop = shop(1).await;
    shop.unknown_files();
    bring(&shop.own(), 4, right);
    shop.rounds().await;
    let asked = shop.asked().await;
    assert_eq!(asked["came"], "own");
    let reply = shop.s.answer(json!([keep_old(&asked)])).await;
    assert_eq!(results(&reply), [TAKEN], "{reply}");
    shop.s.seconds_pass(10);
    shop.restarted().await;
    assert_eq!(shop.at_noah().await, "available");
    assert!(shop.own().join(".done").exists());
    assert_eq!(shop.aside().len(), 0);
    shop.is_quiet_once_it_counts().await;
}

/// As when the admin sends them back: what was set aside before and fetched
/// once more is not put away again.
#[tokio::test]
async fn files_that_were_set_aside_before_stay_if_the_old_ones_do() {
    let mut shop = shop(2).await;
    let before = shop.has_it_already(false).await;
    shop.deliver(4, second).await;
    shop.rounds().await;
    let delivery = shop.deliveries().await[0]["delivery"].clone();
    shop.says_ok("put-back", json!({ "delivery": delivery }))
        .await;
    shop.rounds().await;
    let asked = shop.asked().await;
    assert_eq!(asked["came"], "taken");
    let reply = shop.s.answer(json!([keep_old(&asked)])).await;
    assert_eq!(results(&reply), [TAKEN], "{reply}");
    shop.s.seconds_pass(10);
    shop.restarted().await;
    shop.is_quiet_once_it_counts().await;
    assert_eq!(shop.at_noah().await, "available");
    assert_eq!(shop.content(), before);
    assert!(shop.incoming().exists());
}

/// Better files were wanted: with the old ones that ends.
#[tokio::test]
async fn keeping_old_files_ends_the_search_for_better_ones() {
    let mut shop = shop(1).await;
    shop.sorted().await;
    shop.s.scan(&[(OK_COMPUTER, 4)]).await;
    let run = shop.run().await;
    shop.says_ok("wrong-album", json!({ "reason": "poor", "run": run }))
        .await;
    let adapter = shop.adapter.clone();
    shop.s.wanted(&adapter, None).await;
    let delivered = json!({ "status": "delivered" });
    shop.s
        .reported(&adapter, shop.order, delivered, "open")
        .await;
    let body = json!({ "status": "unclear", "code": "unknown_files", "findings": asks("x") });
    shop.takes(body, "open").await;
    let asked = shop.asked().await;
    assert_eq!(asked["searching"], true, "{asked}");
    shop.s.answer(json!([keep_old(&asked)])).await;
    shop.s.seconds_pass(10);
    shop.is_quiet_once_it_counts().await;
    assert_eq!(shop.said().await, json!([["poor", "ended", null]]));
    assert_eq!(shop.at_noah().await, "available");
    assert_eq!(ids(&shop.s.wanted(&adapter, None).await), [0; 0]);
}

#[tokio::test]
async fn without_old_files_none_can_be_kept() {
    let mut shop = shop(1).await;
    shop.own_half();
    shop.rounds().await;
    let asked = shop.asked().await;
    let reply = shop.s.answer(json!([keep_old(&asked)])).await;
    assert_eq!(results(&reply), ["impossible"], "{reply}");
    assert_eq!(reply["results"][0]["code"], "sorting.no_old_files");
    assert_eq!(reply["undo"], Value::Null);
    shop.asked().await;
}

/// The folder was not shared. Once it is, the sorter goes on, and a service's
/// files are still a service's.
#[tokio::test]
async fn a_delivery_without_files_is_tried_again() {
    let mut shop = shop(1).await;
    let delivered = json!({ "status": "delivered" });
    shop.s
        .reported(&shop.adapter, shop.order, delivered, "open")
        .await;
    shop.rounds().await;
    assert_eq!(shop.s.calls().await, 1);
    assert_eq!(shop.s.sort_again(json!({})).await, 1);
    assert_eq!(shop.s.calls().await, 0);
    assert_eq!(shop.s.sort_again(json!({})).await, 0);
    // Still none: it is told again.
    shop.rounds().await;
    assert_eq!(shop.s.calls().await, 1);
    let one = json!({ "acquisitionId": shop.order });
    assert_eq!(shop.s.sort_again(one).await, 1);
    bring(&shop.incoming(), 4, right);
    shop.rounds().await;
    assert_eq!(shop.album().len(), 4);
    assert_eq!(shop.s.calls().await, 0);
}

/// By itself, the sorter tries again after a minute and longer.
#[tokio::test]
async fn after_a_fault_of_the_set_up_the_sorter_need_not_be_waited_for() {
    let mut shop = shop(1).await;
    shop.deliver(4, right).await;
    let away = shop.folders.incoming.with_file_name("away");
    std::fs::rename(&shop.folders.incoming, &away).unwrap();
    std::fs::create_dir(&shop.folders.incoming).unwrap();
    shop.rounds().await;
    assert_eq!(shop.s.calls().await, 1);
    std::fs::remove_dir(&shop.folders.incoming).unwrap();
    std::fs::rename(&away, &shop.folders.incoming).unwrap();
    shop.rounds().await;
    assert_eq!(shop.album(), [""; 0]);
    assert_eq!(shop.s.sort_again(json!({})).await, 1);
    shop.rounds().await;
    assert_eq!(shop.album().len(), 4);
    assert_eq!(shop.s.calls().await, 0);
}

/// Files an admin put there are tried again as theirs.
#[tokio::test]
async fn own_files_that_cannot_be_sorted_are_tried_again_by_name() {
    let mut shop = shop(1).await;
    bring(&shop.own().join("a/b/c/d/e"), 1, right);
    std::fs::write(shop.own().join(".done"), "").unwrap();
    shop.rounds().await;
    let asked = shop.asked().await;
    assert_eq!(asked["code"], "too_much");
    assert_eq!(asked["retry"], true);
    // That is no fault of the set-up.
    assert_eq!(shop.s.sort_again(json!({})).await, 0);
    std::fs::remove_dir_all(shop.own().join("a")).unwrap();
    bring(&shop.own().join("cd"), 4, right);
    std::fs::remove_file(shop.own().join("cd/.done")).unwrap();
    shop.rounds().await;
    assert_eq!(shop.album(), [""; 0]);
    let one = json!({ "acquisitionId": shop.order });
    assert_eq!(shop.s.sort_again(one).await, 1);
    shop.rounds().await;
    assert_eq!(shop.album().len(), 4);
}
