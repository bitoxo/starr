//! An admin says that an album is another edition: from the question which
//! there are to the new names and tags, with the real sorter.
#![cfg(unix)]

use super::interface::{SERVICES, as_service};
use super::sorting::{FIRST, SECOND, Shop, bring, right, shop};
use super::taking_back::{ALBUM, better};
use super::*;
use std::fs;

impl Shop {
    async fn editions(&self) -> Value {
        let path = format!("/api/v1/admin/acquisitions/{}/editions", self.order);
        let res = self.s.admin(get(&path)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    }

    /// Editions can be read a few times a minute.
    fn minute(&self) {
        self.s
            .m
            .env
            .app
            .clock
            .advance(chrono::TimeDelta::minutes(1));
    }

    /// What the sorter says once it was asked.
    async fn looked(&mut self) -> Value {
        self.minute();
        let asked = self.say("editions", json!({ "run": self.run().await }));
        let asked = asked.await;
        assert_eq!(asked.status, StatusCode::ACCEPTED, "{}", asked.raw);
        assert_eq!(self.editions().await["state"], "asked");
        self.rounds().await;
        self.editions().await
    }

    async fn take_for(&self, edition: &str) -> TestResponse {
        let body = json!({ "run": self.run().await, "edition": edition });
        self.say("edition", body).await
    }

    /// Asks, chooses, and waits for the files.
    async fn becomes(&mut self, edition: &str) {
        self.looked().await;
        let res = self.take_for(edition).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        self.minute();
        self.rounds().await;
        let last = self.said().await.as_array().unwrap().last().cloned();
        assert_eq!(last, Some(json!(["edition", "done", null])));
    }

    fn release_tags(&self) -> Vec<bool> {
        let folder = self.folders.music.join(ALBUM);
        let has = |name: String| {
            let bytes = fs::read(folder.join(name)).unwrap();
            bytes
                .windows(SECOND.len())
                .any(|at| at == SECOND.as_bytes())
        };
        self.album().into_iter().map(has).collect()
    }
}

fn offer<'a>(found: &'a Value, edition: &str) -> &'a Value {
    let mut all = found["editions"].as_array().unwrap().iter();
    let found = all.find(|offer| offer["edition"]["id"] == edition);
    found.unwrap()
}

/// Everything around the files stays: the request, the deliveries, and that
/// nobody looks for anything.
#[tokio::test]
async fn the_files_become_the_edition_an_admin_chooses() {
    let mut shop = shop(2).await;
    shop.sorted().await;
    let before = shop.content();
    assert_eq!(shop.release_tags(), [false; 4]);
    assert_eq!(shop.editions().await["state"], "none");

    let found = shop.looked().await;
    assert_eq!(found["state"], "known", "{found}");
    assert_eq!(
        (&found["there"], &found["until"]),
        (&json!(FIRST), &Value::Null)
    );
    assert_eq!(found["editionsKnown"], true);
    let first = offer(&found, FIRST);
    assert_eq!(
        (&first["current"], &first["fit"]),
        (&json!(true), &json!(4))
    );
    let second = offer(&found, SECOND);
    assert_eq!(second["current"], false);
    assert_eq!((&second["tracks"], &second["fit"]), (&json!(4), &json!(3)));
    assert_eq!(
        second["missing"]["first"],
        json!(["4 Something of its own"])
    );
    assert_eq!(second["left"]["first"], json!(["04 - Tone 4x.flac"]));
    assert_eq!(
        (&second["renamed"], &second["retitled"]),
        (&json!(0), &json!(0))
    );
    assert_eq!(second["edition"]["country"], "JP");
    // No key and no path of the sorter's own.
    assert!(second.get("plan").is_none(), "{second}");
    // Looking is nothing an admin decided.
    assert_eq!(shop.said().await, json!([]));

    let res = shop.take_for(SECOND).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["files"], "after_this_step");
    assert_eq!(shop.album().len(), 4, "only the sorter moves files");
    let mark = shop.s.mark("OK Computer").await;
    assert_eq!(mark.code(), "acquisitions.correction_open");
    shop.rounds().await;

    assert_eq!(shop.album().len(), 3);
    assert_eq!(shop.release_tags(), [true; 3]);
    assert!(shop.content().iter().all(|sound| before.contains(sound)));
    assert_eq!(shop.said().await, json!([["edition", "done", null]]));
    assert_eq!(shop.at_noah().await, "submitted");
    let wanted = shop.s.wanted(&shop.adapter, None).await;
    assert_eq!(wanted["orders"], json!([]), "nothing is fetched again");
    let detail = shop.detail().await;
    let files = &detail["files"][0];
    assert!(files["keptSince"].is_string(), "{detail}");
    assert_eq!(files["bin"]["same"], true);
    assert_eq!(files["bin"]["files"]["count"], 4);
    assert_eq!(detail["corrections"][0]["edition"], SECOND);
    let came = &detail["deliveries"][0];
    assert_eq!(
        (&came["refused"], &came["place"]),
        (&Value::Null, &json!("music"))
    );
    assert_eq!(shop.editions().await["state"], "none", "other files now");

    // And back: the same delivery, and no file of it is refused.
    shop.says_ok("put-back", json!({ "run": shop.run().await }))
        .await;
    shop.rounds().await;
    assert_eq!(shop.content(), before);
    assert_eq!(shop.release_tags(), [false; 4]);
    let detail = shop.detail().await;
    let came = &detail["deliveries"][0];
    assert_eq!(
        (&came["refused"], &came["place"]),
        (&Value::Null, &json!("music"))
    );
    assert_eq!(shop.at_noah().await, "submitted");
}

/// The file without a track comes back for the edition that has one.
#[tokio::test]
async fn the_next_edition_takes_what_the_last_one_had_no_track_for() {
    let mut shop = shop(2).await;
    shop.sorted().await;
    let before = shop.content();
    shop.becomes(SECOND).await;
    let found = shop.looked().await;
    assert_eq!(found["there"], SECOND);
    assert!(found["until"].is_string(), "{found}");
    let first = offer(&found, FIRST);
    assert_eq!((&first["fit"], &first["added"]), (&json!(4), &json!(1)));
    shop.becomes(FIRST).await;
    assert_eq!(shop.content(), before);
}

/// The next delivery is compared with the edition an admin chose, also if
/// they took it back; and those a wrong album was not are not refused.
#[tokio::test]
async fn later_deliveries_are_compared_with_the_edition_chosen() {
    let mut shop = shop(2).await;
    shop.sorted().await;
    shop.becomes(SECOND).await;
    let chosen = async |shop: &Shop| -> Value {
        let decisions = shop.decisions().await;
        let mut all = decisions.as_array().unwrap().iter();
        let last = all.rfind(|decided| decided["kind"] == "admin_chose");
        assert_eq!(last.unwrap()["by"], "root");
        last.unwrap()["edition"]["id"].clone()
    };
    assert_eq!(chosen(&shop).await, SECOND);
    shop.says_ok("put-back", json!({ "run": shop.run().await }))
        .await;
    shop.rounds().await;
    assert_eq!(chosen(&shop).await, FIRST);
}

/// As another edition, wrong files are as wrong: they go, are not taken again,
/// and return only as they were last.
#[tokio::test]
async fn wrong_files_stay_wrong_as_another_edition() {
    let mut shop = shop(2).await;
    shop.sorted().await;
    shop.becomes(SECOND).await;
    shop.says_ok("wrong-album", json!({ "run": shop.run().await }))
        .await;
    shop.rounds().await;
    assert_eq!(shop.album(), [""; 0]);
    let detail = shop.detail().await;
    assert_eq!(detail["files"][0]["bin"]["same"], false, "{detail}");
    let came = &detail["deliveries"][0];
    assert_eq!(
        (&came["refused"], &came["place"]),
        (&json!("wrong"), &json!("bin"))
    );
    shop.deliver(4, right).await;
    shop.rounds().await;
    assert_eq!(shop.album(), [""; 0]);
    // The word on another edition says nothing of these.
    shop.says_ok("put-back", json!({ "run": shop.run().await }))
        .await;
    shop.rounds().await;
    assert_eq!(shop.album().len(), 3);
    assert_eq!(shop.release_tags(), [true; 3]);
    let detail = shop.detail().await;
    let came = &detail["deliveries"][0];
    assert_eq!(
        (&came["refused"], &came["place"]),
        (&Value::Null, &json!("music"))
    );
}

/// A search for better files goes on, and ends without a question.
#[tokio::test]
async fn better_files_are_still_wanted_for_the_other_edition() {
    let mut shop = shop(2).await;
    let run = shop.sorted().await;
    shop.says_ok("wrong-album", json!({ "reason": "poor", "run": run }))
        .await;
    shop.becomes(SECOND).await;
    let said = json!([["poor", "open", null], ["edition", "done", null]]);
    assert_eq!(shop.said().await, said);
    let before = shop.content();
    // All of its tracks: they take the place of those that are there now,
    // which the admin saw before they were this edition.
    let whole = |n| match n {
        4 => "04 Something of its own.flac".to_owned(),
        n => better(n),
    };
    shop.deliver(4, whole).await;
    shop.rounds().await;
    let said = json!([["poor", "done", null], ["edition", "done", null]]);
    assert_eq!(shop.said().await, said, "{}", shop.detail().await);
    assert_eq!(shop.release_tags(), [true; 4]);
    assert_ne!(shop.content(), before);
}

/// Undoing a choice says nothing of the audio: what was refused stays so.
#[tokio::test]
async fn files_that_are_not_good_enough_stay_so_after_a_choice_is_undone() {
    let mut shop = shop(2).await;
    let run = shop.sorted().await;
    shop.says_ok("wrong-album", json!({ "reason": "poor", "run": run }))
        .await;
    shop.becomes(SECOND).await;
    shop.says_ok("put-back", json!({ "run": shop.run().await }))
        .await;
    shop.rounds().await;
    let before = shop.content();
    shop.deliver(4, right).await;
    shop.rounds().await;
    let decided = shop.decisions().await;
    let last = decided.as_array().unwrap().last().unwrap();
    assert_eq!(last["kind"], "rejected_before", "{decided}");
    assert_eq!(shop.said().await[0], json!(["poor", "open", null]));
    assert_eq!(shop.content(), before);
}

#[tokio::test]
async fn only_what_the_sorter_named_for_these_files_can_be_chosen() {
    let mut shop = shop(2).await;
    let run = shop.sorted().await;
    let refused = async |shop: &Shop, what: &str, body: Value, code: &str| {
        let res = shop.say(what, body).await;
        assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
        assert_eq!(res.code(), code);
    };
    let not_offered = "acquisitions.edition_not_offered";
    let choice = |edition: &str| json!({ "run": run, "edition": edition });
    refused(&shop, "edition", choice(SECOND), not_offered).await;
    let earlier = json!({ "run": uuid::Uuid::new_v4() });
    refused(&shop, "editions", earlier, "acquisitions.outdated").await;
    shop.looked().await;
    let unknown = uuid::Uuid::new_v4().to_string();
    refused(&shop, "edition", choice(&unknown), not_offered).await;
    let there = "acquisitions.edition_already_there";
    refused(&shop, "edition", choice(FIRST), there).await;
    let res = shop.say("edition", json!({ "edition": SECOND })).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Somebody puts a file there after the sorter looked.
    let own = shop.folders.music.join(ALBUM);
    bring(&own, 1, |_| "09 - Mine.flac".to_owned());
    fs::remove_file(own.join(".done")).unwrap();
    let before = shop.content();
    assert_eq!(shop.take_for(SECOND).await.status, StatusCode::OK);
    refused(
        &shop,
        "edition",
        choice(SECOND),
        "acquisitions.correction_open",
    )
    .await;
    shop.rounds().await;
    assert_eq!(
        shop.said().await,
        json!([["edition", "refused", "own_files"]])
    );
    assert_eq!(shop.content(), before);
    assert_eq!(shop.at_noah().await, "submitted");
    // What it was chosen from is no answer any more.
    assert_eq!(shop.editions().await["state"], "none");
    let found = shop.looked().await;
    assert_eq!(
        (&found["state"], &found["code"]),
        (&json!("refused"), &json!("own_files"))
    );
    refused(&shop, "edition", choice(SECOND), not_offered).await;

    fs::remove_file(own.join("09 - Mine.flac")).unwrap();
    shop.becomes(SECOND).await;
}

/// `MusicBrainz` has other tracks for it by the time the files are to move.
#[tokio::test]
async fn an_edition_that_is_another_by_now_is_not_carried_out() {
    let mut shop = shop(2).await;
    shop.sorted().await;
    shop.looked().await;
    assert_eq!(shop.take_for(SECOND).await.status, StatusCode::OK);
    let mut second = super::sorting::release(1, SECOND);
    second["media"][0]["tracks"][0]["title"] = "Tone 1x (live)".into();
    shop.s
        .only_editions(vec![super::sorting::release(0, FIRST), second])
        .await;
    sqlx::query("DELETE FROM catalog_cache")
        .execute(shop.s.m.env.app.state.db.pool())
        .await
        .unwrap();
    let before = shop.content();
    shop.rounds().await;
    assert_eq!(
        shop.said().await,
        json!([["edition", "refused", "changed"]])
    );
    assert_eq!(shop.content(), before);
}

/// An older sorter reads only `corrections`, where it would take a word it
/// does not know for trouble: it finds nothing new there.
#[tokio::test]
async fn only_the_sorter_hears_of_it_and_not_where_an_older_one_looks() {
    let mut shop = shop(2).await;
    let run = shop.sorted().await;
    let asked = shop.say("editions", json!({ "run": run })).await;
    assert_eq!(asked.status, StatusCode::ACCEPTED);
    let list = shop.s.wanted(&shop.key, None).await;
    assert!(list.get("corrections").is_none(), "{list}");
    let look = &list["otherEditions"][0];
    assert_eq!((&look["order"], &look["run"]), (&json!(shop.order), &run));
    assert!(look.get("choose").is_none());
    let path = format!(
        "/api/v1/acquisition/corrections/{}",
        look["id"].as_str().unwrap()
    );
    let other = shop.s.wanted(&shop.adapter, None).await;
    assert!(other.get("otherEditions").is_none(), "{other}");
    let read = async |shop: &Shop, key: &str| shop.s.send(as_service(get(&path), key)).await;
    let res = read(&shop, &shop.adapter).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = read(&shop, &shop.key).await;
    assert_eq!(res.body["order"]["title"], "OK Computer", "{}", res.raw);
    assert_eq!(res.body["editions"].as_array().unwrap().len(), 2);

    shop.rounds().await;
    // Answered, and nobody asks any more.
    let res = read(&shop, &shop.key).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert_eq!(shop.take_for(SECOND).await.status, StatusCode::OK);
    let list = shop.s.wanted(&shop.key, None).await;
    assert!(list.get("corrections").is_none(), "{list}");
    assert_eq!(list["otherEditions"][0]["choose"]["edition"], SECOND);

    // Nor do members.
    for what in ["editions", "edition"] {
        let path = format!("/api/v1/admin/acquisitions/{}/{what}", shop.order);
        let body = json!({ "run": run, "edition": SECOND });
        let res = shop.s.as_member(&shop.s.noah, post(&path, body)).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN);
    }

    // Without the sorter nobody could do it.
    let services = shop.s.admin(get(SERVICES)).await.body;
    let all = services.as_array().unwrap().iter();
    let mut sorter = all.filter(|one| one["role"] == "sorter");
    let path = format!("{SERVICES}/{}", sorter.next_back().unwrap()["id"]);
    assert!(shop.s.admin(delete(&path)).await.status.is_success());
    assert_eq!(shop.said().await, json!([["edition", "ended", null]]));
    let res = shop
        .say("editions", json!({ "run": shop.run().await }))
        .await;
    assert_eq!(res.code(), "acquisitions.no_sorter");
}
