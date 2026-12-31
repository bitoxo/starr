//! Open albums an admin moves between Lidarr and the wishlist after the
//! source of music changed.

use chrono::TimeDelta;

use super::*;
use crate::common::music::music_at_wall_clock;

const MOVE: &str = "/api/v1/categories/music/source/move";

impl Setup {
    async fn offer(&self) -> Value {
        let res = self.admin(get(MOVE)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    }

    /// Ask for the move, without letting the worker run.
    async fn ask_to_move(&self) -> Value {
        let res = self.admin(post(MOVE, json!({}))).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    }

    pub async fn move_all(&self) -> Value {
        self.ask_to_move().await;
        self.m.env.drain().await;
        self.offer().await
    }

    pub async fn use_wishlist(&self) {
        let res = self
            .admin(put(&format!("{WISHLIST}?confirm=true"), json!({})))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }

    async fn pause(&self, id: i64, paused: bool) {
        let res = self
            .admin(put(
                &format!("/api/v1/services/{id}/writes-paused"),
                json!({ "paused": paused }),
            ))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }

    /// The history of request `id`, as lines.
    async fn history(&self, id: i64) -> Vec<String> {
        let res = self
            .admin(get(&format!("/api/v1/admin/requests/{id}")))
            .await;
        res.body["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["detail"].as_str().map(str::to_owned))
            .collect()
    }

    /// Whether the Inbox says that a service does not work, once Starr took
    /// the second look of a check already begun (a minute later).
    async fn failing_in_inbox(&self) -> bool {
        self.sql(
            "UPDATE job SET run_after = '2026-01-01T00:00:00.000Z'
             WHERE unique_key LIKE 'services.check:%:again:%'",
        )
        .await;
        self.m.env.drain().await;
        let res = self.admin(get("/api/v1/admin/attention")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.raw.contains("service_failing")
    }

    async fn quota_used(&self, who: &Member) -> Value {
        self.as_member(who, get("/api/v1/me/quotas")).await.body
    }

    /// `who` has `album` on the list beside the order still open at Lidarr:
    /// that one had failed when they asked, and goes on since.
    pub async fn listed_beside(&self, who: &Member, album: &str) {
        const AT_LIDARR: &str = "service_instance_id =
             (SELECT id FROM service_instance WHERE adapter_type = 'lidarr')";
        let pool = self.m.env.app.state.db.pool();
        let (state,): (String,) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT state FROM acquisition WHERE {AT_LIDARR}"
        )))
        .fetch_one(pool)
        .await
        .unwrap();
        let set = async |state: &str| {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE acquisition SET state = ?1, last_error = iif(?1 = 'failed', 'x', NULL)
                 WHERE {AT_LIDARR}"
            )))
            .bind(state)
            .execute(pool)
            .await
            .unwrap();
        };
        set("failed").await;
        self.listed(who, album).await;
        set(&state).await;
    }

    /// Olga, who requests music in `mode`.
    async fn olga(&self, mode: &str) -> Member {
        member(
            &self.m.env,
            "olga",
            json!([{ "category": "music", "enabled": true, "requestMode": mode }]),
        )
        .await
    }

    /// The orders with somebody's request, as `(service, state, requests)`.
    async fn open_orders(&self) -> Vec<(String, String, i64)> {
        sqlx::query_as(
            "SELECT s.adapter_type, a.state, count(*) FROM acquisition a
             JOIN service_instance s ON s.id = a.service_instance_id
             JOIN request_item i ON i.acquisition_id = a.id AND i.decision = 'approved'
             GROUP BY a.id ORDER BY a.id",
        )
        .fetch_all(self.m.env.app.state.db.pool())
        .await
        .unwrap()
    }
}

fn order(service: &str, state: &str, requests: i64) -> (String, String, i64) {
    (service.to_owned(), state.to_owned(), requests)
}

pub struct AtLidarr {
    pub s: Setup,
    pub lidarr: common::lidarr::FakeLidarr,
    pub lidarr_id: i64,
    server: MockServer,
}

/// Lidarr (fake) as the source, with these albums of Noah's (and OK
/// Computer of Mia's too) searching there, then the wishlist chosen.
pub async fn at_lidarr(albums: &[&str]) -> AtLidarr {
    at_lidarr_in(without_source().await, albums).await
}

pub async fn at_lidarr_in(s: Setup, albums: &[&str]) -> AtLidarr {
    let (lidarr, server) = fake_lidarr().await;
    let lidarr_id = s.add_lidarr(&server.uri()).await;
    s.lidarr_as_source(lidarr_id).await;
    for album in albums {
        let res = s.request(&s.noah, &[album]).await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
        s.m.env.drain().await;
    }
    s.listed(&s.m.mia, OK_COMPUTER).await;
    s.use_wishlist().await;
    s.m.env.drain().await;
    lidarr.state().writes.clear();
    AtLidarr {
        s,
        lidarr,
        lidarr_id,
        server,
    }
}

impl AtLidarr {
    fn monitored(&self, album: &str) -> bool {
        self.lidarr.state().album(album)["monitored"] == true
    }

    /// Every album has at most one open order.
    async fn one_order_each(&self) {
        assert_eq!(
            self.s
                .count(
                    "SELECT count(*) FROM (SELECT 1 FROM acquisition
                         WHERE state NOT IN ('cancelled', 'available')
                         GROUP BY catalog_item_id HAVING count(*) > 1)"
                )
                .await,
            0
        );
    }
}

#[tokio::test]
async fn from_lidarr_to_the_wishlist_the_monitoring_stops_first() {
    let l = at_lidarr(&[OK_COMPUTER, MOON_SHAPED_POOL]).await;
    let s = &l.s;
    let offer = s.offer().await;
    assert_eq!(offer["to"], "wishlist", "{offer}");
    assert_eq!(offer["service"], "Lidarr");
    assert_eq!(offer["albums"], 2);
    assert_eq!(offer["staying"], 0);
    assert_eq!(s.wishlist().await.len(), 0);
    let before = (s.kinds(&s.noah).await, s.kinds(&s.m.mia).await);
    let quota = s.quota_used(&s.noah).await;

    let asked = s.ask_to_move().await;
    assert_eq!(asked["moving"], 2, "{asked}");
    // Until Lidarr has confirmed, everything stays where it was.
    assert_eq!(s.wishlist().await.len(), 0);
    s.m.env.drain().await;

    let offer = s.offer().await;
    assert_eq!(
        (&offer["albums"], &offer["moving"], &offer["notMoved"]),
        (&json!(0), &json!(0), &json!([])),
        "{offer}"
    );
    assert!(!l.monitored(OK_COMPUTER) && !l.monitored(MOON_SHAPED_POOL));
    assert_eq!(l.lidarr.state().forbidden, Vec::<String>::new());
    let list = s.wishlist().await;
    assert_eq!(list.len(), 2, "{list:?}");
    assert!(list.iter().all(|e| e["state"] == "submitted"));
    // Two members on one album moved together.
    let ok = list.iter().find(|e| e["title"] == "OK Computer").unwrap();
    assert_eq!(ok["requests"].as_array().unwrap().len(), 2);
    l.one_order_each().await;
    // Requests, quota and notifications as before, one line of history.
    assert_eq!((s.kinds(&s.noah).await, s.kinds(&s.m.mia).await), before);
    assert_eq!(s.quota_used(&s.noah).await, quota);
    let mia = s.my_requests(&s.m.mia).await[0]["id"].as_i64().unwrap();
    assert_eq!(s.my_requests(&s.m.mia).await[0]["state"], "submitted");
    let moved: Vec<String> = s
        .history(mia)
        .await
        .into_iter()
        .filter(|d| d.contains("moved"))
        .collect();
    assert_eq!(moved, ["“OK Computer” moved from Lidarr to Starr"]);
    // Nothing searches for it any more.
    s.sql("UPDATE acquisition SET submitted_at = '2025-01-01T00:00:00.000Z'")
        .await;
    l.lidarr.state().writes.clear();
    s.run("acquisitions.sync").await;
    assert_eq!(l.lidarr.state().writes, vec![]);
    // And it arrives as any album on the list.
    s.scan(&[(OK_COMPUTER, 14), (MOON_SHAPED_POOL, 14)]).await;
    assert_eq!(s.my_requests(&s.m.mia).await[0]["state"], "available");
}

/// Lidarr has every track of OK Computer and Starr has seen it: without
/// `MusicBrainz` tags the music server never shows it under its ID. At the wall
/// clock, which the services of the admin's go by.
pub async fn complete_but_not_shown() -> AtLidarr {
    let m = music_at_wall_clock(Some(json!({}))).await;
    let l = at_lidarr_in(without_source_in(m).await, &[OK_COMPUTER]).await;
    l.lidarr.state().complete(OK_COMPUTER, 11);
    l.s.run("acquisitions.sync").await;
    assert_eq!(
        l.s.count("SELECT count(*) FROM acquisition WHERE download_stage = 'arriving'")
            .await,
        1
    );
    l
}

/// It would stay "arriving" at Lidarr for good. It moves, nobody is told to
/// load it again, and an admin finds its files.
#[tokio::test]
async fn an_album_complete_at_lidarr_moves_without_being_loaded_again() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    let (_, key) = s.new_service("Fetcher", "adapter").await;
    let (_, sorter) = s.new_service("Sorter", "sorter").await;
    let offer = s.offer().await;
    assert_eq!(
        (&offer["albums"], &offer["staying"]),
        (&json!(1), &json!(0)),
        "{offer}"
    );
    let told = s.kinds(&s.noah).await;
    let offer = s.move_all().await;
    assert_eq!(
        (&offer["albums"], &offer["notMoved"]),
        (&json!(0), &json!([])),
        "{offer}"
    );
    assert!(!l.monitored(OK_COMPUTER));
    l.one_order_each().await;
    assert_eq!(
        s.entry("OK Computer").await["whereabouts"]["station"],
        "waiting_for_server"
    );
    for key in [&key, &sorter] {
        assert_eq!(s.wanted(key, None).await["orders"], json!([]));
    }
    assert_eq!(s.kinds(&s.noah).await, told);
    // An hour later the Inbox says so, days later still nobody loads it.
    s.date_back("acquisition", "submitted_at", TimeDelta::days(9))
        .await;
    s.date_back("acquisition_delivery", "delivered_at", TimeDelta::hours(2))
        .await;
    s.run("inventory.sync").await;
    assert!(s.inbox("albums_not_recognised").await.is_some());
    s.date_back("acquisition_offer", "offered_at", TimeDelta::days(8))
        .await;
    s.date_back("acquisition_offer", "reported_at", TimeDelta::days(8))
        .await;
    assert_eq!(s.wanted(&key, None).await["orders"], json!([]));
    // The files are found by name, by the edition Lidarr had.
    s.navidrome.state().scan("nd-1", "OK Computer", None, 11);
    s.run("inventory.sync").await;
    assert_eq!(s.my_requests(&s.noah).await[0]["state"], "available");
}

/// A smaller edition than the usual one is there once the server has what
/// Lidarr had; it is not "partly there" and loaded a second time.
#[tokio::test]
async fn the_edition_lidarr_had_is_the_whole_album() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    s.move_all().await;
    s.scan(&[(OK_COMPUTER, 11)]).await;
    assert_eq!(s.my_requests(&s.noah).await[0]["state"], "available");
}

/// The music server takes the files in bit by bit, and `MusicBrainz` counts
/// another edition: still nobody loads the album.
#[tokio::test]
async fn a_slow_scan_does_not_have_it_loaded_again() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    let (_, key) = s.new_service("Fetcher", "adapter").await;
    s.move_all().await;
    s.date_back("acquisition", "submitted_at", TimeDelta::days(9))
        .await;
    s.scan(&[(OK_COMPUTER, 10)]).await;
    s.run("acquisitions.sync").await;
    assert_eq!(
        s.my_requests(&s.noah).await[0]["state"],
        "partially_available"
    );
    for _ in 0..2 {
        assert_eq!(s.wanted(&key, None).await["orders"], json!([]));
        s.date_back("acquisition_offer", "offered_at", TimeDelta::days(3))
            .await;
        s.date_back("acquisition_offer", "reported_at", TimeDelta::days(3))
            .await;
        // Seen as a part for days, had anybody noted it.
        s.sql(
            "UPDATE acquisition_offer SET part_since = '2026-01-01T00:00:00.000Z'
             WHERE part_since < '9'",
        )
        .await;
    }
    s.scan(&[(OK_COMPUTER, 11)]).await;
    assert_eq!(s.my_requests(&s.noah).await[0]["state"], "available");
}

/// Asked for once more after the switch, while Lidarr is loading the album or
/// has a part of it: the request joins that order. No service gets it, nobody
/// is told to bring files, and it arrives for all of them.
#[tokio::test]
async fn a_new_request_joins_what_lidarr_is_loading() {
    for (mode, tracks) in [("auto", 0), ("approval", 3)] {
        let l = at_lidarr(&[OK_COMPUTER]).await;
        let s = &l.s;
        let (_, key) = s.new_service("Fetcher", "adapter").await;
        l.lidarr.state().album(OK_COMPUTER)["statistics"] =
            json!({ "trackFileCount": tracks, "trackCount": 12, "totalTrackCount": 12 });
        s.run("acquisitions.sync").await;
        let olga = s.olga(mode).await;
        s.listed(&olga, OK_COMPUTER).await;
        assert_eq!(s.wanted(&key, None).await["orders"], json!([]));
        assert_eq!(s.wishlist().await, Vec::<Value>::new());
        let orders = s.open_orders().await;
        assert_eq!((orders.len(), orders[0].2), (1, 3), "{orders:?}");
        assert_eq!(orders[0].0, "lidarr");
        let state = |r: Value| (r[0]["state"].clone(), r[0]["items"][0]["journey"].clone());
        let noahs = state(s.my_requests(&s.noah).await);
        let olgas = state(s.my_requests(&olga).await);
        assert_eq!(olgas.0, noahs.0);
        assert_ne!(olgas.1["wishlist"], true);

        s.scan(&[(OK_COMPUTER, 12)]).await;
        for who in [&s.noah, &s.m.mia, &olga] {
            assert_eq!(s.my_requests(who).await[0]["state"], "available");
        }
        assert_eq!(s.open_orders().await, [order("lidarr", "available", 3)]);
    }
}

/// While Lidarr only searches, the joined request moves with the others.
#[tokio::test]
async fn a_joined_request_moves_with_the_others() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    let olga = s.olga("approval").await;
    // One album joins, the other starts on the list.
    let res = s.request(&olga, &[OK_COMPUTER, MOON_SHAPED_POOL]).await;
    assert_eq!(res.body["request"]["state"], "pending_approval");
    let id = res.body["request"]["id"].as_i64().unwrap();
    s.approve(id, olga.id).await;
    s.m.env.drain().await;
    assert_eq!(
        s.open_orders().await,
        [
            order("lidarr", "submitted", 3),
            order("wishlist", "submitted", 1)
        ]
    );
    assert_eq!(l.lidarr.state().writes, vec![], "nothing new for Lidarr");
    assert_eq!(s.offer().await["albums"], 1);
    s.move_all().await;
    assert!(!l.monitored(OK_COMPUTER));
    let mut orders = s.open_orders().await;
    orders.sort();
    assert_eq!(
        orders,
        [
            order("wishlist", "submitted", 1),
            order("wishlist", "submitted", 3)
        ]
    );
}

/// A request that waits for an admin says where it leads: to Lidarr, which
/// has the album open, and not to the admin's own services.
#[tokio::test]
async fn a_waiting_request_names_the_order_it_joins() {
    let s = without_source().await;
    let (_lidarr, server) = fake_lidarr().await;
    let id = s.add_lidarr(&server.uri()).await;
    s.lidarr_as_source(id).await;
    let olga = s.olga("approval").await;
    let waits = s.request(&olga, &[OK_COMPUTER, MOON_SHAPED_POOL]).await;
    s.listed(&s.noah, OK_COMPUTER).await;
    s.use_wishlist().await;
    let request = waits.body["request"]["id"].as_i64().unwrap();
    let res = s
        .admin(get(&format!("/api/v1/admin/requests/{request}")))
        .await;
    let leads = |title: &str| {
        let items = res.body["request"]["items"].as_array().unwrap();
        let item = items.iter().find(|i| i["album"]["title"] == title).unwrap();
        (
            item["journey"]["wishlist"].clone(),
            item["whereabouts"]["station"].clone(),
        )
    };
    assert_eq!(leads("OK Computer"), (Value::Null, Value::Null));
    assert_eq!(
        leads("A Moon Shaped Pool"),
        (json!(true), json!("waiting_for_approval"))
    );
    s.approve(request, olga.id).await;
    s.m.env.drain().await;
    assert_eq!(
        s.open_orders().await,
        [
            order("lidarr", "submitted", 2),
            order("wishlist", "submitted", 1)
        ]
    );
}

/// The other way round: the album is wanted at Starr, whose services may be
/// loading it, and music uses Lidarr again.
#[tokio::test]
async fn back_at_lidarr_a_new_request_joins_what_starr_has_open() {
    let s = interface::setup().await;
    let (_, key) = s.new_service("Fetcher", "adapter").await;
    s.listed(&s.noah, OK_COMPUTER).await;
    let id = s.order("OK Computer").await;
    assert_eq!(interface::ids(&s.wanted(&key, None).await), [id]);
    let (lidarr, server) = fake_lidarr().await;
    let lidarr_id = s.add_lidarr(&server.uri()).await;
    s.lidarr_as_source(lidarr_id).await;
    let olga = s.olga("approval").await;
    s.listed(&olga, OK_COMPUTER).await;
    assert_eq!(
        lidarr.state().writes_to("POST", "/api/v1/album"),
        Vec::<Value>::new()
    );
    assert_eq!(s.open_orders().await, [order("wishlist", "submitted", 2)]);
    s.move_all().await;
    assert_eq!(lidarr.state().writes_to("POST", "/api/v1/album").len(), 1);
    assert_eq!(s.open_orders().await, [order("lidarr", "submitted", 2)]);
}

/// Asked for once more after the switch and before the move: Lidarr still
/// has the files.
#[tokio::test]
async fn a_new_request_for_it_is_not_loaded_either() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    let (_, key) = s.new_service("Fetcher", "adapter").await;
    let olga = member(
        &s.m.env,
        "olga",
        json!([{ "category": "music", "enabled": true, "requestMode": "auto" }]),
    )
    .await;
    s.listed(&olga, OK_COMPUTER).await;
    assert_eq!(s.wanted(&key, None).await["orders"], json!([]));
    s.move_all().await;
    assert_eq!(s.wanted(&key, None).await["orders"], json!([]));
    l.one_order_each().await;
}

/// Marked by hand and taken back: its files are where they were.
#[tokio::test]
async fn put_back_on_the_list_it_is_not_loaded_either() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    let (_, key) = s.new_service("Fetcher", "adapter").await;
    s.move_all().await;
    let id = s.order("OK Computer").await;
    let path = format!("/api/v1/admin/wishlist/{id}/arrived");
    let res = s.admin(post(&path, json!({}))).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let res = s.admin(delete(&path)).await;
    assert!(res.status.is_success(), "{}", res.raw);
    assert_eq!(
        s.entry("OK Computer").await["whereabouts"]["station"],
        "waiting_for_server"
    );
    assert_eq!(s.wanted(&key, None).await["orders"], json!([]));
}

/// Lidarr's files are not what is wanted, says the admin: a service brings
/// the album, and how many tracks Lidarr had does not make a new delivery
/// complete. Nothing puts Lidarr's files in place again, not even another
/// order that is still open there.
#[tokio::test]
async fn files_the_admin_does_not_want_are_not_in_place_again() {
    for action in ["retry", "wrong-album"] {
        for still_at_lidarr in [false, true] {
            let what = format!("{action}, still at Lidarr: {still_at_lidarr}");
            let l = complete_but_not_shown().await;
            let s = &l.s;
            let (_, key) = s.new_service("Fetcher", "adapter").await;
            let wanted = async || interface::ids(&s.wanted(&key, None).await);
            if still_at_lidarr {
                let olga = member(
                    &s.m.env,
                    "olga",
                    json!([{ "category": "music", "enabled": true, "requestMode": "auto" }]),
                )
                .await;
                s.listed_beside(&olga, OK_COMPUTER).await;
            } else {
                s.move_all().await;
            }
            let order = s.order("OK Computer").await;
            assert_eq!(wanted().await, [0; 0], "{what}");
            let path = format!("/api/v1/admin/acquisitions/{order}/{action}");
            let res = s.admin(post(&path, json!({}))).await;
            assert!(res.status.is_success(), "{what}: {}", res.raw);
            assert_eq!(wanted().await, [order], "{what}");

            // Put back after a mark.
            let arrived = format!("/api/v1/admin/wishlist/{order}/arrived");
            let res = s.admin(post(&arrived, json!({}))).await;
            assert!(res.status.is_success(), "{what}: {}", res.raw);
            let res = s.admin(delete(&arrived)).await;
            assert!(res.status.is_success(), "{what}: {}", res.raw);
            assert_eq!(wanted().await, [order], "{what}");

            // The other order comes over with its number.
            s.run("acquisitions.sync").await;
            s.move_all().await;
            assert_eq!(wanted().await, [order], "{what}");
            l.one_order_each().await;

            // As many as Lidarr had are only a part, and those of a wrong
            // album none at all.
            s.sql(
                "UPDATE catalog_item SET metadata = json_set(metadata, '$.trackCount', 14)
                 WHERE title = 'OK Computer'",
            )
            .await;
            s.scan(&[(OK_COMPUTER, 11)]).await;
            let state = s.my_requests(&s.noah).await[0]["state"].clone();
            let expected = match action {
                "retry" => "partially_available",
                _ => "submitted",
            };
            assert_eq!(state, expected, "{what}");
        }
    }
}

/// The number of Lidarr's files goes with a start over even if no service
/// has the order's files any more.
#[tokio::test]
async fn a_start_over_forgets_the_number_without_a_delivery() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    s.move_all().await;
    let numbers = "SELECT count(*) FROM acquisition WHERE source_tracks IS NOT NULL";
    assert_eq!(s.count(numbers).await, 1);
    // As after a sorter that sent back what a service had brought.
    s.sql("DELETE FROM acquisition_offer").await;
    let order = s.order("OK Computer").await;
    let path = format!("/api/v1/admin/acquisitions/{order}/retry");
    let res = s.admin(post(&path, json!({}))).await;
    assert!(res.status.is_success(), "{}", res.raw);
    assert_eq!(s.count(numbers).await, 0);
}

/// Started over although nothing was there, only to try again: what Lidarr
/// completes afterwards is not loaded a second time.
#[tokio::test]
async fn a_start_over_without_files_refuses_none() {
    let m = music_at_wall_clock(Some(json!({}))).await;
    let l = at_lidarr_in(without_source_in(m).await, &[OK_COMPUTER]).await;
    let s = &l.s;
    let (_, key) = s.new_service("Fetcher", "adapter").await;
    let olga = member(
        &s.m.env,
        "olga",
        json!([{ "category": "music", "enabled": true, "requestMode": "auto" }]),
    )
    .await;
    s.listed_beside(&olga, OK_COMPUTER).await;
    let order = s.order("OK Computer").await;
    let path = format!("/api/v1/admin/acquisitions/{order}/retry");
    let res = s.admin(post(&path, json!({}))).await;
    assert!(res.status.is_success(), "{}", res.raw);
    l.lidarr.state().complete(OK_COMPUTER, 11);
    s.run("acquisitions.sync").await;
    s.move_all().await;
    assert_eq!(s.wishlist().await.len(), 1);
    assert_eq!(s.wanted(&key, None).await["orders"], json!([]));
}

/// Withdrawn and moved to Lidarr, which has it now: that is news, whatever
/// was said of files before.
#[tokio::test]
async fn an_album_lidarr_gets_after_a_start_over_is_in_place() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    let (_, key) = s.new_service("Fetcher", "adapter").await;
    s.move_all().await;
    let order = s.order("OK Computer").await;
    let path = format!("/api/v1/admin/acquisitions/{order}/retry");
    let res = s.admin(post(&path, json!({}))).await;
    assert!(res.status.is_success(), "{}", res.raw);
    s.lidarr_as_source(l.lidarr_id).await;
    s.move_all().await;
    s.run("acquisitions.sync").await;
    s.use_wishlist().await;
    s.move_all().await;
    assert_eq!(s.wishlist().await.len(), 1);
    assert_eq!(s.wanted(&key, None).await["orders"], json!([]));
}

/// Of an album nobody monitors there, Lidarr wants no more than it has:
/// three tracks of fifteen are not the album.
#[tokio::test]
async fn a_part_lidarr_no_longer_monitors_is_not_the_album() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    {
        let mut state = l.lidarr.state();
        let album = state.album(OK_COMPUTER);
        album["monitored"] = json!(false);
        album["statistics"] =
            json!({ "trackFileCount": 3, "trackCount": 3, "totalTrackCount": 15 });
    }
    for _ in 0..2 {
        let offer = s.move_all().await;
        assert_eq!(offer["notMoved"][0]["code"], "in_progress", "{offer}");
        assert_eq!(s.wishlist().await.len(), 0);
        s.run("acquisitions.sync").await;
        assert_eq!(s.offer().await["staying"], 1);
    }
}

/// A better version was loading when the admin asked, nobody monitors the
/// album, and Lidarr goes before it is asked again: it had the files.
#[tokio::test]
async fn an_upgrade_does_not_make_lidarrs_files_forgotten() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    let (_, key) = s.new_service("Fetcher", "adapter").await;
    l.lidarr.state().album(OK_COMPUTER)["monitored"] = json!(false);
    let album = l.lidarr.state().album(OK_COMPUTER)["id"].clone();
    l.lidarr.state().queue = vec![json!({
        "id": 77, "artistId": 1, "albumId": album, "title": "Placeholder",
        "size": 1000, "sizeleft": 500, "status": "downloading",
        "trackedDownloadStatus": "ok", "trackedDownloadState": "downloading",
    })];
    s.move_all().await;
    s.run("acquisitions.sync").await;
    l.lidarr.state().queue.clear();
    s.run("acquisitions.sync").await;
    assert_eq!(s.offer().await["albums"], 1);
    let path = format!("/api/v1/services/{}?confirm=true", l.lidarr_id);
    assert!(s.admin(delete(&path)).await.status.is_success());
    s.move_all().await;
    assert_eq!(s.wishlist().await.len(), 1);
    assert_eq!(s.wanted(&key, None).await["orders"], json!([]));
}

/// Imported long ago, but the download is still listed: nothing is loading,
/// so the album is complete, also once Lidarr is gone.
#[tokio::test]
async fn a_download_still_listed_after_its_import_holds_nothing_back() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    let (_, key) = s.new_service("Fetcher", "adapter").await;
    s.sql("UPDATE acquisition SET source_tracks = NULL").await;
    let album = l.lidarr.state().album(OK_COMPUTER)["id"].clone();
    l.lidarr.state().queue = vec![json!({
        "id": 77, "artistId": 1, "albumId": album, "title": "Placeholder",
        "size": 1000, "sizeleft": 0, "status": "completed",
        "trackedDownloadStatus": "ok", "trackedDownloadState": "imported",
    })];
    s.run("acquisitions.sync").await;
    assert_eq!(s.offer().await["albums"], 1);
    s.move_all().await;
    assert_eq!(s.wishlist().await.len(), 1);
    assert_eq!(s.wanted(&key, None).await["orders"], json!([]));
}

/// The artist was taken out of Lidarr, which says nothing of the files: they
/// count as there, whether a sync noticed first or not.
#[tokio::test]
async fn an_artist_taken_out_of_lidarr_leaves_the_files() {
    for synced in [false, true] {
        let l = complete_but_not_shown().await;
        let s = &l.s;
        let (_, key) = s.new_service("Fetcher", "adapter").await;
        {
            let mut state = l.lidarr.state();
            state.artist = None;
            state.albums.clear();
        }
        if synced {
            s.run("acquisitions.sync").await;
        }
        s.move_all().await;
        assert_eq!(s.wishlist().await.len(), 1, "synced: {synced}");
        assert_eq!(s.wanted(&key, None).await["orders"], json!([]));
    }
}

/// Revoked at Lidarr, Lidarr removed: whoever asks later gets the album
/// brought, for nobody knows of those files any more.
#[tokio::test]
async fn an_order_nobody_wants_says_nothing_of_files() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    let (_, key) = s.new_service("Fetcher", "adapter").await;
    for who in [&s.noah, &s.m.mia] {
        let id = s.my_requests(who).await[0]["id"].as_i64().unwrap();
        let res = s
            .admin(post(
                "/api/v1/admin/requests/revoke",
                json!({ "requests": [{ "id": id, "memberId": who.id }], "reason": "no" }),
            ))
            .await;
        assert_eq!(res.body["revoked"], json!([id]), "{}", res.raw);
    }
    let path = format!("/api/v1/services/{}?confirm=true", l.lidarr_id);
    assert!(s.admin(delete(&path)).await.status.is_success());
    s.m.env.drain().await;
    let olga = member(
        &s.m.env,
        "olga",
        json!([{ "category": "music", "enabled": true, "requestMode": "auto" }]),
    )
    .await;
    s.listed(&olga, OK_COMPUTER).await;
    let orders = s.wanted(&key, None).await["orders"].clone();
    assert_eq!(orders.as_array().unwrap().len(), 1, "{orders}");
}

/// Matched without its ID, then tagged: the edition Lidarr had is all of it,
/// although the usual one has more tracks, so the match has done its work.
#[tokio::test]
async fn once_tagged_the_edition_lidarr_had_is_recognised() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    s.sql(
        "UPDATE catalog_item SET metadata = json_set(metadata, '$.trackCount', 14)
         WHERE title = 'OK Computer'",
    )
    .await;
    s.move_all().await;
    s.navidrome.state().scan("nd-1", "OK Computer", None, 11);
    s.run("inventory.sync").await;
    let matches = "SELECT count(*) FROM server_album_match WHERE state = 'confirmed'";
    assert_eq!(s.count(matches).await, 1);
    s.navidrome
        .state()
        .scan("nd-1", "OK Computer", Some(OK_COMPUTER), 11);
    s.run("inventory.sync").await;
    assert_eq!(s.count(matches).await, 0);
    assert_eq!(s.my_requests(&s.noah).await[0]["state"], "available");
}

/// The files were deleted at Lidarr since the last sync: it moves as one that
/// is searched, and a service gets it.
#[tokio::test]
async fn files_that_are_gone_are_loaded() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    let (_, key) = s.new_service("Fetcher", "adapter").await;
    // Somebody asked for it on the wishlist while they were there.
    let olga = member(
        &s.m.env,
        "olga",
        json!([{ "category": "music", "enabled": true, "requestMode": "auto" }]),
    )
    .await;
    s.listed(&olga, OK_COMPUTER).await;
    l.lidarr.state().album(OK_COMPUTER)["statistics"] =
        json!({ "trackFileCount": 0, "trackCount": 11, "totalTrackCount": 11 });
    let offer = s.move_all().await;
    assert_eq!(offer["notMoved"], json!([]), "{offer}");
    assert_eq!(
        s.wanted(&key, None).await["orders"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

/// While Lidarr loads a better version, the album stays.
#[tokio::test]
async fn a_complete_album_lidarr_is_loading_again_stays() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    let album = l.lidarr.state().album(OK_COMPUTER)["id"].clone();
    l.lidarr.state().queue = vec![json!({
        "id": 77, "artistId": 1, "albumId": album, "title": "Placeholder",
        "size": 1000, "sizeleft": 500, "status": "downloading",
        "trackedDownloadStatus": "ok", "trackedDownloadState": "downloading",
    })];
    let offer = s.move_all().await;
    assert_eq!(offer["notMoved"][0]["code"], "in_progress", "{offer}");
    assert_eq!(s.wishlist().await.len(), 0);
    s.run("acquisitions.sync").await;
    let path = format!("/api/v1/services/{}/removal", l.lidarr_id);
    let open = s.admin(get(&path)).await.body["open"][0].clone();
    assert_eq!(
        (&open["waiting"], &open["underWay"]),
        (&json!(0), &json!(2)),
        "{open}"
    );
}

/// Between "what is loading" and "which files are there" the import ends:
/// that is not "nothing there", which would have it loaded a second time.
#[tokio::test]
async fn an_import_ending_during_the_move_is_not_missed() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    {
        let mut lidarr = l.lidarr.state();
        let album = lidarr.album(OK_COMPUTER)["id"].clone();
        lidarr.queue = vec![json!({
            "id": 77, "artistId": 1, "albumId": album, "title": "Placeholder",
            "size": 1000, "sizeleft": 0, "status": "completed",
            "trackedDownloadStatus": "ok", "trackedDownloadState": "importing",
        })];
        lidarr.import_ends = Some(OK_COMPUTER.to_owned());
    }
    let offer = s.move_all().await;
    assert_eq!(l.lidarr.state().import_ends, None, "it ended");
    assert_eq!(offer["notMoved"][0]["code"], "in_progress", "{offer}");
    assert!(l.monitored(OK_COMPUTER));
    assert_eq!(s.wishlist().await.len(), 0);
}

/// Its monitoring is not Starr's, but there is nothing left to search.
#[tokio::test]
async fn a_complete_album_moves_whoever_monitors_it() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    s.sql("UPDATE acquisition SET starr_added = 0, starr_monitored = 0")
        .await;
    l.lidarr.state().writes.clear();
    let offer = s.move_all().await;
    assert_eq!(offer["notMoved"], json!([]), "{offer}");
    assert_eq!(s.wishlist().await.len(), 1);
    assert_eq!(l.lidarr.state().writes, vec![]);
}

/// Lidarr was removed first: neither the move nor a retry loads again what
/// it had.
#[tokio::test]
async fn after_lidarr_is_gone_a_complete_album_is_not_loaded_again() {
    for retry in [false, true] {
        let l = complete_but_not_shown().await;
        let s = &l.s;
        let (_, key) = s.new_service("Fetcher", "adapter").await;
        let path = format!("/api/v1/services/{}?confirm=true", l.lidarr_id);
        let res = s.admin(delete(&path)).await;
        assert!(res.status.is_success(), "{}", res.raw);
        s.m.env.drain().await;
        assert_eq!(s.my_requests(&s.noah).await[0]["state"], "failed");
        if retry {
            let failed = s
                .count("SELECT id FROM acquisition WHERE state = 'failed'")
                .await;
            let path = format!("/api/v1/admin/acquisitions/{failed}/retry");
            let res = s.admin(post(&path, json!({}))).await;
            assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
            s.m.env.drain().await;
        } else {
            assert_eq!(s.move_all().await["albums"], 0);
        }
        l.one_order_each().await;
        assert_eq!(
            s.entry("OK Computer").await["whereabouts"]["station"],
            "waiting_for_server"
        );
        assert_eq!(s.wanted(&key, None).await["orders"], json!([]));
    }
}

/// What the last sync did not know yet is looked up before anything stops.
#[tokio::test]
async fn what_is_downloading_or_has_files_stays_with_lidarr() {
    let l = at_lidarr(&[OK_COMPUTER, MOON_SHAPED_POOL]).await;
    let s = &l.s;
    l.lidarr.state().album(OK_COMPUTER)["statistics"] =
        json!({ "trackFileCount": 3, "trackCount": 12, "totalTrackCount": 12 });
    let offer = s.move_all().await;
    assert_eq!(offer["albums"], 1, "{offer}");
    assert_eq!(offer["notMoved"][0]["title"], "OK Computer");
    assert_eq!(offer["notMoved"][0]["code"], "in_progress");
    assert!(l.monitored(OK_COMPUTER) && !l.monitored(MOON_SHAPED_POOL));
    assert_eq!(s.wishlist().await.len(), 1);
    // Known to be under way, it is not even offered.
    s.run("acquisitions.sync").await;
    let offer = s.offer().await;
    assert_eq!(
        (&offer["albums"], &offer["staying"]),
        (&json!(0), &json!(1))
    );
    l.one_order_each().await;
}

#[tokio::test]
async fn while_writes_are_paused_nothing_moves_and_the_admin_reads_why() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    s.pause(l.lidarr_id, true).await;
    let offer = s.move_all().await;
    assert_eq!(offer["albums"], 1, "{offer}");
    assert_eq!(offer["moving"], 0);
    assert_eq!(offer["notMoved"][0]["code"], "writes_paused", "{offer}");
    assert!(l.monitored(OK_COMPUTER));
    assert_eq!(l.lidarr.state().writes, vec![]);
    assert_eq!(s.wishlist().await.len(), 0);
    // It does not happen by itself later: the admin asks again.
    s.pause(l.lidarr_id, false).await;
    s.run("requests.submit").await;
    assert_eq!(s.wishlist().await.len(), 0);
    assert_eq!(s.move_all().await["albums"], 0);
    assert_eq!(s.wishlist().await.len(), 1);
}

#[tokio::test]
async fn without_an_answer_from_lidarr_nothing_moves() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    l.server.reset().await;
    wiremock::Mock::given(wiremock::matchers::any())
        .respond_with(wiremock::ResponseTemplate::new(503))
        .mount(&l.server)
        .await;
    let offer = s.move_all().await;
    assert_eq!(offer["notMoved"].as_array().unwrap().len(), 1, "{offer}");
    assert_eq!(offer["notMoved"][0]["code"], "transient");
    assert!(offer["notMoved"][0]["detail"].is_string());
    assert_eq!(offer["albums"], 1);
    assert_eq!(s.wishlist().await.len(), 0);
    for who in [&s.m.mia, &s.noah] {
        assert_eq!(s.my_requests(who).await[0]["state"], "submitted");
    }
    // The Inbox says so without waiting for the next check of all services.
    assert!(s.failing_in_inbox().await);
}

/// The same for a request that could not be sent.
#[tokio::test]
async fn a_request_lidarr_does_not_answer_to_has_it_checked_at_once() {
    let l = at_lidarr(&[]).await;
    let s = &l.s;
    s.lidarr_as_source(l.lidarr_id).await;
    assert!(!s.failing_in_inbox().await);
    l.server.reset().await;
    wiremock::Mock::given(wiremock::matchers::any())
        .respond_with(wiremock::ResponseTemplate::new(503))
        .mount(&l.server)
        .await;
    s.request(&s.noah, &[MOON_SHAPED_POOL]).await;
    s.m.env.drain().await;
    assert!(s.failing_in_inbox().await);
}

/// Radiohead is in Lidarr, but not monitored: Lidarr searches for none of
/// its albums, and Starr does not switch the artist on.
async fn artist_off() -> AtLidarr {
    let s = without_source().await;
    let (lidarr, server) = fake_lidarr().await;
    lidarr.state().radiohead_with(OK_COMPUTER, false, 0);
    lidarr.state().artist.as_mut().unwrap()["monitored"] = json!(false);
    let lidarr_id = s.add_lidarr(&server.uri()).await;
    s.lidarr_as_source(lidarr_id).await;
    s.request(&s.noah, &[OK_COMPUTER]).await;
    s.m.env.drain().await;
    AtLidarr {
        s,
        lidarr,
        lidarr_id,
        server,
    }
}

#[tokio::test]
async fn an_album_whose_artist_is_off_says_so_and_goes_out_once_it_is_on() {
    let l = artist_off().await;
    let s = &l.s;
    assert!(l.monitored(OK_COMPUTER));
    let requests = s.admin(get("/api/v1/admin/requests")).await;
    let item = &requests.body[0]["items"][0];
    assert_eq!(item["state"], "failed", "{}", requests.raw);
    assert_eq!(item["errorCode"], "artist_not_monitored");
    let error = item["lastError"].as_str().unwrap();
    assert!(error.contains("but not its artist"), "{error}");
    let artist = l.lidarr.state().artist.clone().unwrap();
    assert_eq!(artist["monitored"], false, "left to the admin");
    assert_eq!(l.lidarr.state().forbidden, Vec::<String>::new());

    l.lidarr.state().artist.as_mut().unwrap()["monitored"] = json!(true);
    l.lidarr.state().writes.clear();
    let id = item["acquisitionId"].as_i64().unwrap();
    let path = format!("/api/v1/admin/acquisitions/{id}/retry");
    let res = s.admin(post(&path, json!({}))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    s.m.env.drain().await;
    assert_eq!(s.my_requests(&s.noah).await[0]["state"], "submitted");
    let searches = l.lidarr.state().writes_to("POST", "/api/v1/command");
    assert_eq!(searches.len(), 1);
}

/// Starr switched the album on, so it is Starr's to switch off, also after
/// somebody else asked for it again.
#[tokio::test]
async fn an_album_whose_artist_is_off_moves_like_the_others() {
    for again in [false, true] {
        let l = artist_off().await;
        let s = &l.s;
        if again {
            s.listed(&s.m.mia, OK_COMPUTER).await;
            s.m.env.drain().await;
        }
        s.use_wishlist().await;
        let offer = s.move_all().await;
        assert_eq!(offer["notMoved"], json!([]), "{again}: {offer}");
        assert_eq!(s.wishlist().await.len(), 1);
        assert!(!l.monitored(OK_COMPUTER));
    }
}

/// Once nobody wants it, Starr switches the album off again, so that it is
/// not loaded when the artist is switched on.
#[tokio::test]
async fn a_withdrawn_album_whose_artist_is_off_is_switched_off() {
    let l = artist_off().await;
    let s = &l.s;
    let id = s.my_requests(&s.noah).await[0]["id"].as_i64().unwrap();
    let path = format!("/api/v1/requests/{id}/cancel");
    let res = s.as_member(&s.noah, post(&path, json!({}))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    s.m.env.drain().await;
    assert!(!l.monitored(OK_COMPUTER));
    assert_eq!(
        s.count("SELECT count(*) FROM acquisition WHERE state = 'cancelled'")
            .await,
        1
    );
}

/// Nobody withdrew what moved, so Downloads does not list it as withdrawn.
#[tokio::test]
async fn downloads_leaves_out_what_moved_and_keeps_what_was_withdrawn() {
    let l = at_lidarr(&[MOON_SHAPED_POOL]).await;
    let s = &l.s;
    let id = s.my_requests(&s.noah).await[0]["id"].as_i64().unwrap();
    let path = format!("/api/v1/requests/{id}/cancel");
    let res = s.as_member(&s.noah, post(&path, json!({}))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    s.move_all().await;
    assert_eq!(s.wishlist().await.len(), 1);
    let downloads = s.admin(get("/api/v1/admin/acquisitions")).await;
    let states: Vec<_> = downloads.body.as_array().unwrap().iter().collect();
    assert_eq!(states.len(), 1, "{}", downloads.raw);
    assert_eq!(states[0]["state"], "cancelled");
    assert_eq!(states[0]["album"]["id"], MOON_SHAPED_POOL);
}

/// The process died after Lidarr stopped and before Starr wrote it down:
/// the next run finds nothing left to stop and moves the album.
#[tokio::test]
async fn a_move_interrupted_halfway_goes_on() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    s.ask_to_move().await;
    l.lidarr.state().album(OK_COMPUTER)["monitored"] = json!(false);
    // The run that began it is gone, with its job.
    s.sql("DELETE FROM job").await;
    // Nothing is searched again in between.
    s.sql("UPDATE acquisition SET submitted_at = '2025-01-01T00:00:00.000Z'")
        .await;
    l.lidarr.state().writes.clear();
    s.run("requests.submit").await;
    assert_eq!(l.lidarr.state().writes, vec![]);
    assert_eq!(s.wishlist().await.len(), 1);
    assert_eq!(s.offer().await["albums"], 0);
    l.one_order_each().await;
    for who in [&s.m.mia, &s.noah] {
        assert_eq!(s.my_requests(who).await[0]["state"], "submitted");
    }
}

/// One member cancels while the move waits: the other's request moves. Once
/// nobody wants it, nothing moves and the order ends as any cancelled one.
#[tokio::test]
async fn cancelling_during_the_move_ends_only_that_request() {
    let l = at_lidarr(&[OK_COMPUTER, MOON_SHAPED_POOL]).await;
    let s = &l.s;
    s.ask_to_move().await;
    for request in s.my_requests(&s.noah).await.as_array().unwrap() {
        let id = request["id"].as_i64().unwrap();
        let res = s
            .as_member(
                &s.noah,
                post(&format!("/api/v1/requests/{id}/cancel"), json!({})),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }
    s.m.env.drain().await;
    let list = s.wishlist().await;
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0]["title"], "OK Computer");
    assert_eq!(list[0]["requests"].as_array().unwrap().len(), 1);
    assert!(!l.monitored(OK_COMPUTER) && !l.monitored(MOON_SHAPED_POOL));
    let offer = s.offer().await;
    assert_eq!((&offer["albums"], &offer["moving"]), (&json!(0), &json!(0)));
    assert!(
        s.my_requests(&s.noah)
            .await
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["state"] == "cancelled")
    );
}

/// Someone asked for the album while its order at Lidarr had failed, so it
/// stands on the list already: the move brings both orders together.
#[tokio::test]
async fn an_album_wanted_at_both_ends_up_once_on_the_list() {
    let l = at_lidarr(&[]).await;
    let s = &l.s;
    s.listed_beside(&s.noah, OK_COMPUTER).await;
    assert_eq!(s.wishlist().await.len(), 1);
    assert_eq!(s.move_all().await["albums"], 0);
    let list = s.wishlist().await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["requests"].as_array().unwrap().len(), 2);
    assert!(!l.monitored(OK_COMPUTER));
    l.one_order_each().await;
}

/// Only what Starr itself switched on is switched off. What Lidarr monitors
/// otherwise would go on being searched, so it stays, until the admin stops
/// it there.
#[tokio::test]
async fn an_album_monitored_before_starr_stays_with_lidarr() {
    let s = without_source().await;
    let (lidarr, server) = fake_lidarr().await;
    lidarr.state().radiohead_with(OK_COMPUTER, true, 0);
    let lidarr_id = s.add_lidarr(&server.uri()).await;
    s.lidarr_as_source(lidarr_id).await;
    s.request(&s.noah, &[OK_COMPUTER]).await;
    s.m.env.drain().await;
    s.use_wishlist().await;
    lidarr.state().writes.clear();
    let offer = s.move_all().await;
    assert_eq!(offer["notMoved"][0]["code"], "not_ours", "{offer}");
    assert_eq!(s.wishlist().await.len(), 0);
    assert_eq!(lidarr.state().writes, vec![]);
    lidarr.state().album(OK_COMPUTER)["monitored"] = json!(false);
    s.move_all().await;
    assert_eq!(s.wishlist().await.len(), 1);
    assert_eq!(lidarr.state().writes, vec![]);
}

/// Lidarr took the album, but Starr never heard so and counts it as failed:
/// it is searching there, so it does not move silently.
#[tokio::test]
async fn an_album_lidarr_took_without_starr_knowing_stays() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    s.sql(
        "UPDATE acquisition SET state = 'failed', error_code = 'transient', last_error = 'timeout',
             starr_added = 0, starr_monitored = 0",
    )
    .await;
    let offer = s.move_all().await;
    assert_eq!(offer["notMoved"][0]["code"], "not_ours", "{offer}");
    assert_eq!(s.wishlist().await.len(), 0);
}

/// Lidarr answers, but not to the stop: nothing moves, and Starr still knows
/// that the monitoring is its own when the admin goes back to Lidarr.
#[tokio::test]
async fn an_unconfirmed_stop_moves_nothing_and_is_not_forgotten() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    wiremock::Mock::given(wiremock::matchers::method("PUT"))
        .respond_with(wiremock::ResponseTemplate::new(503))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&l.server)
        .await;
    let offer = s.move_all().await;
    assert_eq!(offer["notMoved"][0]["code"], "stop_unconfirmed", "{offer}");
    assert_eq!(s.wishlist().await.len(), 0);
    assert!(l.monitored(OK_COMPUTER));

    s.lidarr_as_source(l.lidarr_id).await;
    s.m.env.drain().await;
    for who in [&s.noah, &s.m.mia] {
        let id = s.my_requests(who).await[0]["id"].as_i64().unwrap();
        let path = format!("/api/v1/requests/{id}/cancel");
        let res = s.as_member(who, post(&path, json!({}))).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }
    s.m.env.drain().await;
    assert!(!l.monitored(OK_COMPUTER), "Starr switched it on");
}

/// The album left Lidarr and someone else put it back there: a retry does
/// not make the monitoring Starr's, and a cancellation leaves it alone.
#[tokio::test]
async fn what_someone_put_back_into_lidarr_is_not_starrs() {
    let l = at_lidarr(&[]).await;
    let s = &l.s;
    let artist = l.lidarr.state().artist.take();
    s.run("acquisitions.sync").await;
    let failed = s
        .count("SELECT id FROM acquisition WHERE state = 'failed'")
        .await;
    l.lidarr.state().artist = artist;
    let path = format!("/api/v1/admin/acquisitions/{failed}/retry");
    let res = s.admin(post(&path, json!({}))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    s.m.env.drain().await;
    let id = s.my_requests(&s.m.mia).await[0]["id"].as_i64().unwrap();
    let path = format!("/api/v1/requests/{id}/cancel");
    let res = s.as_member(&s.m.mia, post(&path, json!({}))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    s.m.env.drain().await;
    assert!(l.monitored(OK_COMPUTER));
}

/// Music has no source any more: a move that had begun goes back to Lidarr.
#[tokio::test]
async fn without_a_source_a_begun_move_is_called_off() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    s.ask_to_move().await;
    s.sql("DELETE FROM job").await;
    s.sql("UPDATE acquisition_move SET stopping_at = '2026-01-01T00:00:00.000Z'")
        .await;
    l.lidarr.state().album(OK_COMPUTER)["monitored"] = json!(false);
    let role = s.music().await["source"]["id"].as_i64().unwrap();
    let path = format!("/api/v1/categories/music/roles/{role}?confirm=true");
    let res = s.admin(delete(&path)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    s.m.env.drain().await;
    assert_eq!(s.count("SELECT count(*) FROM acquisition_move").await, 0);
    assert!(l.monitored(OK_COMPUTER));
}

/// An older release knows no moves: it went back to Lidarr and left one
/// waiting. The album stays there with its order.
#[tokio::test]
async fn a_move_left_over_by_an_older_release_does_nothing() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    s.lidarr_as_source(l.lidarr_id).await;
    s.m.env.drain().await;
    s.sql(
        "INSERT INTO acquisition_move (acquisition_id, requested_at, requested_by)
         SELECT id, '2026-01-01T00:00:00.000Z', 'root' FROM acquisition",
    )
    .await;
    s.run("requests.submit").await;
    assert_eq!(s.count("SELECT count(*) FROM acquisition_move").await, 0);
    assert!(l.monitored(OK_COMPUTER));
    assert_eq!(
        s.count("SELECT count(*) FROM acquisition WHERE state = 'submitted'")
            .await,
        1
    );
}

/// Several albums of one request, of which Starr switched on only some: they
/// move with one line in its history.
#[tokio::test]
async fn a_request_reads_of_its_move_once() {
    let s = without_source().await;
    let (lidarr, server) = fake_lidarr().await;
    let lidarr_id = s.add_lidarr(&server.uri()).await;
    s.lidarr_as_source(lidarr_id).await;
    let res = s.request(&s.noah, &[OK_COMPUTER, MOON_SHAPED_POOL]).await;
    let id = res.body["request"]["id"].as_i64().unwrap();
    s.m.env.drain().await;
    s.use_wishlist().await;
    s.sql(
        "UPDATE acquisition SET starr_added = 0, starr_monitored = 0 WHERE catalog_item_id =
             (SELECT id FROM catalog_item WHERE title = 'OK Computer')",
    )
    .await;
    lidarr.state().album(OK_COMPUTER)["monitored"] = json!(false);
    s.move_all().await;
    assert_eq!(s.wishlist().await.len(), 2);
    let moved: Vec<String> = s.history(id).await;
    let moved: Vec<&String> = moved.iter().filter(|d| d.contains("moved")).collect();
    assert_eq!(moved, ["2 albums moved from Lidarr to Starr"]);
}

/// The admin went back to Lidarr before the move ran: it is off.
#[tokio::test]
async fn switching_back_calls_the_move_off() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    s.ask_to_move().await;
    s.lidarr_as_source(l.lidarr_id).await;
    s.m.env.drain().await;
    assert!(l.monitored(OK_COMPUTER));
    assert_eq!(s.wishlist().await.len(), 0);
    assert_eq!(s.offer().await["albums"], 0);
    s.use_wishlist().await;
    s.m.env.drain().await;
    let offer = s.offer().await;
    assert_eq!((&offer["albums"], &offer["moving"]), (&json!(1), &json!(0)));
}

/// The admin went back to Lidarr after a run had stopped the monitoring and
/// died: Lidarr gets the album again instead of forgetting it.
#[tokio::test]
async fn switching_back_after_an_interrupted_move_submits_again() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    s.ask_to_move().await;
    s.sql("DELETE FROM job").await;
    let db = &s.m.env.app.state.db;
    let unit = db
        .due_moves(chrono::Utc::now())
        .await
        .unwrap()
        .remove(0)
        .unit;
    assert!(
        db.begin_move(unit.acquisition_id, chrono::Utc::now())
            .await
            .unwrap()
    );
    l.lidarr.state().album(OK_COMPUTER)["monitored"] = json!(false);
    s.lidarr_as_source(l.lidarr_id).await;
    assert!(l.monitored(OK_COMPUTER));
    assert_eq!(s.wishlist().await.len(), 0);
    for who in [&s.m.mia, &s.noah] {
        assert_eq!(s.my_requests(who).await[0]["state"], "submitted");
    }
}

/// Before Lidarr is removed the admin hears what is open there, and which of
/// it can still move. Removing it all the same tells the members.
#[tokio::test]
async fn a_removal_says_before_what_is_open_at_lidarr() {
    let l = at_lidarr(&[OK_COMPUTER, MOON_SHAPED_POOL]).await;
    let s = &l.s;
    let path = format!("/api/v1/services/{}", l.lidarr_id);
    let removal = format!("{path}/removal");
    let res = s.admin(get(&removal)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(
        res.body["open"],
        json!([{ "category": "music", "requests": 3, "waiting": 3, "underWay": 0 }])
    );
    // Noah's and Mia's album begins to load: it can't move any more.
    s.sql(
        "UPDATE acquisition SET state = 'downloading' WHERE catalog_item_id =
             (SELECT id FROM catalog_item WHERE title = 'OK Computer')",
    )
    .await;
    let res = s.admin(get(&removal)).await;
    assert_eq!(
        res.body["open"],
        json!([{ "category": "music", "requests": 3, "waiting": 1, "underWay": 2 }])
    );
    assert_eq!(s.offer().await["albums"], 1);

    let failed = "request_failed".to_owned();
    assert!(!s.kinds(&s.m.mia).await.contains(&failed));
    let res = s.admin(delete(&path)).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    for who in [&s.m.mia, &s.noah] {
        assert_eq!(s.my_requests(who).await[0]["state"], "failed");
        assert!(s.kinds(who).await.contains(&failed));
    }
    let res = s.admin(get(&removal)).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert_eq!(res.code(), "services.not_found");
}

/// What was in the way at Lidarr is nothing anybody could still change once
/// it is removed.
#[tokio::test]
async fn a_removed_lidarr_leaves_no_reason_to_stay() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    s.pause(l.lidarr_id, true).await;
    assert_eq!(s.move_all().await["notMoved"][0]["code"], "writes_paused");
    let path = format!("/api/v1/services/{}", l.lidarr_id);
    let res = s.admin(delete(&path)).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let offer = s.offer().await;
    assert_eq!(offer["notMoved"], json!([]), "{offer}");
    assert_eq!(offer["albums"], 1);
}

/// Lidarr is gone from Starr: nobody is left to ask, and the albums that
/// failed with it move.
#[tokio::test]
async fn albums_of_a_removed_lidarr_move_too() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    let path = format!("/api/v1/services/{}", l.lidarr_id);
    let res = s.admin(delete(&path)).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let offer = s.offer().await;
    assert_eq!(
        (&offer["albums"], &offer["service"]),
        (&json!(1), &Value::Null)
    );
    s.move_all().await;
    assert_eq!(s.wishlist().await.len(), 1);
    for who in [&s.m.mia, &s.noah] {
        assert_eq!(s.my_requests(who).await[0]["state"], "submitted");
    }
}

#[tokio::test]
async fn from_the_wishlist_to_lidarr_it_is_a_fresh_submission() {
    let s = setup().await;
    let first = s.listed(&s.noah, OK_COMPUTER).await;
    s.listed(&s.m.mia, OK_COMPUTER).await;
    s.listed(&s.noah, MOON_SHAPED_POOL).await;
    s.mark("A Moon Shaped Pool").await;
    let told = (s.kinds(&s.noah).await, s.kinds(&s.m.mia).await);
    let quota = s.quota_used(&s.noah).await;
    let (lidarr, server) = fake_lidarr().await;
    let lidarr_id = s.add_lidarr(&server.uri()).await;

    // Chosen, but without its settings: refused with the reason.
    let res = s
        .admin(put(
            "/api/v1/categories/music/source",
            json!({ "serviceId": lidarr_id }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    s.m.env.drain().await;
    let offer = s.offer().await;
    assert_eq!(offer["to"], "service", "{offer}");
    assert_eq!(offer["service"], "Lidarr");
    assert_eq!(offer["albums"], 1, "what is marked as arrived stays");
    assert_eq!(offer["ready"], false);
    let refused = s.admin(post(MOVE, json!({}))).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.raw);
    assert_eq!(refused.code(), "requests.category_not_ready");
    assert_eq!(s.wishlist().await.len(), 2);

    s.lidarr_as_source(lidarr_id).await;
    assert_eq!(s.offer().await["ready"], true);
    let offer = s.move_all().await;
    assert_eq!(offer["albums"], 0, "{offer}");
    let sent = lidarr.state().writes_to("POST", "/api/v1/album");
    assert_eq!(sent.len(), 1, "one order for two members");
    assert_eq!(sent[0]["foreignAlbumId"], OK_COMPUTER);
    assert_eq!(sent[0]["artist"]["qualityProfileId"], 2);
    assert_eq!(sent[0]["artist"]["rootFolderPath"], "/music");
    let downloads = s.admin(get("/api/v1/admin/acquisitions")).await;
    assert_eq!(downloads.body.as_array().unwrap().len(), 1);
    assert_eq!(downloads.body[0]["requests"], 2);
    assert_eq!(downloads.body[0]["state"], "submitted");
    assert_eq!((s.kinds(&s.noah).await, s.kinds(&s.m.mia).await), told);
    assert_eq!(s.quota_used(&s.noah).await, quota);
    let moved: Vec<String> = s
        .history(first)
        .await
        .into_iter()
        .filter(|d| d.contains("moved"))
        .collect();
    assert_eq!(moved, ["“OK Computer” moved from Starr to Lidarr"]);
    // The repeated search counts from now.
    assert_eq!(
        s.count(
            "SELECT count(*) FROM acquisition a JOIN service_instance s
                 ON s.id = a.service_instance_id WHERE s.adapter_type = 'lidarr'
                 AND a.search_count = 0 AND a.submitted_at > '2026-01-01'"
        )
        .await,
        1
    );
    assert_eq!(
        s.count("SELECT count(*) FROM audit_log WHERE action = 'categories.source_move'")
            .await,
        1
    );
    // Again: nothing left to do.
    s.move_all().await;
    assert_eq!(lidarr.state().writes_to("POST", "/api/v1/album").len(), 1);
}

/// There and back again: one order each time, with a fresh start in Lidarr.
#[tokio::test]
async fn an_album_can_move_there_and_back() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    s.sql("UPDATE acquisition SET search_count = 4, search_failures = 2")
        .await;
    s.move_all().await;
    assert_eq!(s.wishlist().await.len(), 1);
    s.lidarr_as_source(l.lidarr_id).await;
    assert_eq!(s.offer().await["albums"], 1);
    s.move_all().await;
    assert_eq!(s.wishlist().await.len(), 0);
    assert!(l.monitored(OK_COMPUTER));
    l.one_order_each().await;
    assert_eq!(
        s.count("SELECT search_count + search_failures FROM acquisition WHERE state = 'submitted'")
            .await,
        0
    );
    s.use_wishlist().await;
    s.move_all().await;
    assert_eq!(s.wishlist().await.len(), 1);
    assert!(!l.monitored(OK_COMPUTER), "what Starr turned on again");
    l.one_order_each().await;
}

#[tokio::test]
async fn only_admins_move_and_only_music() {
    let s = setup().await;
    for req in [get(MOVE), post(MOVE, json!({}))] {
        let res = s.as_member(&s.noah, req).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);
    }
    for req in [get(MOVE), post(MOVE, json!({}))] {
        let res = req.send(&s.m.env.app).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{}", res.raw);
    }
    let movies = MOVE.replace("music", "movies");
    for req in [get(&movies), post(&movies, json!({}))] {
        let res = s.admin(req).await;
        assert_eq!(res.code(), "categories.adapter_unsuited", "{}", res.raw);
    }
    // Nothing to move, and no source at all.
    assert_eq!(s.offer().await["albums"], 0);
    let bare = without_source().await;
    assert_eq!(bare.offer().await["to"], Value::Null);
    let res = bare.admin(post(MOVE, json!({}))).await;
    assert_eq!(res.code(), "requests.category_not_ready", "{}", res.raw);
}

/// An album that had failed in Lidarr moves like the others, and what the
/// admins were told about it then leads to the wishlist.
#[tokio::test]
async fn a_failed_album_moves_and_its_notification_leads_to_the_list() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    let id = s
        .count("SELECT id FROM acquisition WHERE state = 'submitted'")
        .await;
    let actor = starr_db::requests::Actor {
        trigger: starr_db::requests::EventTrigger::System,
        name: "test",
    };
    let db = &s.m.env.app.state.db;
    assert!(
        db.fail_acquisition(id, "not_found", "gone", actor, chrono::Utc::now())
            .await
            .unwrap()
    );
    let leads_to_the_list = async || {
        let bell = s.admin(get("/api/v1/admin/notifications")).await;
        let items = bell.body["items"].as_array().unwrap().clone();
        let failed = items.iter().find(|n| n["acquisitionId"] == id).unwrap();
        failed["wishlist"].clone()
    };
    l.lidarr.state().artist = None;
    assert_eq!(leads_to_the_list().await, false);
    assert_eq!(s.offer().await["albums"], 1);
    s.move_all().await;
    assert_eq!(s.wishlist().await[0]["state"], "submitted");
    assert_eq!(leads_to_the_list().await, true);
    assert_eq!(s.my_requests(&s.noah).await[0]["state"], "submitted");
}
