//! What an admin takes back of what Starr decided about an album: from their
//! word to the files, with the real sorter.
#![cfg(unix)]

use super::arrived_wrong::ALL;
use super::interface::{SERVICES, as_service};
use super::rotation::wanted;
use super::sorting::{FIRST, Shop, bring, other, right, shop};
use super::*;
use std::fs;
use std::path::Path;
use uuid::Uuid;

pub const ALBUM: &str = "Radiohead/OK Computer (1997)";

/// Other files of each track than `right`, by their names.
pub fn better(n: u32) -> String {
    format!("0{n} Tone {n}x.flac")
}

/// Half of them are of the album.
pub fn half(n: u32) -> String {
    if n <= 2 { right(n) } else { other(n) }
}

impl Shop {
    pub async fn detail(&self) -> Value {
        let request = self.s.my_requests(&self.s.noah).await[0]["id"].clone();
        let path = format!("/api/v1/admin/requests/{request}");
        self.s.admin(get(&path)).await.body
    }

    pub async fn run(&self) -> Value {
        self.detail().await["files"][0]["run"].clone()
    }

    pub async fn say(&self, what: &str, body: Value) -> TestResponse {
        let path = format!("/api/v1/admin/acquisitions/{}/{what}", self.order);
        self.s.admin(post(&path, body)).await
    }

    pub async fn says_ok(&self, what: &str, body: Value) -> Value {
        let res = self.say(what, body).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    }

    /// Kind, state and code of everything an admin said.
    pub async fn said(&self) -> Value {
        let detail = self.detail().await;
        let all = detail["corrections"].as_array().unwrap().iter();
        all.map(|said| json!([said["kind"], said["state"], said["code"]]))
            .collect()
    }

    pub fn album(&self) -> Vec<String> {
        names(&self.folders.music.join(ALBUM))
    }

    /// The audio in the album's folder: how many different files.
    pub fn content(&self) -> Vec<Vec<u8>> {
        let folder = self.folders.music.join(ALBUM);
        let mut all: Vec<_> = names(&folder)
            .iter()
            .map(|name| fs::read(folder.join(name)).unwrap()[26..42].to_vec())
            .collect();
        all.sort();
        all
    }

    pub fn aside(&self) -> Vec<String> {
        names(&self.folders.incoming.join(".starr-returned"))
    }

    pub async fn at_noah(&self) -> String {
        self.s.state(&self.s.noah).await
    }

    /// The adapter brings it and the sorter sorts it.
    pub async fn sorted(&mut self) -> Value {
        self.deliver(4, right).await;
        self.rounds().await;
        assert_eq!(self.album().len(), 4);
        self.run().await
    }
}

fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten();
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Wrong files go to the bin at once, the album is wanted again, and the same
/// files are not taken again, whoever brings them. Then all of it is undone.
#[tokio::test]
async fn wrong_files_go_and_do_not_come_again_until_they_are_put_back() {
    let mut shop = shop(1).await;
    let run = shop.sorted().await;
    let before = shop.content();
    let old = shop
        .say(
            "wrong-album",
            json!({ "reason": "wrong", "run": Uuid::new_v4() }),
        )
        .await;
    assert_eq!(old.status, StatusCode::CONFLICT);
    assert_eq!(old.code(), "acquisitions.outdated");

    let said = shop.says_ok("wrong-album", json!({ "run": run })).await;
    assert_eq!(said["files"], "after_this_step");
    assert_eq!(shop.album().len(), 4, "only the sorter moves files");
    // Not twice, and nothing else before it is done.
    let again = shop.say("put-back", json!({ "run": run })).await;
    assert_eq!(again.status, StatusCode::CONFLICT, "{}", again.raw);
    // Nor has it arrived with files that are about to go.
    let mark = shop.s.mark("OK Computer").await;
    assert_eq!(mark.code(), "acquisitions.correction_open");
    shop.rounds().await;
    assert_eq!(shop.album(), [""; 0]);
    assert_eq!(shop.said().await, json!([["wrong", "done", null]]));
    // Said of the files in the folder, and of no delivery.
    assert_eq!(
        shop.detail().await["corrections"][0]["delivery"],
        Value::Null
    );
    assert_eq!(shop.at_noah().await, "submitted");
    let detail = shop.detail().await;
    assert_eq!(detail["corrections"][0]["by"], "root", "{detail}");
    assert_eq!(detail["files"][0]["bin"]["files"]["count"], 4, "{detail}");
    assert_eq!(detail["deliveries"][0]["refused"], "wrong");
    assert_eq!(detail["deliveries"][0]["place"], "bin");

    // The same ones, under other names.
    shop.deliver(4, right).await;
    shop.rounds().await;
    assert_eq!(shop.album(), [""; 0]);
    assert_eq!(shop.aside().len(), 1);
    let decided = shop.decisions().await;
    let last = decided.as_array().unwrap().last().unwrap();
    assert_eq!(last["kind"], "rejected_before", "{decided}");

    // The admin was mistaken.
    let run = shop.run().await;
    let said = shop.says_ok("put-back", json!({ "run": run })).await;
    assert_eq!(said["files"], "after_this_step");
    shop.rounds().await;
    assert_eq!(shop.content(), before);
    let detail = shop.detail().await;
    assert!(detail["files"][0]["keptSince"].is_string(), "{detail}");
    assert_eq!(detail["corrections"][1]["returned"], 4);
    let refused = detail["deliveries"].as_array().unwrap();
    assert!(
        refused.iter().all(|one| one["refused"].is_null()),
        "{detail}"
    );
    let wanted = shop.s.wanted(&shop.adapter, None).await;
    assert_eq!(wanted["orders"], json!([]), "nobody looks for it now");
}

/// Files that are not good enough stay until better ones are there.
#[tokio::test]
async fn poor_files_stay_until_better_ones_come() {
    let mut shop = shop(1).await;
    let run = shop.sorted().await;
    shop.s.scan(&[(OK_COMPUTER, 4)]).await;
    assert_eq!(shop.at_noah().await, "available");
    let before = shop.content();
    let said = shop
        .says_ok("wrong-album", json!({ "reason": "poor", "run": run }))
        .await;
    assert_eq!(
        (&said["files"], &said["lost"]),
        (&json!("none"), &json!([]))
    );
    let twice = shop.say("wrong-album", json!({ "reason": "poor" })).await;
    assert_eq!(twice.code(), "acquisitions.correction_open");
    shop.rounds().await;
    assert_eq!(shop.content(), before);
    let wanted = shop.s.wanted(&shop.adapter, None).await;
    assert_eq!(
        wanted["orders"][0]["again"]["reason"], "incomplete",
        "{wanted}"
    );

    // Half of it is something else: that goes back.
    shop.deliver(4, |n| if n <= 2 { better(n) } else { other(n) })
        .await;
    shop.rounds().await;
    assert_eq!(shop.content(), before);
    assert_eq!(shop.said().await, json!([["poor", "open", null]]));
    assert_eq!(shop.aside().len(), 1);
    assert_eq!(shop.at_noah().await, "available");

    // The only service had its two tries: it is asked again on another day.
    let mut wanted = shop.s.wanted(&shop.adapter, None).await;
    for _ in 0..7 {
        shop.s.m.env.app.clock.advance(chrono::TimeDelta::days(1));
        wanted = shop.s.wanted(&shop.adapter, None).await;
        if wanted["orders"][0]["id"] == shop.order {
            break;
        }
    }
    assert_eq!(wanted["orders"][0]["id"], shop.order, "{wanted}");
    shop.deliver(4, better).await;
    shop.rounds().await;
    assert_eq!(shop.album().len(), 4);
    assert_ne!(shop.content(), before);
    assert_eq!(shop.said().await, json!([["poor", "done", null]]));
    assert_eq!(shop.at_noah().await, "available");
    let wanted = shop.s.wanted(&shop.adapter, None).await;
    assert_eq!(wanted["orders"], json!([]), "{wanted}");

    // And back to the old ones.
    let run = shop.run().await;
    shop.says_ok("put-back", json!({ "run": run })).await;
    shop.rounds().await;
    assert_eq!(shop.content(), before);
}

/// What the sorter sent back is taken after all, as it is.
#[tokio::test]
async fn a_delivery_that_was_sent_back_is_taken_after_all() {
    let mut shop = shop(1).await;
    // Too much of something else: the sorter sends it back.
    shop.deliver(4, half).await;
    shop.rounds().await;
    assert_eq!(shop.album(), [""; 0]);
    let deliveries = shop.deliveries().await;
    let delivery = deliveries[0]["delivery"].clone();
    let decided = &deliveries[0]["decisions"][0];
    assert_eq!(decided["edition"]["id"], FIRST, "{deliveries}");
    assert_eq!(shop.aside().len(), 1);

    let none = shop.say("put-back", json!({ "delivery": 99 })).await;
    assert_eq!(none.code(), "acquisitions.cannot_take");
    let nothing = shop.say("put-back", json!({})).await;
    assert_eq!(nothing.status, StatusCode::UNPROCESSABLE_ENTITY);
    shop.says_ok("put-back", json!({ "delivery": delivery }))
        .await;
    shop.rounds().await;
    assert_eq!(shop.album().len(), 2);
    assert_eq!(shop.said().await, json!([["take", "done", null]]));
    let detail = shop.detail().await;
    assert!(detail["files"][0]["keptSince"].is_string(), "{detail}");
}

/// The files are gone from where they were set aside, or others are there.
#[tokio::test]
async fn a_delivery_that_is_gone_or_another_is_not_taken() {
    for gone in [true, false] {
        let mut shop = shop(1).await;
        shop.deliver(4, half).await;
        shop.rounds().await;
        let delivery = shop.deliveries().await[0]["delivery"].clone();
        let aside = shop.folders.incoming.join(".starr-returned");
        let folder = aside.join(&shop.aside()[0]);
        if gone {
            fs::remove_dir_all(&folder).unwrap();
        } else {
            fs::remove_file(folder.join(right(1))).unwrap();
            bring(&folder, 1, |n| format!("0{n} - Tone {n}x (not this).flac"));
        }
        shop.says_ok("put-back", json!({ "delivery": delivery }))
            .await;
        for _ in 0..3 {
            shop.rounds().await;
        }
        assert_eq!(shop.album(), [""; 0], "gone: {gone}");
        let said = shop.said().await;
        assert_eq!(said[0][1], "refused", "gone: {gone}, {said}");
        assert!(said[0][2].is_string());
        assert_eq!(shop.aside().len(), usize::from(!gone));
        assert_eq!(shop.at_noah().await, "submitted");
    }
}

/// Files changed since the sorter put them there: none of them moves.
#[tokio::test]
async fn files_somebody_changed_stay_where_they_are() {
    let mut shop = shop(1).await;
    let run = shop.sorted().await;
    let folder = shop.folders.music.join(ALBUM);
    let one = folder.join(&shop.album()[0]);
    bring(&shop.folders.bin.join("x"), 1, other);
    fs::copy(shop.folders.bin.join("x").join(other(1)), &one).unwrap();
    let before = shop.content();
    shop.says_ok("wrong-album", json!({ "run": run })).await;
    shop.rounds().await;
    assert_eq!(shop.content(), before);
    assert_eq!(shop.said().await, json!([["wrong", "refused", "changed"]]));
    // The album is wanted again all the same.
    assert_eq!(shop.at_noah().await, "submitted");
}

/// Adapters hear nothing of all this, and cannot say anything about it.
#[tokio::test]
async fn only_the_sorter_hears_what_to_move() {
    let mut shop = shop(1).await;
    let run = shop.sorted().await;
    shop.says_ok("wrong-album", json!({ "run": run })).await;
    let page = shop.s.wanted(&shop.key, None).await;
    let open = &page["corrections"][0];
    assert_eq!(
        (&open["kind"], &open["run"], &open["order"]),
        (&json!("wrong"), &run, &json!(shop.order))
    );
    let order = shop.order;
    let adapters = shop.s.wanted(&shop.adapter, None).await;
    assert_eq!(adapters.get("corrections"), None);
    let details = format!("/api/v1/acquisition/wanted/{order}");
    let theirs = shop.s.send(as_service(get(&details), &shop.adapter)).await;
    for field in ["refused", "take", "mayReplace"] {
        assert_eq!(theirs.body.get(field), None, "{}", theirs.raw);
    }

    let path = format!(
        "/api/v1/acquisition/corrections/{}",
        open["id"].as_str().unwrap()
    );
    let done = json!({ "state": "done", "returned": 0 });
    let tell = async |path: &str, body: &Value, key: &str| {
        shop.s.send(as_service(post(path, body.clone()), key)).await
    };
    assert_eq!(
        tell(&path, &done, &shop.adapter).await.status,
        StatusCode::FORBIDDEN
    );
    let refused = json!({ "state": "refused" });
    let without = tell(&path, &refused, &shop.key).await;
    assert_eq!(without.status, StatusCode::UNPROCESSABLE_ENTITY);
    let unknown = format!("/api/v1/acquisition/corrections/{}", Uuid::new_v4());
    let unknown = tell(&unknown, &done, &shop.key).await;
    assert_eq!(unknown.code(), "acquisition.correction_not_found");
    assert_eq!(tell(&path, &done, &shop.key).await.body["taken"], true);
    assert_eq!(tell(&path, &done, &shop.key).await.body["taken"], false);
}

/// Members can read none of it.
#[tokio::test]
async fn members_cannot_take_back() {
    let (s, order) = wanted().await;
    for what in ["wrong-album", "put-back"] {
        let path = format!("/api/v1/admin/acquisitions/{order}/{what}");
        let body = json!({ "run": Uuid::new_v4() });
        let res = s.as_member(&s.noah, post(&path, body.clone())).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN);
        let unknown = format!("/api/v1/admin/acquisitions/999/{what}");
        let res = s.admin(post(&unknown, body)).await;
        assert_eq!(res.code(), "acquisitions.not_found");
    }
}

/// Without a sorter nobody moves files: what was still to be done ends, and
/// the album is wanted again as before.
#[tokio::test]
async fn without_the_sorter_no_word_stays_open() {
    let mut shop = shop(1).await;
    let run = shop.sorted().await;
    shop.says_ok("wrong-album", json!({ "run": run })).await;
    let services = shop.s.admin(get(SERVICES)).await;
    let all = services.body.as_array().unwrap().iter();
    let mut id = all.filter(|x| x["role"] == "sorter").map(|x| &x["id"]);
    let id = id.next_back().unwrap();
    let gone = shop.s.admin(delete(&format!("{SERVICES}/{id}"))).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.raw);
    assert_eq!(shop.said().await, json!([["wrong", "ended", null]]));
    let back = shop.say("put-back", json!({ "run": run })).await;
    assert_eq!(back.code(), "acquisitions.nothing_to_put_back");
    assert_eq!(shop.album().len(), 4);
}

/// An older sorter says nothing of what it holds: the word on the album
/// counts as before, and no file is promised to move.
#[tokio::test]
async fn with_an_older_sorter_no_file_is_promised_to_move() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    let sorter = s.sorter().await;
    s.says(&first, order, "delivered").await;
    s.says(&sorter, order, "sorting").await;
    s.says(&sorter, order, "sorted").await;
    let path = format!("/api/v1/admin/acquisitions/{order}");
    let run = json!({ "run": Uuid::new_v4() });
    let back = s
        .admin(post(&format!("{path}/put-back"), run.clone()))
        .await;
    assert_eq!(back.code(), "acquisitions.nothing_to_put_back");
    let wrong = format!("{path}/wrong-album");
    let unseen = s.admin(post(&wrong, run)).await;
    assert_eq!(unseen.code(), "acquisitions.outdated");
    let said = s.admin(post(&wrong, json!({}))).await;
    assert_eq!(
        (&said.body["files"], &said.body["lost"]),
        (&json!("none"), &json!([]))
    );
    assert_eq!(s.has(&first).await, [order]);
    let odd = s.admin(post(&wrong, json!({ "reason": "ugly" }))).await;
    assert_eq!(odd.code(), "acquisitions.correction_invalid");
}

/// The bin keeps files for 30 days: the last day is not promised.
#[tokio::test]
async fn what_is_about_to_leave_the_bin_is_not_offered() {
    let mut shop = shop(1).await;
    let run = shop.sorted().await;
    shop.says_ok("wrong-album", json!({ "run": run })).await;
    shop.rounds().await;
    let run = shop.run().await;
    shop.s
        .sql("UPDATE acquisition_sorting SET bin = json_set(bin, '$.day', '2020-01-01')")
        .await;
    let late = shop.say("put-back", json!({ "run": run })).await;
    assert_eq!(late.code(), "acquisitions.nothing_to_put_back");
}

/// Files that moved are news for the music servers.
#[tokio::test]
async fn the_music_server_scans_after_files_moved() {
    let mut shop = shop(1).await;
    let run = shop.sorted().await;
    let due = async |shop: &Shop| {
        let state = &shop.s.m.env.app.state;
        let servers = state.db.server_scans(chrono::Utc::now()).await.unwrap();
        servers.iter().any(|server| server.due_at().is_some())
    };
    shop.s
        .sql("UPDATE library_scan SET settled_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')")
        .await;
    shop.s
        .sql(
            "INSERT OR IGNORE INTO library_scan (service_instance_id, settled_at)
              SELECT id, strftime('%Y-%m-%dT%H:%M:%fZ', 'now') FROM service_instance",
        )
        .await;
    assert!(!due(&shop).await);
    let clock = &shop.s.m.env.app.clock;
    clock.advance(chrono::TimeDelta::minutes(1));
    shop.says_ok("wrong-album", json!({ "run": run })).await;
    assert!(!due(&shop).await, "nothing has moved yet");
    shop.rounds().await;
    assert!(due(&shop).await);
}

/// Wrong files are in the folder, and the sorter asks about the right ones:
/// a word on the first is none on the others.
#[tokio::test]
async fn a_word_on_the_files_there_does_not_refuse_those_in_question() {
    let mut shop = shop(1).await;
    let run = shop.sorted().await;
    let wrong = shop.content();
    shop.says_ok("wrong-album", json!({})).await;
    shop.rounds().await;
    assert_eq!(shop.content(), wrong, "nobody said which files");
    shop.deliver(4, better).await;
    shop.rounds().await;
    let path = format!("/api/v1/admin/acquisitions/{}/sorting", shop.order);
    let asked = shop.s.admin(get(&path)).await;
    let told = shop.deliveries().await;
    assert_eq!(asked.body["code"], "already_there", "{told}");

    // Another delivery cannot be fetched into the folder of this one.
    let busy = shop
        .say("put-back", json!({ "delivery": 1, "run": run }))
        .await;
    assert_eq!(busy.status, StatusCode::CONFLICT, "{}", busy.raw);

    shop.says_ok("wrong-album", json!({ "run": run })).await;
    for _ in 0..3 {
        shop.rounds().await;
    }
    assert_eq!(shop.album().len(), 4);
    assert_ne!(shop.content(), wrong);
    let detail = shop.detail().await;
    let refused = detail["deliveries"].as_array().unwrap().iter();
    let refused: Vec<_> = refused.map(|one| one["refused"].clone()).collect();
    assert_eq!(refused, [json!("wrong"), Value::Null], "{detail}");
}

/// A delivery may take the place of files that are there only if the admin
/// saw them, and not while the sorter has another one.
#[tokio::test]
async fn a_delivery_taken_after_all_replaces_only_what_the_admin_saw() {
    let mut shop = shop(1).await;
    let run = shop.sorted().await;
    shop.says_ok("wrong-album", json!({ "reason": "poor", "run": run }))
        .await;
    // All of the album, but not as good: with a sample rate of 16 kHz.
    bring(&shop.incoming(), 4, better);
    for n in 1..=4 {
        let path = shop.incoming().join(better(n));
        let mut bytes = fs::read(&path).unwrap();
        (bytes[18], bytes[19], bytes[20]) = (0x03, 0xe8, bytes[20] & 0x0f);
        fs::write(path, bytes).unwrap();
    }
    shop.deliver(0, right).await;
    // It waits for the sorter.
    let wait = shop.say("wrong-album", json!({ "run": run })).await;
    assert_eq!(wait.code(), "acquisitions.files_in_use");
    let wait = shop
        .say("put-back", json!({ "delivery": 2, "run": run }))
        .await;
    assert_eq!(wait.status, StatusCode::CONFLICT);
    shop.rounds().await;
    let before = shop.content();
    let blind = shop.say("put-back", json!({ "delivery": 2 })).await;
    assert_eq!(blind.code(), "acquisitions.outdated", "{}", blind.raw);
    let body = json!({ "delivery": 2, "run": run });
    shop.says_ok("put-back", body).await;
    for _ in 0..3 {
        shop.rounds().await;
    }
    let said = shop.said().await;
    assert_eq!(said[1], json!(["take", "done", null]), "{said}");
    assert_eq!(shop.album().len(), 4);
    assert_ne!(shop.content(), before);
    let run = shop.run().await;
    shop.says_ok("put-back", json!({ "run": run })).await;
    shop.rounds().await;
    assert_eq!(shop.content(), before);
}

/// The files are good after all, or nobody wants the album any more: the
/// services stop looking for better ones.
#[tokio::test]
async fn the_search_for_better_files_can_end() {
    for arrived in [true, false] {
        let mut shop = shop(1).await;
        let run = shop.sorted().await;
        shop.s.scan(&[(OK_COMPUTER, 4)]).await;
        let blind = shop.say("wrong-album", json!({ "reason": "poor" })).await;
        assert_eq!(blind.code(), "acquisitions.outdated");
        shop.says_ok("wrong-album", json!({ "reason": "poor", "run": run }))
            .await;
        let wanted = shop.s.wanted(&shop.adapter, None).await;
        assert_eq!(wanted["orders"][0]["id"], shop.order, "{wanted}");
        if arrived {
            let path = format!("/api/v1/admin/wishlist/{}/arrived", shop.order);
            let res = shop.s.admin(post(&path, json!({}))).await;
            assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
        } else {
            shop.s
                .sql("UPDATE request_item SET decision = 'revoked'")
                .await;
        }
        let wanted = shop.s.wanted(&shop.adapter, None).await;
        assert_eq!(wanted["orders"], json!([]), "arrived: {arrived}");
        let ended = shop.s.stored_corrections().await;
        assert_eq!(ended, ["ended"], "arrived: {arrived}");
    }
}

impl Setup {
    async fn stored_corrections(&self) -> Vec<String> {
        sqlx::query_scalar("SELECT state FROM sorter_correction ORDER BY rowid")
            .fetch_all(self.m.env.app.state.db.pool())
            .await
            .unwrap()
    }
}

/// Without a sorter, what a service brings next is taken for the better one.
#[tokio::test]
async fn without_a_sorter_the_next_delivery_ends_the_search() {
    let (s, order) = wanted().await;
    let first = s.adapter("First").await;
    s.says(&first, order, "delivered").await;
    s.scan(&[(OK_COMPUTER, ALL)]).await;
    assert_eq!(s.state(&s.noah).await, "available");
    let path = format!("/api/v1/admin/acquisitions/{order}/wrong-album");
    let said = s.admin(post(&path, json!({ "reason": "poor" }))).await;
    assert_eq!(said.status, StatusCode::OK, "{}", said.raw);
    assert_eq!(s.has(&first).await, [order]);
    s.says(&first, order, "delivered").await;
    assert_eq!(s.stored_corrections().await, ["done"]);
    assert_eq!(s.has(&first).await, [0; 0]);
}

/// A question about a delivery that was to be taken: whoever starts the
/// album over does not want it.
#[tokio::test]
async fn starting_over_ends_what_was_to_be_taken() {
    let mut shop = shop(1).await;
    shop.deliver(4, half).await;
    shop.rounds().await;
    shop.says_ok("put-back", json!({ "delivery": 1 })).await;
    let res = shop.s.retry(shop.order).await;
    assert!(res.status.is_success(), "{}", res.raw);
    assert_eq!(shop.said().await, json!([["take", "ended", null]]));
}

/// An album Starr did not sort is there. What a service brings instead is
/// worse: nobody asks the admin about it, as the question would end the
/// search. The better files are asked about, as old ones are in the way.
#[tokio::test]
async fn worse_files_are_no_question_while_better_ones_are_wanted() {
    let mut shop = shop(1).await;
    let folder = shop.folders.music.join(ALBUM);
    bring(&folder, 4, |n| format!("0{n} - Old {n}.flac"));
    fs::remove_file(folder.join(".done")).unwrap();
    let before = shop.content();
    shop.s.scan(&[(OK_COMPUTER, ALL)]).await;
    assert_eq!(shop.at_noah().await, "available");
    shop.says_ok("wrong-album", json!({ "reason": "poor" }))
        .await;
    let asked = format!("/api/v1/admin/acquisitions/{}/sorting", shop.order);
    // As often as the only service may try.
    for name in [half, |n| if n <= 2 { better(n) } else { other(n) }] {
        let wanted = shop.s.wanted(&shop.adapter, None).await;
        if wanted["orders"][0]["id"] == shop.order {
            shop.deliver(4, name).await;
            shop.rounds().await;
        }
        let res = shop.s.admin(get(&asked)).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    }
    for _ in 0..9 {
        shop.s.m.env.app.clock.advance(chrono::TimeDelta::days(1));
        let wanted = shop.s.wanted(&shop.adapter, None).await;
        if wanted["orders"][0]["id"] == shop.order {
            break;
        }
    }
    shop.deliver(4, right).await;
    shop.rounds().await;
    let res = shop.s.admin(get(&asked)).await;
    assert_eq!(res.body["code"], "unknown_files", "{}", res.raw);
    assert_eq!(shop.content(), before);
    assert_eq!(shop.said().await, json!([["poor", "open", null]]));

    // They are another album: the one that is there stays, and so does the
    // search for a better one.
    shop.says_ok("wrong-album", json!({})).await;
    let res = shop.s.admin(get(&asked)).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert_eq!(shop.at_noah().await, "available");
    let said = json!([["poor", "open", null], ["wrong", "done", null]]);
    assert_eq!(shop.said().await, said);
    let last = shop.deliveries().await;
    let last = last.as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["refused"], "wrong", "{last}");
}
