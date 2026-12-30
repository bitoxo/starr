//! Old files that go for new ones, or settle a request, without a question:
//! what Starr leaves to the sorter, and how an admin takes it back.
#![cfg(unix)]

use super::interface::{WANTED, as_service};
use super::matching::second_server;
use super::sorting::{FIRST, SECOND, Shop, release, shop};
use super::taking_back::better;
use super::*;
use std::fs;

const LONGER: &str = "00000000-0000-4000-a000-000000000005";

/// The tracks of `FIRST` and one more.
fn longer() -> Value {
    let mut longer = release(0, LONGER);
    let tracks = longer["media"][0]["tracks"].as_array_mut().unwrap();
    let mut fifth = tracks[3].clone();
    fifth["position"] = json!(5);
    fifth["title"] = json!("Tone 5x");
    fifth["recording"]["id"] = json!("00000000-0000-4000-9000-000000000205");
    tracks.push(fifth);
    for (n, track) in (1..).zip(tracks) {
        track["id"] = json!(format!("00000005-0000-4000-8000-{n:012}"));
    }
    longer
}

/// `SECOND` has a track of its own at the end.
fn second(n: u32) -> String {
    match n {
        4 => "04 Something of its own.flac".to_owned(),
        n => better(n),
    }
}

impl Shop {
    /// The files of the album are from before it was wanted. `known`: the
    /// sorter put them there.
    async fn has_it_already(&mut self, known: bool) -> Vec<Vec<u8>> {
        self.sorted().await;
        for table in [
            "DELETE FROM acquisition_sorting",
            "DELETE FROM sorter_delivery",
            "DELETE FROM sorter_decision",
            "DELETE FROM acquisition_offer",
            "DELETE FROM acquisition_had",
            "DELETE FROM acquisition_delivery",
            "UPDATE acquisition SET source_tracks = NULL",
        ] {
            self.s.sql(table).await;
        }
        if !known {
            let notes = self.folders.music.join(".starr-sort/albums");
            fs::remove_dir_all(notes).unwrap();
        }
        let wanted = self.s.wanted(&self.adapter, None).await;
        assert_eq!(wanted["orders"][0]["id"], self.order, "{wanted}");
        self.content()
    }

    async fn leave(&self) -> Option<Vec<String>> {
        let db = &self.s.m.env.app.state.db;
        db.old_files(self.order).await.unwrap()
    }

    /// Nobody is to fetch it, and it waits for the music server.
    async fn assert_settled(&self) {
        let wanted = self.s.wanted(&self.adapter, None).await;
        assert_eq!(wanted["orders"], json!([]), "{wanted}");
        assert_eq!(self.at_noah().await, "submitted");
        let at = self.s.entry("OK Computer").await["whereabouts"].clone();
        assert_eq!(at["station"], "waiting_for_server", "{at}");
    }
}

#[tokio::test]
async fn old_files_go_where_nothing_is_lost_and_can_be_put_back() {
    for known in [true, false] {
        let mut shop = shop(1).await;
        shop.s
            .only_editions(vec![release(0, FIRST), longer()])
            .await;
        let before = shop.has_it_already(known).await;
        assert_eq!(shop.leave().await.unwrap(), ["navidrome"]);
        shop.deliver(5, better).await;
        shop.rounds().await;
        assert_eq!(shop.album().len(), 5, "{}", shop.deliveries().await);
        shop.assert_settled().await;
        let decided = shop.decisions().await;
        assert_eq!(decided[0]["kind"], "replaced_old", "{decided}");
        assert_eq!(decided[0]["edition"]["id"], LONGER);
        assert_eq!(decided[0]["others"][0]["id"], FIRST);
        assert_eq!(decided[0]["old"]["count"], 4);
        let came = shop.deliveries().await[0].clone();
        assert_eq!(came["place"], "music");

        shop.says_ok("put-back", json!({ "run": shop.run().await }))
            .await;
        shop.rounds().await;
        assert_eq!(shop.content(), before);
        assert_eq!(shop.said().await, json!([["put_back", "done", null]]));
        let detail = shop.detail().await;
        assert!(detail["files"][0]["keptSince"].is_string(), "{detail}");
        // From now on, only on an admin's word.
        assert_eq!(shop.leave().await, Some(Vec::new()));
    }
}

#[tokio::test]
async fn old_files_that_are_the_whole_album_settle_the_request() {
    let mut shop = shop(2).await;
    let before = shop.has_it_already(true).await;
    shop.deliver(4, second).await;
    shop.rounds().await;
    assert_eq!(shop.content(), before);
    shop.assert_settled().await;
    let came = shop.deliveries().await[0].clone();
    assert_eq!(
        (&came["place"], &came["refused"]),
        (&Value::Null, &Value::Null)
    );
    let decided = &came["decisions"][0];
    assert_eq!(
        (&decided["kind"], &decided["reason"]),
        (&json!("kept_old"), &json!("other_tracks")),
        "{came}"
    );
    assert_eq!(decided["edition"]["id"], SECOND);
    assert_eq!(decided["others"][0]["id"], FIRST);
    assert_eq!(shop.aside().len(), 1);

    // The admin wants the others, and then the old ones again.
    let body = json!({ "delivery": came["delivery"], "run": shop.run().await });
    shop.says_ok("put-back", body).await;
    shop.rounds().await;
    assert_ne!(shop.content(), before);
    assert_eq!(shop.said().await, json!([["take", "done", null]]));
    shop.assert_settled().await;
    let came = shop.deliveries().await;
    let last = came.as_array().unwrap().last().unwrap();
    assert_eq!(last["place"], "music", "{came}");
    shop.says_ok("put-back", json!({ "run": shop.run().await }))
        .await;
    shop.rounds().await;
    assert_eq!(shop.content(), before);

    // The music server has what stayed: that is what was wanted.
    shop.s.scan(&[(OK_COMPUTER, 4)]).await;
    assert_eq!(shop.at_noah().await, "available");
}

/// Old files Starr has no record of: the admin is shown all of them first.
#[tokio::test]
async fn what_was_set_aside_can_be_taken_for_files_from_before_starr() {
    let mut shop = shop(2).await;
    let before = shop.has_it_already(false).await;
    shop.deliver(4, second).await;
    shop.rounds().await;
    shop.assert_settled().await;
    let delivery = shop.deliveries().await[0]["delivery"].clone();
    shop.says_ok("put-back", json!({ "delivery": delivery }))
        .await;
    shop.rounds().await;
    assert_eq!(shop.content(), before);
    assert_eq!(shop.said().await, json!([["take", "open", null]]));
    let path = format!("/api/v1/admin/acquisitions/{}/sorting", shop.order);
    let asked = shop.s.admin(get(&path)).await.body;
    let files = &asked["question"]["replacement"]["files"];
    assert_eq!(files.as_array().map(Vec::len), Some(4), "{asked}");
    let card = shop.asked().await;
    assert_eq!(card["came"], "taken", "{card}");
    let agree = json!({ "question": asked["question"]["id"] });
    let res = shop.s.admin(post(&format!("{path}/replace"), agree)).await;
    assert!(res.status.is_success(), "{}", res.raw);
    shop.rounds().await;
    assert_ne!(shop.content(), before);
    assert_eq!(shop.said().await, json!([["take", "done", null]]));
}

/// Asked about the old files, the admin has enough of the delivery.
#[tokio::test]
async fn a_delivery_taken_after_all_can_go_back_while_it_is_in_question() {
    let mut shop = shop(2).await;
    let before = shop.has_it_already(false).await;
    shop.deliver(4, second).await;
    shop.rounds().await;
    let delivery = shop.deliveries().await[0]["delivery"].clone();
    shop.says_ok("put-back", json!({ "delivery": delivery }))
        .await;
    shop.rounds().await;
    let card = shop.asked().await;
    shop.says_ok("wrong-album", json!({ "delivery": card["delivery"] }))
        .await;
    shop.not_asked().await;
    assert_eq!(shop.said().await[0], json!(["take", "ended", null]));
    shop.rounds().await;
    shop.not_asked().await;
    assert_eq!(shop.content(), before);
}

/// An incomplete one never takes the place of a whole album; and what cannot
/// be taken any more leaves the request as it was: settled.
#[tokio::test]
async fn a_delivery_that_cannot_be_taken_changes_nothing() {
    let mut shop = shop(1).await;
    shop.s
        .only_editions(vec![release(0, FIRST), longer()])
        .await;
    let before = shop.has_it_already(true).await;
    // Track 5 is there, and track 1 is not.
    let without_first = |n| better(n + 1);
    shop.deliver(4, without_first).await;
    shop.rounds().await;
    let came = shop.deliveries().await[0].clone();
    assert_eq!(came["decisions"][0]["reason"], "incomplete", "{came}");
    let body = json!({ "delivery": came["delivery"], "run": shop.run().await });
    let res = shop.say("put-back", body).await;
    assert_eq!(res.code(), "acquisitions.cannot_take");
    shop.assert_settled().await;
    assert_eq!(shop.content(), before);

    let mut shop = self::shop(2).await;
    let before = shop.has_it_already(true).await;
    shop.deliver(4, second).await;
    shop.rounds().await;
    let aside = shop.folders.incoming.join(".starr-returned");
    fs::remove_dir_all(aside.join(&shop.aside()[0])).unwrap();
    let delivery = shop.deliveries().await[0]["delivery"].clone();
    let body = json!({ "delivery": delivery, "run": shop.run().await });
    shop.says_ok("put-back", body).await;
    for _ in 0..3 {
        shop.rounds().await;
    }
    assert_eq!(shop.said().await, json!([["take", "refused", "gone"]]));
    assert_eq!(shop.content(), before);
    shop.assert_settled().await;
}

/// Old files an admin did not want settle nothing: the services go on.
#[tokio::test]
async fn old_files_an_admin_refused_settle_nothing() {
    for reason in ["wrong", "poor", "start over"] {
        let mut shop = shop(2).await;
        shop.has_it_already(true).await;
        shop.deliver(4, second).await;
        shop.rounds().await;
        shop.assert_settled().await;
        let delivery = shop.deliveries().await[0]["delivery"].clone();
        let run = shop.run().await;
        if reason == "start over" {
            shop.s
                .sql("UPDATE acquisition_sorting SET refused_at = '2999-01-01T00:00:00.000Z'")
                .await;
        } else {
            shop.says_ok("wrong-album", json!({ "reason": reason, "run": run }))
                .await;
        }
        shop.rounds().await;
        let aside = shop.folders.incoming.join(".starr-returned");
        for name in shop.aside() {
            fs::remove_dir_all(aside.join(name)).unwrap();
        }
        let body = json!({ "delivery": delivery, "run": shop.run().await });
        shop.says_ok("put-back", body).await;
        for _ in 0..3 {
            shop.rounds().await;
        }
        let said = shop.said().await;
        let last = said
            .as_array()
            .unwrap()
            .iter()
            .any(|said| said[1] == "refused");
        assert!(last, "{said}");
        let wanted = shop.s.wanted(&shop.adapter, None).await;
        assert_eq!(wanted["orders"][0]["id"], shop.order, "{reason}: {wanted}");
    }
}

/// Every word of an admin on the album takes the decision from the sorter.
#[tokio::test]
async fn an_admins_word_outranks_what_the_sorter_may_decide() {
    let mut shop = shop(2).await;
    let run = shop.sorted().await;
    let all = Some(vec!["navidrome".to_owned()]);
    assert_eq!(shop.leave().await, all);
    let _second = second_server(&shop.s).await;
    assert_eq!(shop.leave().await, all, "each kind once");
    shop.s
        .sql("UPDATE service_instance SET adapter_type = 'emby' WHERE name = 'Second'")
        .await;
    let both = Some(vec!["emby".to_owned(), "navidrome".to_owned()]);
    assert_eq!(shop.leave().await, both);

    // Another order for the album: there is one folder.
    shop.s
        .sql(
            "INSERT INTO acquisition (id, catalog_item_id, category, state, created_at, updated_at,
                                      quality_profile_id, root_folder_path)
             SELECT 900, catalog_item_id, category, 'cancelled', created_at, updated_at,
                    quality_profile_id, root_folder_path FROM acquisition",
        )
        .await;
    for (told, leave) in [
        ("kept_since = '2020-01-01T00:00:00.000Z'", Some(Vec::new())),
        ("kept_since = NULL, revived = 1", None),
        ("revived = NULL", both),
    ] {
        let told = format!("UPDATE acquisition_sorting SET {told}");
        shop.s.sql(told.leak()).await;
        let of_other = shop.s.m.env.app.state.db.old_files(900).await.unwrap();
        assert_eq!(of_other, leave);
    }
    shop.s.sql("DELETE FROM acquisition WHERE id = 900").await;

    shop.s
        .sql("DELETE FROM service_role WHERE kind = 'consume' AND category = 'music'")
        .await;
    assert_eq!(shop.leave().await, Some(Vec::new()), "nobody can tell");

    // Open words of every kind, on this order or another for the album.
    for kind in ["poor", "wrong", "put_back", "take", "edition"] {
        sqlx::query(
            "INSERT INTO sorter_correction (id, acquisition_id, kind, by_name, at, state)
             VALUES ('x', ?, ?, 'root', '2026-01-01T00:00:00.000Z', 'open')",
        )
        .bind(shop.order)
        .bind(kind)
        .execute(shop.s.m.env.app.state.db.pool())
        .await
        .unwrap();
        assert_eq!(shop.leave().await, None, "{kind}");
        shop.s
            .sql("UPDATE sorter_correction SET state = 'done'")
            .await;
        assert_eq!(shop.leave().await, Some(Vec::new()), "{kind}");
        shop.s.sql("DELETE FROM sorter_correction").await;
    }
    for told in [
        "UPDATE acquisition_sorting SET wrong_since = '2020-01-01T00:00:00.000Z'",
        "UPDATE acquisition_sorting SET wrong_since = NULL, refused_at = '2999-01-01T00:00:00.000Z'",
        "UPDATE acquisition_sorting SET refused_at = NULL, revived = 1",
    ] {
        shop.s.sql(told).await;
        assert_eq!(shop.leave().await, None, "{told}");
    }
    shop.s
        .sql("UPDATE acquisition_sorting SET revived = NULL")
        .await;
    assert_eq!(shop.leave().await, Some(Vec::new()));

    // Adapters hear nothing of it.
    shop.says_ok("wrong-album", json!({ "reason": "poor", "run": run }))
        .await;
    let details = format!("{WANTED}/{}", shop.order);
    let theirs = shop.s.send(as_service(get(&details), &shop.adapter)).await;
    assert_eq!(theirs.status, StatusCode::OK, "{}", theirs.raw);
    assert_eq!(theirs.body.get("oldFiles"), None);
}

/// An admin says something while the sorter is about to report that the old
/// files stay: it hears that, and does not get its way.
#[tokio::test]
async fn a_late_word_that_old_files_stay_does_not_count() {
    let mut shop = shop(2).await;
    shop.has_it_already(true).await;
    shop.deliver(4, second).await;
    let order = shop.order;
    let sorting = json!({ "status": "sorting", "delivery": 1 });
    let res = shop.s.report(&shop.key, order, sorting).await;
    assert_eq!(res.body["oldFiles"], json!({ "servers": ["navidrome"] }));
    let edition = |id: &str| json!({ "id": id, "date": null, "tracks": 4, "fit": 4 });
    let kept = |decision: Value| {
        json!({
            "status": "sorted", "delivery": 1, "decision": decision,
            "album": { "edition": FIRST, "tracks": 4, "missing": { "count": 0, "first": [] } },
            "decisions": [{ "kind": "kept_old", "files": 4, "edition": edition(SECOND),
                            "others": [edition(FIRST)], "reason": "worse",
                            "old": { "count": 1, "first": ["x.flac"] } }],
        })
    };
    let open = "INSERT INTO sorter_correction (id, acquisition_id, kind, by_name, at, state)
                SELECT 'x', id, 'poor', 'root', '2026-01-01T00:00:00.000Z', 'open' FROM acquisition";
    shop.s.sql(open).await;
    let key = shop.key.clone();
    let withdrawn = async |shop: &Shop, body: Value| {
        shop.s.reported(&key, order, body, "withdrawn").await;
        let told = shop.decisions().await;
        assert_eq!(told, json!([]));
    };
    withdrawn(&shop, kept(Value::Null)).await;
    shop.s.sql("DELETE FROM sorter_correction").await;
    // An answer the sorter does not know.
    shop.s
        .sql("UPDATE acquisition_sorting SET decision = 'one'")
        .await;
    withdrawn(&shop, kept(Value::Null)).await;
    shop.s
        .reported(&shop.key, order, kept(json!("one")), "open")
        .await;
    shop.assert_settled().await;
}
