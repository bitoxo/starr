//! The way out of Lidarr as one answer, from a stack that has only Lidarr to
//! one without it.

use chrono::TimeDelta;

use super::moves::{at_lidarr, complete_but_not_shown};
use super::*;

const LEAVING: &str = "/api/v1/admin/leaving-lidarr";
const NAMES: [&str; 8] = [
    "music_server",
    "adapters",
    "sorter",
    "wishlist",
    "first_album",
    "open_albums",
    "watched_artists",
    "remove_lidarr",
];

impl Setup {
    async fn leaving(&self) -> Value {
        let res = self.admin(get(LEAVING)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    }

    /// The status of each step, in order, with what blocks it.
    async fn steps(&self) -> Vec<String> {
        let state = self.leaving().await;
        let steps = state["steps"].as_array().unwrap();
        let names: Vec<&str> = steps.iter().map(|s| s["step"].as_str().unwrap()).collect();
        assert_eq!(names, NAMES);
        steps
            .iter()
            .map(|s| {
                let by = s["blockedBy"].as_array().unwrap();
                let by: Vec<&str> = by.iter().map(|b| b.as_str().unwrap()).collect();
                assert_eq!(by.is_empty(), s["status"] != "blocked", "{s}");
                [&[s["status"].as_str().unwrap()][..], &by]
                    .concat()
                    .join(" ")
            })
            .collect()
    }

    async fn settle(&self, lidarr: i64, settled: bool) -> TestResponse {
        self.admin(put(
            &format!("/api/v1/services/{lidarr}/watched-artists/settled"),
            json!({ "settled": settled }),
        ))
        .await
    }

    async fn read_artists(&self, lidarr: i64) {
        let path = format!("/api/v1/services/{lidarr}/watched-artists/refresh");
        let res = self.admin(post(&path, json!({}))).await;
        assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
        self.m.env.drain().await;
    }
}

#[tokio::test]
async fn before_the_first_step_everything_is_open_or_waits() {
    let s = without_source().await;
    s.sql("UPDATE service_instance SET library_read_at = NULL")
        .await;
    let (_lidarr, server) = fake_lidarr().await;
    let lidarr_id = s.add_lidarr(&server.uri()).await;
    s.lidarr_as_source(lidarr_id).await;
    s.sql("UPDATE service_instance SET library_read_at = NULL")
        .await;
    assert_eq!(
        s.steps().await,
        [
            "open",
            "not_needed",
            "not_needed",
            "blocked music_server",
            "blocked wishlist",
            "blocked wishlist",
            "open",
            "blocked wishlist watched_artists",
        ]
    );
    let state = s.leaving().await;
    assert_eq!(state["source"], "Lidarr");
    assert_eq!(state["musicServers"].as_array().unwrap().len(), 1);
    assert_eq!(state["libraryReadAt"], Value::Null);
    assert_eq!(state["lidarr"][0]["artists"]["fetchedAt"], Value::Null);
    for who in [None, Some(&s.noah)] {
        let res = match who {
            None => get(LEAVING).send(&s.m.env.app).await,
            Some(who) => s.as_member(who, get(LEAVING)).await,
        };
        let expected = who.map_or(StatusCode::UNAUTHORIZED, |_| StatusCode::FORBIDDEN);
        assert_eq!(res.status, expected, "{}", res.raw);
    }
}

/// From Lidarr to nothing but the music server, by hand: no service of the
/// admin's is needed on the way.
#[tokio::test]
async fn an_admin_leaves_step_by_step() {
    let l = at_lidarr(&[OK_COMPUTER]).await;
    let s = &l.s;
    s.run("inventory.sync").await;
    // Lidarr looks for new albums of one artist by itself.
    l.lidarr.state().artist.as_mut().unwrap()["monitorNewItems"] = json!("all");
    assert_eq!(
        s.steps().await,
        [
            "done",
            "not_needed",
            "not_needed",
            "done",
            "open",
            "open",
            "open",
            "blocked open_albums watched_artists",
        ]
    );
    let state = s.leaving().await;
    let album = &state["openAlbums"][0];
    assert_eq!(
        (&album["title"], &album["service"], &album["state"]),
        (&json!("OK Computer"), &json!("Lidarr"), &json!("can_move"))
    );
    assert_eq!(state["lidarr"][0]["open"][0]["requests"], 2);

    // One album goes the whole way by hand.
    s.listed(&s.noah, MOON_SHAPED_POOL).await;
    s.date_back("acquisition", "submitted_at", TimeDelta::hours(1))
        .await;
    s.scan(&[(MOON_SHAPED_POOL, 14)]).await;
    let state = s.leaving().await;
    assert_eq!(state["steps"][4]["status"], "done", "{state}");
    assert_eq!(state["firstAlbum"]["adapters"], Value::Null);

    s.move_all().await;
    assert_eq!(s.leaving().await["openAlbums"], json!([]));

    // Nobody read the artists: that is not "dealt with".
    let res = s.settle(l.lidarr_id, true).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    s.read_artists(l.lidarr_id).await;
    let artists = s.leaving().await["lidarr"][0]["artists"].clone();
    assert_eq!(
        (&artists["total"], &artists["left"], &artists["followed"]),
        (&json!(1), &json!(1), &json!(0)),
        "{artists}"
    );
    assert_eq!(s.steps().await[6..], ["open", "blocked watched_artists"]);
    let res = s.settle(l.lidarr_id, true).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["settledBy"], "root", "{}", res.raw);
    assert_eq!(s.steps().await[4..], ["done", "done", "done", "open"]);
    s.settle(l.lidarr_id, false).await;
    assert_eq!(s.steps().await[6], "open");
    s.settle(l.lidarr_id, true).await;

    let path = format!("/api/v1/services/{}?confirm=true", l.lidarr_id);
    let res = s.admin(delete(&path)).await;
    assert!(res.status.is_success(), "{}", res.raw);
    assert_eq!(s.steps().await[4..], ["done", "done", "not_needed", "done"]);
    assert_eq!(s.leaving().await["lidarr"], json!([]));
}

/// Each kind of album is named, and the numbers are those of the move.
#[tokio::test]
async fn open_albums_say_whether_they_can_move() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    let album = async || s.leaving().await["openAlbums"][0].clone();
    let found = album().await;
    assert_eq!(
        (&found["state"], &found["complete"]),
        (&json!("can_move"), &json!(true)),
        "{found}"
    );
    // Complete there, it no longer counts as "loading" when Lidarr goes.
    let open = s.leaving().await["lidarr"][0]["open"][0].clone();
    assert_eq!(
        (&open["waiting"], &open["underWay"]),
        (&json!(2), &json!(0)),
        "{open}"
    );
    l.lidarr.state().album(OK_COMPUTER)["statistics"] =
        json!({ "trackFileCount": 3, "trackCount": 12, "totalTrackCount": 12 });
    s.move_all().await;
    s.run("acquisitions.sync").await;
    let found = album().await;
    assert_eq!(
        (&found["state"], &found["complete"], &found["code"]),
        (&json!("loading"), &json!(false), &json!("in_progress")),
        "{found}"
    );
    s.scan(&[(OK_COMPUTER, 3)]).await;
    s.run("acquisitions.sync").await;
    assert_eq!(album().await["state"], "partly_there");
}

/// With services of the admin's, theirs is the way an album has to go: one
/// brought by hand, marked, or moved over with its files shows nothing.
#[tokio::test]
async fn the_first_album_is_one_the_services_brought() {
    let l = complete_but_not_shown().await;
    let s = &l.s;
    s.move_all().await;
    s.scan(&[(OK_COMPUTER, 11)]).await;
    assert_eq!(s.my_requests(&s.noah).await[0]["state"], "available");
    assert_eq!(s.steps().await[4], "open", "Lidarr brought its files");

    s.listed(&s.noah, MOON_SHAPED_POOL).await;
    s.date_back("acquisition", "submitted_at", TimeDelta::hours(1))
        .await;
    let (_, key) = s.new_service("Fetcher", "adapter").await;
    assert_eq!(s.steps().await[1], "open", "it has not called yet");
    let id = s.wanted(&key, None).await["orders"][0]["id"]
        .as_i64()
        .unwrap();
    assert_eq!(s.steps().await[1..3], ["done", "not_needed"]);
    s.reported(&key, id, json!({ "status": "delivered" }), "open")
        .await;
    s.scan(&[(OK_COMPUTER, 11), (MOON_SHAPED_POOL, 14)]).await;
    let state = s.leaving().await;
    assert_eq!(state["steps"][4]["status"], "done", "{state}");
    assert_eq!(state["firstAlbum"]["adapters"], "Fetcher");
    // A sorter since then: none has gone through it yet.
    s.new_service("Sorter", "sorter").await;
    assert_eq!(s.steps().await[2], "open");
    assert_eq!(s.steps().await[4], "open");
}
