//! The edition the sorter put into the music folder says how many tracks the
//! album has, whatever the usual one has.
#![cfg(unix)]

use super::sorting::{FIRST, Shop, bring, right, shop};
use super::*;
use chrono::TimeDelta;

/// A shop with an edition of four tracks, while the usual one has `usual`.
async fn usual(usual: u32) -> Shop {
    let shop = Box::pin(shop(1)).await;
    shop.usual(usual).await;
    shop
}

impl Shop {
    async fn usual(&self, tracks: u32) {
        sqlx::query("UPDATE catalog_item SET metadata = json_set(metadata, '$.trackCount', ?) WHERE kind = 'album'")
            .bind(tracks)
            .execute(self.s.m.env.app.state.db.pool())
            .await
            .unwrap();
    }

    async fn state(&self) -> String {
        let journey = self.s.journey(&self.s.noah).await;
        journey["state"].as_str().unwrap().to_owned()
    }

    /// On the wishlist: state, tracks there and expected, and the next step.
    async fn stands(&self) -> Value {
        let e = self.s.entry("OK Computer").await;
        json!([
            e["state"],
            e["tracks"]["have"],
            e["tracks"]["total"],
            e["whereabouts"]["nextStep"]
        ])
    }

    async fn shows(&self, tracks: u32) {
        self.s.scan(&[(OK_COMPUTER, tracks)]).await;
    }

    /// The admin's own files: tracks `from` to four.
    async fn bring_own(&mut self, from: u32) {
        let own = self
            .folders
            .incoming
            .join("own")
            .join(self.order.to_string());
        bring(&own, 4, right);
        for n in 1..from {
            std::fs::remove_file(own.join(right(n))).unwrap();
        }
        self.rounds().await;
    }
}

#[tokio::test]
async fn an_edition_with_holes_is_not_there_however_many_tracks_the_usual_one_has() {
    let mut shop = usual(2).await;
    shop.deliver(3, right).await;
    shop.rounds().await;
    shop.shows(3).await;
    let rest = json!(["partially_available", 3, 4, "bring_the_rest"]);
    assert_eq!(shop.stands().await, rest);
    let entry = shop.s.entry("OK Computer").await;
    let missing = entry["report"]["message"].as_str().unwrap();
    assert!(missing.ends_with("Missing: 4 Tone 4x"), "{missing}");
}

#[tokio::test]
async fn a_whole_edition_is_there_though_the_usual_one_has_more_tracks() {
    let mut shop = usual(5).await;
    shop.deliver(4, right).await;
    shop.rounds().await;
    shop.shows(3).await;
    // The server is not through with it.
    assert_eq!(
        shop.stands().await,
        json!(["partially_available", 3, 4, null])
    );
    shop.shows(4).await;
    assert_eq!(shop.state().await, "available");
}

impl Shop {
    /// The sorter, by its reports alone, puts files into the music folder:
    /// an edition with so many tracks, some of which are missing. It takes
    /// what was delivered, else the admin's own files.
    async fn sorts(&self, tracks: u32, missing: u32) {
        let album = json!({ "edition": FIRST, "tracks": tracks,
                            "missing": { "count": missing, "first": [] } });
        self.says(json!({ "status": "sorting" })).await;
        self.says(json!({ "status": "sorted", "album": album }))
            .await;
    }

    async fn withdraw(&self) {
        let s = &self.s;
        let id = s.my_requests(&s.noah).await[0]["id"].clone();
        let body = json!({ "requests": [{ "id": id, "memberId": s.noah.id }], "reason": "no" });
        let res = s.admin(post("/api/v1/admin/requests/revoke", body)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }

    async fn says(&self, body: Value) {
        self.s.reported(&self.key, self.order, body, "open").await;
    }

    async fn asks(&self, what: &str) {
        let path = format!("/api/v1/admin/acquisitions/{}/{what}", self.order);
        let res = self.s.admin(post(&path, json!({}))).await;
        assert!(res.status.is_success(), "{}", res.raw);
    }

    /// What an adapter is asked for: tracks, and how many are there.
    async fn asked_for(&self, key: &str) -> Value {
        let page = self.s.wanted(key, None).await;
        let order = &page["orders"][0];
        json!([order["tracks"], order["tracksOnServer"]])
    }

    /// As its own page and the artist's say it.
    async fn on_pages(&self, who: &Member) -> (Value, Value) {
        let album = format!("/api/v1/albums/{OK_COMPUTER}");
        let album = self.s.as_member(who, get(&album)).await;
        let artist = format!("/api/v1/artists/{RADIOHEAD}");
        let artist = self.s.as_member(who, get(&artist)).await;
        let listed = artist.body["albums"].as_array().unwrap().iter();
        let mut listed = listed.filter(|a| a["id"] == OK_COMPUTER);
        let listed = listed.next().unwrap()["status"].clone();
        (album.body["status"].clone(), listed)
    }
}

fn both(status: &str) -> (Value, Value) {
    (json!(status), json!(status))
}

#[tokio::test]
async fn the_rest_of_an_edition_makes_it_whole() {
    let mut shop = usual(2).await;
    shop.deliver(3, right).await;
    shop.rounds().await;
    shop.shows(3).await;
    assert_eq!(shop.stands().await[3], "bring_the_rest");
    shop.bring_own(4).await;
    // Nothing is left to bring, before the server shows it.
    let scan = json!(["partially_available", 3, 4, null]);
    assert_eq!(shop.stands().await, scan);
    shop.shows(4).await;
    assert_eq!(shop.state().await, "available");
}

/// Old files beside the new ones, or another music server with more.
#[tokio::test]
async fn more_tracks_than_the_edition_has_fill_no_hole() {
    let shop = usual(11).await;
    shop.sorts(18, 5).await;
    let (second, _server) = matching::second_server(&shop.s).await;
    second
        .state()
        .scan(OK_COMPUTER, "Album", Some(OK_COMPUTER), 24);
    shop.shows(9).await;
    let rest = json!(["partially_available", 13, 18, "bring_the_rest"]);
    assert_eq!(shop.stands().await, rest);
    assert_eq!(
        shop.on_pages(&shop.s.noah).await,
        both("partially_available")
    );
    let mine = shop.s.my_requests(&shop.s.noah).await;
    let steps = &mine[0]["items"][0]["journey"];
    assert!(steps.to_string().contains(r#""total":18"#), "{steps}");
    // All of it is there on one of them.
    shop.sorts(18, 0).await;
    shop.shows(9).await;
    assert_eq!(shop.state().await, "available");
}

#[tokio::test]
async fn another_edition_brings_its_own_number() {
    let shop = usual(11).await;
    shop.sorts(18, 5).await;
    shop.shows(13).await;
    assert_eq!(shop.stands().await[2], 18);
    // Added to, or replaced on the admin's word: the last word counts.
    shop.sorts(12, 1).await;
    assert_eq!(shop.stands().await[2], 12);
    shop.sorts(10, 0).await;
    shop.shows(10).await;
    assert_eq!(shop.state().await, "available");
}

#[tokio::test]
async fn files_nobody_wants_leave_no_number() {
    for what in ["wrong-album", "retry"] {
        let shop = usual(11).await;
        shop.sorts(18, 5).await;
        shop.asks(what).await;
        assert_eq!(shop.asked_for(&shop.adapter).await[0], 11, "{what}");
        // Late, on files that are not wanted.
        let late = json!({ "status": "sorted", "delivery": 1,
            "album": { "edition": FIRST, "tracks": 18, "missing": { "count": 5, "first": [] } } });
        shop.s
            .reported(&shop.key, shop.order, late, "withdrawn")
            .await;
        assert_eq!(shop.asked_for(&shop.adapter).await[0], 11, "{what}");
        shop.s
            .reported(
                &shop.adapter,
                shop.order,
                json!({ "status": "delivered" }),
                "open",
            )
            .await;
        shop.sorts(10, 0).await;
        shop.shows(10).await;
        assert_eq!(shop.state().await, "available", "{what}");
    }
}

/// The server still shows more files than the usual edition has.
#[tokio::test]
async fn a_wrong_album_leaves_no_number_once_it_was_there() {
    let shop = usual(11).await;
    let s = &shop.s;
    shop.sorts(13, 0).await;
    shop.shows(13).await;
    assert_eq!(shop.state().await, "available");
    s.is_wrong(shop.order).await;
    assert_eq!(shop.asked_for(&shop.adapter).await, json!([11, 0]));
    shop.shows(13).await;
    s.run("acquisitions.sync").await;
    assert_eq!(shop.state().await, "submitted");
    assert_ne!(shop.on_pages(&s.noah).await, both("available"));
    assert_eq!(shop.asked_for(&shop.adapter).await, json!([11, 0]));

    // The right files, of another edition than the usual one.
    s.catch_up();
    let delivered = json!({ "status": "delivered" });
    s.reported(&shop.adapter, shop.order, delivered, "open")
        .await;
    shop.sorts(12, 0).await;
    s.run("acquisitions.sync").await;
    assert_eq!(shop.state().await, "submitted", "not read since");
    shop.shows(10).await;
    let stands = json!(["partially_available", 10, 12, null]);
    assert_eq!(shop.stands().await, stands);
    shop.shows(12).await;
    assert_eq!(shop.state().await, "available");
}

/// Nobody wants it any more: it is still the wrong one, for whoever asks next.
/// Another source brings files of its own.
#[tokio::test]
async fn a_wrong_album_stays_wrong_without_its_request() {
    for elsewhere in [false, true] {
        let shop = usual(11).await;
        let s = &shop.s;
        shop.sorts(13, 0).await;
        shop.shows(13).await;
        s.is_wrong(shop.order).await;
        shop.withdraw().await;
        shop.shows(13).await;
        assert_ne!(shop.on_pages(&s.m.mia).await, both("available"));
        if elsewhere {
            let (_lidarr, server) = fake_lidarr().await;
            let lidarr = s.add_lidarr(&server.uri()).await;
            s.lidarr_as_source(lidarr).await;
        }
        s.catch_up();
        s.listed(&s.m.mia, OK_COMPUTER).await;
        shop.shows(13).await;
        s.run("acquisitions.sync").await;
        if elsewhere {
            // Whether it has taken the order by now is a matter of time.
            s.sql(
                "UPDATE acquisition SET state = 'pending', submitted_at = NULL
                 WHERE service_instance_id IN
                     (SELECT id FROM service_instance WHERE adapter_type = 'lidarr')",
            )
            .await;
            assert_ne!(shop.on_pages(&s.m.mia).await, both("available"));
            s.sql(
                "UPDATE acquisition SET state = 'submitted',
                     submitted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                 WHERE submitted_at IS NULL",
            )
            .await;
            assert_eq!(shop.on_pages(&s.m.mia).await, both("available"));
        } else {
            assert_eq!(s.my_requests(&s.m.mia).await[0]["state"], "submitted");
            let page = s.wanted(&shop.key, None).await;
            assert_eq!(page["orders"], json!([]), "nothing to sort yet");
            s.catch_up();
            let delivered = json!({ "status": "delivered" });
            s.reported(&shop.adapter, shop.order, delivered, "open")
                .await;
            let again = async || s.wanted(&shop.key, None).await["orders"][0]["again"].clone();
            assert_eq!(again().await["reason"], "wrong_album");
            shop.sorts(12, 1).await;
            s.catch_up();
            shop.says(json!({ "status": "sorting" })).await;
            assert_eq!(again().await, Value::Null, "the right files are there");
        }
    }
}

/// The sorter called the refused files whole: that puts nothing in place.
#[tokio::test]
async fn files_of_a_wrong_album_are_not_in_place_again() {
    let shop = usual(11).await;
    let s = &shop.s;
    shop.sorts(13, 0).await;
    shop.shows(5).await;
    assert_eq!(shop.asked_for(&shop.adapter).await, json!([null, null]));
    s.is_wrong(shop.order).await;
    assert!(s.mark("OK Computer").await.status.is_success());
    let res = s.unmark("OK Computer").await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    shop.shows(5).await;
    assert_eq!(shop.state().await, "submitted");
    assert_eq!(shop.asked_for(&shop.adapter).await, json!([11, 0]));
}

/// The word of the admin is about the album, not about its files.
#[tokio::test]
async fn a_mark_taken_back_leaves_what_the_sorter_found() {
    let shop = usual(11).await;
    shop.sorts(18, 5).await;
    shop.shows(13).await;
    assert!(shop.s.mark("OK Computer").await.status.is_success());
    let entry = shop.s.entry("OK Computer").await;
    assert_eq!(entry["marked"]["by"], "root", "{entry}");
    let res = shop.s.unmark("OK Computer").await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let state = json!(["partially_available", 13, 18, "bring_the_rest"]);
    assert_eq!(shop.stands().await, state);
}

/// The next service is asked for the rest of an edition, and for nothing of
/// one that is whole, however long the server takes.
#[tokio::test]
async fn a_service_gets_the_number_of_the_edition() {
    let shop = usual(11).await;
    let (_, next) = shop.s.new_service("Second", "adapter").await;
    let delivered = json!({ "status": "delivered" });
    let day = TimeDelta::hours(25);
    for (missing, asked) in [(0, Value::Null), (5, json!(18))] {
        shop.s
            .reported(&shop.adapter, shop.order, delivered.clone(), "open")
            .await;
        shop.sorts(18, missing).await;
        shop.shows(12).await;
        // New files also by the app's clock, which is days ahead.
        shop.s
            .sql("UPDATE inventory SET files_since = '9999-12-31T00:00:00.000Z'")
            .await;
        shop.s.run("acquisitions.sync").await;
        assert_eq!(shop.asked_for(&next).await, json!([null, null]));
        shop.s.m.env.app.clock.advance(day);
        assert_eq!(shop.asked_for(&next).await[0], asked, "{missing}");
        if missing == 0 {
            // It has the files, and does not show all of them.
            assert_eq!(shop.stands().await[3], "check_server");
            shop.asks("wrong-album").await;
        }
    }
    assert_eq!(shop.asked_for(&next).await, json!([18, 12]));
}

/// Without a sorter nobody knows which files are there.
#[tokio::test]
async fn without_a_sorter_the_usual_number_counts() {
    // One from before it said which edition it is.
    let shop = usual(11).await;
    shop.sorts(18, 5).await;
    shop.says(json!({ "status": "sorting" })).await;
    shop.says(json!({ "status": "sorted" })).await;
    shop.shows(11).await;
    assert_eq!(shop.state().await, "available");

    let shop = usual(11).await;
    shop.sorts(18, 5).await;
    let services = shop.s.admin(get(interface::SERVICES)).await;
    let services = services.body.as_array().unwrap().iter();
    let mut sorters = services.filter(|s| s["role"] == "sorter");
    let path = format!("{}/{}", interface::SERVICES, sorters.next().unwrap()["id"]);
    assert!(shop.s.admin(delete(&path)).await.status.is_success());
    shop.shows(11).await;
    assert_eq!(shop.stands().await[2], 18, "the files are still those");
    shop.asks("retry").await;
    shop.s
        .reported(
            &shop.adapter,
            shop.order,
            json!({ "status": "delivered" }),
            "open",
        )
        .await;
    shop.shows(11).await;
    assert_eq!(shop.state().await, "available");
}

/// Lidarr had 14; the sorter knows better what it put there since.
#[tokio::test]
async fn the_sorter_has_the_last_word_on_an_album_from_lidarr() {
    let shop = usual(11).await;
    shop.s
        .sql("UPDATE acquisition SET source_tracks = 14")
        .await;
    shop.shows(11).await;
    assert_eq!(shop.stands().await[2], 14);
    shop.sorts(10, 0).await;
    shop.shows(10).await;
    assert_eq!(shop.state().await, "available");
}

/// Withdrawn and requested again, by anybody, the files are the same.
#[tokio::test]
async fn the_number_outlives_the_request() {
    let shop = usual(11).await;
    let s = &shop.s;
    shop.sorts(18, 5).await;
    shop.shows(13).await;
    shop.withdraw().await;
    assert_eq!(shop.on_pages(&s.m.mia).await, both("partially_available"));
    s.listed(&s.m.mia, OK_COMPUTER).await;
    assert_eq!(shop.stands().await[2], 18);
    // Whole now, with fewer than the usual tracks, and there for everybody.
    shop.sorts(10, 0).await;
    shop.shows(10).await;
    assert_eq!(s.my_requests(&s.m.mia).await[0]["state"], "available");
    assert_eq!(shop.on_pages(&s.noah).await, both("available"));
    let res = s.request(&s.noah, &[OK_COMPUTER]).await;
    assert_eq!(res.code(), "requests.already_available", "{}", res.raw);
}

/// Follows go by the same number.
#[tokio::test]
async fn whoever_counts_gets_the_number_of_the_edition() {
    let shop = usual(11).await;
    let db = &shop.s.m.env.app.state.db;
    let album: uuid::Uuid = OK_COMPUTER.parse().unwrap();
    let counted = async || db.track_counts(&[album]).await.unwrap()[&album];
    assert_eq!(counted().await, 11);
    shop.sorts(18, 5).await;
    assert_eq!(counted().await, 18);
}

#[tokio::test]
async fn numbers_that_cannot_be_are_refused() {
    let shop = usual(11).await;
    let album = |tracks: u32, count: u32| json!({ "edition": FIRST, "tracks": tracks, "missing": { "count": count, "first": [] } });
    shop.says(json!({ "status": "sorting" })).await;
    let mut odd = album(4, 0);
    odd["more"] = json!(1);
    for body in [
        json!({ "status": "sorted", "album": album(4, 4) }),
        json!({ "status": "sorted", "album": album(0, 0) }),
        json!({ "status": "sorted", "album": odd }),
        json!({ "status": "sorting", "album": album(4, 0) }),
    ] {
        let res = shop.s.report(&shop.key, shop.order, body).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
        assert_eq!(res.code(), "acquisition.report_invalid");
    }
}

/// Of an album that is whole nothing is left to load, though it comes back
/// on the list. Whoever runs the server hears that it does not show it all.
#[tokio::test]
async fn a_whole_edition_back_on_the_list_is_not_loaded_again() {
    for again in ["unmarked", "requested"] {
        let shop = usual(11).await;
        let s = &shop.s;
        shop.sorts(12, 0).await;
        shop.shows(10).await;
        if again == "unmarked" {
            assert!(s.mark("OK Computer").await.status.is_success());
            let res = s.unmark("OK Computer").await;
            assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
        } else {
            shop.withdraw().await;
            s.listed(&s.m.mia, OK_COMPUTER).await;
        }
        assert_eq!(
            shop.asked_for(&shop.adapter).await,
            json!([null, null]),
            "{again}"
        );
        assert_eq!(
            shop.stands().await,
            json!(["partially_available", 10, 12, null]),
            "{again}"
        );
        assert!(s.inbox("albums_not_recognised").await.is_none(), "{again}");
        s.date_back("acquisition_delivery", "delivered_at", TimeDelta::hours(2))
            .await;
        shop.shows(10).await;
        let entry = s.entry("OK Computer").await;
        assert_eq!(entry["notRecognised"], true, "{again}: {entry}");
        assert_eq!(entry["whereabouts"]["nextStep"], "check_server", "{again}");
        assert!(s.inbox("albums_not_recognised").await.is_some(), "{again}");
    }
}

/// Lidarr loads its own edition: what the sorter had of another one says
/// nothing about it, neither moved there nor asked for there anew.
#[tokio::test]
async fn at_lidarr_the_number_of_the_sorter_is_gone() {
    for moved in [true, false] {
        let shop = usual(11).await;
        let s = &shop.s;
        shop.sorts(18, 17).await;
        if !moved {
            shop.withdraw().await;
        }
        let (_lidarr, server) = fake_lidarr().await;
        let lidarr = s.add_lidarr(&server.uri()).await;
        s.lidarr_as_source(lidarr).await;
        if moved {
            assert_eq!(s.move_all().await["albums"], 0);
        } else {
            s.listed(&s.noah, OK_COMPUTER).await;
        }
        shop.shows(11).await;
        s.run("acquisitions.sync").await;
        assert_eq!(shop.on_pages(&s.noah).await, both("available"), "{moved}");
    }
}

/// Lidarr still has an order for the same album, with other files: the
/// sorter's word about those in the music folder stays.
#[tokio::test]
async fn an_order_moved_from_lidarr_does_not_overrule_the_sorter() {
    let m = common::music::music_at_wall_clock(Some(json!({}))).await;
    let l = super::moves::at_lidarr_in(without_source_in(m).await, &[OK_COMPUTER]).await;
    let s = &l.s;
    let (_, key) = s.new_service("Sorter", "sorter").await;
    let olga = member(
        &s.m.env,
        "olga",
        json!([{ "category": "music", "enabled": true, "requestMode": "auto" }]),
    )
    .await;
    s.listed_beside(&olga, OK_COMPUTER).await;
    let order = s.order("OK Computer").await;
    let album = json!({ "edition": FIRST, "tracks": 18, "missing": { "count": 5, "first": [] } });
    for body in [
        json!({ "status": "sorting" }),
        json!({ "status": "sorted", "album": album }),
    ] {
        s.reported(&key, order, body, "open").await;
    }
    l.lidarr.state().complete(OK_COMPUTER, 11);
    s.run("acquisitions.sync").await;
    s.move_all().await;
    s.scan(&[(OK_COMPUTER, 13)]).await;
    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["state"], "partially_available", "{entry}");
    assert_eq!(entry["tracks"], json!({ "have": 13, "total": 18 }));

    // Nor by an order that is still open there, once this one starts afresh.
    s.sql(
        "UPDATE acquisition SET state = 'downloading', source_tracks = 12
         WHERE service_instance_id IN
             (SELECT id FROM service_instance WHERE adapter_type = 'lidarr')",
    )
    .await;
    assert!(s.mark("OK Computer").await.status.is_success());
    let res = s.unmark("OK Computer").await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["tracks"], json!({ "have": 13, "total": 18 }));
}
