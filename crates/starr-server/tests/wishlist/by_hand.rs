//! Albums an admin marks as arrived because the music server has them
//! without Starr recognising them: they stay available through every check,
//! nobody is told twice, and the admin can take the mark back.

use super::*;

const ADMIN: &str = "root";

impl Setup {
    /// Requested by `who`, approved and on the list; its request.
    pub async fn listed(&self, who: &Member, album: &str) -> i64 {
        let res = self.request(who, &[album]).await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
        let id = res.body["request"]["id"].as_i64().unwrap();
        if res.body["request"]["state"] == "pending_approval" {
            self.approve(id, who.id).await;
        }
        self.m.env.drain().await;
        id
    }

    pub async fn entry(&self, title: &str) -> Value {
        let list = self.wishlist().await;
        list.iter()
            .find(|e| e["title"] == title)
            .unwrap_or_else(|| panic!("{title} is not on the page: {list:?}"))
            .clone()
    }

    pub async fn mark(&self, title: &str) -> TestResponse {
        let id = self.entry(title).await["id"].as_i64().unwrap();
        self.admin(post(
            &format!("/api/v1/admin/wishlist/{id}/arrived"),
            json!({}),
        ))
        .await
    }

    pub async fn unmark(&self, title: &str) -> TestResponse {
        let id = self.entry(title).await["id"].as_i64().unwrap();
        self.admin(delete(&format!("/api/v1/admin/wishlist/{id}/arrived")))
            .await
    }

    pub async fn told(&self, who: &Member, kind: &str) -> usize {
        self.kinds(who).await.iter().filter(|k| *k == kind).count()
    }

    pub async fn sql(&self, sql: &'static str) {
        sqlx::query(sql)
            .execute(self.m.env.app.state.db.pool())
            .await
            .unwrap();
    }

    /// Long after the last look, so that nothing waits for its time.
    async fn age(&self) {
        self.sql("UPDATE inventory SET last_seen = '2026-01-01T00:00:00.000Z'")
            .await;
        self.sql("UPDATE acquisition SET synced_at = '2026-01-01T00:00:00.000Z'")
            .await;
    }

    pub async fn album_page(&self, who: &Member, album: &str) -> Value {
        let res = self
            .as_member(who, get(&format!("/api/v1/albums/{album}")))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // one story, from the list to a lost file
async fn a_smaller_edition_marked_by_hand_is_there_for_good() {
    let s = setup().await;
    s.listed(&s.m.mia, OK_COMPUTER).await;
    s.listed(&s.noah, OK_COMPUTER).await;
    // An edition with fewer tracks than MusicBrainz counts.
    s.scan(&[(OK_COMPUTER, 5)]).await;
    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["state"], "partially_available");
    assert_eq!(entry["marked"], Value::Null);
    assert_eq!(entry["releaseGroup"], OK_COMPUTER);
    // How much of it is there: on the list, for members and in the
    // request's details.
    let tracks = json!({ "have": 5, "total": 14 });
    assert_eq!(entry["tracks"], tracks);
    let mine = &s.my_requests(&s.noah).await[0];
    let ready = |item: &Value| item["journey"]["steps"].as_array().unwrap().last().cloned();
    assert_eq!(ready(&mine["items"][0]).unwrap()["tracks"], tracks);
    let detail = s
        .admin(get(&format!("/api/v1/admin/requests/{}", mine["id"])))
        .await;
    assert_eq!(
        ready(&detail.body["request"]["items"][0]).unwrap()["tracks"],
        tracks,
        "{}",
        detail.raw
    );

    let res = s.mark("OK Computer").await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    // Done for both, as if the server had it, each told once.
    for who in [&s.m.mia, &s.noah] {
        assert_eq!(s.my_requests(who).await[0]["state"], "available");
        assert_eq!(s.told(who, "request_available").await, 1);
        assert_eq!(s.album_page(who, OK_COMPUTER).await["status"], "available");
    }
    // The page says who marked it and when, and offers to take it back.
    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["state"], "available");
    assert_eq!(entry["marked"]["by"], ADMIN);
    assert!(entry["marked"]["at"].is_string(), "{entry}");
    assert_eq!(entry["tracks"], Value::Null, "there, says the admin");
    assert_eq!(s.by_word().await, "marked");
    assert_eq!(entry["requests"].as_array().unwrap().len(), 2);
    assert_eq!(
        s.count(
            "SELECT count(*) FROM audit_log WHERE action = 'wishlist.mark_arrived'
                 AND target = 'OK Computer' AND actor_name = 'root'"
        )
        .await,
        1
    );
    let id = s.my_requests(&s.noah).await[0]["id"].as_i64().unwrap();
    let detail = s.admin(get(&format!("/api/v1/admin/requests/{id}"))).await;
    let last = detail.body["events"].as_array().unwrap().last().unwrap();
    assert_eq!(last["detail"], "“OK Computer” marked as arrived by hand");
    assert_eq!(last["actor"], ADMIN);
    // Members read nothing of it.
    let mine = s.as_member(&s.noah, get("/api/v1/requests")).await;
    assert!(!mine.raw.contains("by hand"), "{}", mine.raw);

    // Neither a sync nor the check for removed titles takes it away.
    s.age().await;
    s.scan(&[]).await;
    s.navidrome.state().lose(OK_COMPUTER);
    s.run("inventory.sync").await;
    s.age().await;
    s.run("inventory.sync").await;
    s.run("acquisitions.sync").await;
    assert_eq!(
        s.count("SELECT count(*) FROM inventory WHERE gone_since IS NOT NULL")
            .await,
        1,
        "the server lists it only as gone"
    );
    for who in [&s.m.mia, &s.noah] {
        assert_eq!(s.my_requests(who).await[0]["state"], "available");
    }

    // The real thing arrives: recognised, no longer a matter of the mark,
    // and nobody is told again.
    s.scan(&[(OK_COMPUTER, 14)]).await;
    s.age().await;
    s.run("acquisitions.sync").await;
    assert_eq!(s.wishlist().await, Vec::<Value>::new());
    assert_eq!(s.by_word().await, Value::Null);
    for who in [&s.m.mia, &s.noah] {
        assert_eq!(s.my_requests(who).await[0]["state"], "available");
        assert_eq!(s.told(who, "request_available").await, 1);
    }
}

#[tokio::test]
async fn an_album_the_server_does_not_list_at_all_can_be_marked_and_taken_back() {
    let s = setup().await;
    let id = s.listed(&s.noah, OK_COMPUTER).await;
    let entry = s.entry("OK Computer").await["id"].as_i64().unwrap();
    assert_eq!(
        s.mark("OK Computer").await.status,
        StatusCode::NO_CONTENT,
        "no files that Starr knows of"
    );
    let path = format!("/api/v1/admin/wishlist/{entry}/arrived");
    let again = s.admin(post(&path, json!({}))).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND, "{}", again.raw);
    assert_eq!(again.code(), "wishlist.not_listed");

    let told = s.kinds(&s.noah).await;
    let res = s.unmark("OK Computer").await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let back = s.entry("OK Computer").await;
    assert_eq!(back["state"], "submitted");
    assert_eq!(back["marked"], Value::Null);
    assert_eq!(s.my_requests(&s.noah).await[0]["state"], "submitted");
    assert_eq!(s.kinds(&s.noah).await, told, "nobody is told");
    assert_eq!(
        s.album_page(&s.noah, OK_COMPUTER).await["status"],
        "requested"
    );
    let detail = s.admin(get(&format!("/api/v1/admin/requests/{id}"))).await;
    let last = detail.body["events"].as_array().unwrap().last().unwrap();
    assert_eq!(last["detail"], "“OK Computer” is wanted again");
    assert_eq!(
        s.count("SELECT count(*) FROM audit_log WHERE action = 'wishlist.unmark_arrived'")
            .await,
        1
    );
    let twice = s.admin(delete(&path)).await;
    assert_eq!(twice.code(), "wishlist.not_marked", "{}", twice.raw);

    // From here on like any album on the list.
    s.scan(&[(OK_COMPUTER, 14)]).await;
    assert_eq!(s.my_requests(&s.noah).await[0]["state"], "available");
    assert_eq!(s.told(&s.noah, "request_available").await, 1);
}

/// Once the server has it itself there is nothing to take back.
#[tokio::test]
async fn a_recognised_album_is_not_put_back() {
    let s = setup().await;
    s.listed(&s.noah, OK_COMPUTER).await;
    let entry = s.entry("OK Computer").await["id"].as_i64().unwrap();
    s.mark("OK Computer").await;
    s.sql("UPDATE catalog_item SET metadata = json_set(metadata, '$.trackCount', 14) WHERE kind = 'album'")
        .await;
    s.scan(&[(OK_COMPUTER, 14)]).await;
    let res = s
        .admin(delete(&format!("/api/v1/admin/wishlist/{entry}/arrived")))
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "wishlist.recognised");
    assert_eq!(s.my_requests(&s.noah).await[0]["state"], "available");
}

/// Whoever asks later finds it there, whatever the source is by then.
#[tokio::test]
async fn a_later_request_starts_no_new_order() {
    let s = setup().await;
    // Mia's request waits while Noah's album is marked.
    s.listed(&s.noah, OK_COMPUTER).await;
    let res = s.request(&s.m.mia, &[MOON_SHAPED_POOL]).await;
    let waiting = res.body["request"]["id"].as_i64().unwrap();
    s.listed(&s.noah, MOON_SHAPED_POOL).await;
    s.mark("OK Computer").await;
    s.mark("A Moon Shaped Pool").await;

    let res = s.request(&s.m.mia, &[OK_COMPUTER]).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "requests.already_available");

    let (lidarr, server) = fake_lidarr().await;
    let lidarr_id = s.add_lidarr(&server.uri()).await;
    s.lidarr_as_source(lidarr_id).await;
    let res = s.request(&s.m.mia, &[OK_COMPUTER]).await;
    assert_eq!(res.code(), "requests.already_available", "{}", res.raw);
    // Approved only now: there at once, and Lidarr hears nothing of it.
    s.approve(waiting, s.m.mia.id).await;
    s.m.env.drain().await;
    assert_eq!(s.my_requests(&s.m.mia).await[0]["state"], "available");
    assert_eq!(s.told(&s.m.mia, "request_available").await, 1);
    assert_eq!(lidarr.state().writes, vec![]);
}

/// A request for several albums is done when all of them are there.
#[tokio::test]
async fn one_of_two_albums_marked_leaves_the_other_on_the_list() {
    let s = setup().await;
    s.request(&s.noah, &[OK_COMPUTER, MOON_SHAPED_POOL]).await;
    s.m.env.drain().await;
    s.mark("OK Computer").await;
    let mine = s.my_requests(&s.noah).await;
    assert_eq!(mine[0]["state"], "partially_available", "{mine}");
    assert_eq!(s.entry("A Moon Shaped Pool").await["state"], "submitted");
    let told = s.kinds(&s.noah).await;
    s.unmark("OK Computer").await;
    assert_eq!(s.my_requests(&s.noah).await[0]["state"], "submitted");
    s.mark("OK Computer").await;
    s.mark("A Moon Shaped Pool").await;
    assert_eq!(s.my_requests(&s.noah).await[0]["state"], "available");
    // Back from "all there" to "some of it": still nobody is told.
    s.unmark("OK Computer").await;
    let after = s.kinds(&s.noah).await;
    assert_eq!(after.len(), told.len() + 1, "{after:?}");
}

/// The mark of an album nobody asks for any more is just taken back: there
/// is no request to put on the list.
#[tokio::test]
async fn a_mark_without_requests_ends_the_order() {
    let s = setup().await;
    let id = s.listed(&s.noah, OK_COMPUTER).await;
    s.mark("OK Computer").await;
    let res = s
        .admin(post(
            "/api/v1/admin/requests/revoke",
            json!({ "requests": [{ "id": id, "memberId": s.noah.id }], "reason": "no" }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(s.entry("OK Computer").await["requests"], json!([]));
    // Found where it can be taken back.
    assert_eq!(s.picked("by_hand").await.0, [id]);
    assert_eq!(s.unmark("OK Computer").await.status, StatusCode::NO_CONTENT);
    assert_eq!(s.wishlist().await, Vec::<Value>::new());
    assert_eq!(s.album_page(&s.m.mia, OK_COMPUTER).await["status"], "new");
}

#[tokio::test]
async fn only_admins_mark_and_only_what_is_on_the_wishlist() {
    let s = setup().await;
    s.listed(&s.noah, OK_COMPUTER).await;
    let id = s.entry("OK Computer").await["id"].as_i64().unwrap();
    let path = format!("/api/v1/admin/wishlist/{id}/arrived");
    for req in [post(&path, json!({})), delete(&path)] {
        let res = s.as_member(&s.noah, req).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);
    }
    for req in [post(&path, json!({})), delete(&path)] {
        let res = req.send(&s.m.env.app).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{}", res.raw);
    }
    assert_eq!(s.entry("OK Computer").await["state"], "submitted");
    let res = s
        .admin(post("/api/v1/admin/wishlist/99999/arrived", json!({})))
        .await;
    assert_eq!(res.code(), "wishlist.not_listed");

    // An order at Lidarr is nobody's to mark.
    let (_lidarr, server) = fake_lidarr().await;
    let lidarr_id = s.add_lidarr(&server.uri()).await;
    s.lidarr_as_source(lidarr_id).await;
    s.request(&s.noah, &[MOON_SHAPED_POOL]).await;
    s.m.env.drain().await;
    let downloads = s.admin(get("/api/v1/admin/acquisitions")).await;
    let order = downloads.body[0]["id"].as_i64().unwrap();
    let res = s
        .admin(post(
            &format!("/api/v1/admin/wishlist/{order}/arrived"),
            json!({}),
        ))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
}

/// The album was partly there on the list when music went to Lidarr, and
/// someone ordered it there too. Marked as arrived, it is there for all.
#[tokio::test]
async fn a_mark_counts_before_a_newer_order_elsewhere() {
    let s = setup().await;
    s.listed(&s.noah, OK_COMPUTER).await;
    s.scan(&[(OK_COMPUTER, 3)]).await;
    let (_lidarr, server) = fake_lidarr().await;
    let lidarr_id = s.add_lidarr(&server.uri()).await;
    s.lidarr_as_source(lidarr_id).await;
    s.listed(&s.m.mia, OK_COMPUTER).await;
    let res = s.mark("OK Computer").await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let (album, title): (i64, i64) =
        sqlx::query_as("SELECT id, parent_id FROM catalog_item WHERE title = 'OK Computer'")
            .fetch_one(s.m.env.app.state.db.pool())
            .await
            .unwrap();
    let facts =
        s.m.env
            .app
            .state
            .db
            .unit_facts(title, s.noah.id)
            .await
            .unwrap();
    let facts = facts.iter().find(|f| f.catalog_item_id == album).unwrap();
    assert_eq!(
        facts.acquisition,
        Some(starr_core::requests::AcquisitionState::Available)
    );
}
