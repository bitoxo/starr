//! Albums the music server has without a `MusicBrainz` ID: a clear match
//! counts as arrived, an unclear one an admin decides, and all of it can be
//! taken back. Which match is clear: `starr_core::album_match`.

use super::*;

/// An album without an ID, as the fake Navidrome lists it.
pub struct Untagged<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub year: u32,
    pub tracks: u32,
}

pub const CLEAR: Untagged<'static> = Untagged {
    id: "nd-1",
    title: "ok computer",
    year: 1997,
    tracks: 12,
};

const TOLD: &str = "request_available";

impl Setup {
    pub fn put_on_server(&self, albums: &[Untagged<'_>]) {
        put_on(&self.navidrome, albums);
    }

    /// Starr reads the libraries, as often as `times`, hours apart.
    pub async fn read(&self, times: usize) {
        for _ in 0..times {
            self.sql(
                "UPDATE server_album_match SET last_seen = '2026-01-01T00:00:00.000Z'
                 WHERE missing_runs > 0",
            )
            .await;
            self.run("inventory.sync").await;
        }
    }

    /// The one Inbox item about matches: its matches.
    pub async fn asked(&self) -> Vec<Value> {
        let res = self.admin(get("/api/v1/admin/attention")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        let items: Vec<&Value> = res.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["kind"] == "albums_matched")
            .collect();
        assert!(items.len() <= 1, "one item for all: {}", res.raw);
        items.first().map_or_else(Vec::new, |item| {
            assert_eq!(item["section"], "decide");
            assert_eq!(item["id"], "albums-matched");
            item["albumMatches"].as_array().unwrap().clone()
        })
    }

    async fn decide(&self, found: &Value, what: &str) -> TestResponse {
        self.admin(post(
            &format!("/api/v1/admin/album-matches/{}/{what}", found["id"]),
            json!({}),
        ))
        .await
    }

    pub async fn state(&self, who: &Member) -> String {
        let mine = self.my_requests(who).await;
        mine[0]["state"].as_str().unwrap().to_owned()
    }

    /// The requests with an album that needs an admin.
    async fn need_attention(&self) -> usize {
        let res = self
            .admin(get("/api/v1/admin/requests?music=attention"))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body.as_array().unwrap().len()
    }

    /// What is asked about the album on the music server, and the next step.
    async fn to_confirm(&self) -> Value {
        let entry = self.entry("OK Computer").await;
        json!([entry["matchAsked"], entry["whereabouts"]["nextStep"]])
    }

    /// What the history of Noah's request says, without what is empty.
    async fn said(&self) -> Vec<Value> {
        let id = self.my_requests(&self.noah).await[0]["id"].clone();
        let res = self
            .admin(get(&format!("/api/v1/admin/requests/{id}")))
            .await;
        let events = res.body["events"].as_array().unwrap().iter();
        events
            .filter(|e| e["detail"].is_string())
            .map(|e| json!([e["actor"], e["detail"]]))
            .collect()
    }

    /// Why the album counts as there, the same for the member and the admin.
    pub async fn by_word(&self) -> Value {
        let [mine, admins] = self.words().await;
        assert_eq!(mine, admins);
        mine
    }

    /// The same for each: the member's word, and the admin's.
    pub async fn words(&self) -> [Value; 2] {
        let mine = self.my_requests(&self.noah).await[0].clone();
        let id = &mine["id"];
        let res = self
            .admin(get(&format!("/api/v1/admin/requests/{id}")))
            .await;
        [&mine["items"][0], &res.body["request"]["items"][0]]
            .map(|item| item["journey"]["byWord"].clone())
    }

    async fn times_told(&self, who: &Member) -> usize {
        self.kinds(who).await.iter().filter(|k| *k == TOLD).count()
    }

    pub async fn counted(&self) {
        self.sql(
            "UPDATE catalog_item SET metadata = json_set(metadata, '$.trackCount', 12)
             WHERE title = 'OK Computer'",
        )
        .await;
    }
}

fn put_on(server: &FakeNavidrome, albums: &[Untagged<'_>]) {
    let mut state = server.state();
    state.albums.clear();
    for a in albums {
        state.scan(a.id, a.title, None, a.tracks);
        state.albums.last_mut().unwrap()["maxYear"] = json!(a.year);
    }
}

/// Another Navidrome for music.
pub async fn second_server(s: &Setup) -> (FakeNavidrome, MockServer) {
    let (navidrome, server) = fake_navidrome().await;
    let res = s
        .admin(post(
            "/api/v1/services",
            json!({ "adapterType": "navidrome", "name": "Second", "baseUrl": server.uri(),
                    "username": ND_USER, "password": ND_PASSWORD }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    let res = s
        .admin(post(
            "/api/v1/categories/music/roles",
            json!({ "kind": "consume", "serviceId": res.body["service"]["id"] }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    s.m.env.drain().await;
    (navidrome, server)
}

/// Noah waits for "OK Computer" (1997, 12 tracks).
async fn waiting() -> Setup {
    let s = setup().await;
    s.listed(&s.noah, OK_COMPUTER).await;
    s.counted().await;
    s
}

#[tokio::test]
async fn a_clear_match_has_arrived_and_can_be_taken_back() {
    let s = waiting().await;
    s.listed(&s.m.mia, OK_COMPUTER).await;
    s.put_on_server(&[CLEAR]);
    s.read(1).await;
    for who in [&s.m.mia, &s.noah] {
        assert_eq!(s.state(who).await, "available");
        assert_eq!(s.times_told(who).await, 1);
    }
    assert_eq!(s.asked().await, Vec::<Value>::new());
    assert_eq!(s.picked("matched").await.1, ["OK Computer"]);
    assert_eq!(s.picked("by_hand").await.0, [] as [i64; 0]);
    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["marked"]["by"], "Starr");
    assert_eq!(
        entry["matched"],
        json!({ "automatic": true, "service": "Navidrome", "artist": "Radiohead",
                "title": "ok computer", "year": 1997, "tracks": 12 })
    );
    let id = s.my_requests(&s.noah).await[0]["id"].as_i64().unwrap();
    let detail = s.admin(get(&format!("/api/v1/admin/requests/{id}"))).await;
    let last = detail.body["events"].as_array().unwrap().last().unwrap();
    assert_eq!(
        last["detail"],
        "“OK Computer” recognised on Navidrome without a MusicBrainz ID \
         (“ok computer” by Radiohead, 1997, 12 tracks)"
    );
    let mine = s.as_member(&s.noah, get("/api/v1/requests")).await;
    assert!(!mine.raw.contains("without a MusicBrainz ID"));

    // It stays, however often Starr looks.
    s.read(3).await;
    s.run("acquisitions.sync").await;
    assert_eq!(s.state(&s.noah).await, "available");

    // Taken back it waits again, and this album is not matched again.
    let res = s.unmark("OK Computer").await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    s.read(2).await;
    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["state"], "submitted");
    assert_eq!(entry["matched"], Value::Null);
    assert_eq!(s.asked().await, Vec::<Value>::new());
    // Not even under a new ID: then it is asked about.
    s.put_on_server(&[Untagged {
        id: "nd-2",
        ..CLEAR
    }]);
    s.read(1).await;
    assert_eq!(s.entry("OK Computer").await["state"], "submitted");
    let asked = s.asked().await;
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0]["differences"], json!([]));
    s.decide(&asked[0], "confirm").await;
    assert_eq!(s.state(&s.noah).await, "available");
    assert_eq!(s.times_told(&s.noah).await, 1, "told once");
}

#[tokio::test]
async fn an_unclear_match_is_for_an_admin_to_decide() {
    let s = waiting().await;
    s.put_on_server(&[
        Untagged {
            id: "live",
            title: "OK Computer (Live)",
            ..CLEAR
        },
        Untagged {
            id: "remaster",
            year: 2017,
            ..CLEAR
        },
        Untagged {
            id: "other",
            title: "Kid A",
            ..CLEAR
        },
    ]);
    s.read(1).await;
    assert_eq!(s.state(&s.noah).await, "submitted");
    let asked = s.asked().await;
    assert_eq!(asked.len(), 2, "{asked:?}");
    let (live, remaster) = (&asked[0], &asked[1]);
    assert_eq!(live["state"], "suggested");
    assert_eq!(live["differences"], json!(["version"]));
    assert_eq!(live["listed"]["title"], "OK Computer (Live)");
    assert_eq!(live["listed"]["service"], "Navidrome");
    assert_eq!(live["ordered"]["title"], "OK Computer");
    assert_eq!(live["ordered"]["artist"], "Radiohead");
    assert_eq!(live["ordered"]["year"], 1997);
    assert_eq!(live["ordered"]["tracks"], 12);
    assert_eq!(remaster["differences"], json!(["year"]));
    assert_eq!(remaster["listed"]["year"], 2017);
    assert_eq!(remaster["orderId"], live["orderId"]);

    // Refused: gone for good, unless that is taken back.
    let res = s.decide(live, "refuse").await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    s.read(1).await;
    assert_eq!(s.asked().await.len(), 1);
    let again = s.decide(live, "confirm").await;
    assert_eq!(again.code(), "album_matches.not_open", "{}", again.raw);
    let path = format!("/api/v1/admin/album-matches/{}/refuse", live["id"]);
    let res = s.admin(delete(&path)).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    assert_eq!(s.asked().await.len(), 2);
    let res = s.admin(delete(&path)).await;
    assert_eq!(res.code(), "album_matches.not_refused", "{}", res.raw);

    let res = s.decide(remaster, "confirm").await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    assert_eq!(s.state(&s.noah).await, "available");
    assert_eq!(s.times_told(&s.noah).await, 1);
    assert_eq!(s.asked().await, Vec::<Value>::new());
    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["marked"]["by"], "root");
    assert_eq!(entry["matched"]["automatic"], false);
    assert_eq!(entry["matched"]["year"], 2017);
    assert_eq!(
        s.count("SELECT count(*) FROM audit_log WHERE action LIKE 'album_match.%'")
            .await,
        3
    );
    // The other one is no question any more.
    s.read(1).await;
    assert_eq!(s.asked().await, Vec::<Value>::new());
}

/// What the Inbox asks is at the request too, and every answer stays there.
#[tokio::test]
async fn a_question_about_a_match_needs_attention_and_its_answers_are_kept() {
    let s = waiting().await;
    assert_eq!(s.to_confirm().await, json!([null, "bring_files"]));
    assert_eq!(s.need_attention().await, 0);
    s.put_on_server(&[Untagged {
        year: 2017,
        ..CLEAR
    }]);
    s.read(1).await;
    // Nobody reported files, and Starr knows of no scan.
    assert_eq!(s.to_confirm().await, json!(["suggested", "confirm_match"]));
    assert_eq!(s.need_attention().await, 1);
    let confirm = ("needsYou", json!("confirm_match"));
    assert_eq!(s.view().await, confirm);
    // It stays a question while a service has trouble with the album.
    let (_, key) = s.new_service("Service", "adapter").await;
    s.wanted(&key, None).await;
    let order = s.order("OK Computer").await;
    s.reported(&key, order, json!({ "status": "failed" }), "open")
        .await;
    assert_eq!(s.to_confirm().await, json!(["suggested", "try_again"]));
    assert_eq!(s.view().await, confirm);
    s.reported(&key, order, json!({ "status": "not_found" }), "open")
        .await;

    let before = s.said().await.len();
    let found = s.asked().await.remove(0);
    s.decide(&found, "refuse").await;
    assert_eq!(s.to_confirm().await, json!([null, "bring_files"]));
    assert_eq!(s.need_attention().await, 0);
    let path = format!("/api/v1/admin/album-matches/{}/refuse", found["id"]);
    s.admin(delete(&path)).await;
    assert_eq!(s.need_attention().await, 1);
    s.decide(&found, "confirm").await;
    assert_eq!(s.need_attention().await, 0);
    assert_eq!(s.to_confirm().await, json!([null, null]));
    assert_eq!(s.by_word().await, "matched");

    // The server lists it no longer: that is a question too.
    s.put_on_server(&[]);
    s.read(3).await;
    assert_eq!(s.to_confirm().await, json!(["vanished", "confirm_match"]));
    assert_eq!(s.need_attention().await, 1);
    assert_eq!(s.by_word().await, "gone");
    s.decide(&s.asked().await[0], "confirm").await;
    assert_eq!(s.need_attention().await, 0);
    assert_eq!(s.by_word().await, "marked");

    let listed = "“ok computer” by Radiohead, 2017, 12 tracks";
    let said = [
        format!("“OK Computer” is not the album on Navidrome ({listed})"),
        "“OK Computer” is asked about again".to_owned(),
        format!("“OK Computer” recognised on Navidrome without a MusicBrainz ID ({listed})"),
        "“OK Computer” is still there, says an admin".to_owned(),
    ];
    let said: Vec<Value> = said.iter().map(|line| json!(["root", line])).collect();
    assert_eq!(s.said().await[before..], said);
}

/// A no that is taken back once the album has come asks nothing any more.
#[tokio::test]
async fn a_no_taken_back_too_late_leaves_no_line_about_a_question() {
    let s = waiting().await;
    s.put_on_server(&[Untagged {
        year: 2017,
        ..CLEAR
    }]);
    s.read(1).await;
    let found = s.asked().await.remove(0);
    s.decide(&found, "refuse").await;
    s.mark("OK Computer").await;
    let before = s.said().await;
    let path = format!("/api/v1/admin/album-matches/{}/refuse", found["id"]);
    let res = s.admin(delete(&path)).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    assert_eq!(s.asked().await, Vec::<Value>::new());
    assert_eq!(s.said().await, before);
}

/// Two editions that look the same: Starr does not guess.
#[tokio::test]
async fn two_equal_albums_are_asked_about_and_one_gone_makes_it_clear() {
    let s = waiting().await;
    s.put_on_server(&[
        CLEAR,
        Untagged {
            id: "nd-2",
            ..CLEAR
        },
    ]);
    s.read(1).await;
    assert_eq!(s.state(&s.noah).await, "submitted");
    assert_eq!(s.asked().await.len(), 2);
    s.put_on_server(&[CLEAR]);
    s.read(1).await;
    assert_eq!(s.state(&s.noah).await, "available");
}

#[tokio::test]
async fn a_matched_album_that_is_gone_is_looked_for_and_asked_about() {
    let s = waiting().await;
    s.put_on_server(&[CLEAR]);
    s.read(1).await;

    // Retagged: a new ID, found again by itself.
    s.put_on_server(&[Untagged {
        id: "nd-2",
        title: "OK Computer",
        ..CLEAR
    }]);
    s.read(1).await;
    assert_eq!(
        s.entry("OK Computer").await["matched"]["title"],
        "OK Computer"
    );
    assert_eq!(s.asked().await, Vec::<Value>::new());

    // Gone: nobody is asked at once, and nothing is taken away.
    s.put_on_server(&[]);
    s.read(1).await;
    assert_eq!(s.asked().await, Vec::<Value>::new());
    s.read(2).await;
    s.run("acquisitions.sync").await;
    let asked = s.asked().await;
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0]["state"], "vanished");
    assert_eq!(s.state(&s.noah).await, "available");

    // Back again: no question.
    s.put_on_server(&[Untagged {
        id: "nd-2",
        ..CLEAR
    }]);
    s.read(1).await;
    assert_eq!(s.asked().await, Vec::<Value>::new());

    // Something similar turns up instead: offered beside the question.
    s.put_on_server(&[Untagged {
        id: "nd-3",
        year: 2017,
        ..CLEAR
    }]);
    s.read(3).await;
    let asked = s.asked().await;
    let states: Vec<&Value> = asked.iter().map(|m| &m["state"]).collect();
    assert_eq!(states, ["vanished", "suggested"]);
    s.decide(&asked[1], "confirm").await;
    assert_eq!(s.asked().await, Vec::<Value>::new());
    assert_eq!(s.entry("OK Computer").await["matched"]["year"], 2017);

    // The admin knows better: it is there.
    s.put_on_server(&[]);
    s.read(3).await;
    let asked = s.asked().await;
    s.decide(&asked[0], "confirm").await;
    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["marked"]["by"], "root");
    assert_eq!(entry["matched"], Value::Null);
    s.read(3).await;
    assert_eq!(s.asked().await, Vec::<Value>::new());
    assert_eq!(s.state(&s.noah).await, "available");
    assert_eq!(s.times_told(&s.noah).await, 1);
}

/// Really gone: it waits again, and the same album may come back.
#[tokio::test]
async fn a_matched_album_that_is_gone_can_be_put_back_on_the_list() {
    let s = waiting().await;
    s.put_on_server(&[CLEAR]);
    s.read(1).await;
    s.put_on_server(&[]);
    s.read(3).await;
    let res = s.decide(&s.asked().await[0], "refuse").await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    assert_eq!(s.state(&s.noah).await, "submitted");
    assert_eq!(s.asked().await, Vec::<Value>::new());
    s.put_on_server(&[CLEAR]);
    s.read(1).await;
    assert_eq!(s.state(&s.noah).await, "available");
    assert_eq!(s.times_told(&s.noah).await, 1);
}

#[tokio::test]
async fn the_real_id_takes_over_without_a_word() {
    let s = waiting().await;
    s.put_on_server(&[CLEAR]);
    s.read(1).await;
    s.navidrome.state().albums.clear();
    s.scan(&[(OK_COMPUTER, 12)]).await;
    assert_eq!(s.wishlist().await, Vec::<Value>::new());
    assert_eq!(s.state(&s.noah).await, "available");
    assert_eq!(s.times_told(&s.noah).await, 1);
    assert_eq!(
        s.count("SELECT count(*) FROM server_album_match").await
            + s.count("SELECT count(*) FROM album_match").await,
        0
    );
    // From here on the album is like any other: gone when it is gone.
    s.navidrome.state().lose(OK_COMPUTER);
    s.run("inventory.sync").await;
    s.sql("UPDATE inventory SET last_seen = '2026-01-01T00:00:00.000Z'")
        .await;
    s.run("inventory.sync").await;
    s.sql("UPDATE acquisition SET synced_at = '2026-01-01T00:00:00.000Z'")
        .await;
    s.run("acquisitions.sync").await;
    assert_ne!(s.state(&s.noah).await, "available");
}

/// Half of the files carry the ID: which are the album's is not clear.
#[tokio::test]
async fn an_album_partly_there_by_its_id_is_asked_about() {
    let s = waiting().await;
    s.put_on_server(&[CLEAR]);
    s.scan(&[(OK_COMPUTER, 5)]).await;
    assert_eq!(s.state(&s.noah).await, "partially_available");
    assert_eq!(s.asked().await.len(), 1);
}

/// Lists of an artist's albums have no track counts: read when it matters.
#[tokio::test]
async fn an_unknown_number_of_tracks_is_read_first() {
    let s = waiting().await;
    s.sql("UPDATE catalog_item SET metadata = json_remove(metadata, '$.trackCount')")
        .await;
    // The usual edition has 14.
    s.put_on_server(&[Untagged {
        tracks: 14,
        ..CLEAR
    }]);
    s.read(1).await;
    assert_eq!(s.state(&s.noah).await, "available");
}

#[tokio::test]
async fn only_open_orders_of_the_list_are_matched() {
    let s = setup().await;
    s.put_on_server(&[CLEAR]);
    // Nobody asked for it.
    s.read(1).await;
    // Asked for, not approved.
    s.request(&s.m.mia, &[OK_COMPUTER]).await;
    s.counted().await;
    s.read(1).await;
    assert_eq!(s.count("SELECT count(*) FROM server_album_match").await, 0);
    assert_eq!(s.state(&s.m.mia).await, "pending_approval");

    // With Lidarr its files decide.
    let (_lidarr, server) = fake_lidarr().await;
    let lidarr_id = s.add_lidarr(&server.uri()).await;
    s.lidarr_as_source(lidarr_id).await;
    s.listed(&s.noah, OK_COMPUTER).await;
    s.read(1).await;
    assert_eq!(s.count("SELECT count(*) FROM server_album_match").await, 0);
}

/// A suggestion for an order somebody ends is no question any more.
#[tokio::test]
async fn a_withdrawn_order_takes_its_suggestions_along() {
    let s = setup().await;
    let request = s.listed(&s.noah, OK_COMPUTER).await;
    s.counted().await;
    s.put_on_server(&[Untagged {
        year: 2017,
        ..CLEAR
    }]);
    s.read(1).await;
    let asked = s.asked().await;
    assert_eq!(asked.len(), 1);
    let cancel = post(&format!("/api/v1/requests/{request}/cancel"), json!({}));
    s.as_member(&s.noah, cancel).await;
    assert_eq!(s.asked().await, Vec::<Value>::new());
    let res = s.decide(&asked[0], "confirm").await;
    assert_eq!(res.code(), "album_matches.not_open", "{}", res.raw);
    s.read(1).await;
    assert_eq!(s.count("SELECT count(*) FROM server_album_match").await, 0);
}

/// The same files on two servers: what an admin took back at one, Starr
/// does not decide alone at the other.
#[tokio::test]
async fn a_second_server_does_not_undo_the_undo() {
    let s = waiting().await;
    let (second, _server) = second_server(&s).await;
    s.put_on_server(&[CLEAR]);
    put_on(&second, &[CLEAR]);
    s.read(1).await;
    assert_eq!(s.state(&s.noah).await, "available");
    assert_eq!(s.times_told(&s.noah).await, 1);
    s.unmark("OK Computer").await;
    s.read(2).await;
    assert_eq!(s.state(&s.noah).await, "submitted");
    let asked = s.asked().await;
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0]["listed"]["service"], "Second");
    // Gone from one, it is found on the other.
    s.decide(&asked[0], "confirm").await;
    put_on(&second, &[]);
    s.sql("DELETE FROM server_album_match WHERE state = 'refused'")
        .await;
    s.read(3).await;
    assert_eq!(s.asked().await, Vec::<Value>::new());
    assert_eq!(
        s.entry("OK Computer").await["matched"]["service"],
        "Navidrome"
    );
}

/// Libraries another category uses are not music.
#[tokio::test]
async fn only_music_libraries_count() {
    let s = waiting().await;
    s.put_on_server(&[CLEAR]);
    s.sql(
        "UPDATE service_role SET settings = json_set(coalesce(settings, '{}'), '$.libraries',
             json('[{\"id\":\"2\",\"grantId\":\"2\",\"name\":\"Audiobooks\"}]'))
         WHERE category = 'music' AND kind = 'consume'",
    )
    .await;
    s.read(1).await;
    assert_eq!(s.state(&s.noah).await, "submitted");
    assert_eq!(s.asked().await, Vec::<Value>::new());
}

#[tokio::test]
async fn members_decide_nothing() {
    let s = waiting().await;
    s.put_on_server(&[Untagged {
        year: 2017,
        ..CLEAR
    }]);
    s.read(1).await;
    let id = s.asked().await[0]["id"].as_i64().unwrap();
    let path = |what: &str| format!("/api/v1/admin/album-matches/{id}/{what}");
    for req in [
        post(&path("confirm"), json!({})),
        post(&path("refuse"), json!({})),
        delete(&path("refuse")),
    ] {
        let res = s.as_member(&s.noah, req).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);
    }
    assert_eq!(s.asked().await.len(), 1);
}

/// Two albums that agree in everything. Which copy is whose an admin says;
/// that one is settled does not make the rest clear.
#[tokio::test]
async fn a_settled_namesake_keeps_the_other_in_doubt() {
    let s = waiting().await;
    s.listed(&s.m.mia, MOON_SHAPED_POOL).await;
    s.sql(
        "UPDATE catalog_item SET title = 'OK Computer', metadata = json_set(metadata,
             '$.trackCount', 12, '$.releaseDate', '1997-01-01') WHERE title = 'A Moon Shaped Pool'",
    )
    .await;
    let (second, _server) = second_server(&s).await;
    s.put_on_server(&[CLEAR]);
    put_on(&second, &[CLEAR]);
    s.read(1).await;
    let asked = s.asked().await;
    assert_eq!(asked.len(), 4, "{asked:?}");
    s.decide(&asked[0], "confirm").await;
    s.read(2).await;
    let left = s.asked().await;
    assert_eq!(left.len(), 1, "{left:?}");
    assert_ne!(left[0]["orderId"], asked[0]["orderId"]);
    assert_ne!(left[0]["listed"]["service"], asked[0]["listed"]["service"]);
    assert_eq!(
        s.count("SELECT count(*) FROM acquisition WHERE state = 'available'")
            .await,
        1
    );
}

/// One album on the server is one order's: the one that had it.
#[tokio::test]
async fn a_retagged_album_goes_to_the_order_that_had_it() {
    let s = waiting().await;
    let edition = Untagged {
        year: 2017,
        ..CLEAR
    };
    s.put_on_server(&[edition]);
    s.read(1).await;
    s.decide(&s.asked().await[0], "confirm").await;
    // Another album of that name, which the edition fits in all respects.
    s.listed(&s.m.mia, MOON_SHAPED_POOL).await;
    s.sql(
        "UPDATE catalog_item SET title = 'OK Computer', metadata = json_set(metadata,
             '$.trackCount', 12, '$.releaseDate', '2017-01-01') WHERE title = 'A Moon Shaped Pool'",
    )
    .await;
    s.put_on_server(&[Untagged {
        id: "nd-2",
        year: 2017,
        ..CLEAR
    }]);
    s.read(2).await;
    assert_eq!(s.state(&s.noah).await, "available");
    assert_eq!(s.state(&s.m.mia).await, "submitted");
    assert_eq!(
        s.count("SELECT count(*) FROM server_album_match WHERE state = 'confirmed' AND remote_id = 'nd-2'")
            .await,
        1
    );
}

/// "Undo" on the list says that the match was wrong, also while the album
/// is away.
#[tokio::test]
async fn an_undone_match_stays_undone_when_the_album_returns() {
    let s = waiting().await;
    s.put_on_server(&[CLEAR]);
    s.read(1).await;
    s.put_on_server(&[]);
    s.read(3).await;
    assert_eq!(s.asked().await.len(), 1);
    let res = s.unmark("OK Computer").await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    s.put_on_server(&[CLEAR]);
    s.read(2).await;
    assert_eq!(s.state(&s.noah).await, "submitted");
    assert_eq!(s.asked().await, Vec::<Value>::new());
}

#[tokio::test]
async fn a_match_outlives_its_server_as_a_question() {
    let s = waiting().await;
    let (second, _server) = second_server(&s).await;
    s.put_on_server(&[CLEAR]);
    s.read(1).await;
    let remove = format!("/api/v1/services/{}?confirm=true", s.navidrome_id);
    let res = s.admin(delete(&remove)).await;
    assert!(res.status.is_success(), "{}", res.raw);
    s.read(1).await;
    assert_eq!(s.state(&s.noah).await, "available");
    let asked = s.asked().await;
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0]["state"], "vanished");
    assert_eq!(asked[0]["listed"]["service"], Value::Null);
    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["matched"]["automatic"], true);
    // The other server has it as well.
    put_on(&second, &[CLEAR]);
    s.read(1).await;
    assert_eq!(s.asked().await, Vec::<Value>::new());
    assert_eq!(s.entry("OK Computer").await["matched"]["service"], "Second");
}

/// What an admin undid Starr does not decide alone again, even if the
/// server was connected anew.
#[tokio::test]
async fn an_undo_outlives_its_server() {
    let s = waiting().await;
    let (second, _server) = second_server(&s).await;
    s.put_on_server(&[CLEAR]);
    s.read(1).await;
    s.unmark("OK Computer").await;
    let remove = format!("/api/v1/services/{}?confirm=true", s.navidrome_id);
    let res = s.admin(delete(&remove)).await;
    assert!(res.status.is_success(), "{}", res.raw);
    put_on(&second, &[CLEAR]);
    s.read(1).await;
    assert_eq!(s.state(&s.noah).await, "submitted");
    assert_eq!(s.asked().await.len(), 1);
}

/// Tagged as it should be, but an edition with fewer tracks than usual, and
/// the server gave it a new ID: it is the matched album all the same.
#[tokio::test]
async fn a_smaller_edition_tagged_later_is_still_there() {
    let s = waiting().await;
    s.put_on_server(&[Untagged { tracks: 9, ..CLEAR }]);
    s.read(1).await;
    s.decide(&s.asked().await[0], "confirm").await;
    s.put_on_server(&[]);
    s.navidrome
        .state()
        .scan("nd-9", "OK Computer", Some(OK_COMPUTER), 9);
    s.read(3).await;
    assert_eq!(s.asked().await, Vec::<Value>::new());
    assert_eq!(s.state(&s.noah).await, "available");
    assert_eq!(s.times_told(&s.noah).await, 1);
}

/// A listing that may lack something proves nothing.
#[tokio::test]
async fn an_incomplete_reading_confirms_and_drops_nothing() {
    let s = waiting().await;
    let stray = || {
        let mut state = s.navidrome.state();
        state.scan("stray", "Elsewhere", None, 3);
        state.albums.last_mut().unwrap()["libraryId"] = json!(2);
    };
    s.put_on_server(&[CLEAR]);
    stray();
    s.read(1).await;
    assert_eq!(s.state(&s.noah).await, "submitted");
    assert_eq!(s.asked().await.len(), 1);
    s.put_on_server(&[]);
    stray();
    s.read(1).await;
    assert_eq!(s.asked().await.len(), 1);
    s.put_on_server(&[CLEAR]);
    s.read(1).await;
    assert_eq!(s.state(&s.noah).await, "available");
    s.put_on_server(&[]);
    stray();
    s.read(4).await;
    assert_eq!(s.asked().await, Vec::<Value>::new());
}

/// An album that arrived through Lidarr counts as a namesake also after
/// Lidarr was removed.
#[tokio::test]
async fn a_namesake_from_a_removed_source_keeps_the_doubt() {
    let s = waiting().await;
    s.listed(&s.m.mia, MOON_SHAPED_POOL).await;
    s.sql(
        "UPDATE catalog_item SET title = 'OK Computer', metadata = json_set(metadata,
             '$.trackCount', 12, '$.releaseDate', '1997-01-01') WHERE title = 'A Moon Shaped Pool'",
    )
    .await;
    s.sql(
        "UPDATE acquisition SET state = 'available', service_instance_id = NULL
         WHERE catalog_item_id IN (SELECT catalog_item_id FROM catalog_key
                                   WHERE value = 'c4d5e6f7-0a1b-4c2d-8e3f-4a5b6c7d8e9f')",
    )
    .await;
    s.put_on_server(&[CLEAR]);
    s.read(1).await;
    assert_eq!(s.state(&s.noah).await, "submitted");
    assert_eq!(s.asked().await.len(), 1);
}

/// What is left under the real ID is only a part: the admin is asked.
#[tokio::test]
async fn a_part_with_the_id_does_not_stand_in_for_the_whole() {
    let s = waiting().await;
    let part = || {
        let mut state = s.navidrome.state();
        state.scan("part", "OK Computer", Some(OK_COMPUTER), 5);
    };
    s.put_on_server(&[CLEAR]);
    part();
    s.read(1).await;
    s.decide(&s.asked().await[0], "confirm").await;
    assert_eq!(s.state(&s.noah).await, "available");
    s.put_on_server(&[]);
    part();
    s.read(3).await;
    let asked = s.asked().await;
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0]["state"], "vanished");
    s.decide(&asked[0], "refuse").await;
    assert_eq!(s.state(&s.noah).await, "partially_available");
}

/// What a match says is there no service gets; taken back, the album starts
/// with the first service like a new order.
#[tokio::test]
async fn a_match_ends_the_turns_of_the_services_and_its_undo_starts_them_anew() {
    let s = interface::setup().await;
    s.listed(&s.noah, OK_COMPUTER).await;
    s.counted().await;
    let (_, first) = s.new_service("First", "adapter").await;
    let (_, second) = s.new_service("Second", "adapter").await;
    let order = interface::ids(&s.wanted(&first, None).await)[0];
    s.reported(&first, order, json!({ "status": "not_found" }), "open")
        .await;
    let loading = json!({ "status": "downloading" });
    s.reported(&second, order, loading.clone(), "open").await;

    s.put_on_server(&[Untagged {
        year: 2017,
        ..CLEAR
    }]);
    s.read(1).await;
    let asked = s.asked().await;
    // While it is only asked about, the album is still wanted.
    s.reported(&second, order, loading.clone(), "open").await;
    s.decide(&asked[0], "confirm").await;
    assert_eq!(s.state(&s.noah).await, "available");
    assert_eq!(
        s.count("SELECT count(*) FROM acquisition_offer").await
            + s.count("SELECT count(*) FROM acquisition_pass").await,
        0,
        "at once, before any service calls"
    );
    // Taken back before any service called.
    assert_eq!(s.unmark("OK Computer").await.status, StatusCode::NO_CONTENT);
    assert_eq!(interface::ids(&s.wanted(&first, None).await), [order]);
    s.reported(&second, order, loading.clone(), "withdrawn")
        .await;

    // Confirmed again, nobody gets it.
    assert_eq!(s.mark("OK Computer").await.status, StatusCode::NO_CONTENT);
    for key in [&first, &second] {
        assert_eq!(interface::ids(&s.wanted(key, None).await), [0; 0]);
        s.reported(key, order, loading.clone(), "arrived").await;
    }
}

/// The usual number of tracks says nothing about an album of which the sorter
/// knows the edition.
#[tokio::test]
async fn the_edition_that_was_sorted_is_matched() {
    for (missing, state) in [(0, "available"), (2, "submitted")] {
        let s = interface::setup().await;
        s.waits(OK_COMPUTER).await;
        s.counted().await;
        let order = s.order("OK Computer").await;
        let (_, sorter) = s.new_service("Sorter", "sorter").await;
        s.reported(&sorter, order, json!({ "status": "sorting" }), "open")
            .await;
        let report = json!({ "status": "sorted", "album": {
            "edition": sorting::FIRST, "tracks": 10, "missing": { "count": missing, "first": [] } } });
        s.reported(&sorter, order, report, "open").await;
        // As many as the usual one has: that is another edition.
        s.put_on_server(&[CLEAR]);
        s.read(1).await;
        assert_eq!(s.state(&s.noah).await, "submitted", "{missing}");
        assert_eq!(s.asked().await.len(), 1);
        s.put_on_server(&[Untagged {
            tracks: 10,
            ..CLEAR
        }]);
        s.read(1).await;
        assert_eq!(s.state(&s.noah).await, state, "{missing}");
    }
}
