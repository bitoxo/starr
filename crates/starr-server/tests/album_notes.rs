//! Albums members miss that `MusicBrainz` does not have yet, end to end:
//! noted, looked for, and requested for everyone who misses them once they
//! are there. `MusicBrainz`, Deezer and Navidrome are local fakes; nothing
//! real is contacted.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::StatusCode;
use common::media::{member, put};
use common::missing_albums::{
    ADMIN_NOTES, ARTIST, ARTIST_NAME, DEEZER_ARTIST, DEEZER_NAME, DEEZER_STRANGER, MbAlbum, NOTES,
    SOMEONE_ELSE, Setup, album, release, setup,
};
use common::services::delete;
use common::{get, post};
use serde_json::{Value, json};
use sqlx::Row;

/// Deezer's title and barcode of album 7: found in no table afterwards.
const DEEZER_TITLE: &str = "Nightharbourfromdeezer";
const DEEZER_UPC: &str = "0000000070007";

impl Setup {
    fn deezer_has(&self, id: u64, title: &str, upc: &str, artist: u64) {
        let album = (id, title.to_owned(), upc.to_owned(), artist);
        self.world.state().deezer.push(album);
    }

    fn musicbrainz_has(&self, album: MbAlbum) {
        self.world.state().albums.push(album);
    }

    async fn similar(&self, query: &str) -> Value {
        let url = format!("{NOTES}/similar?{query}");
        let res = self.as_member(&self.m.mia, get(&url)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    }

    async fn admin_does(&self, id: i64, what: &str, body: Value) {
        let res = self
            .admin(post(&format!("{ADMIN_NOTES}/{id}/{what}"), body))
            .await;
        assert_eq!(res.status, StatusCode::NO_CONTENT, "{what}: {}", res.raw);
    }

    async fn suggested(&self) -> Vec<Value> {
        let res = self.admin(get("/api/v1/admin/attention")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        let items = res.body["items"].as_array().unwrap().iter();
        items
            .filter(|i| i["kind"] == "album_suggested")
            .cloned()
            .collect()
    }

    /// The places in the database that hold `text`.
    async fn holding(&self, text: &str) -> Vec<String> {
        let pool = self.m.env.app.state.db.pool();
        let columns = sqlx::query(
            "SELECT m.name AS t, c.name AS c FROM sqlite_schema m, pragma_table_info(m.name) c
             WHERE m.type = 'table'",
        )
        .fetch_all(pool)
        .await
        .unwrap();
        let mut found = Vec::new();
        for column in columns {
            let (t, c): (String, String) = (column.get("t"), column.get("c"));
            let sql = format!(
                "SELECT count(*) FROM \"{t}\" WHERE instr(lower(CAST(\"{c}\" AS TEXT)), lower(?))"
            );
            let (n,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(sql))
                .bind(text)
                .fetch_one(pool)
                .await
                .unwrap();
            if n > 0 {
                found.push(format!("{t}.{c}"));
            }
        }
        found
    }
}

fn titles(albums: &Value) -> Vec<&str> {
    let albums = albums.as_array().unwrap().iter();
    albums.map(|a| a["title"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn what_musicbrainz_has_is_offered_before_an_album_is_noted() {
    let s = setup().await;
    s.musicbrainz_has(MbAlbum::new(1, "Night Harbour (Deluxe Edition)"));
    s.musicbrainz_has(MbAlbum {
        // Compilations and live albums are hidden in this category.
        secondary: vec!["Live"],
        primary: "Single",
        ..MbAlbum::new(2, "Night Harbour (Live)")
    });
    s.musicbrainz_has(MbAlbum::new(3, "Night Harbour, Pt. 2"));
    s.musicbrainz_has(MbAlbum::new(4, "Harbour Lights"));
    s.musicbrainz_has(MbAlbum {
        artist: SOMEONE_ELSE,
        ..MbAlbum::new(5, "Night Harbour")
    });
    let found = s
        .similar(&format!("artistId={ARTIST}&title=Night%20Harbour"))
        .await;
    assert_eq!(found["artist"]["name"], ARTIST_NAME);
    assert_eq!(found["checked"], true);
    assert_eq!(
        titles(&found["albums"]),
        ["Night Harbour (Deluxe Edition)", "Night Harbour (Live)"]
    );
    // The search left nothing behind.
    assert_eq!(s.holding("Night Harbour").await, Vec::<String>::new());

    // A Deezer album whose artist Starr can map needs no name.
    s.deezer_has(7, "Night Harbour", DEEZER_UPC, DEEZER_ARTIST);
    let found = s.similar("deezerId=7").await;
    assert_eq!(found["artist"]["id"], ARTIST);
    assert_eq!(found["facts"]["title"], "Night Harbour");
    assert_eq!(found["facts"]["released"], "1987-03-14");
    assert_eq!(titles(&found["albums"]).len(), 2);
    // One it cannot map asks who it is.
    s.deezer_has(8, "Night Harbour", DEEZER_UPC, DEEZER_STRANGER);
    let found = s.similar("deezerId=8").await;
    assert_eq!(found["artist"], Value::Null);
    let artists = s
        .as_member(&s.m.mia, get(&format!("{NOTES}/artists?deezerId=8")))
        .await;
    assert_eq!(artists.body[0]["mbid"], ARTIST, "{}", artists.raw);
    let found = s.similar(&format!("deezerId=8&artistId={ARTIST}")).await;
    assert_eq!(titles(&found["albums"]).len(), 2);

    // MusicBrainz down: that is said, and the album can be noted.
    s.world.state().mb_down = true;
    let found = s
        .similar(&format!("artistId={ARTIST}&title=Night%20Harbour"))
        .await;
    assert_eq!(found["checked"], false);
}

/// The whole way from a Deezer page to a request, and nothing of Deezer's
/// kept on it: no title, no barcode, no name.
#[tokio::test]
async fn an_album_from_deezer_becomes_a_request_and_leaves_no_copy() {
    let s = setup().await;
    s.deezer_has(7, DEEZER_TITLE, DEEZER_UPC, DEEZER_ARTIST);
    s.similar("deezerId=7").await;
    let artists = s
        .as_member(&s.m.mia, get(&format!("{NOTES}/artists?deezerId=7")))
        .await;
    assert_eq!(artists.status, StatusCode::OK, "{}", artists.raw);
    let id = s.note(&s.noah, json!({ "deezerId": 7 })).await;
    // Shown as Deezer has it now.
    let mine = s.as_member(&s.noah, get(NOTES)).await;
    assert_eq!(mine.body[0]["title"], DEEZER_TITLE);
    assert_eq!(s.admin_note(id).await["title"], DEEZER_TITLE);
    assert_eq!(
        s.admin_note(id).await["deezerUrl"],
        "https://www.deezer.com/album/7"
    );
    // Looked for by link, barcode and title, in vain.
    let run = s.check().await;
    assert_eq!(run["report"]["counters"]["found"], 0, "{run}");
    assert!(
        s.world
            .state()
            .searched
            .iter()
            .any(|q| q.contains(DEEZER_UPC))
    );
    assert_eq!(s.notes(&s.noah).await, [(id, "looking".to_owned())]);
    // MusicBrainz lists it under its own name, linked to the Deezer page.
    s.musicbrainz_has(MbAlbum {
        deezer: Some(7),
        ..MbAlbum::new(1, "Night Harbour")
    });
    let run = s.check().await;
    assert_eq!(run["report"]["counters"]["found"], 1, "{run}");
    assert_eq!(s.requested(&s.noah).await, ["Night Harbour"]);
    assert_eq!(s.notes(&s.noah).await, []);
    let note = s.admin_note(id).await;
    assert_eq!(note["state"], "found");
    assert_eq!(note["album"]["foundBy"], "deezer");
    assert_eq!(note["members"][0]["state"], "requested");
    s.run("notifications.deliver").await;
    for text in [DEEZER_TITLE, DEEZER_UPC, DEEZER_NAME, "1987-03-14"] {
        assert_eq!(s.holding(text).await, Vec::<String>::new(), "{text}");
    }
    // The Deezer page leads to the album from now on.
    let page = s.as_member(&s.noah, get("/api/v1/albums/deezer:7")).await;
    assert_eq!(page.body["musicbrainzId"], album(1), "{}", page.raw);
}

#[tokio::test]
async fn a_barcode_decides_when_it_leads_to_one_album_of_the_artist() {
    let s = setup().await;
    let typed = |title: &str, barcode: &str| json!({ "title": title, "barcode": barcode });
    let sure = s
        .note(&s.noah, typed("Night Harbour", "0000000000017"))
        .await;
    let two = s.note(&s.noah, typed("Day Harbour", "0000000000024")).await;
    let other = s.note(&s.noah, typed("Elsewhere", "0000000000031")).await;
    s.deezer_has(7, DEEZER_TITLE, DEEZER_UPC, DEEZER_ARTIST);
    let deezer = s.note(&s.noah, json!({ "deezerId": 7 })).await;
    let with = |n, title: &str, barcode| MbAlbum {
        barcode: Some(barcode),
        ..MbAlbum::new(n, title)
    };
    // What it is called does not matter then.
    s.musicbrainz_has(with(1, "Harbour at Night", "0000000000017"));
    s.musicbrainz_has(with(2, "Day Harbour", "0000000000024"));
    s.musicbrainz_has(with(3, "Day Harbour (Remixes)", "0000000000024"));
    s.musicbrainz_has(MbAlbum {
        artist: SOMEONE_ELSE,
        ..with(4, "Elsewhere", "0000000000031")
    });
    s.musicbrainz_has(with(5, "Harbour in Winter", DEEZER_UPC));
    let before = s.world.state().searched.len();
    let run = s.check().await;
    assert_eq!(run["report"]["counters"]["found"], 2, "{run}");
    let barcodes = |q: &&String| q.contains("barcode:");
    // Four barcodes, one search.
    let searched = s.world.state().searched[before..].to_vec();
    assert_eq!(searched.iter().filter(barcodes).count(), 1);
    assert_eq!(
        s.requested(&s.noah).await,
        ["Harbour at Night", "Harbour in Winter"]
    );
    assert_eq!(s.admin_note(sure).await["album"]["foundBy"], "barcode");
    assert_eq!(s.admin_note(deezer).await["album"]["foundBy"], "deezer");
    let two = s.admin_note(two).await;
    assert_eq!(two["state"], "open");
    assert_eq!(two["suggestions"].as_array().unwrap().len(), 2);
    let other = s.admin_note(other).await;
    assert_eq!(other["suggestions"][0]["artist"], "Someone Else");
    assert_eq!(s.suggested().await.len(), 2);
}

#[tokio::test]
async fn a_title_alone_is_only_suggested() {
    let s = setup().await;
    let id = s.note(&s.m.mia, json!({ "title": "Night Harbour" })).await;
    s.musicbrainz_has(MbAlbum::new(1, "Night Harbour (Deluxe Edition)"));
    s.musicbrainz_has(MbAlbum {
        secondary: vec!["Live"],
        ..MbAlbum::new(2, "Night Harbour (Live)")
    });
    s.musicbrainz_has(MbAlbum::new(3, "Night Harbour, Part II"));
    s.check().await;
    let items = s.suggested().await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["section"], "decide");
    let suggestions = items[0]["albumNote"]["suggestions"].as_array().unwrap();
    assert_eq!(suggestions.len(), 1);
    assert_eq!(suggestions[0]["id"], album(1));
    assert_eq!(suggestions[0]["foundBy"], "title");
    assert_eq!(s.requested(&s.m.mia).await, Vec::<String>::new());
    // Refused: it does not come back.
    s.admin_does(id, "refuse", json!({ "albumId": album(1) }))
        .await;
    s.check().await;
    assert_eq!(s.suggested().await, Vec::<Value>::new());
    // Mia needs an approval: the album is a request like any other of hers.
    s.admin_does(
        id,
        "match",
        json!({ "album": format!("https://musicbrainz.org/release/{}", release(2)) }),
    )
    .await;
    s.m.env.drain().await;
    let mine = s.as_member(&s.m.mia, get("/api/v1/requests")).await;
    assert!(mine.raw.contains(&album(2)), "{}", mine.raw);
    assert!(mine.raw.contains("pending"), "{}", mine.raw);
    assert_eq!(s.suggested().await, Vec::<Value>::new());
    let res = s
        .admin(post(
            &format!("{ADMIN_NOTES}/{id}/match"),
            json!({ "album": album(1) }),
        ))
        .await;
    assert_eq!(res.code(), "album_notes.not_open");
}

/// One is over their quota, one suspended, one lost music, one has asked
/// for it already: each gets what is due to them, whatever becomes of the
/// others.
#[tokio::test]
async fn everyone_who_misses_it_gets_their_own_answer() {
    let s = setup().await;
    let auto = json!([{ "category": "music", "enabled": true, "requestMode": "auto" }]);
    let mut others = Vec::new();
    for name in ["olga", "paul", "quinn", "rosa"] {
        others.push(member(&s.m.env, name, auto.clone()).await);
    }
    let [olga, paul, quinn, rosa] = others.as_slice() else {
        unreachable!()
    };
    s.musicbrainz_has(MbAlbum::new(9, "Winter Harbour"));
    let night = json!({ "title": "Night Harbour", "barcode": "0000000000017" });
    let id = s.note(olga, night.clone()).await;
    let mut join = night.clone();
    join["joinNote"] = json!(id);
    for who in [paul, quinn, rosa, &s.noah] {
        assert_eq!(s.note(who, join.clone()).await, id);
    }
    // Olga's quota is used up: what others ordered costs nothing, an album
    // only she misses waits.
    let day = json!({ "title": "Day Harbour", "barcode": "0000000000024" });
    let alone = s.note(olga, day).await;
    s.musicbrainz_has(MbAlbum {
        barcode: Some("0000000000024"),
        ..MbAlbum::new(2, "Day Harbour")
    });
    let res = s
        .admin(put(
            &format!("/api/v1/members/{}/quotas/music", olga.id),
            json!({ "mode": "limited", "quota": { "limit": 1, "days": 7 } }),
        ))
        .await;
    assert!(res.status.is_success(), "{}", res.raw);
    let request = |n| json!({ "kind": "album", "titleId": album(n) });
    let res = s
        .as_member(olga, post("/api/v1/requests", request(9)))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    // Paul is suspended, Quinn lost music.
    let paul_is = async |what: &str| {
        let path = format!("/api/v1/members/{}/{what}", paul.id);
        let res = s.admin(post(&path, json!({}))).await;
        assert!(res.status.is_success(), "{what}: {}", res.raw);
    };
    paul_is("suspend").await;
    s.sql("UPDATE entitlement SET enabled = 0 WHERE member_id = (SELECT id FROM member WHERE username = 'quinn')").await;
    // Rosa asks for it by hand the moment it is there.
    s.musicbrainz_has(MbAlbum {
        barcode: Some("0000000000017"),
        ..MbAlbum::new(1, "Night Harbour")
    });
    let res = s
        .as_member(rosa, post("/api/v1/requests", request(1)))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    s.check().await;
    let of = |note: &Value, name: &str| {
        let members = note["members"].as_array().unwrap().iter();
        members
            .clone()
            .find(|m| m["member"]["username"] == name)
            .unwrap()["state"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let note = s.admin_note(id).await;
    for (name, state) in [
        ("olga", "requested"),
        ("paul", "waiting"),
        ("quinn", "waiting"),
        ("rosa", "requested"),
        ("noah", "requested"),
    ] {
        assert_eq!(of(&note, name), state, "{name}: {note}");
    }
    assert_eq!(s.notes(olga).await, [(alone, "over_quota".to_owned())]);
    let night = "SELECT count(*) FROM request_item i JOIN catalog_item c
                 ON c.id = i.catalog_item_id WHERE c.title = 'Night Harbour'";
    assert_eq!(s.count(night).await, 3);
    // One order for all of them.
    assert_eq!(
        s.count(
            "SELECT count(*) FROM acquisition a JOIN catalog_item c
             ON c.id = a.catalog_item_id WHERE c.title = 'Night Harbour'"
        )
        .await,
        1
    );
    // Again: nothing twice.
    s.check().await;
    assert_eq!(s.count(night).await, 3);
    // Paul comes back, and Olga gets room.
    paul_is("reactivate").await;
    s.sql("UPDATE entitlement SET quota_limit = 5 WHERE quota_limit = 1")
        .await;
    s.check().await;
    assert_eq!(s.count(night).await, 4);
    assert_eq!(s.notes(olga).await, []);
}

#[tokio::test]
async fn an_album_that_is_there_is_not_requested() {
    let s = setup().await;
    let body = json!({ "title": "Night Harbour", "barcode": "0000000000017" });
    let id = s.note(&s.noah, body).await;
    s.musicbrainz_has(MbAlbum {
        barcode: Some("0000000000017"),
        ..MbAlbum::new(1, "Night Harbour")
    });
    s.navidrome
        .state()
        .scan(&album(1), "Night Harbour", Some(&album(1)), 5);
    s.run("inventory.sync").await;
    s.check().await;
    assert_eq!(s.notes(&s.noah).await, [(id, "available".to_owned())]);
    assert_eq!(s.count("SELECT count(*) FROM request").await, 0);
    // Read, and gone.
    let url = format!("{NOTES}/{id}");
    let res = s.as_member(&s.noah, delete(&url)).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    assert_eq!(s.notes(&s.noah).await, []);
}

/// One track of an album nobody can count is not the album: whoever misses
/// it still gets a request, as from its page, which says "partly available".
#[tokio::test]
async fn a_track_of_an_album_without_a_count_is_not_the_album() {
    let s = setup().await;
    s.world.state().uncounted = Some(1);
    let body = json!({ "title": "Night Harbour", "barcode": "0000000000017" });
    s.note(&s.noah, body).await;
    s.musicbrainz_has(MbAlbum {
        barcode: Some("0000000000017"),
        ..MbAlbum::new(1, "Night Harbour")
    });
    s.navidrome
        .state()
        .scan(&album(1), "Night Harbour", Some(&album(1)), 1);
    s.run("inventory.sync").await;
    s.check().await;
    assert_eq!(s.requested(&s.noah).await, ["Night Harbour"]);
}

/// A follow and a note of the same album, whichever comes first: one
/// request, and the note goes on for the others.
#[tokio::test]
async fn a_follow_and_a_note_make_one_request() {
    for follow_first in [true, false] {
        let s = setup().await;
        let follow = json!({ "kind": "artist", "titleId": ARTIST });
        let res = s.as_member(&s.noah, post("/api/v1/follows", follow)).await;
        assert!(res.status.is_success(), "{}", res.raw);
        let body = json!({ "title": "Night Harbour", "barcode": "0000000000017" });
        let id = s.note(&s.noah, body.clone()).await;
        let mut join = body;
        join["joinNote"] = json!(id);
        s.note(&s.m.mia, join).await;
        let today = chrono::Utc::now().date_naive().to_string();
        s.musicbrainz_has(MbAlbum {
            barcode: Some("0000000000017"),
            date: today,
            ..MbAlbum::new(1, "Night Harbour")
        });
        s.sql("UPDATE album_entry SET next_check_at = '2999-01-01T00:00:00.000Z'")
            .await;
        if follow_first {
            s.run("follows.check").await;
            assert_eq!(s.requested(&s.noah).await, ["Night Harbour"]);
            // The follow makes the artist's notes due.
            s.run("album-notes.check").await;
        } else {
            s.check().await;
            s.run("follows.check").await;
        }
        assert_eq!(s.notes(&s.noah).await, [], "follow first: {follow_first}");
        assert_eq!(s.notes(&s.m.mia).await, []);
        assert_eq!(s.count("SELECT count(*) FROM request").await, 2);
        assert_eq!(
            s.count("SELECT count(*) FROM album_entry_member WHERE state = 'requested' AND request_id IS NOT NULL")
                .await,
            2
        );
    }
}

/// Stopped between two members: the next run goes on with the second.
#[tokio::test]
async fn an_interrupted_run_requests_nothing_twice() {
    let s = setup().await;
    let body = json!({ "title": "Night Harbour", "barcode": "0000000000017" });
    let id = s.note(&s.noah, body.clone()).await;
    let mut join = body;
    join["joinNote"] = json!(id);
    s.note(&s.m.mia, join).await;
    s.musicbrainz_has(MbAlbum {
        barcode: Some("0000000000017"),
        ..MbAlbum::new(1, "Night Harbour")
    });
    // Mia's request cannot be written: hers alone waits.
    s.sql(
        "CREATE TRIGGER broken BEFORE INSERT ON request
         WHEN NEW.member_id = (SELECT id FROM member WHERE username = 'mia')
         BEGIN SELECT RAISE(ABORT, 'broken'); END",
    )
    .await;
    let run = s.check().await;
    assert_eq!(run["report"]["failed"], 1, "{run}");
    assert_eq!(s.requested(&s.noah).await, ["Night Harbour"]);
    assert_eq!(s.notes(&s.m.mia).await, [(id, "found".to_owned())]);
    s.sql("DROP TRIGGER broken").await;
    s.check().await;
    s.check().await;
    assert_eq!(s.count("SELECT count(*) FROM request").await, 2);
    assert_eq!(s.notes(&s.m.mia).await, []);
}

#[tokio::test]
async fn joining_is_offered_never_done_and_names_nobody() {
    let s = setup().await;
    s.deezer_has(7, "Night Harbour", DEEZER_UPC, DEEZER_ARTIST);
    let deezer = s.note(&s.noah, json!({ "deezerId": 7 })).await;
    let part = s
        .note(&s.noah, json!({ "title": "Night Harbour, Pt. 2" }))
        .await;
    let query = format!("artistId={ARTIST}&title=Night%20Harbor");
    let found = s.similar(&query).await;
    let offered = found["notes"].as_array().unwrap();
    assert_eq!(offered.len(), 1, "{found}");
    assert_eq!(offered[0]["id"], deezer);
    assert_eq!(offered[0]["title"], "Night Harbour");
    assert_eq!(offered[0]["mine"], false);
    assert!(!found.to_string().to_lowercase().contains("noah"));
    // Noted without joining: a note of its own.
    let own = s.note(&s.m.mia, json!({ "title": "Night Harbor" })).await;
    assert_ne!(own, deezer);
    // One that was not offered cannot be joined, nor told from none.
    for (artist, title, note) in [
        (ARTIST, "Night Harbour", part),
        (ARTIST, "Night Harbour", 999),
        (SOMEONE_ELSE, "Night Harbour", deezer),
    ] {
        let body = json!({ "artistId": artist, "title": title, "joinNote": note });
        let res = s.as_member(&s.m.mia, post(NOTES, body)).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
        assert_eq!(res.code(), "album_notes.not_found");
    }
    let mine = s
        .note(
            &s.m.mia,
            json!({ "title": "Night Harbour", "joinNote": deezer }),
        )
        .await;
    assert_eq!(mine, deezer);
    assert_eq!(s.similar(&query).await["notes"][0]["mine"], true);
    // Nothing a member reads says who else misses it.
    let list = s.as_member(&s.m.mia, get(NOTES)).await;
    assert!(!list.raw.to_lowercase().contains("noah"), "{}", list.raw);
    // Somebody else's note is nobody's to withdraw.
    let url = format!("{NOTES}/{part}");
    let res = s.as_member(&s.m.mia, delete(&url)).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn what_can_be_noted_has_limits() {
    let s = setup().await;
    s.deezer_has(7, "Night Harbour", DEEZER_UPC, DEEZER_ARTIST);
    let long = "a".repeat(201);
    for (body, code) in [
        (json!({}), "album_notes.title"),
        (json!({ "title": long }), "album_notes.title"),
        (
            json!({ "title": "https://example.com/album" }),
            "album_notes.title",
        ),
        (
            json!({ "title": "A", "released": "soon" }),
            "album_notes.released",
        ),
        (
            json!({ "title": "A", "trackCount": 0 }),
            "album_notes.track_count",
        ),
        (
            json!({ "title": "A", "barcode": "12" }),
            "album_notes.barcode",
        ),
        // Deezer's facts are never sent back to be stored.
        (json!({ "title": "A", "deezerId": 7 }), "album_notes.either"),
        (
            json!({ "released": "2026", "deezerId": 7 }),
            "album_notes.either",
        ),
    ] {
        let mut body = body;
        body["artistId"] = json!(ARTIST);
        let res = s.as_member(&s.m.mia, post(NOTES, body.clone())).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(res.code(), code, "{body}");
    }
    // An artist or album that is not there.
    for body in [
        json!({ "artistId": "00000000-0000-4000-8000-0000000000ff", "title": "A" }),
        json!({ "artistId": ARTIST, "deezerId": 8 }),
    ] {
        let res = s.as_member(&s.m.mia, post(NOTES, body)).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    }
    // Markup is a title like any other, as text.
    let id = s
        .note(&s.m.mia, json!({ "title": "<img src=x onerror=alert(1)>" }))
        .await;
    let mine = s.as_member(&s.m.mia, get(NOTES)).await;
    assert_eq!(mine.body[0]["title"], "<img src=x onerror=alert(1)>");
    for n in 1..10 {
        s.note(&s.m.mia, json!({ "title": format!("Harbour {n}") }))
            .await;
    }
    let body = json!({ "artistId": ARTIST, "title": "Harbour 10" });
    let res = s.as_member(&s.m.mia, post(NOTES, body.clone())).await;
    assert_eq!(res.code(), "album_notes.too_many", "{}", res.raw);
    let res = s
        .as_member(&s.m.mia, delete(&format!("{NOTES}/{id}")))
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let res = s.as_member(&s.m.mia, post(NOTES, body)).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
}

#[tokio::test]
async fn without_deezer_a_note_stays_and_says_so() {
    let s = setup().await;
    s.deezer_has(7, DEEZER_TITLE, DEEZER_UPC, DEEZER_ARTIST);
    let id = s.note(&s.noah, json!({ "deezerId": 7 })).await;
    let why = async |s: &Setup| {
        let mine = s.as_member(&s.noah, get(NOTES)).await;
        assert_eq!(mine.status, StatusCode::OK, "{}", mine.raw);
        assert_eq!(mine.body[0]["title"], Value::Null);
        assert_eq!(mine.body[0]["artist"], ARTIST_NAME);
        s.admin_note(id).await["noTitle"].clone()
    };
    s.world.state().deezer_down = true;
    assert_eq!(why(&s).await, "unreachable");
    s.check().await;
    s.world.state().deezer_down = false;
    s.world.state().deezer.clear();
    assert_eq!(why(&s).await, "gone");
    s.check().await;
    let res = s
        .admin(delete(&format!("/api/v1/services/{}", s.deezer_service)))
        .await;
    assert!(res.status.is_success(), "{}", res.raw);
    assert_eq!(why(&s).await, "no_deezer");
    // MusicBrainz still knows the Deezer page once somebody links it.
    s.musicbrainz_has(MbAlbum {
        deezer: Some(7),
        ..MbAlbum::new(1, "Night Harbour")
    });
    s.check().await;
    assert_eq!(s.requested(&s.noah).await, ["Night Harbour"]);
}

#[tokio::test]
async fn musicbrainz_down_leaves_the_notes_due() {
    let s = setup().await;
    let body = json!({ "title": "Night Harbour", "barcode": "0000000000017" });
    s.note(&s.noah, body).await;
    s.world.state().mb_down = true;
    let run = s.check().await;
    assert_eq!(run["report"]["expectation"]["status"], "unmet", "{run}");
    let due = "SELECT count(*) FROM album_entry WHERE next_check_at < '2026-06-01'";
    assert_eq!(s.count(due).await, 1);
    s.world.state().mb_down = false;
    s.check().await;
    assert_eq!(s.count(due).await, 0);
}

#[tokio::test]
async fn an_admin_keeps_the_list_in_order() {
    let s = setup().await;
    s.deezer_has(7, DEEZER_TITLE, DEEZER_UPC, DEEZER_ARTIST);
    let deezer = s.note(&s.noah, json!({ "deezerId": 7 })).await;
    let typed = s.note(&s.m.mia, json!({ "title": "Nihgt" })).await;
    // Corrected: in the admin's words.
    let body = json!({ "title": "Night Harbour", "releaseType": "ep", "released": "2026-11" });
    let res = s.admin(put(&format!("{ADMIN_NOTES}/{typed}"), body)).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let note = s.admin_note(typed).await;
    assert_eq!(note["title"], "Night Harbour");
    assert_eq!(note["released"], "2026-11");
    // Joined: everyone misses the one that stays.
    s.admin_does(deezer, "join", json!({ "into": typed })).await;
    let note = s.admin_note(typed).await;
    assert_eq!(note["members"].as_array().unwrap().len(), 2);
    assert_eq!(note["deezerUrl"], "https://www.deezer.com/album/7");
    assert_eq!(s.notes(&s.noah).await, [(typed, "looking".to_owned())]);
    // Closed with a reason, and opened again.
    s.admin_does(typed, "close", json!({ "reason": "Never came out" }))
        .await;
    let mine = s.as_member(&s.noah, get(NOTES)).await;
    assert_eq!(mine.body[0]["state"], "closed");
    assert_eq!(mine.body[0]["closedReason"], "Never came out");
    s.admin_does(typed, "reopen", json!({})).await;
    // Matched to the wrong album: only once its requests are gone can the
    // note go on, and never to that album again.
    s.musicbrainz_has(MbAlbum::new(1, "Day Harbour"));
    s.admin_does(typed, "match", json!({ "album": album(1) }))
        .await;
    s.m.env.drain().await;
    let reopen = format!("{ADMIN_NOTES}/{typed}/reopen");
    let res = s.admin(post(&reopen, json!({}))).await;
    assert_eq!(res.code(), "album_notes.request_stands", "{}", res.raw);
    s.sql("UPDATE request_item SET decision = 'revoked'").await;
    s.admin_does(typed, "reopen", json!({})).await;
    assert_eq!(s.notes(&s.noah).await, [(typed, "looking".to_owned())]);
    let numbers = s.admin(get(ADMIN_NOTES)).await.body["numbers"].clone();
    assert_eq!(
        numbers,
        json!({ "made": 1, "found": 0, "foundWithin30Days": 0, "foundWithin90Days": 0, "open": 1 })
    );
    for (what, body, code) in [
        (
            "match",
            json!({ "album": "nonsense" }),
            "album_notes.unknown_album",
        ),
        (
            "match",
            json!({ "album": album(99) }),
            "album_notes.unknown_album",
        ),
        (
            "refuse",
            json!({ "albumId": album(1) }),
            "album_notes.not_found",
        ),
        ("join", json!({ "into": typed }), "album_notes.not_open"),
    ] {
        let url = format!("{ADMIN_NOTES}/{typed}/{what}");
        assert_eq!(s.admin(post(&url, body)).await.code(), code, "{what}");
    }
    let res = s
        .admin(post(&format!("{ADMIN_NOTES}/999/close"), json!({})))
        .await;
    assert_eq!(res.code(), "album_notes.not_found");
}

#[tokio::test]
async fn members_and_admins_keep_to_their_side() {
    let s = setup().await;
    let id = s.note(&s.m.mia, json!({ "title": "Night Harbour" })).await;
    let member_side = [
        get(NOTES),
        get(&format!("{NOTES}/similar?artistId={ARTIST}&title=A")),
        get(&format!("{NOTES}/artists?name=A")),
        post(NOTES, json!({ "artistId": ARTIST, "title": "A" })),
        delete(&format!("{NOTES}/{id}")),
    ];
    for req in member_side {
        assert_eq!(s.admin(req).await.status, StatusCode::FORBIDDEN);
    }
    let of = |what: &str| format!("{ADMIN_NOTES}/{id}/{what}");
    let admin_side = [
        get(ADMIN_NOTES),
        put(&format!("{ADMIN_NOTES}/{id}"), json!({ "title": "A" })),
        post(&of("join"), json!({ "into": 1 })),
        post(&of("close"), json!({})),
        post(&of("match"), json!({ "album": album(1) })),
        post(&of("refuse"), json!({ "albumId": album(1) })),
        post(&of("reopen"), json!({})),
    ];
    for req in admin_side {
        let res = s.as_member(&s.m.mia, req).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);
    }
    // Without music nothing can be noted or looked up, but old notes can
    // still be read and withdrawn.
    s.sql("UPDATE entitlement SET enabled = 0").await;
    for req in [
        get(&format!("{NOTES}/similar?artistId={ARTIST}&title=A")),
        get(&format!("{NOTES}/artists?name=A")),
        post(NOTES, json!({ "artistId": ARTIST, "title": "A" })),
    ] {
        let res = s.as_member(&s.m.mia, req).await;
        assert_eq!(res.code(), "discover.unavailable", "{}", res.raw);
    }
    assert_eq!(s.notes(&s.m.mia).await.len(), 1);
}

/// A follow is faster, and only the title says it is the same album: the
/// note ends for the one who follows and is a suggestion for the other.
#[tokio::test]
async fn a_followed_album_ends_a_note_by_its_title() {
    let s = setup().await;
    let follow = json!({ "kind": "artist", "titleId": ARTIST });
    let res = s.as_member(&s.noah, post("/api/v1/follows", follow)).await;
    assert!(res.status.is_success(), "{}", res.raw);
    let id = s.note(&s.noah, json!({ "title": "Night Harbour" })).await;
    let join = json!({ "title": "Night Harbour", "joinNote": id });
    s.note(&s.m.mia, join).await;
    s.musicbrainz_has(MbAlbum {
        date: chrono::Utc::now().date_naive().to_string(),
        ..MbAlbum::new(1, "Night Harbour")
    });
    s.run("follows.check").await;
    s.run("album-notes.check").await;
    assert_eq!(s.requested(&s.noah).await, ["Night Harbour"]);
    assert_eq!(s.notes(&s.noah).await, []);
    assert_eq!(s.notes(&s.m.mia).await, [(id, "looking".to_owned())]);
    assert_eq!(s.suggested().await.len(), 1);
}

/// Deezer hangs: it is asked once, and the other notes get their turn.
#[tokio::test]
async fn a_hanging_deezer_does_not_hold_up_the_others() {
    let s = setup().await;
    for id in [7, 8, 9] {
        s.deezer_has(id, DEEZER_TITLE, DEEZER_UPC, DEEZER_ARTIST);
        s.note(&s.noah, json!({ "deezerId": id })).await;
    }
    let body = json!({ "title": "Day Harbour", "barcode": "0000000000017" });
    s.note(&s.m.mia, body).await;
    s.musicbrainz_has(MbAlbum {
        barcode: Some("0000000000017"),
        ..MbAlbum::new(1, "Day Harbour")
    });
    s.world.state().deezer_hangs = true;
    let asked = s.world.state().deezer_asked;
    s.check().await;
    assert_eq!(s.notes(&s.m.mia).await, []);
    assert_eq!(s.world.state().deezer_asked, asked + 1);
    // The other three are looked for again within the hour or so.
    let soon = "SELECT count(*) FROM album_entry WHERE state = 'open' AND next_check_at
                < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+2 hours')";
    assert_eq!(s.count(soon).await, 3);
}

/// The follow requests an EP of the same name: the album is still missed.
/// Neither does a request by hand end a note by its title.
#[tokio::test]
async fn another_release_of_the_same_name_ends_no_note() {
    for by_follow in [true, false] {
        let s = setup().await;
        let body = json!({ "title": "Night Harbour", "releaseType": "single" });
        let id = s.note(&s.noah, body).await;
        let today = chrono::Utc::now().date_naive().to_string();
        if by_follow {
            let follow = json!({ "kind": "artist", "titleId": ARTIST });
            let res = s.as_member(&s.noah, post("/api/v1/follows", follow)).await;
            assert!(res.status.is_success(), "{}", res.raw);
        }
        s.musicbrainz_has(MbAlbum {
            date: today,
            ..MbAlbum::new(1, "Night Harbour")
        });
        if by_follow {
            s.run("follows.check").await;
        } else {
            s.sql("UPDATE album_entry SET release_type = NULL").await;
            let body = json!({ "kind": "artist", "titleId": ARTIST, "albums": [album(1)],
                               "follow": true });
            let res = s.as_member(&s.noah, post("/api/v1/requests", body)).await;
            assert!(res.status.is_success(), "{}", res.raw);
        }
        s.check().await;
        assert_eq!(s.requested(&s.noah).await, ["Night Harbour"]);
        assert_eq!(s.notes(&s.noah).await, [(id, "looking".to_owned())]);
    }
}

/// Everyone who misses it follows the artist: the note counts as found.
#[tokio::test]
async fn a_note_whose_last_member_follows_is_found() {
    let s = setup().await;
    let follow = json!({ "kind": "artist", "titleId": ARTIST });
    let res = s.as_member(&s.noah, post("/api/v1/follows", follow)).await;
    assert!(res.status.is_success(), "{}", res.raw);
    s.note(&s.noah, json!({ "title": "Night Harbour" })).await;
    s.musicbrainz_has(MbAlbum {
        date: chrono::Utc::now().date_naive().to_string(),
        ..MbAlbum::new(1, "Night Harbour")
    });
    s.run("follows.check").await;
    s.run("album-notes.check").await;
    assert_eq!(s.notes(&s.noah).await, []);
    let numbers = s.admin(get(ADMIN_NOTES)).await.body["numbers"].clone();
    assert_eq!(
        (&numbers["found"], &numbers["open"]),
        (&json!(1), &json!(0))
    );
    // It was another album after all: refused, it is not suggested again.
    let notes = s.admin(get(ADMIN_NOTES)).await.body["notes"].clone();
    assert_eq!(notes[0]["album"]["title"], "Night Harbour", "{notes}");
    s.sql("UPDATE request_item SET decision = 'revoked'").await;
    s.admin_does(notes[0]["id"].as_i64().unwrap(), "reopen", json!({}))
        .await;
    s.check().await;
    assert_eq!(s.notes(&s.noah).await.len(), 1);
    assert_eq!(s.suggested().await, Vec::<Value>::new());
}

/// Refused under the ID it has now, while its barcode leads to an old one.
#[tokio::test]
async fn a_refused_album_does_not_keep_the_job_busy() {
    let s = setup().await;
    let body = json!({ "title": "Night Harbour", "barcode": "0000000000017" });
    let id = s.note(&s.noah, body).await;
    s.musicbrainz_has(MbAlbum {
        barcode: Some("0000000000017"),
        ..MbAlbum::new(1, "Night Harbour")
    });
    s.world.state().merged = Some((1, 2));
    s.musicbrainz_has(MbAlbum::new(2, "Night Harbour"));
    sqlx::query(
        "INSERT INTO album_entry_candidate (entry_id, release_group, found_by, title,
             artist_name, refused_at, created_at)
         VALUES (?1, ?2, 'title', 'Night Harbour', 'x', ?3, ?3)",
    )
    .bind(id)
    .bind(album(2))
    .bind("2026-01-01T00:00:00.000Z")
    .execute(s.m.env.app.state.db.pool())
    .await
    .unwrap();
    s.check().await;
    assert_eq!(s.requested(&s.noah).await, Vec::<String>::new());
    assert_eq!(s.notes(&s.noah).await, [(id, "looking".to_owned())]);
    let due = "SELECT count(*) FROM album_entry
               WHERE next_check_at <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";
    assert_eq!(s.count(due).await, 0);
}

/// An admin marked the album as arrived by hand: it is there, also for
/// those who noted it, and nothing is requested.
#[tokio::test]
async fn an_album_marked_as_arrived_by_hand_is_there() {
    let s = setup().await;
    s.musicbrainz_has(MbAlbum {
        barcode: Some("0000000000017"),
        ..MbAlbum::new(1, "Night Harbour")
    });
    let body = json!({ "kind": "album", "titleId": album(1) });
    let res = s.as_member(&s.noah, post("/api/v1/requests", body)).await;
    assert!(res.status.is_success(), "{}", res.raw);
    s.m.env.drain().await;
    let listed = s.admin(get("/api/v1/admin/wishlist")).await;
    let row = listed.body[0]["id"].as_i64().unwrap();
    let url = format!("/api/v1/admin/wishlist/{row}/arrived");
    let res = s.admin(post(&url, json!({}))).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let body = json!({ "title": "Night Harbour", "barcode": "0000000000017" });
    let id = s.note(&s.m.mia, body).await;
    s.check().await;
    assert_eq!(s.notes(&s.m.mia).await, [(id, "available".to_owned())]);
    assert_eq!(s.requested(&s.m.mia).await, Vec::<String>::new());
    assert_eq!(s.count("SELECT count(*) FROM request").await, 1);
}
