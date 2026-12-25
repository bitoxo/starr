//! Receiving music plays: the ListenBrainz-compatible address a music
//! server sends them to, and the member's own switch for it.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use chrono::TimeDelta;
use common::services::{Env, patch, wall_clock_env};
use common::{
    PUBLIC_URL, Req, TestApp, TestResponse, get, post, setup_admin, t0, test_app, test_app_with,
};
use serde_json::{Value, json};

const PASSWORD: &str = "member password 1";
const STATUS: &str = "/api/v1/me/plays";
const SUMMARY: &str = "/api/v1/me/plays/summary?timeZone=Europe/Vienna";
const TOP: &str = "/api/v1/me/plays/top?timeZone=Europe/Vienna";
const TOKEN: &str = "/api/v1/me/plays/token";
const SPOTIFY_REQUEST: &str = "/api/v1/me/plays/spotify-request";
const VALIDATE: &str = "/listenbrainz/1/validate-token";
const SUBMIT: &str = "/listenbrainz/1/submit-listens";

fn delete(path: &str) -> Req {
    Req::new(Method::DELETE, path, None)
}

struct Member {
    id: i64,
    cookie: String,
}

struct World {
    app: TestApp,
    admin: String,
    mia: Member,
    noah: Member,
}

async fn world() -> World {
    world_on(test_app().await).await
}

async fn world_on(app: TestApp) -> World {
    let admin = setup_admin(&app).await;
    let mia = member(&app, &admin, "mia").await;
    let noah = member(&app, &admin, "noah").await;
    World {
        app,
        admin,
        mia,
        noah,
    }
}

async fn member(app: &TestApp, admin: &str, username: &str) -> Member {
    let res = post(
        "/api/v1/members",
        json!({ "username": username, "email": format!("{username}@example.org") }),
    )
    .cookie(admin)
    .send(app)
    .await;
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

impl World {
    /// Turn receiving on and return the token.
    async fn turn_on(&self, who: &Member) -> String {
        let res = post(TOKEN, json!({}))
            .cookie(&who.cookie)
            .send(&self.app)
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
        res.body["token"].as_str().unwrap().to_owned()
    }

    async fn status(&self, who: &Member) -> Value {
        let res = get(STATUS).cookie(&who.cookie).send(&self.app).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    }

    async fn plays(&self, who: &Member) -> i64 {
        self.status(who).await["plays"].as_i64().unwrap()
    }

    async fn submit(&self, token: &str, body: Value) -> TestResponse {
        as_player(post(SUBMIT, body), token).send(&self.app).await
    }

    async fn validate(&self, token: &str) -> TestResponse {
        as_player(get(VALIDATE), token).send(&self.app).await
    }
}

/// The kinds in the member's bell, newest first.
async fn bell(env: &Env, who: &Member) -> Vec<Value> {
    let res = get("/api/v1/notifications")
        .cookie(&who.cookie)
        .send(&env.app)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    res.body["items"].as_array().unwrap().clone()
}

#[tokio::test]
async fn a_week_after_asking_spotify_the_worker_asks_the_member_once() {
    // The worker reads the wall clock, the web side the manual one.
    let env = wall_clock_env().await;
    let mia = member(&env.app, &env.admin, "mia").await;
    let noah = member(&env.app, &env.admin, "noah").await;
    let prefs = async |who: &Member| {
        let req = get("/api/v1/me/notification-preferences").cookie(&who.cookie);
        req.send(&env.app).await.body["kinds"].clone()
    };
    let reminder = json!("spotify_reminder");
    assert!(!prefs(&mia).await.as_array().unwrap().contains(&reminder));
    for req in [
        patch("/api/v1/categories/music", json!({ "enabled": true })),
        Req::new(
            Method::PUT,
            &format!("/api/v1/members/{}/entitlements", mia.id),
            Some(json!({ "entitlements": [
                { "category": "music", "enabled": true, "requestMode": "approval" }] })),
        ),
    ] {
        let res = env.send(req).await;
        assert!(res.status.is_success(), "{}", res.raw);
    }
    assert!(prefs(&mia).await.as_array().unwrap().contains(&reminder));

    let ask = async |who: &Member| {
        let req = Req::new(Method::PUT, SPOTIFY_REQUEST, None).cookie(&who.cookie);
        assert_eq!(req.send(&env.app).await.status, StatusCode::NO_CONTENT);
    };
    ask(&mia).await;
    ask(&noah).await;
    env.drain().await;
    assert_eq!(bell(&env, &mia).await, [] as [Value; 0]);

    sqlx::query(
        "UPDATE spotify_request
         SET requested_at = strftime('%Y-%m-%dT%H:%M:%fZ', requested_at, '-7 days')",
    )
    .execute(env.app.state.db.pool())
    .await
    .unwrap();
    env.drain().await;
    let first = bell(&env, &mia).await;
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(first[0]["kind"], "spotify_reminder");
    assert_eq!(first[0]["title"], "Spotify");
    assert_eq!(bell(&env, &noah).await, [] as [Value; 0], "has no music");
    // Nothing is left to do, so the scheduler queues no further run.
    env.drain().await;
    assert_eq!(bell(&env, &mia).await.len(), 1);
    let (runs,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM run WHERE kind = 'listening.remind'")
            .fetch_one(env.app.state.db.pool())
            .await
            .unwrap();
    assert_eq!(runs, 1);
    let (details,): (String,) =
        sqlx::query_as("SELECT report FROM run WHERE kind = 'listening.remind'")
            .fetch_one(env.app.state.db.pool())
            .await
            .unwrap();
    assert!(!details.contains("mia"), "{details}");
}

/// A music server sends neither `Origin` nor cookies.
fn as_player(req: Req, token: &str) -> Req {
    req.origin(None)
        .header("authorization", &format!("Token {token}"))
}

fn t0_unix() -> i64 {
    t0().timestamp() - 600
}

/// A submission exactly as Navidrome builds it.
fn navidrome(listened_at: i64) -> Value {
    json!({
        "listen_type": "single",
        "payload": [{
            "listened_at": listened_at,
            "track_metadata": {
                "artist_name": "The Placeholders feat. Sample Trio",
                "track_name": "Blank Page",
                "release_name": "Lorem Ipsum",
                "additional_info": {
                    "submission_client": "navidrome",
                    "submission_client_version": "0.65.0",
                    "tracknumber": 3,
                    "artist_names": ["The Placeholders", "Sample Trio"],
                    "artist_mbids": [
                        "00000000-0000-4000-8000-000000000001",
                        "00000000-0000-4000-8000-000000000002"
                    ],
                    "recording_mbid": "00000000-0000-4000-8000-000000000003",
                    "release_mbid": "00000000-0000-4000-8000-000000000004",
                    "release_group_mbid": "00000000-0000-4000-8000-000000000005",
                    "duration_ms": 215_000
                }
            }
        }]
    })
}

/// The smallest listen a player may send.
fn bare(listened_at: i64, title: &str) -> Value {
    json!({
        "listened_at": listened_at,
        "track_metadata": { "artist_name": "Sample Trio", "track_name": title }
    })
}

fn single(listen: &Value) -> Value {
    json!({ "listen_type": "single", "payload": [listen] })
}

type SongRow = (
    String,
    String,
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

async fn songs(app: &TestApp) -> Vec<SongRow> {
    sqlx::query_as(
        "SELECT artist, title, album, track_number, duration_ms, recording_mbid,
                release_mbid, release_group_mbid, artist_mbids, artist_names
         FROM song ORDER BY id",
    )
    .fetch_all(app.state.db.pool())
    .await
    .unwrap()
}

#[tokio::test]
async fn a_member_turns_receiving_on_and_their_music_server_sends_a_play() {
    let w = world().await;
    let off = w.status(&w.mia).await;
    assert_eq!(
        off,
        json!({
            "receiving": false,
            "address": format!("{PUBLIC_URL}/listenbrainz/1/"),
            "createdAt": null,
            "lastUsedAt": null,
            "firstPlayedAt": null,
            "lastPlayedAt": null,
            "spotifyUntil": null,
            "spotifyRequestedAt": null,
            "plays": 0,
            "sources": [],
            "nothingArrives": false,
        })
    );

    let res = post(TOKEN, json!({}))
        .cookie(&w.mia.cookie)
        .send(&w.app)
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    assert_eq!(
        res.body["address"],
        format!("{PUBLIC_URL}/listenbrainz/1/").as_str()
    );
    assert_eq!(res.headers["cache-control"], "no-store");
    let token = res.body["token"].as_str().unwrap().to_owned();

    let res = w.validate(&token).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["code"], 200);
    assert_eq!(res.body["valid"], true);
    assert_eq!(res.body["user_name"], "mia");
    assert!(res.body["message"].is_string());
    assert_eq!(res.headers["cache-control"], "no-store");

    let res = w.submit(&token, navidrome(t0_unix())).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body, json!({ "status": "ok" }));

    let on = get(STATUS).cookie(&w.mia.cookie).send(&w.app).await;
    assert!(!on.raw.contains(&token), "the token is shown only once");
    assert_eq!(on.body["receiving"], true);
    assert_eq!(on.body["plays"], 1);
    assert_eq!(on.body["createdAt"], "2026-11-01T12:00:00Z");
    assert_eq!(on.body["lastUsedAt"], "2026-11-01T12:00:00Z");
    assert_eq!(on.body["firstPlayedAt"], "2026-11-01T11:50:00Z");
    assert_eq!(on.body["lastPlayedAt"], "2026-11-01T11:50:00Z");
    assert_eq!(
        on.body["sources"],
        json!([{ "source": "received", "plays": 1,
                 "firstPlayedAt": "2026-11-01T11:50:00Z",
                 "lastPlayedAt": "2026-11-01T11:50:00Z" }])
    );

    let id = |n: u8| Some(format!("00000000-0000-4000-8000-{n:012}"));
    assert_eq!(
        songs(&w.app).await,
        [(
            "The Placeholders feat. Sample Trio".to_owned(),
            "Blank Page".to_owned(),
            Some("Lorem Ipsum".to_owned()),
            Some(3),
            Some(215_000),
            id(3),
            id(4),
            id(5),
            Some(format!("[\"{}\",\"{}\"]", id(1).unwrap(), id(2).unwrap())),
            Some("[\"The Placeholders\",\"Sample Trio\"]".to_owned()),
        )]
    );
}

#[tokio::test]
async fn missing_and_unusable_details_are_left_out_not_refused() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    let mut empty = navidrome(t0_unix());
    let info = &mut empty["payload"][0]["track_metadata"]["additional_info"];
    for id in ["recording_mbid", "release_mbid", "release_group_mbid"] {
        info[id] = json!("");
    }
    info["recording_mbid"] = json!("not an id");
    info["artist_mbids"] = json!([""]);
    info["artist_names"] = json!("no list");
    info["tracknumber"] = json!(0);
    info["duration_ms"] = json!(-1);
    empty["payload"][0]["track_metadata"]["release_name"] = json!(" ");
    let mut bare_listen = single(&bare(t0_unix(), "Blank Page"));
    bare_listen["payload"][0]["track_metadata"]["release_name"] = json!(7);
    for body in [empty, bare_listen] {
        let res = w.submit(&token, body).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }
    let songs = songs(&w.app).await;
    assert_eq!(songs.len(), 2);
    for (_, title, album, track, duration, recording, release, group, ids, names) in songs {
        assert_eq!(title, "Blank Page");
        assert_eq!((album, track, duration), (None, None, None));
        assert_eq!(
            (recording, release, group, ids, names),
            (None, None, None, None, None)
        );
    }
}

#[tokio::test]
async fn a_play_sent_twice_is_stored_once() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    for _ in 0..2 {
        let res = w.submit(&token, navidrome(t0_unix())).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }
    assert_eq!(w.plays(&w.mia).await, 1);
    w.submit(&token, navidrome(t0_unix() + 300)).await;
    assert_eq!(w.plays(&w.mia).await, 2);
    assert_eq!(songs(&w.app).await.len(), 1);
}

#[tokio::test]
async fn now_playing_is_answered_and_dropped() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    let mut body = navidrome(0);
    body["listen_type"] = json!("playing_now");
    body["payload"][0]
        .as_object_mut()
        .unwrap()
        .remove("listened_at");
    let res = w.submit(&token, body).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body, json!({ "status": "ok" }));
    assert_eq!(w.plays(&w.mia).await, 0);
    assert_eq!(songs(&w.app).await.len(), 0);
}

#[tokio::test]
async fn an_import_holds_up_to_a_hundred_listens() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    let import = |n: i64| {
        let payload: Vec<Value> = (0..n)
            .map(|i| bare(t0_unix() - i * 200, &format!("Track {i}")))
            .collect();
        json!({ "listen_type": "import", "payload": payload })
    };
    let res = w.submit(&token, import(101)).await;
    assert_refused(&res, StatusCode::BAD_REQUEST);
    assert_eq!(w.plays(&w.mia).await, 0);
    let res = w.submit(&token, import(100)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(w.plays(&w.mia).await, 100);
}

/// The answer to a connection test with a token that does not work.
fn assert_invalid_token(res: &TestResponse) {
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(
        res.body,
        json!({ "code": 200, "message": "Token invalid.", "valid": false })
    );
}

/// The protocol's error shape: the status again as a number, and a text.
fn assert_refused(res: &TestResponse, status: StatusCode) {
    assert_eq!(res.status, status, "{}", res.raw);
    assert_eq!(res.body["code"], status.as_u16(), "{}", res.raw);
    assert!(res.body["error"].is_string(), "{}", res.raw);
}

#[tokio::test]
async fn malformed_submissions_are_refused_whole_without_echoing_them() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    let good = bare(t0_unix(), "Blank Page");
    let long = "Secretsong".repeat(51);
    for body in [
        json!("Secretsong"),
        json!({ "listen_type": "Secretsong", "payload": [good] }),
        json!({ "listen_type": "single", "payload": [] }),
        json!({ "listen_type": "single", "payload": [good, good] }),
        json!({ "listen_type": "single", "payload": "Secretsong" }),
        single(&bare(t0_unix(), " ")),
        single(&bare(t0_unix(), &long)),
        single(
            &json!({ "listened_at": t0_unix(), "track_metadata": { "track_name": "Secretsong" } }),
        ),
        single(&json!({ "track_metadata": { "artist_name": "Secretsong", "track_name": "x" } })),
        json!({ "listen_type": "import", "payload": [good, bare(1, "Secretsong")] }),
    ] {
        let res = w.submit(&token, body.clone()).await;
        assert_refused(&res, StatusCode::BAD_REQUEST);
        assert!(!res.raw.contains("Secretsong"), "{}", res.raw);
    }
    assert_eq!(w.plays(&w.mia).await, 0);
    assert_eq!(songs(&w.app).await.len(), 0);
}

#[tokio::test]
async fn long_names_fit_and_an_excess_of_details_does_not_lose_the_play() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    let longest = "ä".repeat(500);
    let with_artists = |n: usize| {
        let ids = vec!["00000000-0000-4000-8000-000000000001"; n];
        // A second each: in one second they would be one play.
        let at = t0_unix() - i64::try_from(n).unwrap();
        let mut listen = bare(at, &longest);
        listen["track_metadata"]["artist_name"] = json!(longest);
        listen["track_metadata"]["release_name"] = json!("ä".repeat(400 + n));
        listen["track_metadata"]["additional_info"] = json!({ "artist_mbids": ids });
        single(&listen)
    };
    for n in [100, 101] {
        let res = w.submit(&token, with_artists(n)).await;
        assert_eq!(res.status, StatusCode::OK, "{n}: {}", res.raw);
    }
    let songs = songs(&w.app).await;
    assert_eq!(songs.len(), 2);
    assert_eq!(songs[0].2.as_ref().unwrap().chars().count(), 500);
    assert!(songs[0].8.is_some());
    assert_eq!((&songs[1].2, &songs[1].8), (&None, &None));

    let mut listen = bare(t0_unix(), "Blank Page");
    listen["track_metadata"]["artist_name"] = json!("ä".repeat(501));
    let res = w.submit(&token, single(&listen)).await;
    assert_refused(&res, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn implausible_times_are_refused() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    let now = t0().timestamp();
    let y2k = 946_684_800;
    for at in [i64::MIN, -1, 0, y2k - 1, now + 3601, now * 1000, i64::MAX] {
        let res = w.submit(&token, single(&bare(at, "Blank Page"))).await;
        assert_refused(&res, StatusCode::BAD_REQUEST);
    }
    assert_eq!(w.plays(&w.mia).await, 0);
    for at in [y2k, now + 3600] {
        let res = w.submit(&token, single(&bare(at, "Blank Page"))).await;
        assert_eq!(res.status, StatusCode::OK, "{at}: {}", res.raw);
    }
}

#[tokio::test]
async fn an_oversize_body_is_refused() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    let mut body = navidrome(t0_unix());
    body["padding"] = json!("x".repeat(256 * 1024));
    // Without a valid token the body is not even read.
    let res = w.submit("made-up", body.clone()).await;
    assert_refused(&res, StatusCode::UNAUTHORIZED);
    let res = w.submit(&token, body).await;
    assert_refused(&res, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(w.plays(&w.mia).await, 0);
}

#[tokio::test]
async fn too_many_plays_are_slowed_down_per_member() {
    let w = world().await;
    let mia = w.turn_on(&w.mia).await;
    let noah = w.turn_on(&w.noah).await;
    let import: Vec<Value> = (0..100)
        .map(|i| bare(t0_unix() - i, "Blank Page"))
        .collect();
    let import = json!({ "listen_type": "import", "payload": import });
    for _ in 0..3 {
        let res = w.submit(&mia, import.clone()).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }
    w.app.clock.advance(TimeDelta::seconds(20));
    let res = w.submit(&mia, navidrome(t0_unix())).await;
    assert_refused(&res, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(res.headers["x-ratelimit-reset-in"], "40");
    assert_refused(&w.validate(&mia).await, StatusCode::TOO_MANY_REQUESTS);
    // A new token is no way around it, and others are not slowed down.
    let again = w.turn_on(&w.mia).await;
    assert_refused(&w.validate(&again).await, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(w.validate(&noah).await.body["valid"], true);

    w.app.clock.advance(TimeDelta::seconds(40));
    let res = w.submit(&again, navidrome(t0_unix())).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
}

#[tokio::test]
async fn now_playing_counts_and_an_import_over_the_rest_is_refused_whole() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    let now_playing = json!({ "listen_type": "playing_now", "payload": [] });
    for _ in 0..201 {
        let res = w.submit(&token, now_playing.clone()).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }
    let payload: Vec<Value> = (0..100)
        .map(|i| bare(t0_unix() - i, "Blank Page"))
        .collect();
    let import = json!({ "listen_type": "import", "payload": payload });
    let res = w.submit(&token, import.clone()).await;
    assert_refused(&res, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(w.plays(&w.mia).await, 0);
    w.app.clock.advance(TimeDelta::minutes(1));
    let res = w.submit(&token, import).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(w.plays(&w.mia).await, 100);
}

#[tokio::test]
async fn only_a_live_token_is_accepted() {
    let w = world().await;
    let replaced = w.turn_on(&w.mia).await;
    let revoked = w.turn_on(&w.mia).await;
    assert_eq!(w.validate(&revoked).await.body["valid"], true);
    let res = delete(TOKEN).cookie(&w.mia.cookie).send(&w.app).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);

    for token in [&replaced, &revoked, "made-up"] {
        assert_invalid_token(&w.validate(token).await);
        let res = w.submit(token, navidrome(t0_unix())).await;
        assert_refused(&res, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(w.plays(&w.mia).await, 0);
    assert_eq!(w.status(&w.mia).await["receiving"], false);
}

#[tokio::test]
async fn a_session_is_no_token_and_a_token_is_no_session() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    let session = w.mia.cookie.split_once('=').unwrap().1.to_owned();
    // Without a token the protocol answers a connection test with 400. A
    // cookie, an empty token or another scheme is none.
    for (method, path, refused) in [
        (Method::GET, VALIDATE, StatusCode::BAD_REQUEST),
        (Method::POST, SUBMIT, StatusCode::UNAUTHORIZED),
    ] {
        let req = || Req::new(method.clone(), path, Some(navidrome(t0_unix())));
        let res = req().cookie(&w.mia.cookie).send(&w.app).await;
        assert_refused(&res, refused);
        let res = as_player(req(), "").send(&w.app).await;
        assert_refused(&res, refused);
        let res = req()
            .header("authorization", &format!("Bearer {token}"))
            .send(&w.app)
            .await;
        assert_refused(&res, refused);
    }
    assert_invalid_token(&w.validate(&session).await);
    let res = w.submit(&session, navidrome(t0_unix())).await;
    assert_refused(&res, StatusCode::UNAUTHORIZED);
    for req in [
        get(STATUS),
        get("/api/v1/me"),
        delete(STATUS),
        delete(TOKEN),
    ] {
        let res = req
            .header("authorization", &format!("Token {token}"))
            .cookie(&format!("starr_session={token}"))
            .send(&w.app)
            .await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{}", res.raw);
    }
}

#[tokio::test]
async fn a_suspended_or_deleted_members_token_is_refused() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    w.submit(&token, navidrome(t0_unix())).await;
    let path = format!("/api/v1/members/{}", w.mia.id);
    common::elevate_in_place(&w.app, &w.admin).await;
    let res = post(&format!("{path}/suspend"), json!({}))
        .cookie(&w.admin)
        .send(&w.app)
        .await;
    assert!(res.status.is_success(), "{}", res.raw);
    assert_invalid_token(&w.validate(&token).await);
    let res = w.submit(&token, navidrome(t0_unix() + 300)).await;
    assert_refused(&res, StatusCode::UNAUTHORIZED);

    let res = Req::new(Method::DELETE, &path, Some(json!({ "username": "mia" })))
        .cookie(&w.admin)
        .send(&w.app)
        .await;
    assert!(res.status.is_success(), "{}", res.raw);
    assert_invalid_token(&w.validate(&token).await);
    let totals = w.app.state.db.play_totals(w.mia.id).await.unwrap();
    assert_eq!(totals.plays, 1, "nothing was added while refused");

    let due = w.app.clock.now() + TimeDelta::days(31);
    w.app.state.db.tombstone_due_members(due).await.unwrap();
    w.app.state.db.delete_tombstoned_plays().await.unwrap();
    assert_invalid_token(&w.validate(&token).await);
    let totals = w.app.state.db.play_totals(w.mia.id).await.unwrap();
    assert_eq!(totals.plays, 0);
    assert_eq!(songs(&w.app).await.len(), 0);
}

#[tokio::test]
async fn members_never_reach_each_others_plays() {
    let w = world().await;
    let mia = w.turn_on(&w.mia).await;
    let noah = w.turn_on(&w.noah).await;
    for _ in 0..2 {
        w.submit(&mia, navidrome(t0_unix())).await;
    }
    w.submit(&mia, navidrome(t0_unix() + 300)).await;
    w.submit(&noah, navidrome(t0_unix())).await;
    assert_eq!(w.plays(&w.mia).await, 2);
    assert_eq!(w.plays(&w.noah).await, 1);

    let res = delete(TOKEN).cookie(&w.noah.cookie).send(&w.app).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let res = delete(STATUS).cookie(&w.noah.cookie).send(&w.app).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    assert_eq!(w.plays(&w.noah).await, 0);
    assert_eq!(w.plays(&w.mia).await, 2);
    assert_eq!(w.validate(&mia).await.body["valid"], true);

    // Deleting leaves receiving on.
    let res = delete(STATUS).cookie(&w.mia.cookie).send(&w.app).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let status = w.status(&w.mia).await;
    assert_eq!(
        (&status["plays"], &status["receiving"]),
        (&json!(0), &json!(true))
    );
    assert_eq!(songs(&w.app).await.len(), 0);
}

#[tokio::test]
async fn a_member_is_told_when_no_play_arrives_for_long() {
    let mut w = world().await;
    let moment = TimeDelta::seconds(1);

    // Never a play: three days from turning it on, whatever else came.
    pass(&mut w, TimeDelta::days(4)).await;
    assert_eq!(silent(&w).await, false, "receiving is off");
    let token = w.turn_on(&w.mia).await;
    pass(&mut w, TimeDelta::days(3)).await;
    assert_eq!(silent(&w).await, false);
    pass(&mut w, moment).await;
    assert_eq!(silent(&w).await, true);
    w.validate(&token).await;
    import(&w, &w.mia).await;
    assert_eq!(
        silent(&w).await,
        true,
        "neither a test nor an import is one"
    );

    // The first play ends it, for two weeks.
    let now = w.app.clock.now().timestamp();
    let res = w.submit(&token, single(&bare(now, "Blank Page"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(silent(&w).await, false);
    pass(&mut w, TimeDelta::days(14)).await;
    assert_eq!(silent(&w).await, false);
    pass(&mut w, moment).await;
    w.validate(&token).await;
    import(&w, &w.mia).await;
    assert_eq!(silent(&w).await, true);

    // A new token gets its three days too.
    w.turn_on(&w.mia).await;
    assert_eq!(silent(&w).await, false);
    pass(&mut w, TimeDelta::days(3) + moment).await;
    assert_eq!(silent(&w).await, true);
    assert_eq!(w.status(&w.noah).await["nothingArrives"], false);

    let res = delete(TOKEN).cookie(&w.mia.cookie).send(&w.app).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    assert_eq!(silent(&w).await, false, "receiving is off again");
}

async fn silent(w: &World) -> Value {
    w.status(&w.mia).await["nothingArrives"].clone()
}

/// Time goes by; the members log in again, as sessions end after a while.
async fn pass(w: &mut World, time: TimeDelta) {
    w.app.clock.advance(time);
    for (who, username) in [(&mut w.mia, "mia"), (&mut w.noah, "noah")] {
        let login = json!({ "username": username, "password": PASSWORD });
        let res = post("/api/v1/auth/login", login).send(&w.app).await;
        who.cookie = res.session_cookie().unwrap();
    }
}

/// A play just now from each kind of import.
async fn import(w: &World, who: &Member) {
    sqlx::query("INSERT INTO song (artist, title) VALUES ('Sample Trio', 'Imported ' || ?)")
        .bind(w.app.clock.now().timestamp())
        .execute(w.app.state.db.pool())
        .await
        .unwrap();
    for source in [2, 3] {
        sqlx::query(
            "INSERT INTO play (member_id, played_at, song_id, source)
             VALUES (?, ?, (SELECT max(id) FROM song), ?)",
        )
        .bind(who.id)
        .bind(w.app.clock.now().timestamp() - source)
        .bind(source)
        .execute(w.app.state.db.pool())
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn a_member_waits_for_spotify_on_every_device_until_they_say_otherwise() {
    let w = world().await;
    let wait = async |who: &Member| {
        let req = Req::new(Method::PUT, SPOTIFY_REQUEST, None);
        let res = req.cookie(&who.cookie).send(&w.app).await;
        assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    };
    let since = async |who: &Member| w.status(who).await["spotifyRequestedAt"].take();
    wait(&w.mia).await;
    wait(&w.noah).await;
    assert_eq!(since(&w.mia).await, "2026-11-01T12:00:00Z");
    // Asked again, after the wrong package came.
    w.app.clock.advance(TimeDelta::days(3));
    wait(&w.mia).await;
    assert_eq!(since(&w.mia).await, "2026-11-04T12:00:00Z");
    for path in [SPOTIFY_REQUEST, SPOTIFY_REQUEST, STATUS] {
        let res = delete(path).cookie(&w.mia.cookie).send(&w.app).await;
        assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
        assert_eq!(since(&w.mia).await, Value::Null);
        wait(&w.mia).await;
    }
    assert_eq!(since(&w.noah).await, "2026-11-01T12:00:00Z");
}

#[tokio::test]
async fn the_member_view_reaches_the_linked_members_plays_and_an_admin_session_none() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    w.submit(&token, navidrome(t0_unix())).await;
    let noah = w.turn_on(&w.noah).await;
    for at in [t0_unix(), t0_unix() + 300] {
        w.submit(&noah, navidrome(at)).await;
    }

    // Linking needs the member's password: it is the admin's own profile.
    let res = Req::new(
        Method::PUT,
        "/api/v1/auth/linked-member",
        Some(json!({ "memberId": w.mia.id, "memberPassword": PASSWORD })),
    )
    .cookie(&w.admin)
    .send(&w.app)
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    for req in [
        get(STATUS),
        get("/api/v1/me/plays/export"),
        get(SUMMARY),
        get(TOP),
        post(TOKEN, json!({})),
        delete(TOKEN),
        delete(STATUS),
        Req::new(Method::PUT, SPOTIFY_REQUEST, None),
        delete(SPOTIFY_REQUEST),
    ] {
        let res = req.cookie(&w.admin).send(&w.app).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);
        assert_eq!(res.code(), "auth.forbidden");
    }
    assert_eq!(w.validate(&token).await.body["valid"], true);

    let res = post("/api/v1/auth/switch", json!({}))
        .cookie(&w.admin)
        .send(&w.app)
        .await;
    let view = Member {
        id: w.mia.id,
        cookie: res.session_cookie().unwrap(),
    };
    assert_eq!(w.plays(&view).await, 1);
    for path in [SUMMARY, TOP] {
        let res = get(path).cookie(&view.cookie).send(&w.app).await;
        assert_eq!(res.body["plays"], 1, "{}", res.raw);
    }
    let replaced = w.turn_on(&view).await;
    assert_invalid_token(&w.validate(&token).await);
    assert_eq!(w.validate(&replaced).await.body["user_name"], "mia");
    for path in [TOKEN, STATUS] {
        let res = delete(path).cookie(&view.cookie).send(&w.app).await;
        assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    }
    assert_eq!(w.plays(&w.mia).await, 0);
    assert_eq!(w.plays(&w.noah).await, 2);
    assert_eq!(w.validate(&noah).await.body["valid"], true);

    // The audit log says that an admin acted, and still nothing else.
    let entries = w.app.state.db.recent_audit(3).await.unwrap();
    let seen: Vec<_> = entries
        .iter()
        .map(|e| {
            (
                e.action.as_str(),
                e.actor_name.as_deref(),
                e.details.as_deref(),
            )
        })
        .collect();
    let via = Some(r#"{"viaAdmin":"root"}"#);
    assert_eq!(
        seen,
        [
            ("plays.deleted", Some("mia"), via),
            ("plays.receiving_off", Some("mia"), via),
            ("plays.receiving_on", Some("mia"), via),
        ]
    );
}

#[tokio::test]
async fn artist_names_and_ids_keep_their_places() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    let id = "00000000-0000-4000-8000-000000000001";
    let many = vec!["Someone"; 101];
    let most = vec!["x".repeat(20); 100];
    let long = vec!["x".repeat(1000), "y".repeat(1001)];
    for (i, (names, ids, stored_names, stored_ids)) in [
        // Navidrome sends an empty ID for an artist without one.
        (
            json!(["Sample Trio", " The Placeholders "]),
            json!(["", id]),
            Some(json!(["Sample Trio", "The Placeholders"])),
            Some(json!([null, id])),
        ),
        (
            json!(["", 7, "Sample Trio"]),
            json!([id, "nonsense", null]),
            Some(json!([null, null, "Sample Trio"])),
            Some(json!([id, null, null])),
        ),
        // A hundred names with 2000 characters are the most that is kept.
        (
            json!(most),
            json!([id]),
            Some(json!(most)),
            Some(json!([id])),
        ),
        (json!(many), json!([id]), None, Some(json!([id]))),
        (json!(long), json!([]), None, None),
        (json!(["", " "]), json!(["", ""]), None, None),
    ]
    .into_iter()
    .enumerate()
    {
        let mut listen = bare(t0_unix(), &format!("Track {i}"));
        listen["track_metadata"]["additional_info"] =
            json!({ "artist_names": names, "artist_mbids": ids });
        let res = w.submit(&token, single(&listen)).await;
        assert_eq!(res.status, StatusCode::OK, "{i}: {}", res.raw);
        let song = songs(&w.app).await.pop().unwrap();
        let json = |v: Option<String>| v.map(|v| serde_json::from_str::<Value>(&v).unwrap());
        assert_eq!(
            (json(song.9), json(song.8)),
            (stored_names, stored_ids),
            "{i}"
        );
    }
}

#[tokio::test]
async fn a_full_history_refuses_new_plays_whole() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    w.submit(&token, navidrome(t0_unix())).await;
    sqlx::query("UPDATE member SET play_count = 999999 WHERE username = 'mia'")
        .execute(w.app.state.db.pool())
        .await
        .unwrap();
    let two = json!({ "listen_type": "import", "payload": [
        bare(t0_unix(), "Track 1"), bare(t0_unix(), "Track 2")
    ]});
    assert_refused(&w.submit(&token, two).await, StatusCode::BAD_REQUEST);
    assert_eq!(w.plays(&w.mia).await, 1);
    assert_eq!(songs(&w.app).await.len(), 1);
    let last = w.submit(&token, single(&bare(t0_unix(), "Track 1"))).await;
    assert_eq!(last.status, StatusCode::OK, "{}", last.raw);
    let over = w.submit(&token, single(&bare(t0_unix(), "Track 2"))).await;
    assert_refused(&over, StatusCode::BAD_REQUEST);
    // What is stored already may be sent again, and deleting makes room.
    let res = w.submit(&token, navidrome(t0_unix())).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    delete(STATUS).cookie(&w.mia.cookie).send(&w.app).await;
    let res = w.submit(&token, navidrome(t0_unix())).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(w.plays(&w.mia).await, 1);
}

#[tokio::test]
async fn changes_are_audited_without_content() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    w.submit(&token, navidrome(t0_unix())).await;
    for _ in 0..2 {
        // The second time there is nothing to turn off or delete.
        for path in [TOKEN, STATUS] {
            let res = delete(path).cookie(&w.mia.cookie).send(&w.app).await;
            assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
        }
    }
    let entries: Vec<_> = w
        .app
        .state
        .db
        .recent_audit(50)
        .await
        .unwrap()
        .into_iter()
        .rev()
        .filter(|e| e.action.starts_with("plays."))
        .collect();
    let actions: Vec<_> = entries.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(
        actions,
        ["plays.receiving_on", "plays.receiving_off", "plays.deleted"]
    );
    for entry in entries {
        assert_eq!(entry.actor_name.as_deref(), Some("mia"));
        assert_eq!((entry.target, entry.details), (None, None));
    }
}

#[tokio::test]
async fn wrong_paths_below_the_address_never_answer_with_the_web_ui() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    for path in [
        "/listenbrainz",
        "/listenbrainz/",
        "/listenbrainz/1",
        "/listenbrainz/1/",
        "/listenbrainz/validate-token",
        "/listenbrainz/1/validate-token/",
        "/listenbrainz/1/user/mia/listens",
        "/listenbrainz/1/1/submit-listens",
    ] {
        for method in [Method::GET, Method::POST] {
            let req = Req::new(method, path, None);
            let res = as_player(req, &token).send(&w.app).await;
            assert_refused(&res, StatusCode::NOT_FOUND);
        }
    }
    let res = as_player(get(SUBMIT), &token).send(&w.app).await;
    assert_refused(&res, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn without_a_public_url_the_address_is_only_a_path() {
    let app = test_app_with(None).await;
    // Setup needs a public URL; the member is made in the database.
    sqlx::query(
        "INSERT INTO member (id, username, display_name, created_at)
         VALUES (1, 'mia', 'Mia', '2026-11-01T12:00:00.000Z')",
    )
    .execute(app.state.db.pool())
    .await
    .unwrap();
    app.state
        .db
        .create_session(
            &starr_db::auth::NewSession {
                token_hash: &starr_server::auth::crypto::hash_token("s"),
                subject_kind: starr_core::auth::SubjectKind::Member,
                subject_id: 1,
                expires_at: t0() + TimeDelta::days(1),
                ip: "203.0.113.1",
                user_agent: None,
            },
            t0(),
        )
        .await
        .unwrap();
    let res = get(STATUS).cookie("starr_session=s").send(&app).await;
    assert_eq!(res.body["address"], "/listenbrainz/1/", "{}", res.raw);
}

#[tokio::test]
async fn a_member_sees_what_their_own_plays_add_up_to() {
    // The first of the artists `navidrome` names, with the ID paired to it.
    const ARTIST_MBID: &str = "00000000-0000-4000-8000-000000000001";
    let w = world().await;
    let ask = async |who: &Member, path: &str| {
        let res = get(path).cookie(&who.cookie).send(&w.app).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    };
    assert_eq!(
        ask(&w.mia, SUMMARY).await,
        json!({ "plays": 0, "msHeard": 0, "songs": 0, "artists": 0, "firstPlay": null, "years": [],
            "artistYears": [], "forgotten": [], "onThisDay": [], "missingAlbums": [] })
    );
    let nothing = json!({ "plays": 0, "msHeard": 0, "songs": [], "albums": [], "artists": [],
        "week": vec![vec![0; 24]; 7] });
    assert_eq!(ask(&w.mia, TOP).await, nothing);

    // 2020-12-31 23:30 UTC, a Thursday: already 2021 in Vienna, Friday 00:30.
    let token = w.turn_on(&w.mia).await;
    let noah = w.turn_on(&w.noah).await;
    w.submit(&token, navidrome(1_609_457_400)).await;
    for at in [1_609_457_400, 1_609_457_700] {
        w.submit(&noah, navidrome(at)).await;
    }
    assert_eq!(
        ask(&w.mia, SUMMARY).await,
        json!({
            "plays": 1, "msHeard": 215_000, "songs": 1, "artists": 1,
            "firstPlay": { "playedAt": "2020-12-31T23:30:00Z", "title": "Blank Page",
                "artist": "The Placeholders feat. Sample Trio" },
            "years": [{ "year": 2021, "plays": 1, "msHeard": 215_000 }],
            "artistYears": [{ "name": "The Placeholders", "mbid": ARTIST_MBID,
                "msHeard": [215_000] }],
            "forgotten": [], "onThisDay": [], "missingAlbums": [],
        })
    );
    let top = ask(&w.mia, &format!("{TOP}&year=2021")).await;
    assert_eq!(top["plays"], 1);
    assert_eq!(top["week"][4][0], 215_000);
    assert_eq!(
        top["songs"],
        json!([{ "title": "Blank Page", "artist": "The Placeholders",
            "artistMbid": ARTIST_MBID, "plays": 1 }])
    );
    assert_eq!(
        top["albums"],
        json!([{ "title": "Lorem Ipsum", "artist": "The Placeholders",
            "artistMbid": ARTIST_MBID, "plays": 1 }])
    );
    assert_eq!(
        top["artists"],
        json!([{ "name": "The Placeholders", "mbid": ARTIST_MBID, "plays": 1 }])
    );
    assert_eq!(ask(&w.mia, &format!("{TOP}&year=2020")).await, nothing);
    assert_eq!(ask(&w.noah, SUMMARY).await["plays"], 2);

    delete(STATUS).cookie(&w.mia.cookie).send(&w.app).await;
    assert_eq!(ask(&w.mia, TOP).await, nothing);
}

#[tokio::test]
async fn a_member_sees_what_they_forgot_and_what_played_on_this_day() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    let noah = w.turn_on(&w.noah).await;
    // Noon on November 1, 2020, then every five minutes; it is 2026 now.
    let noon = 1_604_232_000;
    for n in 0..20 {
        w.submit(&token, navidrome(noon + n * 300)).await;
    }
    let ask = async |who: &Member| {
        let res = get(SUMMARY).cookie(&who.cookie).send(&w.app).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    };
    let told = ask(&w.mia).await;
    assert_eq!(
        told["onThisDay"],
        json!([{ "year": 2020, "plays": 20, "msHeard": 20 * 215_000,
            "firstPlayedAt": "2020-11-01T12:00:00Z", "lastPlayedAt": "2020-11-01T13:35:00Z",
            "top": { "title": "Blank Page", "artist": "The Placeholders",
                "artistMbid": "00000000-0000-4000-8000-000000000001", "plays": 20 } }])
    );
    // Nothing since: nobody knows what was played meanwhile.
    assert_eq!(told["forgotten"], json!([]));

    for n in 0..20 {
        let mut other = navidrome(t0_unix() - 3_600 - n * 300);
        other["payload"][0]["track_metadata"]["track_name"] = json!(format!("Another Page {n}"));
        w.submit(&token, other).await;
    }
    assert_eq!(
        ask(&w.mia).await["forgotten"],
        json!([{ "title": "Blank Page", "artist": "The Placeholders", "plays": 20,
            "artistMbid": "00000000-0000-4000-8000-000000000001", "lastPlayedAt": "2020-11-01T13:35:00Z" }])
    );
    w.submit(&noah, navidrome(noon)).await;
    let noahs = ask(&w.noah).await;
    assert_eq!(noahs["onThisDay"][0]["plays"], 1);
    assert_eq!(noahs["forgotten"], json!([]));
}

#[tokio::test]
async fn a_member_with_music_sees_which_albums_they_played_often_are_missing() {
    let w = world().await;
    let token = w.turn_on(&w.mia).await;
    let noah = w.turn_on(&w.noah).await;
    // Noon on November 1, 2020, then four plays a day.
    let noon = 1_604_232_000;
    for n in 0..24 {
        let at = noon + n / 4 * 86_400 + n % 4 * 300;
        w.submit(&token, navidrome(at)).await;
    }
    w.submit(&noah, navidrome(noon)).await;
    let ask = async |who: &Member| {
        let res = get(SUMMARY).cookie(&who.cookie).send(&w.app).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body["missingAlbums"].clone()
    };
    // Music is switched on and theirs, but no server lists its tracks.
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "UPDATE category SET enabled = 1 WHERE name = 'music';
         DELETE FROM entitlement WHERE category = 'music';
         INSERT INTO entitlement (member_id, category, enabled, updated_at)
         VALUES ({}, 'music', 1, '2026'), ({}, 'music', 1, '2026')",
        w.mia.id, w.noah.id
    )))
    .execute(w.app.state.db.pool())
    .await
    .unwrap();
    assert_eq!(ask(&w.mia).await, json!([]));
    sqlx::raw_sql(
        "INSERT INTO service_instance (id, adapter_type, name, base_url, credential_sealed,
             credential_recipient, created_at, updated_at)
         VALUES (1, 'navidrome', 'nd', 'http://nd:4533', x'00', 'x',
             '2026-11-01T00:00:00.000Z', '2026-11-01T00:00:00.000Z');
         INSERT INTO service_role (category, kind, service_instance_id, created_at, updated_at)
         VALUES ('music', 'consume', 1, '2026-11-01T00:00:00.000Z', '2026-11-01T00:00:00.000Z');
         INSERT INTO track_listing (service_instance_id, listed_at, matched_rules)
         VALUES (1, '2026-11-01T00:00:00.000Z', 1);
         INSERT INTO song_track (service_instance_id, song_id) SELECT 1, id FROM song;",
    )
    .execute(w.app.state.db.pool())
    .await
    .unwrap();
    assert_eq!(
        ask(&w.mia).await,
        json!([{ "title": "Lorem Ipsum", "artist": "The Placeholders", "song": "Blank Page",
            "songs": 1, "plays": 24, "days": 6, "lastPlayedAt": "2020-11-06T12:15:00Z" }])
    );
    // One play is no habit, and what mia plays is nobody else's business.
    assert_eq!(ask(&w.noah).await, json!([]));

    // Without music, what the library has or lacks is not theirs to see.
    sqlx::query("UPDATE entitlement SET enabled = 0 WHERE member_id = ? AND category = 'music'")
        .bind(w.mia.id)
        .execute(w.app.state.db.pool())
        .await
        .unwrap();
    assert_eq!(ask(&w.mia).await, json!([]));
}

#[tokio::test]
async fn an_unknown_time_zone_is_refused_and_nobody_else_gets_in() {
    let w = world().await;
    for path in ["summary", "top"] {
        for zone in [
            "",
            "Europe/Nowhere",
            "%2B02:00",
            "..%2F..%2Fetc%2Flocaltime",
            "%00",
        ] {
            let res = get(&format!("/api/v1/me/plays/{path}?timeZone={zone}"))
                .cookie(&w.mia.cookie)
                .send(&w.app)
                .await;
            assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{zone}");
            assert_eq!(res.code(), "validation.time_zone");
        }
        let url = format!("/api/v1/me/plays/{path}?timeZone=UTC");
        let res = get(&url).send(&w.app).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    }
}
