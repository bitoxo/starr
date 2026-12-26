//! A member's own mixes: who may see and switch them, and what each state
//! says. What is built and written is the worker's (its own tests).
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::{Req, TestApp, TestResponse, get, post, setup_admin, t0, test_app};
use serde_json::{Value, json};
use starr_core::adapters::SecretClass;
use starr_db::mixes::{Built, MixAccount, MixTarget, NewEdition, TargetState};
use starr_db::remote_accounts::{AccountScan, ObservedAccount};
use starr_db::service_accounts::DecisionChange;
use starr_db::services::{NewServiceInstance, StoredCredential};

const PASSWORD: &str = "member password 1";
const MIXES: &str = "/api/v1/me/mixes";
const VIENNA: &str = "Europe/Vienna";

struct Member {
    id: i64,
    cookie: String,
}

struct World {
    app: TestApp,
    admin: String,
    /// With an account on the music server.
    mia: Member,
    /// Without one.
    noah: Member,
    service: i64,
}

async fn member(app: &TestApp, admin: &str, username: &str, music: bool) -> Member {
    let body = json!({ "username": username, "email": format!("{username}@example.org"),
        "entitlements": [{ "category": "music", "enabled": music, "requestMode": "approval" }] });
    let res = post("/api/v1/members", body).cookie(admin).send(app).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let id = res.body["member"]["id"].as_i64().unwrap();
    let link = res.body["setPasswordLink"]["url"].as_str().unwrap();
    let token = link.rsplit('/').next().unwrap();
    let res = post(
        &format!("/api/v1/password-tokens/{token}"),
        json!({ "password": PASSWORD }),
    )
    .send(app)
    .await;
    Member {
        id,
        cookie: res.session_cookie().unwrap(),
    }
}

async fn world() -> World {
    let app = test_app().await;
    let admin = setup_admin(&app).await;
    let mia = member(&app, &admin, "mia", true).await;
    let noah = member(&app, &admin, "noah", true).await;
    let db = &app.state.db;
    db.set_category_enabled(starr_core::members::Category::Music, true, t0())
        .await
        .unwrap();
    let new = NewServiceInstance {
        adapter_type: "navidrome",
        name: "Music",
        base_url: "http://navidrome:4533",
        public_url: None,
        credential: &StoredCredential {
            ciphertext: b"sealed".to_vec(),
            recipient: "age1test".to_owned(),
            class: SecretClass::ServiceCredential,
        },
    };
    let service = db.create_service(&new, t0()).await.unwrap().id;
    sqlx::query(
        "INSERT INTO service_role (category, kind, service_instance_id, created_at, updated_at)
         VALUES ('music', 'consume', ?1, '2026-11-01T00:00:00.000Z', '2026-11-01T00:00:00.000Z')",
    )
    .bind(service)
    .execute(db.pool())
    .await
    .unwrap();
    let scan = AccountScan {
        complete: true,
        service_user: None,
        observed: vec![ObservedAccount {
            remote_id: "r-mia".into(),
            username: "mia".into(),
            enabled: true,
            privileged: false,
            locked_by_service: false,
            libraries: None,
        }],
        missing: vec![],
    };
    db.store_account_scan(service, &scan, t0()).await.unwrap();
    let link = DecisionChange::Link { remote_id: "r-mia" };
    db.decide_service_account(mia.id, service, link, "root", t0())
        .await
        .unwrap();
    World {
        app,
        admin,
        mia,
        noah,
        service,
    }
}

impl World {
    async fn send(&self, who: &Member, req: Req) -> TestResponse {
        req.cookie(&who.cookie).send(&self.app).await
    }

    async fn mixes(&self, who: &Member) -> Value {
        let res = self.send(who, get(MIXES)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    }

    async fn turn_on(&self, zone: &str) -> TestResponse {
        self.send(&self.mia, put(MIXES, json!({ "timeZone": zone })))
            .await
    }

    async fn set(&self, family: &str, enabled: bool) -> TestResponse {
        let path = format!("{MIXES}/{family}");
        self.send(&self.mia, put(&path, json!({ "enabled": enabled })))
            .await
    }

    async fn store(&self, family: &str, built: Built<'_>) {
        let account = MixAccount {
            service_id: self.service,
            owner_id: "r-mia".into(),
        };
        let db = &self.app.state.db;
        let stored = db.store_mix(self.mia.id, family, &account, built, t0());
        assert!(stored.await.unwrap());
    }

    /// The worker wrote the mix it was given last.
    async fn written(&self, family: &str, name: &str) -> MixTarget {
        let db = &self.app.state.db;
        self.store(family, EVENING).await;
        let mut target = db.claim_mix_target(&[], t0()).await.unwrap().unwrap();
        target.playlist_id = Some("p".into());
        target.written_edition_id = target.edition_id;
        target.written = Some(starr_db::mixes::Content {
            name: name.into(),
            tracks: vec![1, 2, 3],
        });
        assert!(db.save_mix_target(&target).await.unwrap());
        target
    }

    async fn queued(&self, kind: &str) -> i64 {
        let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM job WHERE kind = ?")
            .bind(kind)
            .fetch_one(self.app.state.db.pool())
            .await
            .unwrap();
        n
    }

    async fn audited(&self) -> Vec<String> {
        let entries = self.app.state.db.recent_audit(50).await.unwrap();
        for entry in entries.iter().filter(|e| e.action.starts_with("mixes.")) {
            assert_eq!((&entry.target, &entry.details), (&None, &None));
        }
        let actions = entries.into_iter().rev().map(|e| e.action);
        actions.filter(|a| a.starts_with("mixes.")).collect()
    }
}

const EVENING: Built<'static> = Built::Edition(NewEdition {
    seed: 1,
    engine_version: 1,
    about: r#"{"your_day":{"weekday":"Fri","part":"evening","plays":7}}"#,
    tracks: "[]",
    keep_earlier: false,
});

fn put(path: &str, body: Value) -> Req {
    Req::new(Method::PUT, path, Some(body))
}

fn delete(path: &str) -> Req {
    Req::new(Method::DELETE, path, None)
}

/// The mix of that family in an answer.
fn mix<'a>(mixes: &'a Value, family: &str) -> &'a Value {
    let mixes = mixes["mixes"].as_array().unwrap();
    mixes.iter().find(|mix| mix["family"] == family).unwrap()
}

#[tokio::test]
async fn off_by_default_and_turned_on_with_the_browsers_time_zone() {
    let w = world().await;
    let before = w.mixes(&w.mia).await;
    assert_eq!(before["availability"], "available");
    assert_eq!(
        (&before["on"], &before["since"]),
        (&json!(false), &Value::Null)
    );
    // Five kinds of one mix each, and five of "Your mixes"; those for an
    // occasion only once tracks are measured.
    assert_eq!(before["mixes"].as_array().unwrap().len(), 10);
    assert_eq!(mix(&before, "yourDay")["state"], "off");
    assert_eq!(mix(&before, "yourDay")["slot"], Value::Null);

    let res = w.turn_on(VIENNA).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(
        (&res.body["on"], &res.body["timeZone"]),
        (&json!(true), &json!(VIENNA))
    );
    assert_eq!(mix(&res.body, "onRepeat")["state"], "waiting");
    assert_eq!(w.queued("mixes.build").await, 1);

    // Opened again, at home and on a journey: no second entry in the log.
    for zone in [VIENNA, "Asia/Tokyo"] {
        assert_eq!(w.turn_on(zone).await.body["timeZone"], zone);
    }
    assert_eq!(w.audited().await, ["mixes.on"]);
    let res = w.turn_on("Nowhere/Land").await;
    assert_eq!(
        (res.status, res.code()),
        (StatusCode::UNPROCESSABLE_ENTITY, "validation.time_zone")
    );
}

#[tokio::test]
async fn it_says_why_there_can_be_none() {
    let w = world().await;
    assert_eq!(w.mixes(&w.noah).await["availability"], "noAccount");
    let res = w
        .send(&w.noah, put(MIXES, json!({ "timeZone": VIENNA })))
        .await;
    assert_eq!(
        (res.status, res.code()),
        (StatusCode::CONFLICT, "mixes.unavailable")
    );
    let lea = member(&w.app, &w.admin, "lea", false).await;
    assert_eq!(w.mixes(&lea).await["availability"], "noMusic");
    sqlx::query("DELETE FROM service_role")
        .execute(w.app.state.db.pool())
        .await
        .unwrap();
    assert_eq!(w.mixes(&w.mia).await["availability"], "noServer");
}

#[tokio::test]
async fn only_the_member_sees_and_switches_their_mixes() {
    let w = world().await;
    w.turn_on(VIENNA).await;
    w.written("your_day", "Friday evening").await;
    for req in [
        get(MIXES),
        put(MIXES, json!({ "timeZone": VIENNA })),
        delete(MIXES),
        put("/api/v1/me/mixes/yourDay", json!({ "enabled": false })),
    ] {
        let res = req.cookie(&w.admin).send(&w.app).await;
        assert_eq!(
            (res.status, res.code()),
            (StatusCode::FORBIDDEN, "auth.forbidden")
        );
    }
    assert_eq!(
        get(MIXES).send(&w.app).await.status,
        StatusCode::UNAUTHORIZED
    );

    let other = w.mixes(&w.noah).await;
    assert_eq!(
        (&other["on"], &mix(&other, "yourDay")["title"]),
        (&json!(false), &Value::Null)
    );
    let res = w
        .send(
            &w.noah,
            put("/api/v1/me/mixes/yourDay", json!({ "enabled": false })),
        )
        .await;
    assert_eq!(
        (res.status, res.code()),
        (StatusCode::CONFLICT, "mixes.off")
    );
    assert_eq!(w.send(&w.noah, delete(MIXES)).await.status, StatusCode::OK);
    assert_eq!(mix(&w.mixes(&w.mia).await, "yourDay")["state"], "inApp");

    // What an admin sees of a member, of runs and of the log tells nothing.
    for path in [
        format!("/api/v1/members/{}", w.mia.id),
        "/api/v1/audit".into(),
        "/api/v1/runs".into(),
    ] {
        let res = get(&path).cookie(&w.admin).send(&w.app).await;
        assert!(!res.raw.contains("Friday evening"), "{path}");
    }
}

#[tokio::test]
async fn every_state_says_what_the_page_needs() {
    let w = world().await;
    let db = &w.app.state.db;
    w.turn_on(VIENNA).await;
    let target = w.written("your_day", "Friday evening").await;
    let heard = r#"{"heard":{"plays":120,"artists":9}}"#;
    w.store("on_repeat", Built::Withdrawn(heard)).await;
    let tracks = r#"{"tracks":{"found":12,"needed":20}}"#;
    w.store("back_then", Built::Withdrawn(tracks)).await;

    let seen = w.mixes(&w.mia).await;
    let day = mix(&seen, "yourDay");
    assert_eq!(
        (&day["state"], &day["tracks"]),
        (&json!("inApp"), &json!(3))
    );
    assert_eq!(day["title"], "Your Friday evening");
    assert_eq!(day["builtAt"], "2026-11-01T12:00:00Z");
    let shortage = |found, needed| json!({ "found": found, "needed": needed });
    let repeat = mix(&seen, "onRepeat");
    assert_eq!(repeat["state"], "tooLittle");
    assert_eq!(repeat["shortage"]["plays"], shortage(120, 200));
    assert_eq!(repeat["shortage"]["artists"], shortage(9, 25));
    let then = mix(&seen, "backThen");
    assert_eq!(then["shortage"]["tracks"], shortage(12, 20));

    // In the member's language, whatever the playlist is still called.
    let german = Req::new(
        Method::PATCH,
        "/api/v1/me",
        Some(json!({ "language": "de" })),
    );
    let writes = w.queued("playlists.write").await;
    assert_eq!(w.send(&w.mia, german).await.status, StatusCode::OK);
    assert_eq!((writes, w.queued("playlists.write").await), (0, 1));
    assert_eq!(
        mix(&w.mixes(&w.mia).await, "yourDay")["title"],
        "Dein Freitagabend"
    );

    // Off, the playlist is still to be removed.
    let off = w.set("yourDay", false).await;
    assert_eq!(mix(&off.body, "yourDay")["state"], "removing");
    assert_eq!(mix(&off.body, "yourDay")["delayed"], false);
    let mut troubled = target.clone();
    troubled.trouble = Some("transient".into());
    assert!(db.save_mix_target(&troubled).await.unwrap());
    assert_eq!(mix(&w.mixes(&w.mia).await, "yourDay")["delayed"], true);
    // Waiting for a list of the server's tracks is no trouble with it.
    troubled.trouble = Some("unclear".into());
    assert!(db.save_mix_target(&troubled).await.unwrap());
    assert_eq!(mix(&w.mixes(&w.mia).await, "yourDay")["delayed"], false);
    w.set("yourDay", true).await;

    assert!(
        db.end_mix_target(&target, TargetState::LetGo)
            .await
            .unwrap()
    );
    let gone = w.mixes(&w.mia).await;
    let day = mix(&gone, "yourDay");
    assert_eq!(
        (&day["state"], &day["enabled"]),
        (&json!("letGo"), &json!(false))
    );
    assert_eq!(day["title"], "Friday evening");
    let on = w.set("yourDay", true).await;
    assert_eq!(mix(&on.body, "yourDay")["state"], "waiting");
    assert_eq!(
        w.audited().await,
        [
            "mixes.on",
            "mixes.changed",
            "mixes.changed",
            "mixes.changed"
        ]
    );
}

#[tokio::test]
async fn turned_off_and_with_the_history_deleted_there_are_none() {
    for path in [MIXES, "/api/v1/me/plays"] {
        let w = world().await;
        w.turn_on(VIENNA).await;
        let target = w.written("your_day", "Friday evening").await;
        for _ in 0..2 {
            let res = w.send(&w.mia, delete(path)).await;
            assert!(res.status.is_success(), "{}", res.raw);
        }
        let seen = w.mixes(&w.mia).await;
        assert_eq!(seen["on"], false);
        assert_eq!(mix(&seen, "yourDay")["state"], "removing");
        assert_eq!(w.queued("playlists.write").await, 1);
        assert_eq!(w.audited().await, ["mixes.on", "mixes.off"]);
        let db = &w.app.state.db;
        assert!(db.mix_playlist_removed(&target, t0()).await.unwrap());
        assert_eq!(mix(&w.mixes(&w.mia).await, "yourDay")["state"], "off");
    }
}

#[tokio::test]
async fn unknown_kinds_and_fields_are_refused() {
    let w = world().await;
    w.turn_on(VIENNA).await;
    let res = w.set("somethingElse", true).await;
    assert!(res.status.is_client_error(), "{}", res.raw);
    let res = w
        .send(&w.mia, put(MIXES, json!({ "timeZone": VIENNA, "more": 1 })))
        .await;
    assert!(res.status.is_client_error(), "{}", res.raw);
}

/// The page reports the browser's time zone by itself: never a consent.
#[tokio::test]
async fn another_time_zone_is_noted_but_turns_nothing_on() {
    let w = world().await;
    let zone = |zone: &str| Req::new(Method::PATCH, MIXES, Some(json!({ "timeZone": zone })));
    let res = w.send(&w.mia, zone(VIENNA)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["on"], false);
    assert_eq!(w.queued("mixes.build").await, 0);

    w.turn_on(VIENNA).await;
    let res = w.send(&w.mia, zone("America/New_York")).await;
    assert_eq!(res.body["timeZone"], "America/New_York");
    let res = w.send(&w.mia, zone("Mars/Base")).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(w.audited().await, ["mixes.on"]);
}

#[tokio::test]
async fn on_without_an_account_says_so() {
    let w = world().await;
    w.turn_on(VIENNA).await;
    let db = &w.app.state.db;
    db.decide_service_account(w.mia.id, w.service, DecisionChange::NoAccount, "root", t0())
        .await
        .unwrap();
    let seen = w.mixes(&w.mia).await;
    assert_eq!(
        (&seen["on"], &seen["availability"]),
        (&json!(true), &json!("noAccount"))
    );
}

/// The mixes of "Your mixes", by slot.
fn your_mixes(mixes: &Value) -> Vec<&Value> {
    let mixes = mixes["mixes"].as_array().unwrap();
    mixes
        .iter()
        .filter(|mix| mix["family"] == "yourMixes")
        .collect()
}

const CORNER: Built<'static> = Built::Edition(NewEdition {
    seed: 1,
    engine_version: 1,
    about: r#"{"your_mix":{"slot":2,"artists":["Artist A","Artist B"],"plays":300}}"#,
    tracks: "[]",
    keep_earlier: false,
});

#[tokio::test]
async fn your_mixes_are_one_kind_with_a_mix_for_each_corner() {
    let w = world().await;
    let on = w.turn_on(VIENNA).await.body;
    let slots: Vec<&Value> = your_mixes(&on).iter().map(|mix| &mix["slot"]).collect();
    assert_eq!(
        slots,
        [&json!(1), &json!(2), &json!(3), &json!(4), &json!(5)]
    );
    assert!(your_mixes(&on).iter().all(|mix| mix["state"] == "waiting"));

    // The second corner is in the app.
    w.store("your_mix_2", CORNER).await;
    let mut target = w
        .app
        .state
        .db
        .claim_mix_target(&[], t0())
        .await
        .unwrap()
        .unwrap();
    target.playlist_id = Some("p".into());
    target.written_edition_id = target.edition_id;
    target.written = Some(starr_db::mixes::Content {
        name: "Artist A, Artist B and more".into(),
        tracks: vec![1, 2, 3],
    });
    assert!(w.app.state.db.save_mix_target(&target).await.unwrap());
    let seen = w.mixes(&w.mia).await;
    let second = your_mixes(&seen)[1];
    assert_eq!(
        (&second["state"], &second["title"]),
        (&json!("inApp"), &json!("Artist A, Artist B and more"))
    );
    let cover = |slot: &str| get(&format!("{MIXES}/yourMixes/cover?slot={slot}&v=1"));
    let res = w.send(&w.mia, cover("2")).await;
    assert_eq!(
        (res.status, header(&res, "content-type")),
        (StatusCode::OK, "image/png")
    );
    for other in ["1", "6"] {
        let res = w.send(&w.mia, cover(other)).await;
        assert_eq!(
            (res.status, res.code()),
            (StatusCode::NOT_FOUND, "mixes.cover_not_found")
        );
    }

    // Switched off and on together, with one line in the log each time.
    let off = w.set("yourMixes", false).await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.raw);
    let states: Vec<&Value> = your_mixes(&off.body)
        .iter()
        .map(|mix| &mix["state"])
        .collect();
    let off_ = json!("off");
    let removing = json!("removing");
    assert_eq!(states, [&off_, &removing, &off_, &off_, &off_]);
    assert!(
        your_mixes(&off.body)
            .iter()
            .all(|mix| mix["enabled"] == false)
    );
    assert_eq!(mix(&off.body, "yourDay")["enabled"], true);
    let on = w.set("yourMixes", true).await;
    assert!(
        your_mixes(&on.body)
            .iter()
            .all(|mix| mix["enabled"] == true)
    );
    assert_eq!(
        w.audited().await,
        ["mixes.on", "mixes.changed", "mixes.changed"]
    );
}

fn header<'a>(res: &'a TestResponse, name: &str) -> &'a str {
    res.headers.get(name).unwrap().to_str().unwrap()
}

fn cover(family: &str) -> Req {
    get(&format!("{MIXES}/{family}/cover"))
}

#[tokio::test]
async fn the_cover_is_the_members_alone_and_changes_with_the_mix() {
    let w = world().await;
    w.turn_on(VIENNA).await;
    let missing = w.send(&w.mia, cover("yourDay")).await;
    assert_eq!(
        (missing.status, missing.code()),
        (StatusCode::NOT_FOUND, "mixes.cover_not_found")
    );
    let before = w.mixes(&w.mia).await;
    assert_eq!(mix(&before, "yourDay")["coverVersion"], Value::Null);

    let target = w.written("your_day", "Friday evening").await;
    let version = |mixes: &Value| mix(mixes, "yourDay")["coverVersion"].clone();
    let english = version(&w.mixes(&w.mia).await);
    assert!(english.is_string());
    let first = w.send(&w.mia, cover("yourDay")).await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(header(&first, "content-type"), "image/png");
    assert_eq!(header(&first, "cache-control"), "private, no-cache");
    let etag = header(&first, "etag").to_owned();
    let again = cover("yourDay").header("if-none-match", &etag);
    let again = w.send(&w.mia, again).await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);
    assert_eq!(header(&again, "cache-control"), "private, no-cache");

    for family in ["onRepeat", "backThen"] {
        let res = w.send(&w.mia, cover(family)).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND);
    }
    assert_eq!(
        w.send(&w.noah, cover("yourDay")).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        cover("yourDay").cookie(&w.admin).send(&w.app).await.status,
        StatusCode::FORBIDDEN
    );
    let nobody = cover("yourDay").send(&w.app).await;
    assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);
    assert_eq!(header(&nobody, "cache-control"), "no-store");

    // "FRI" becomes "FR".
    let german = json!({ "language": "de" });
    let german = Req::new(Method::PATCH, "/api/v1/me", Some(german));
    assert_eq!(w.send(&w.mia, german).await.status, StatusCode::OK);
    assert_ne!(version(&w.mixes(&w.mia).await), english);
    let renamed = w.send(&w.mia, cover("yourDay")).await;
    assert_ne!(header(&renamed, "etag"), etag);

    // Once it is the member's, Starr's cover is not on it any more.
    let db = &w.app.state.db;
    db.end_mix_target(&target, TargetState::LetGo)
        .await
        .unwrap();
    assert_eq!(version(&w.mixes(&w.mia).await), Value::Null);
    let gone = w.send(&w.mia, cover("yourDay")).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
}

/// "Around an artist" with four tracks: known, gone from the library, never
/// known here, and one whose reason only a newer release can read.
const AROUND: Built<'static> = Built::Edition(NewEdition {
    seed: 1,
    engine_version: 1,
    about: r#"{"around_artist":{"artist":"Artist A","plays":186,"beside":12}}"#,
    tracks: r#"[{"track":2,"reason":{"beside":{"sessions":31,"plays":0}}},
        {"track":1,"reason":{"played_last":{"plays":23,"last":1761998400}}},
        {"track":99,"reason":{"artist_played":{"plays":2}}},
        {"track":3,"reason":{"moon_phase":{"full":true}}}]"#,
    keep_earlier: true,
});

fn tracks_of(kind: &str) -> Req {
    get(&format!("{MIXES}/{kind}/tracks"))
}

impl World {
    /// Three tracks on the music server, the first gone from it.
    async fn with_tracks(&self) {
        sqlx::query(
            "INSERT INTO track (id, service_instance_id, remote_id, library_id, path, artist,
                 title, duration_ms, compilation, gone_since)
             VALUES (1, ?1, 'a', '1', 'a', 'Artist A', 'Song 1', 180000, 0,
                     '2026-11-01T00:00:00.000Z'),
                    (2, ?1, 'b', '1', 'b', 'Artist B', 'Song 2', 200000, 0, NULL),
                    (3, ?1, 'c', '1', 'c', 'Artist C', 'Song 3', NULL, 0, NULL)",
        )
        .bind(self.service)
        .execute(self.app.state.db.pool())
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn each_track_of_a_mix_says_why_it_is_there() {
    let w = world().await;
    w.with_tracks().await;
    w.turn_on(VIENNA).await;
    w.store("around_artist", AROUND).await;
    let res = w.send(&w.mia, tracks_of("aroundArtist")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    // An edition of an earlier release: the artists are worked out.
    let [b, c] = [0, 2].map(|n| res.body["tracks"][n]["artists"][0].clone());
    assert_eq!(
        (&b["name"], &c["name"]),
        (&json!("Artist B"), &json!("Artist C"))
    );
    assert_ne!(b["id"], c["id"]);
    assert_eq!(
        res.body["tracks"],
        json!([
            { "id": 2, "title": "Song 2", "artist": "Artist B", "artists": [&b], "durationMs": 200_000, "inLibrary": true,
              "reason": { "kind": "beside", "sessions": 31, "plays": 0 } },
            { "id": 1, "title": "Song 1", "artist": "Artist A", "artists": [], "durationMs": 180_000, "inLibrary": false,
              "reason": { "kind": "playedLast", "plays": 23, "last": "2025-11-01T12:00:00Z" } },
            { "id": 3, "title": "Song 3", "artist": "Artist C", "artists": [&c], "durationMs": null, "inLibrary": true,
              "reason": null },
        ])
    );
}

#[tokio::test]
async fn the_tracks_of_a_mix_are_the_members_alone() {
    let w = world().await;
    w.with_tracks().await;
    w.turn_on(VIENNA).await;
    w.store("around_artist", AROUND).await;
    let refused = |res: &TestResponse| (res.status, res.code().to_owned());
    let none = (StatusCode::NOT_FOUND, "mixes.not_found".to_owned());
    // Noah asks for his own, and has none.
    let other = w.send(&w.noah, tracks_of("aroundArtist")).await;
    assert_eq!(refused(&other), none);
    assert!(!other.raw.contains("Song"));
    let admin = tracks_of("aroundArtist").cookie(&w.admin).send(&w.app);
    assert_eq!(admin.await.status, StatusCode::FORBIDDEN);
    let nobody = tracks_of("aroundArtist").send(&w.app).await;
    assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);

    // Nothing built, no such slot, turned off.
    for path in [
        "yourDay/tracks",
        "aroundArtist/tracks?slot=1",
        "yourMixes/tracks?slot=9",
    ] {
        let res = w.send(&w.mia, get(&format!("{MIXES}/{path}"))).await;
        assert_eq!(refused(&res), none, "{path}");
    }
    w.set("aroundArtist", false).await;
    let off = w.send(&w.mia, tracks_of("aroundArtist")).await;
    assert_eq!(refused(&off), none);
}

/// Put together while the music server is down: there is something to show,
/// but nobody says it is in the app.
#[tokio::test]
async fn a_mix_on_its_way_is_there_to_see_but_not_in_the_app() {
    let w = world().await;
    let db = &w.app.state.db;
    w.turn_on(VIENNA).await;
    w.store("around_artist", AROUND).await;
    let mut target = db.claim_mix_target(&[], t0()).await.unwrap().unwrap();
    target.trouble = Some("transient".into());
    assert!(db.save_mix_target(&target).await.unwrap());
    let seen = w.mixes(&w.mia).await;
    let around = mix(&seen, "aroundArtist");
    assert_eq!(
        (&around["state"], &around["delayed"], &around["title"]),
        (&json!("waiting"), &json!(true), &json!("Around Artist A"))
    );
    assert_eq!(
        around["about"],
        json!({ "kind": "aroundArtist", "artist": "Artist A", "plays": 186, "beside": 12 })
    );
    assert_eq!(around["tracks"], Value::Null);
    // Sunday noon; the next one comes at the first moment of Monday in Vienna.
    assert_eq!(around["renewedAt"], "2026-11-01T23:00:00Z");
    assert!(around["coverVersion"].is_string());
    let drawn = w.send(&w.mia, cover("aroundArtist")).await;
    assert_eq!(drawn.status, StatusCode::OK);

    // In the app, and later a newer one that cannot get there.
    let target = w.written("your_day", "Friday evening").await;
    assert_eq!(mix(&w.mixes(&w.mia).await, "yourDay")["delayed"], false);
    w.store("your_day", EVENING).await;
    assert_eq!(mix(&w.mixes(&w.mia).await, "yourDay")["delayed"], false);
    let mut target = target;
    target.trouble = Some("transient".into());
    assert!(db.save_mix_target(&target).await.unwrap());
    let seen = w.mixes(&w.mia).await;
    let day = mix(&seen, "yourDay");
    assert_eq!(
        (&day["state"], &day["delayed"]),
        (&json!("inApp"), &json!(true))
    );
}

#[tokio::test]
async fn around_an_artist_says_why_none_can_lead_it() {
    let w = world().await;
    w.turn_on(VIENNA).await;
    for (why, no_lead) in [
        (
            "too_small",
            json!({ "kind": "tooSmall", "songsNeeded": 8, "playsNeeded": 10 }),
        ),
        ("alone", json!({ "kind": "alone", "sessionsNeeded": 2 })),
    ] {
        let stored = format!(r#"{{"tracks":{{"found":0,"needed":20,"no_lead":"{why}"}}}}"#);
        w.store("around_artist", Built::Withdrawn(&stored)).await;
        let seen = w.mixes(&w.mia).await;
        let around = mix(&seen, "aroundArtist");
        assert_eq!(around["state"], "tooLittle");
        assert_eq!(around["shortage"]["noLead"], no_lead);
        assert_eq!(around["shortage"]["tracks"], Value::Null);
    }
}

/// What the admin pages say about the playlists there.
#[tokio::test]
async fn never_heard_has_its_own_switch_and_cover() {
    let w = world().await;
    w.turn_on(VIENNA).await;
    assert_eq!(
        mix(&w.mixes(&w.mia).await, "neverHeard")["state"],
        "waiting"
    );
    let res = w.set("neverHeard", false).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let mixes = w.mixes(&w.mia).await;
    assert_eq!(mix(&mixes, "neverHeard")["state"], "off");
    assert_eq!(mix(&mixes, "neverHeard")["slot"], Value::Null);
    assert_ne!(mix(&mixes, "yourDay")["state"], "off");
    assert_eq!(w.set("neverHeard", true).await.status, StatusCode::OK);

    w.written("never_heard", "Already here, never heard").await;
    let res = w.send(&w.mia, cover("neverHeard")).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(header(&res, "content-type"), "image/png");
}

#[tokio::test]
async fn around_artist_has_its_own_switch_and_cover() {
    let w = world().await;
    w.turn_on(VIENNA).await;
    assert_eq!(
        mix(&w.mixes(&w.mia).await, "aroundArtist")["state"],
        "waiting"
    );
    let res = w.set("aroundArtist", false).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let mixes = w.mixes(&w.mia).await;
    assert_eq!(mix(&mixes, "aroundArtist")["state"], "off");
    assert_eq!(mix(&mixes, "aroundArtist")["slot"], Value::Null);
    assert_ne!(mix(&mixes, "neverHeard")["state"], "off");
    assert_eq!(w.set("aroundArtist", true).await.status, StatusCode::OK);
}

impl World {
    async fn analysis(&self, on: bool) {
        let db = &self.app.state.db;
        let mut setting = db.analysis_setting().await.unwrap();
        setting.on = on;
        db.set_analysis_setting(&setting).await.unwrap();
    }

    async fn measure(&self, track: i64) {
        let analyser = starr_worker::audio_analysis::ANALYSER;
        sqlx::query(
            "INSERT INTO track_sound (track_id, analysis, analysis_version, version, model,
                 model_version, state, failures, tried_at)
             VALUES (?1, '{}', ?2, ?2, ?3, ?4, 'measured', 0, 't')",
        )
        .bind(track)
        .bind(analyser.version)
        .bind(analyser.model)
        .bind(analyser.model_version)
        .execute(self.app.state.db.pool())
        .await
        .unwrap();
    }

    /// The kinds of mix the member is shown that are for an occasion.
    async fn occasions(&self) -> Vec<String> {
        let mixes = self.mixes(&self.mia).await;
        let mixes = mixes["mixes"].as_array().unwrap();
        let families = mixes.iter().map(|mix| mix["family"].as_str().unwrap());
        families
            .filter(|family| ["windDown", "party", "sport"].contains(family))
            .map(Into::into)
            .collect()
    }
}

const ALL_THREE: [&str; 3] = ["windDown", "party", "sport"];

#[tokio::test]
async fn occasion_mixes_have_their_own_switches_and_covers() {
    let w = world().await;
    w.analysis(true).await;
    w.turn_on(VIENNA).await;
    assert_eq!(w.occasions().await, ALL_THREE);
    let mixes = w.mixes(&w.mia).await;
    assert_eq!(mix(&mixes, "party")["state"], "waiting");
    assert_eq!(mix(&mixes, "party")["slot"], Value::Null);
    assert_eq!(w.set("party", false).await.status, StatusCode::OK);
    let mixes = w.mixes(&w.mia).await;
    assert_eq!(mix(&mixes, "party")["state"], "off");
    assert_eq!(mix(&mixes, "sport")["state"], "waiting");

    let calm = Built::Edition(NewEdition {
        seed: 1,
        engine_version: 1,
        about: r#"{"occasion":{"occasion":"wind_down","songs":120}}"#,
        tracks: "[]",
        keep_earlier: false,
    });
    w.store("wind_down", calm).await;
    let mixes = w.mixes(&w.mia).await;
    let calm = mix(&mixes, "windDown");
    assert_eq!(calm["title"], "Wind down");
    assert_eq!(calm["about"], json!({ "kind": "occasion", "songs": 120 }));
    let res = w.send(&w.mia, cover("windDown")).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(header(&res, "content-type"), "image/png");
}

/// They are there while they can come or something is there of them; a member
/// can do nothing about the sound analysis.
#[tokio::test]
async fn occasion_mixes_that_cannot_come_are_not_shown() {
    let w = world().await;
    assert_eq!(w.occasions().await, [""; 0]);
    w.turn_on(VIENNA).await;
    assert_eq!(w.occasions().await, [""; 0]);
    let heard = r#"{"heard":{"plays":120,"artists":9}}"#;
    w.store("sport", Built::Withdrawn(heard)).await;
    assert_eq!(w.occasions().await, [""; 0]);

    // Being measured: with how far it is.
    w.analysis(true).await;
    let measured = r#"{"measured":{"found":300,"needed":1000}}"#;
    w.store("party", Built::Withdrawn(measured)).await;
    assert_eq!(w.occasions().await, ALL_THREE);
    let party = mix(&w.mixes(&w.mia).await, "party").clone();
    assert_eq!(party["state"], "tooLittle");
    assert_eq!(
        party["shortage"]["measured"],
        json!({ "found": 300, "needed": 1000 })
    );
    assert_eq!(party["shortage"]["tracks"], Value::Null);

    // Turned off with one of three measured: none can come any more.
    w.with_tracks().await;
    sqlx::query("UPDATE track SET gone_since = NULL")
        .execute(w.app.state.db.pool())
        .await
        .unwrap();
    w.measure(1).await;
    w.analysis(false).await;
    assert_eq!(w.occasions().await, [""; 0]);
    // With two of three they can, but for the one that said it waits.
    w.measure(2).await;
    assert_eq!(w.occasions().await, ["windDown", "sport"]);

    // And one that is there stays.
    w.written("party", "Party").await;
    assert_eq!(w.occasions().await, ALL_THREE);
}

async fn admin_sees(w: &World) -> (Value, Vec<Value>) {
    let path = format!("/api/v1/services/{}", w.service);
    let service = get(&path).cookie(&w.admin).send(&w.app).await;
    assert_eq!(service.status, StatusCode::OK, "{}", service.raw);
    let inbox = get("/api/v1/admin/attention").cookie(&w.admin);
    let inbox = inbox.send(&w.app).await;
    assert_eq!(inbox.status, StatusCode::OK, "{}", inbox.raw);
    for raw in [&service.raw, &inbox.raw] {
        assert!(!raw.contains("evening") && !raw.contains("Your day"));
    }
    let items = inbox.body["items"].as_array().unwrap().iter();
    let paused = items.filter(|item| item["kind"] == "writes_paused");
    let paused = paused.map(|item| item["writes"].clone()).collect();
    (service.body["writes"].clone(), paused)
}

#[tokio::test]
async fn an_admin_pauses_and_resumes_playlists_without_touching_account_writes() {
    let w = world().await;
    let db = &w.app.state.db;
    let path = format!("/api/v1/services/{}/writes-paused", w.service);
    let set = async |cookie: &str, paused: bool| {
        let req = put(&path, json!({ "paused": paused })).cookie(cookie);
        req.send(&w.app).await
    };
    assert_eq!(set(&w.mia.cookie, true).await.status, StatusCode::FORBIDDEN);

    // Nobody has mixes: nothing to see, until it is paused all the same.
    assert_eq!(admin_sees(&w).await.0["playlists"], Value::Null);
    assert_eq!(set(&w.admin, true).await.status, StatusCode::OK);
    let (writes, inbox) = admin_sees(&w).await;
    assert_eq!(writes["playlists"], json!({ "paused": true, "waiting": 0 }));
    assert_eq!(inbox, [] as [Value; 0]);
    assert_eq!(set(&w.admin, false).await.status, StatusCode::OK);
    assert_eq!(w.queued("playlists.write").await, 0, "nothing waited");

    w.turn_on(VIENNA).await;
    w.store("your_day", EVENING).await;
    let (writes, inbox) = admin_sees(&w).await;
    assert_eq!(writes["state"], "planOnly");
    assert_eq!(writes["pausedAt"], Value::Null);
    assert_eq!(
        writes["playlists"],
        json!({ "paused": false, "waiting": 0 })
    );
    assert_eq!(inbox, [] as [Value; 0]);

    for _ in 0..2 {
        let res = set(&w.admin, true).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        assert_eq!(res.body["writes"]["state"], "planOnly");
        assert_eq!(res.body["writes"]["pausedBy"], common::ADMIN_USER);
    }
    let (writes, inbox) = admin_sees(&w).await;
    assert_eq!(writes["playlists"], json!({ "paused": true, "waiting": 1 }));
    assert_eq!(writes["waiting"], Value::Null);
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0]["kind"], "playlists");
    assert_eq!(inbox[0]["playlists"], 1);
    assert_eq!(inbox[0]["canResume"], true);

    for _ in 0..2 {
        let res = set(&w.admin, false).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        assert_eq!(res.body["writes"]["state"], "planOnly");
        assert_eq!(res.body["writes"]["pausedAt"], Value::Null);
    }
    assert_eq!(admin_sees(&w).await.1, [] as [Value; 0]);
    assert_eq!(w.queued("playlists.write").await, 1);
    let mode = db.account_writes(w.service).await.unwrap().unwrap().mode();
    assert_eq!(mode, starr_core::provisioning::WritesMode::PlanOnly);

    let entries = db.recent_audit(50).await.unwrap();
    let actions = entries.iter().rev().map(|entry| entry.action.as_str());
    let actions: Vec<&str> = actions.filter(|a| a.contains("writes_")).collect();
    let (pause, resume) = ("services.writes_paused", "services.writes_resumed");
    assert_eq!(actions, [pause, resume, pause, resume]);
}

#[tokio::test]
async fn once_account_writes_were_live_their_pause_is_the_only_one() {
    let w = world().await;
    let db = &w.app.state.db;
    w.turn_on(VIENNA).await;
    w.store("your_day", EVENING).await;
    let path = format!("/api/v1/services/{}/writes-paused", w.service);
    for paused_at in [None, Some("2026-11-02T00:00:00.000Z")] {
        sqlx::query(
            "UPDATE service_instance SET accounts_live_since = '2026-11-01T00:00:00.000Z',
                 writes_paused_at = ?",
        )
        .bind(paused_at)
        .execute(db.pool())
        .await
        .unwrap();
        for paused in [true, false] {
            let req = put(&path, json!({ "paused": paused })).cookie(&w.admin);
            let res = req.send(&w.app).await;
            assert_eq!(
                (res.status, res.code()),
                (StatusCode::CONFLICT, "accounts.already_live")
            );
        }
        let (writes, inbox) = admin_sees(&w).await;
        let paused = paused_at.is_some();
        assert_eq!(writes["state"], if paused { "paused" } else { "live" });
        assert_eq!(
            writes["playlists"],
            json!({ "paused": paused, "waiting": u32::from(paused) })
        );
        let shown: Vec<_> = inbox
            .iter()
            .map(|item| (&item["kind"], &item["playlists"]))
            .collect();
        let expected = [(&json!("accounts"), &json!(1))];
        assert_eq!(shown, expected[..usize::from(paused)]);
    }
}

const STATEMENTS: &str = "/api/v1/me/mixes/statements";

/// A mix of three tracks, by a duo with a guest, by the guest, by nobody.
const BY_SEVERAL: Built<'static> = Built::Edition(NewEdition {
    seed: 1,
    engine_version: 2,
    about: r#"{"on_repeat":{"since":0,"plays":9}}"#,
    tracks: r#"[
        {"track":1,"reason":{"artist_played":{"plays":2}},"artists":[
            {"key":["lorem","ipsum"],"name":"Lorem & Ipsum"},{"key":["dolor"],"name":"Dolor"}]},
        {"track":2,"reason":{"artist_played":{"plays":2}},"artists":[
            {"key":["dolor"],"name":"Dolor"}]},
        {"track":3,"reason":{"artist_played":{"plays":2}},"artists":[]}]"#,
    keep_earlier: false,
});

impl World {
    async fn say(&self, body: Value) -> TestResponse {
        self.send(&self.mia, post(STATEMENTS, body)).await
    }

    async fn said(&self, who: &Member) -> Vec<Value> {
        let res = self.send(who, get(STATEMENTS)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body.as_array().unwrap().clone()
    }
}

#[tokio::test]
async fn a_statement_names_an_artist_of_a_track_and_can_be_taken_back() {
    let w = world().await;
    w.with_tracks().await;
    w.turn_on(VIENNA).await;
    w.store("on_repeat", BY_SEVERAL).await;
    sqlx::query("DELETE FROM job")
        .execute(w.app.state.db.pool())
        .await
        .unwrap();
    let tracks = w.send(&w.mia, tracks_of("onRepeat")).await.body["tracks"].clone();
    let names = |n: usize| {
        let artists = tracks[n]["artists"].as_array().unwrap().iter();
        artists.map(|a| a["name"].clone()).collect::<Vec<_>>()
    };
    assert_eq!(names(0), ["Lorem & Ipsum", "Dolor"]);
    assert_eq!(names(2), [] as [&str; 0]);
    let (duo, dolor) = (&tracks[0]["artists"][0], &tracks[0]["artists"][1]);
    assert_eq!(&tracks[1]["artists"][0], dolor);

    // A phase is no reason to look at the mixes now.
    let phase = json!({ "kind": "phase", "track": 1, "artist": duo["id"] });
    let res = w.say(phase.clone()).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    assert_eq!(
        (&res.body["kind"], &res.body["artist"]),
        (&json!("phase"), duo)
    );
    assert_eq!(res.body["statedAt"], "2026-11-01T12:00:00Z");
    assert_eq!(w.queued("mixes.build").await, 0);
    assert_eq!(w.say(phase).await.status, StatusCode::OK);

    // The only artist need not be named.
    let not = w.say(json!({ "kind": "notThisArtist", "track": 2 })).await;
    assert_eq!(not.status, StatusCode::CREATED, "{}", not.raw);
    assert_eq!(&not.body["artist"], dolor);
    assert_eq!(w.queued("mixes.build").await, 1);
    assert_eq!(w.said(&w.mia).await, [not.body.clone(), res.body]);

    let back = |id: &Value| delete(&format!("{STATEMENTS}/{id}"));
    let taken = w.send(&w.mia, back(&not.body["id"])).await;
    assert_eq!(taken.status, StatusCode::NO_CONTENT);
    assert_eq!(w.said(&w.mia).await.len(), 1);
    let gone = w.send(&w.mia, back(&not.body["id"])).await;
    assert_eq!(
        (gone.status, gone.code()),
        (StatusCode::NOT_FOUND, "mixes.statement_not_found")
    );
    // Nothing of it is in the log.
    assert_eq!(w.audited().await, ["mixes.on"]);
}

#[tokio::test]
async fn a_statement_needs_a_track_of_a_mix_and_one_artist_of_it() {
    let w = world().await;
    w.with_tracks().await;
    w.turn_on(VIENNA).await;
    w.store("on_repeat", BY_SEVERAL).await;
    let unclear = (StatusCode::UNPROCESSABLE_ENTITY, "mixes.artist_unclear");
    let no_track = (StatusCode::NOT_FOUND, "mixes.track_not_found");
    for (track, artist, refused) in [
        (1, Value::Null, unclear),
        (1, json!("Dolor"), unclear),
        (3, Value::Null, unclear),
        (9, Value::Null, no_track),
    ] {
        let body = json!({ "kind": "notThisArtist", "track": track, "artist": artist });
        let res = w.say(body).await;
        assert_eq!((res.status, res.code()), refused, "{track}");
    }
    let named = json!({ "kind": "phase", "track": 2, "name": "Dolor" });
    assert!(w.say(named).await.status.is_client_error());
    let kind = json!({ "kind": "less", "track": 2 });
    assert!(w.say(kind).await.status.is_client_error());
    assert_eq!(w.said(&w.mia).await.len(), 0);
}

#[tokio::test]
async fn statements_are_the_members_alone() {
    let w = world().await;
    w.with_tracks().await;
    w.turn_on(VIENNA).await;
    w.store("on_repeat", BY_SEVERAL).await;
    let body = json!({ "kind": "notThisArtist", "track": 2 });
    let not = w.say(body.clone()).await.body;
    let one = format!("{STATEMENTS}/{}", not["id"]);
    let requests = || {
        [
            get(STATEMENTS),
            post(STATEMENTS, body.clone()),
            delete(&one),
        ]
    };
    for req in requests() {
        let res = req.cookie(&w.admin).send(&w.app).await;
        assert_eq!(
            (res.status, res.code()),
            (StatusCode::FORBIDDEN, "auth.forbidden")
        );
    }
    for req in requests() {
        let res = req.send(&w.app).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    }
    // Noah neither sees nor ends it, nor can he use a track of Mia's mix.
    let [seen, said, ended] = requests().map(|req| w.send(&w.noah, req));
    assert_eq!(seen.await.body, json!([]));
    assert_eq!(said.await.code(), "mixes.track_not_found");
    assert_eq!(ended.await.code(), "mixes.statement_not_found");
    assert_eq!(w.said(&w.mia).await, [not]);
    for path in [
        format!("/api/v1/members/{}", w.mia.id),
        "/api/v1/audit".into(),
        "/api/v1/runs".into(),
    ] {
        let res = get(&path).cookie(&w.admin).send(&w.app).await;
        assert!(!res.raw.contains("Dolor"), "{path}");
    }

    // They stay without mixes, and are there when these come back.
    assert_eq!(w.send(&w.mia, delete(MIXES)).await.status, StatusCode::OK);
    assert_eq!(w.said(&w.mia).await.len(), 1);
}

impl World {
    /// Keep the edition of "On repeat" built then.
    async fn keep(&self, who: &Member, built_at: &str) -> TestResponse {
        let body = json!({ "builtAt": built_at });
        self.send(who, post(&format!("{MIXES}/onRepeat/keep"), body))
            .await
    }

    /// The tracks of all kept editions, as they wait to be written.
    async fn kept_tracks(&self) -> Vec<String> {
        let rows: Vec<(String,)> = sqlx::query_as("SELECT tracks FROM kept_mix ORDER BY id")
            .fetch_all(self.app.state.db.pool())
            .await
            .unwrap();
        rows.into_iter().map(|(tracks,)| tracks).collect()
    }
}

const NOON: &str = "2026-11-01T12:00:00Z";

#[tokio::test]
async fn an_edition_is_kept_once_and_the_page_says_how_it_stands() {
    let w = world().await;
    w.with_tracks().await;
    w.turn_on(VIENNA).await;
    w.store("on_repeat", BY_SEVERAL).await;
    assert_eq!(mix(&w.mixes(&w.mia).await, "onRepeat")["kept"], Value::Null);

    let name = "On repeat (November 1, 2026)";
    for _ in 0..2 {
        let res = w.keep(&w.mia, NOON).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        assert_eq!(
            mix(&res.body, "onRepeat")["kept"],
            json!({ "state": "waiting", "name": name, "delayed": false })
        );
    }
    assert_eq!(w.kept_tracks().await, ["[1,2,3]"]);
    assert_eq!(w.queued("playlists.write").await, 1);
    // It is no mix: there are as many as before.
    let seen = w.mixes(&w.mia).await;
    assert_eq!(seen["mixes"].as_array().unwrap().len(), 10);

    for (state, trouble, expected, delayed) in [
        ("waiting", Some("paused"), "waiting", true),
        ("kept", None, "kept", false),
        ("failed", Some("nothing_to_write"), "noTracks", false),
        ("failed", Some("rejected"), "refused", false),
    ] {
        sqlx::query("UPDATE kept_mix SET state = ?, trouble = ?")
            .bind(state)
            .bind(trouble)
            .execute(w.app.state.db.pool())
            .await
            .unwrap();
        let seen = w.mixes(&w.mia).await;
        assert_eq!(
            mix(&seen, "onRepeat")["kept"],
            json!({ "state": expected, "name": name, "delayed": delayed })
        );
    }
    // Nothing of it is in the log.
    assert_eq!(w.audited().await, ["mixes.on"]);
}

#[tokio::test]
async fn what_is_kept_is_the_edition_seen_without_unwanted_artists() {
    let w = world().await;
    w.with_tracks().await;
    w.turn_on(VIENNA).await;
    w.store("on_repeat", BY_SEVERAL).await;
    // Said, and the mix not shortened yet.
    let said = w.say(json!({ "kind": "notThisArtist", "track": 2 })).await;
    assert_eq!(said.status, StatusCode::CREATED);
    let phase = json!({ "kind": "phase", "track": 1, "artist":
        w.send(&w.mia, tracks_of("onRepeat")).await.body["tracks"][0]["artists"][0]["id"] });
    assert_eq!(w.say(phase).await.status, StatusCode::CREATED);
    // Renewed since the page was opened.
    let later = t0() + chrono::TimeDelta::days(1);
    let account = MixAccount {
        service_id: w.service,
        owner_id: "r-mia".into(),
    };
    let db = &w.app.state.db;
    let renewed = db.store_mix(w.mia.id, "on_repeat", &account, EVENING, later);
    assert!(renewed.await.unwrap());

    let res = w.keep(&w.mia, NOON).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(w.kept_tracks().await, ["[3]"]);
    // The one shown now is another one.
    assert_eq!(mix(&res.body, "onRepeat")["kept"], Value::Null);
}

#[tokio::test]
async fn asked_again_it_goes_by_what_the_member_said_since() {
    let w = world().await;
    w.with_tracks().await;
    w.turn_on(VIENNA).await;
    w.store("on_repeat", BY_SEVERAL).await;
    w.keep(&w.mia, NOON).await;
    sqlx::query("UPDATE kept_mix SET state = 'failed', trouble = 'rejected'")
        .execute(w.app.state.db.pool())
        .await
        .unwrap();
    w.say(json!({ "kind": "notThisArtist", "track": 2 })).await;
    let res = w.keep(&w.mia, NOON).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(w.kept_tracks().await, ["[3]"]);
}

#[tokio::test]
async fn only_the_members_own_editions_can_be_kept() {
    let w = world().await;
    w.with_tracks().await;
    w.turn_on(VIENNA).await;
    w.store("on_repeat", BY_SEVERAL).await;
    let path = format!("{MIXES}/onRepeat/keep");
    let req = || post(&path, json!({ "builtAt": NOON }));
    let res = req().cookie(&w.admin).send(&w.app).await;
    assert_eq!(
        (res.status, res.code()),
        (StatusCode::FORBIDDEN, "auth.forbidden")
    );
    assert_eq!(req().send(&w.app).await.status, StatusCode::UNAUTHORIZED);

    // Noah has no account, and with one there is still nothing of Mia's.
    let unavailable = (StatusCode::CONFLICT, "mixes.unavailable");
    let res = w.keep(&w.noah, NOON).await;
    assert_eq!((res.status, res.code()), unavailable);
    let db = &w.app.state.db;
    let decide =
        |member, change| db.decide_service_account(member, w.service, change, "root", t0());
    decide(w.mia.id, DecisionChange::NoAccount).await.unwrap();
    let res = w.keep(&w.mia, NOON).await;
    assert_eq!((res.status, res.code()), unavailable);
    let link = DecisionChange::Link { remote_id: "r-mia" };
    decide(w.noah.id, link).await.unwrap();
    let gone = (StatusCode::NOT_FOUND, "mixes.edition_not_found");
    let res = w.keep(&w.noah, NOON).await;
    assert_eq!((res.status, res.code()), gone);

    // Nor one that never was, or without any track.
    decide(w.noah.id, DecisionChange::NoAccount).await.unwrap();
    decide(w.mia.id, link).await.unwrap();
    let res = w.keep(&w.mia, "2026-11-01T11:00:00Z").await;
    assert_eq!((res.status, res.code()), gone);
    w.store("on_repeat", EVENING).await;
    let res = w.keep(&w.mia, NOON).await;
    assert_eq!((res.status, res.code()), gone);
    assert_eq!(w.kept_tracks().await, [""; 0]);
}
