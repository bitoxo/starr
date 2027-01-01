//! Albums without a download service are shown as requests: picked by how
//! they are, called by one name in every place, and one link away.

use super::interface::ids;
use super::*;

impl Setup {
    /// The requests `GET /admin/requests` picks, and the albums of
    /// `GET /admin/wishlist` for the same word.
    pub async fn picked(&self, music: &str) -> (Vec<i64>, Vec<String>) {
        let requests = self
            .admin(get(&format!("/api/v1/admin/requests?music={music}")))
            .await;
        assert_eq!(requests.status, StatusCode::OK, "{}", requests.raw);
        let albums = self
            .admin(get(&format!("/api/v1/admin/wishlist?music={music}")))
            .await;
        assert_eq!(albums.status, StatusCode::OK, "{}", albums.raw);
        let requests = requests.body.as_array().unwrap().iter();
        let albums = albums.body.as_array().unwrap().iter();
        (
            requests.map(|r| r["id"].as_i64().unwrap()).collect(),
            albums
                .map(|a| a["title"].as_str().unwrap().to_owned())
                .collect(),
        )
    }

    /// What a member and an admin see of the only album Noah asked for,
    /// after the approval.
    async fn both_see(&self, request: i64) -> [String; 2] {
        let mine = self.my_requests(&self.noah).await;
        let path = format!("/api/v1/admin/requests/{request}");
        let theirs = self.admin(get(&path)).await;
        [&mine[0]["items"][0], &theirs.body["request"]["items"][0]].map(|item| {
            let current = steps(item).into_iter().find(|(_, s)| *s == "current");
            current.unwrap().0.to_owned()
        })
    }
}

#[tokio::test]
async fn requests_are_picked_by_how_their_albums_are() {
    let s = interface::setup().await;
    let nothing = (Vec::new(), Vec::new());
    for word in ["open", "not_found", "attention", "upcoming", "by_hand"] {
        assert_eq!(s.picked(word).await, nothing, "{word}");
    }
    let first = s.listed(&s.noah, OK_COMPUTER).await;
    let one = |id: i64, title: &str| (vec![id], vec![title.to_owned()]);
    // Waiting for approval, nobody wants it yet.
    let res = s.request(&s.m.mia, &[MOON_SHAPED_POOL]).await;
    assert_eq!(res.body["request"]["state"], "pending_approval");
    assert_eq!(s.picked("open").await, one(first, "OK Computer"));
    let second = res.body["request"]["id"].as_i64().unwrap();
    s.approve(second, s.m.mia.id).await;
    s.m.env.drain().await;
    assert_eq!(
        s.picked("open").await,
        (
            vec![second, first],
            vec!["OK Computer".to_owned(), "A Moon Shaped Pool".to_owned()]
        )
    );

    let key = s.new_key().await;
    s.wanted(&key, None).await;
    let order = s.order("OK Computer").await;
    s.reported(&key, order, json!({ "status": "not_found" }), "open")
        .await;
    assert_eq!(s.picked("not_found").await, one(first, "OK Computer"));
    assert_eq!(s.picked("attention").await, nothing);

    s.sql(
        "UPDATE catalog_item SET metadata = json_set(metadata, '$.releaseDate', '2031-05-09')
         WHERE title = 'A Moon Shaped Pool'",
    )
    .await;
    assert_eq!(
        s.picked("upcoming").await,
        one(second, "A Moon Shaped Pool")
    );

    let order = s.order("A Moon Shaped Pool").await;
    s.reported(&key, order, json!({ "status": "failed" }), "open")
        .await;
    assert_eq!(
        s.picked("attention").await,
        one(second, "A Moon Shaped Pool")
    );

    // There by an admin's word: no longer open, whatever was said before.
    assert_eq!(s.mark("OK Computer").await.status, StatusCode::NO_CONTENT);
    assert_eq!(s.picked("by_hand").await, one(first, "OK Computer"));
    assert_eq!(s.picked("matched").await, nothing);
    assert_eq!(s.picked("not_found").await, nothing);
    assert_eq!(s.picked("open").await, one(second, "A Moon Shaped Pool"));

    // Beside the other filters, and an unknown word is refused.
    let path = "/api/v1/admin/requests?music=open&memberId=";
    let res = s.admin(get(&format!("{path}{}", s.noah.id))).await;
    assert_eq!(res.body, json!([]));
    let res = s.admin(get("/api/v1/admin/requests?music=lost")).await;
    assert!(res.status.is_client_error(), "{}", res.raw);
}

/// The usual limit counts what was picked, not what the list has.
#[tokio::test]
async fn an_open_album_behind_hundreds_of_requests_is_picked() {
    let s = interface::setup().await;
    let first = s.listed(&s.noah, OK_COMPUTER).await;
    s.sql(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 600)
         INSERT INTO request (member_id, catalog_item_id, category, state, created_at, updated_at)
         SELECT r.member_id, r.catalog_item_id, 'music', 'cancelled', '2099-01-01T00:00:00.000Z',
                r.updated_at
         FROM n, request r",
    )
    .await;
    let all = s.admin(get("/api/v1/admin/requests")).await;
    assert_eq!(all.body.as_array().unwrap().len(), 500);
    assert_eq!(s.picked("open").await.0, [first]);
    // All of them, if all are picked: a mark nobody has a request for any
    // more is found at every request that was.
    assert_eq!(s.mark("OK Computer").await.status, StatusCode::NO_CONTENT);
    s.sql("UPDATE request_item SET decision = 'cancelled'")
        .await;
    s.sql(
        "INSERT INTO request_item
             (request_id, member_id, catalog_item_id, acquisition_id, decision)
         SELECT r.id, r.member_id, i.catalog_item_id, i.acquisition_id, 'cancelled'
         FROM request r, request_item i WHERE r.id <> i.request_id",
    )
    .await;
    assert_eq!(s.picked("by_hand").await.0.len(), 601);
}

/// "Searching" while a service brings albums, "Waiting for files" while only
/// the admin can.
#[tokio::test]
async fn an_album_waits_for_files_only_while_no_service_brings_any() {
    let s = interface::setup().await;
    let request = s.listed(&s.noah, OK_COMPUTER).await;
    let waits = ["listed", "listed"].map(str::to_owned);
    let searched = ["searching", "searching"].map(str::to_owned);
    assert_eq!(s.both_see(request).await, waits);
    // A sorter brings nothing by itself.
    s.sorter().await;
    assert_eq!(s.both_see(request).await, waits);
    let (service, key) = s.new_service("Service", "adapter").await;
    assert_eq!(s.both_see(request).await, searched);
    s.change(service, json!({ "paused": true })).await;
    assert_eq!(s.both_see(request).await, waits);
    s.change(service, json!({ "paused": false })).await;
    let order = ids(&s.wanted(&key, None).await)[0];
    s.reported(&key, order, json!({ "status": "accepted" }), "open")
        .await;
    assert_eq!(s.both_see(request).await, searched);
    // Members read nothing of a service.
    let mine = s.my_requests(&s.noah).await.to_string();
    assert!(!mine.contains("Service"), "{mine}");
}

/// Where one failed album is told of, its request is named.
#[tokio::test]
async fn a_failed_album_names_its_request() {
    let s = interface::setup().await;
    let request = s.listed(&s.noah, OK_COMPUTER).await;
    let order = s.order("OK Computer").await;
    s.sql("UPDATE acquisition SET state = 'failed', last_error = 'no release group'")
        .await;
    s.sql(
        "INSERT INTO notification (kind, payload, dedup_key, created_at)
         SELECT 'acquisition_failed',
                json_object('title', 'Radiohead', 'category', 'music', 'acquisitionId', id),
                'failed', '2026-12-30T10:00:00.000Z'
         FROM acquisition",
    )
    .await;
    let item = s.inbox("failed").await.expect("in the Inbox");
    assert_eq!(
        item["albums"],
        json!([{
            "acquisitionId": order,
            "requestId": request,
            "artist": "Radiohead",
            "title": "OK Computer"
        }])
    );
    let bell = s.admin(get("/api/v1/admin/notifications")).await;
    let told = bell.body["items"].as_array().unwrap().iter();
    let told: Vec<_> = told.filter(|n| n["kind"] == "acquisition_failed").collect();
    assert_eq!(told.len(), 1, "{}", bell.raw);
    assert_eq!(told[0]["requestId"], request);
    assert_eq!(told[0]["wishlist"], true);
}

/// Each album is a row of its own, with everybody who wants it: also one of
/// a request for several.
#[tokio::test]
async fn in_the_list_every_album_is_a_row_with_its_members() {
    let s = interface::setup().await;
    let res = s.request(&s.noah, &[OK_COMPUTER, MOON_SHAPED_POOL]).await;
    let both = res.body["request"]["id"].as_i64().unwrap();
    s.approve(both, s.noah.id).await;
    s.m.env.drain().await;
    let one = s.listed(&s.m.mia, OK_COMPUTER).await;
    let listed = async |body: Value| {
        let res = s.admin(post("/api/v1/admin/requests/titles", body)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    };
    let album = |list: &Value, title: &str| -> Value {
        let mut rows = list["titles"].as_array().unwrap().iter();
        rows.find(|t| t["album"]["title"] == title).unwrap().clone()
    };
    let list = listed(json!({})).await;
    assert_eq!(list["view"], "on_the_way");
    assert_eq!(list["counts"]["all"], 2);
    let shared = album(&list, "OK Computer");
    let requests: Vec<_> = shared["requests"].as_array().unwrap().iter().collect();
    assert_eq!(requests[0]["request"]["id"], one);
    assert_eq!(requests[0]["otherItems"], json!([]));
    assert_eq!(requests[1]["request"]["id"], both);
    assert_eq!(
        requests[1]["otherItems"],
        json!([{ "album": "A Moon Shaped Pool", "season": null, "pending": false }])
    );
    // Of each request only this album.
    for request in requests {
        let items = request["request"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["album"]["title"], "OK Computer");
    }
    // A search or a music filter is about albums, not about all of a request.
    let found = listed(json!({ "view": "all", "search": "moon shaped" })).await;
    assert_eq!(found["counts"]["all"], 1);
    album(&found, "A Moon Shaped Pool");
    let by_artist = listed(json!({ "search": "radiohead" })).await;
    assert_eq!(by_artist["counts"]["all"], 2);

    // A service that failed is asked again by itself; the sorter's question
    // is for the admin.
    let (_, key) = s.new_service("Service", "adapter").await;
    let order = s.order("OK Computer").await;
    s.wanted(&key, None).await;
    s.reported(&key, order, json!({ "status": "failed" }), "open")
        .await;
    let attention = listed(json!({ "view": "all", "music": "attention" })).await;
    assert_eq!(attention["counts"]["all"], 1);
    album(&attention, "OK Computer");
    assert_eq!(attention["counts"]["needsYou"], 0);
    assert_eq!(attention["counts"]["onTheWay"], 1);

    // The others that want the album, not those that want another of the artist.
    let detail = async |id: i64| {
        let res = s.admin(get(&format!("/api/v1/admin/requests/{id}"))).await;
        let others = res.body["others"].as_array().unwrap().clone();
        others.iter().map(|o| o["id"].clone()).collect::<Vec<_>>()
    };
    assert_eq!(detail(one).await, [json!(both)]);
    let apart = s.listed(&s.m.mia, MOON_SHAPED_POOL).await;
    assert_eq!(detail(one).await, [json!(both)]);
    assert_eq!(detail(apart).await, [json!(both)]);

    assert_eq!(s.mark("OK Computer").await.status, StatusCode::NO_CONTENT);
    let list = listed(json!({})).await;
    assert_eq!(list["counts"]["there"], 1);
    let by_hand = listed(json!({ "view": "there", "music": "by_hand" })).await;
    album(&by_hand, "OK Computer");
}
