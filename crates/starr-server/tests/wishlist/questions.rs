//! What is left for the admin: one question for each album in the Inbox, the
//! same at the request; faults of the set-up once; and quietly, what Starr
//! decided by itself.
#![cfg(unix)]

use super::interface::{as_service, ids};
use super::sorting::{FIRST, Shop, bring, right, shop};
use super::taking_back::{better, half};
use super::*;

impl Setup {
    pub async fn attention(&self) -> Value {
        let res = self.admin(get("/api/v1/admin/attention")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    }

    /// The questions about albums, as the Inbox gets them.
    pub async fn questions(&self) -> Vec<Value> {
        self.of_kind("album_question").await
    }

    /// How many entries about albums call for an admin: what the numbers of the
    /// Inbox say, without the rest that no test here sets up.
    pub async fn calls(&self) -> u64 {
        let body = self.attention().await;
        let items = body["items"].as_array().unwrap();
        let about_albums = |item: &&Value| {
            let kind = item["kind"].as_str().unwrap();
            kind.starts_with("album") || kind.starts_with("own_service")
        };
        let others = items.len() - items.iter().filter(about_albums).count();
        body["total"].as_u64().unwrap() - u64::try_from(others).unwrap()
    }

    async fn of_kind(&self, kind: &str) -> Vec<Value> {
        let body = self.attention().await;
        let items = body["items"].as_array().unwrap();
        let counted = items.iter().filter(|i| i["settlesItself"] != true);
        assert_eq!(body["total"], counted.count());
        let sections = body["sections"].as_object().unwrap().values();
        let sum: u64 = sections.map(|n| n.as_u64().unwrap()).sum();
        assert_eq!(body["total"], sum);
        items
            .iter()
            .filter(|i| i["kind"] == kind)
            .cloned()
            .collect()
    }
}

impl Shop {
    /// The one question, the same in the Inbox and at the request.
    pub async fn asked(&self) -> Value {
        let items = self.s.questions().await;
        let [item] = &items[..] else {
            panic!("one question: {items:?}");
        };
        assert_eq!(item["section"], "decide");
        assert_eq!(item["id"], format!("album-question:{}", self.order));
        let detail = self.detail().await;
        let [report] = &detail["reports"].as_array().unwrap()[..] else {
            panic!("one report: {detail}");
        };
        assert_eq!(report["question"], item["albumQuestion"]);
        assert_eq!(report["report"]["code"], item["albumQuestion"]["code"]);
        assert_eq!(self.s.of_kind("own_service_failed").await, [""; 0]);
        item["albumQuestion"].clone()
    }

    pub async fn not_asked(&self) {
        assert_eq!(self.s.questions().await, [""; 0]);
        let detail = self.detail().await;
        for report in detail["reports"].as_array().unwrap() {
            assert_eq!(report["question"], Value::Null, "{detail}");
        }
    }

    /// The sorter's delivery is another album.
    async fn wrong(&self, delivery: impl Into<Value>) -> TestResponse {
        let delivery: Value = delivery.into();
        self.say("wrong-album", json!({ "delivery": delivery }))
            .await
    }

    async fn given_out(&self) -> bool {
        ids(&self.s.wanted(&self.adapter, None).await) == [self.order]
    }
}

fn is_outdated(res: &TestResponse) {
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "acquisitions.outdated");
}

#[tokio::test]
async fn an_album_that_waits_for_the_admin_is_a_question_of_its_own() {
    let mut shop = shop(1).await;
    shop.own_half();
    shop.not_asked().await;
    shop.rounds().await;
    let asked = shop.asked().await;
    let request = shop.detail().await["request"]["id"].clone();
    let question = shop.question().await["id"].clone();
    assert_eq!(asked["requestId"], request);
    assert_eq!(asked["artist"], "Radiohead");
    assert_eq!(asked["title"], "OK Computer");
    assert_eq!(asked["code"], "not_all_fit");
    assert_eq!(asked["came"], "own");
    assert_eq!(asked["service"], Value::Null);
    assert_eq!(asked["available"], false);
    assert_eq!(asked["retry"], false);
    let mut asked = asked;
    let missing = asked["answer"]["edition"]["missing"].take();
    assert_eq!(missing["count"], 2, "{missing}");
    assert_eq!(missing["first"].as_array().unwrap().len(), 2);
    let edition = json!({ "id": FIRST, "date": "1997-06-16", "tracks": 4, "fit": 2, "left": 2,
                          "missing": null });
    assert_eq!(
        asked["answer"],
        json!({ "question": question, "edition": edition, "editions": 1, "oldFiles": null })
    );
    // An admin's own files go back to nobody.
    is_outdated(&shop.wrong(asked["delivery"].clone()).await);
    shop.asked().await;

    // Answered, it is gone, also while the sorter still works on it.
    let open = shop.question().await;
    let res = shop.choose(&open, FIRST).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    shop.not_asked().await;
    shop.rounds().await;
    shop.not_asked().await;
    assert_eq!(shop.album().len(), 2);
}

#[tokio::test]
async fn old_files_in_the_way_are_asked_about_with_their_number() {
    let mut shop = shop(1).await;
    shop.unknown_files();
    shop.deliver(4, right).await;
    shop.rounds().await;
    let asked = shop.asked().await;
    assert_eq!(asked["code"], "unknown_files");
    assert_eq!(asked["service"], "First");
    assert_eq!(asked["came"], "brought");
    assert_eq!(asked["answer"]["oldFiles"], 2, "{asked}");
    assert_eq!(asked["answer"]["edition"], Value::Null);

    // A word on another delivery changes nothing.
    let delivery = asked["delivery"].as_i64().unwrap();
    is_outdated(&shop.wrong(delivery + 1).await);
    assert_eq!(shop.asked().await, asked);
    assert!(!shop.given_out().await);
    let res = shop.wrong(delivery).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    shop.not_asked().await;
    // The history can say that it went back, and not that nothing moved.
    let said = shop.detail().await["corrections"][0].clone();
    assert_eq!(
        (&said["kind"], &said["delivery"]),
        (&json!("wrong"), &json!(delivery))
    );
    assert!(shop.given_out().await);
    // Said again from a page that is still open: nobody asks any more.
    is_outdated(&shop.wrong(delivery).await);

    // What the only service brings next is not wanted either: it looks once
    // more, as the button says, and not on some later day.
    shop.deliver(4, better).await;
    shop.rounds().await;
    let asked = shop.asked().await;
    let res = shop.wrong(asked["delivery"].clone()).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    shop.not_asked().await;
    assert!(shop.given_out().await);
}

/// A part of the album is there and stays what it is, whatever comes for the
/// rest.
#[tokio::test]
async fn refusing_what_came_for_the_rest_leaves_the_part_that_is_there() {
    let mut shop = shop(1).await;
    shop.own_half();
    shop.rounds().await;
    let open = shop.question().await;
    shop.choose(&open, FIRST).await;
    shop.rounds().await;
    shop.s.scan(&[(OK_COMPUTER, 2)]).await;
    assert_eq!(shop.at_noah().await, "partially_available");
    std::fs::remove_dir_all(shop.own()).ok();
    shop.s.m.env.app.clock.advance(chrono::TimeDelta::hours(25));
    let before = shop.unknown_files();
    shop.deliver(4, better).await;
    shop.rounds().await;
    let asked = shop.asked().await;
    let res = shop.wrong(asked["delivery"].clone()).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    shop.rounds().await;
    shop.s.scan(&[(OK_COMPUTER, 2)]).await;
    assert_eq!(shop.at_noah().await, "partially_available");
    assert_eq!(shop.unknown_files(), before);
}

/// Also when no file was read, the sorter knows whose they are.
#[tokio::test]
async fn an_own_folder_with_too_much_in_it_is_the_admins() {
    let mut shop = shop(1).await;
    shop.deliver(4, half).await;
    shop.rounds().await;
    bring(&shop.own().join("a/b/c/d/e"), 1, right);
    std::fs::write(shop.own().join(".done"), "").unwrap();
    shop.rounds().await;
    let asked = shop.asked().await;
    assert_eq!(asked["code"], "too_much", "{asked}");
    assert_eq!(asked["came"], "own");
    assert_eq!(asked["service"], Value::Null);
    is_outdated(&shop.wrong(asked["delivery"].clone()).await);
}

/// The sorter tries the admin's own files again now and then: the question
/// stays, and so does the time it was asked first.
#[tokio::test]
async fn a_question_stays_while_the_sorter_tries_again() {
    let mut shop = shop(1).await;
    shop.own_half();
    shop.rounds().await;
    let asked = shop.asked().await;
    let since = shop.s.questions().await[0]["since"].clone();
    shop.s.m.env.app.clock.advance(chrono::TimeDelta::hours(12));
    let number = &asked["delivery"];
    shop.takes(json!({ "status": "sorting", "delivery": number }), "open")
        .await;
    assert_eq!(shop.asked().await, asked);
    let again = json!({ "status": "unclear", "delivery": number, "code": asked["code"],
        "message": asked["message"], "findings": super::decisions::asks("later") });
    shop.takes(again, "open").await;
    assert_eq!(shop.s.questions().await[0]["since"], since);
    // Requests says the same, not that all is well.
    assert_eq!(shop.s.picked("attention").await.1, ["OK Computer"]);
    let entry = shop.s.entry("OK Computer").await;
    assert_eq!(entry["whereabouts"]["station"], "unclear", "{entry}");
}

/// The admin saw a question, and meanwhile the album came right.
#[tokio::test]
async fn a_late_answer_does_not_make_the_right_album_wrong() {
    let mut shop = shop(1).await;
    shop.unknown_files();
    shop.deliver(4, right).await;
    shop.rounds().await;
    let delivery = shop.asked().await["delivery"].clone();
    let open = shop.question().await;
    assert_eq!(shop.replace(&open).await.status, StatusCode::NO_CONTENT);
    shop.rounds().await;
    shop.moved_ago(chrono::TimeDelta::hours(2)).await;
    shop.s.scan(&[(OK_COMPUTER, 4)]).await;
    assert_eq!(shop.at_noah().await, "available");
    is_outdated(&shop.wrong(delivery).await);
    assert_eq!(shop.at_noah().await, "available");
    assert_eq!(shop.said().await, json!([]));
}

/// The best of what all services brought is not wanted either: they look
/// again at once, not on some later day.
#[tokio::test]
async fn refusing_the_best_that_came_has_the_album_searched_again() {
    let mut shop = shop(1).await;
    for time in 0..2 {
        let name = |n| match n {
            1 | 2 => right(n),
            _ => format!("0{n} - Something {time}.flac"),
        };
        shop.deliver(4, name).await;
        shop.rounds().await;
    }
    let asked = shop.asked().await;
    assert_eq!(asked["came"], "revived", "{asked}");
    assert_eq!(asked["service"], "First");
    assert!(!shop.given_out().await);
    let res = shop.wrong(asked["delivery"].clone()).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    shop.not_asked().await;
    assert!(shop.given_out().await);
    shop.rounds().await;
    shop.not_asked().await;
}

/// Asked about the best that came, the admin brings files that don't fit
/// either: then the question is about these.
#[tokio::test]
async fn own_files_are_not_the_best_the_services_brought() {
    let mut shop = shop(1).await;
    for time in 0..2 {
        let name = |n| match n {
            1 | 2 => right(n),
            _ => format!("0{n} - Something {time}.flac"),
        };
        shop.deliver(4, name).await;
        shop.rounds().await;
    }
    assert_eq!(shop.asked().await["came"], "revived");
    shop.own_half();
    shop.rounds().await;
    let asked = shop.asked().await;
    assert_eq!(asked["came"], "own", "{asked}");
    assert_eq!(asked["service"], Value::Null);
}

/// While better files are looked for, the album is there and not on the
/// list; what the sorter asks about others for it is asked all the same.
#[tokio::test]
async fn an_album_that_is_there_can_have_a_question_too() {
    let mut shop = shop(1).await;
    let run = shop.sorted().await;
    shop.s.scan(&[(OK_COMPUTER, 4)]).await;
    shop.says_ok("wrong-album", json!({ "reason": "poor", "run": run }))
        .await;
    bring(&shop.own(), 4, half);
    shop.rounds().await;
    let asked = shop.asked().await;
    assert_eq!(asked["available"], true, "{asked}");
    assert_eq!(asked["came"], "own");
    assert_eq!(asked["searching"], true);
    assert_eq!(shop.at_noah().await, "available");
    let open = shop.question().await;
    let res = shop.choose(&open, FIRST).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    shop.not_asked().await;
    // Of the admin's own files only what the album lacks is taken, and that
    // was their last word on better ones.
    let before = shop.content();
    shop.rounds().await;
    assert_eq!(shop.content(), before);
    assert_eq!(shop.said().await, json!([["poor", "done", null]]));
}

/// Folders that do not fit together are the fault of no album.
#[tokio::test]
async fn a_fault_of_the_set_up_is_told_once_at_the_sorter() {
    let (s, order) = super::rotation::wanted().await;
    s.waits(MOON_SHAPED_POOL).await;
    let second = s.order("A Moon Shaped Pool").await;
    let adapter = s.adapter("First").await;
    let sorter = s.sorter().await;
    s.has(&adapter).await;
    for id in [order, second] {
        s.says(&adapter, id, "delivered").await;
        let body = json!({ "status": "rejected", "code": "no_files", "message": "no folder" });
        s.reported(&sorter.key, id, body, "open").await;
    }
    assert_eq!(s.questions().await, [""; 0]);
    let items = s.of_kind("own_service_failed").await;
    let [item] = &items[..] else {
        panic!("one item: {items:?}");
    };
    assert_eq!(item["ownServiceRole"], "sorter");
    assert_eq!(item["code"], "no_files");
    assert_eq!(item["count"], 2);
    assert_eq!(item["settlesItself"], Value::Null);
    assert_eq!(item["albums"].as_array().unwrap().len(), 2);

    // What the sorter itself needs comes first: it may be why.
    let hello = json!({ "state": "attention", "message": "not mounted" });
    let req = post("/api/v1/acquisition/hello", hello);
    let res = s.send(as_service(req, &sorter.key)).await;
    assert!(res.status.is_success(), "{}", res.raw);
    let item = s.of_kind("own_service_failed").await.remove(0);
    assert_eq!(item["message"], "not mounted");
    assert_eq!(item["code"], Value::Null);
    assert_eq!(item["count"], 2);
}

#[tokio::test]
async fn what_a_service_could_not_get_is_named() {
    let (s, order) = super::rotation::wanted().await;
    let adapter = s.adapter("First").await;
    s.says(&adapter, order, "failed").await;
    let item = s.of_kind("own_service_failed").await.remove(0);
    assert_eq!(item["ownServiceRole"], "adapter");
    assert_eq!(item["code"], Value::Null);
    let album = &item["albums"][0];
    assert_eq!(album["acquisitionId"], order);
    assert_eq!(album["title"], "OK Computer");
    assert!(album["requestId"].is_number(), "{item}");

    // It tries again by itself: listed, but nobody is called for it.
    assert_eq!(item["settlesItself"], true);
    assert_eq!(s.calls().await, 0);
    // Unless it asks for the admin.
    for (state, settles) in [("attention", false), ("ready", true)] {
        let req = post("/api/v1/acquisition/hello", json!({ "state": state }));
        let res = s.send(as_service(req, &adapter.key)).await;
        assert!(res.status.is_success(), "{}", res.raw);
        let item = s.of_kind("own_service_failed").await.remove(0);
        assert_eq!(item["settlesItself"] == true, settles);
        assert_eq!(s.calls().await, u64::from(!settles));
    }

    s.says(&adapter, order, "delivered").await;
    s.m.env.app.clock.advance(chrono::TimeDelta::hours(2));
    let item = s.of_kind("albums_not_recognised").await.remove(0);
    assert_eq!(item["albums"], json!([album]));
}

/// The list of requests and the line in the Inbox.
#[tokio::test]
async fn what_starr_decided_by_itself_is_marked_and_counted() {
    let mut shop = shop(1).await;
    let list = async |s: &Setup, query: &str| {
        let res = s
            .admin(get(&format!("/api/v1/admin/requests{query}")))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body.as_array().unwrap().clone()
    };
    shop.deliver(4, half).await;
    assert_eq!(list(&shop.s, "").await[0].get("decided"), None);
    assert_eq!(list(&shop.s, "?decided=any").await.len(), 0);
    assert_eq!(shop.s.attention().await["decidedThisWeek"], Value::Null);
    shop.rounds().await;
    let marked = list(&shop.s, "?decided=week").await;
    assert_eq!(marked.len(), 1);
    assert_eq!(marked[0]["decided"]["kind"], "not_all_fit");
    let total = shop.s.attention().await;
    assert_eq!(
        total["decidedThisWeek"],
        json!({ "albums": 1, "replaced": 0 })
    );
    assert_eq!(total["total"], total["items"].as_array().unwrap().len());

    // Later it is still marked, but no news.
    shop.s.m.env.app.clock.advance(chrono::TimeDelta::days(8));
    assert_eq!(list(&shop.s, "?decided=week").await.len(), 0);
    assert_eq!(list(&shop.s, "?decided=any").await.len(), 1);
    assert_eq!(shop.s.attention().await["decidedThisWeek"], Value::Null);
}

/// Who let old files go, and how many: said once, whatever the sorter says
/// afterwards.
#[tokio::test]
async fn an_admins_word_on_old_files_stays_with_the_request() {
    let mut shop = shop(1).await;
    shop.unknown_files();
    shop.deliver(4, right).await;
    shop.rounds().await;
    let res = shop.replace(&shop.question().await).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let word = shop.decisions().await;
    let all = word.as_array().unwrap();
    assert_eq!(all.len(), 1, "{word}");
    assert_eq!(all[0]["kind"], "admin_replaced");
    assert_eq!(all[0]["by"], "root");
    assert_eq!(all[0]["old"]["count"], 2);
    assert_eq!(all[0]["old"]["first"].as_array().unwrap().len(), 2);
    assert!(all[0]["at"].is_string());

    shop.rounds().await;
    assert_eq!(shop.album().len(), 4);
    assert_eq!(shop.decisions().await, word);
    let detail = shop.detail().await;
    assert_eq!(detail["request"].get("decided"), None, "{detail}");
}

/// Nothing is marked that an admin said, or that simply fits.
#[tokio::test]
async fn an_album_that_fits_and_an_admins_word_are_no_decision() {
    let mut shop = shop(1).await;
    shop.own_half();
    shop.rounds().await;
    let open = shop.question().await;
    shop.choose(&open, FIRST).await;
    shop.rounds().await;
    let chose = shop.decisions().await[0].clone();
    assert_eq!(chose["kind"], "admin_chose");
    assert_eq!(chose["by"], "root");
    // Editions with as many tracks are told apart by it.
    assert_eq!(chose["edition"]["date"], "1997-06-16", "{chose}");
    let detail = shop.detail().await;
    assert_eq!(detail["request"].get("decided"), None, "{detail}");
}
