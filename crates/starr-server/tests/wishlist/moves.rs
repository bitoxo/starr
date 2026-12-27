//! Open albums an admin moves between Lidarr and the wishlist after the
//! source of music changed.

use super::*;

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

    async fn use_wishlist(&self) {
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

    async fn quota_used(&self, who: &Member) -> Value {
        self.as_member(who, get("/api/v1/me/quotas")).await.body
    }
}

struct AtLidarr {
    s: Setup,
    lidarr: common::lidarr::FakeLidarr,
    lidarr_id: i64,
    server: MockServer,
}

/// Lidarr (fake) as the source, with these albums of Noah's (and OK
/// Computer of Mia's too) searching there, then the wishlist chosen.
async fn at_lidarr(albums: &[&str]) -> AtLidarr {
    let s = without_source().await;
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
    assert_eq!(moved, ["“OK Computer” moved from Lidarr to the wishlist"]);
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

/// Someone asked for the album after the switch, so it stands on the list
/// already: the move brings both orders together.
#[tokio::test]
async fn an_album_wanted_at_both_ends_up_once_on_the_list() {
    let l = at_lidarr(&[]).await;
    let s = &l.s;
    s.listed(&s.noah, OK_COMPUTER).await;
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
    assert_eq!(moved, ["2 albums moved from Lidarr to the wishlist"]);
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
    assert_eq!(moved, ["“OK Computer” moved from the wishlist to Lidarr"]);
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
