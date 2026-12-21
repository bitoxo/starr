//! Exporting a member's plays: what the file holds, who gets one, and that
//! an export that breaks off never looks complete.
#![allow(clippy::unwrap_used)]

mod common;

use std::net::SocketAddr;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tower::ServiceExt;

use common::{PEER, Req, TestApp, get, post, setup_admin, t0, test_app};

const EXPORT: &str = "/api/v1/me/plays/export";

struct Member {
    id: i64,
    cookie: String,
}

async fn member(app: &TestApp, admin: &str, username: &str) -> Member {
    let res = post(
        "/api/v1/members",
        json!({ "username": username, "email": format!("{username}@example.org") }),
    )
    .cookie(admin)
    .send(app)
    .await;
    let id = res.body["member"]["id"].as_i64().unwrap();
    let link = res.body["setPasswordLink"]["url"].as_str().unwrap();
    let path = format!(
        "/api/v1/password-tokens/{}",
        link.rsplit('/').next().unwrap()
    );
    let res = post(&path, json!({ "password": "member password 1" }))
        .send(app)
        .await;
    Member {
        id,
        cookie: res.session_cookie().unwrap(),
    }
}

async fn world() -> (TestApp, Member, Member) {
    let app = test_app().await;
    let admin = setup_admin(&app).await;
    let mia = member(&app, &admin, "mia").await;
    let noah = member(&app, &admin, "noah").await;
    (app, mia, noah)
}

async fn sql(app: &TestApp, sql: String) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(app.state.db.pool())
        .await
        .unwrap();
}

/// `count` plays of one song each, a minute apart.
async fn history(app: &TestApp, member: &Member, count: i64) {
    sql(
        app,
        format!(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {count})
             INSERT INTO song (id, artist, title) SELECT i, 'Sample Trio', 'Track ' || i FROM n;
             INSERT INTO play (member_id, played_at, song_id, source)
             SELECT {}, 1700000000 + 60 * id, id, 1 FROM song;",
            member.id
        ),
    )
    .await;
}

/// The response to an export with its body still to be read.
async fn start(app: &TestApp, member: &Member) -> axum::response::Response {
    let mut req = Request::get(EXPORT)
        .header(header::COOKIE, &member.cookie)
        .body(Body::empty())
        .unwrap();
    let peer: SocketAddr = PEER.parse().unwrap();
    req.extensions_mut().insert(ConnectInfo(peer));
    app.router.clone().oneshot(req).await.unwrap()
}

#[tokio::test]
async fn the_file_holds_everything_stored_about_each_play() {
    let (app, mia, noah) = world().await;
    sql(
        &app,
        format!(
            r#"INSERT INTO song (id, artist, title, album, track_number, duration_ms, recording_mbid,
                 release_mbid, release_group_mbid, artist_names, artist_mbids)
             VALUES (41, 'The Placeholders feat. Sample Trio', 'Blank "Page" \ ünïcödé 音楽 🎧',
                 'Lorem' || char(10) || 'Ipsum', 3, 215000,
                 '00000000-0000-4000-8000-000000000003', '00000000-0000-4000-8000-000000000004',
                 '00000000-0000-4000-8000-000000000005', '["The Placeholders",null]',
                 '[null,"00000000-0000-4000-8000-000000000002"]'),
                (42, 'Sample Trio', '</script>', NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL);
             INSERT INTO play (member_id, played_at, song_id, ms_heard, skipped, source)
             VALUES ({mia}, 1700000300, 42, NULL, NULL, 3), ({mia}, 1700000000, 41, 61000, 0, 2),
                ({mia}, 1700000100, 42, 0, 1, 2), ({mia}, 1700000200, 41, NULL, NULL, 1),
                ({mia}, 1700000400, 42, NULL, NULL, 99), ({noah}, 1700000000, 42, NULL, NULL, 1);"#,
            mia = mia.id,
            noah = noah.id
        ),
    )
    .await;
    let res = get(EXPORT).cookie(&mia.cookie).send(&app).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let header = |name| res.headers.get(name).unwrap().to_str().unwrap();
    assert_eq!(header(header::CONTENT_TYPE), "application/json");
    assert_eq!(header(header::CACHE_CONTROL), "no-store");
    assert_eq!(
        header(header::CONTENT_DISPOSITION),
        format!(
            "attachment; filename=\"starr-plays-{}.json\"",
            t0().format("%Y-%m-%d")
        )
    );

    let long = |at: i64, more: Value| {
        let mut info = json!({
            "tracknumber": 3,
            "duration_ms": 215_000,
            "artist_names": ["The Placeholders", null],
            "artist_mbids": [null, "00000000-0000-4000-8000-000000000002"],
            "recording_mbid": "00000000-0000-4000-8000-000000000003",
            "release_mbid": "00000000-0000-4000-8000-000000000004",
            "release_group_mbid": "00000000-0000-4000-8000-000000000005",
        });
        info.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        json!({ "listened_at": at, "track_metadata": {
            "artist_name": "The Placeholders feat. Sample Trio",
            "track_name": "Blank \"Page\" \\ ünïcödé 音楽 🎧",
            "release_name": "Lorem\nIpsum",
            "additional_info": info,
        }})
    };
    let short = |at: i64, info: Value| {
        json!({ "listened_at": at, "track_metadata": {
            "artist_name": "Sample Trio", "track_name": "</script>", "additional_info": info,
        }})
    };
    assert_eq!(
        res.body,
        json!({ "listen_type": "import", "payload": [
            long(1_700_000_000, json!({ "duration_played_ms": 61_000, "skipped": false,
                "music_service": "spotify.com", "starr_source": "spotify" })),
            short(1_700_000_100, json!({ "duration_played_ms": 0, "skipped": true,
                "music_service": "spotify.com", "starr_source": "spotify" })),
            long(1_700_000_200, json!({ "starr_source": "received" })),
            short(1_700_000_300, json!({ "starr_source": "music_server" })),
            short(1_700_000_400, json!({ "starr_source": "unknown" })),
        ]})
    );
}

#[tokio::test]
async fn an_empty_history_is_a_valid_file_without_plays() {
    let (app, mia, _) = world().await;
    let res = get(EXPORT).cookie(&mia.cookie).send(&app).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body, json!({ "listen_type": "import", "payload": [] }));
}

#[tokio::test]
async fn each_member_gets_their_own_plays_and_nobody_else_any() {
    let (app, mia, noah) = world().await;
    history(&app, &mia, 2_500).await;
    let res = get(EXPORT).cookie(&mia.cookie).send(&app).await;
    let plays = res.body["payload"].as_array().unwrap();
    assert_eq!(plays.len(), 2_500);
    for (i, play) in (1..).zip(plays) {
        assert_eq!(play["track_metadata"]["track_name"], format!("Track {i}"));
    }
    let res = get(EXPORT).cookie(&noah.cookie).send(&app).await;
    assert_eq!(res.body["payload"], json!([]));
    let res = get(EXPORT).send(&app).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    // Admins in `the_member_view_reaches_the_linked_members_plays_…`.
}

#[tokio::test]
async fn a_member_has_one_export_at_a_time() {
    let (app, mia, noah) = world().await;
    history(&app, &mia, 6_000).await;
    let mut first = start(&app, &mia).await;
    assert_eq!(first.status(), StatusCode::OK);
    let mut file = first
        .body_mut()
        .frame()
        .await
        .unwrap()
        .unwrap()
        .into_data()
        .unwrap()
        .to_vec();
    let res = get(EXPORT).cookie(&mia.cookie).send(&app).await;
    assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS, "{}", res.raw);
    assert_eq!(res.code(), "plays.export_running");
    assert_eq!(res.headers[header::RETRY_AFTER], "60");
    // Somebody else's goes on meanwhile.
    let res = get(EXPORT).cookie(&noah.cookie).send(&app).await;
    assert_eq!(res.status, StatusCode::OK);

    // Once the file is complete, the next one can start.
    file.extend(first.into_body().collect().await.unwrap().to_bytes());
    let file: Value = serde_json::from_slice(&file).unwrap();
    assert_eq!(file["payload"].as_array().unwrap().len(), 6_000);
    let second = start(&app, &mia).await;
    assert_eq!(second.status(), StatusCode::OK);
    // So it can once the client gave up on the one before.
    drop(second);
    let res = get(EXPORT).cookie(&mia.cookie).send(&app).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body["payload"].as_array().unwrap().len(), 6_000);
}

#[tokio::test]
async fn an_export_while_plays_come_in_is_complete() {
    let (app, mia, _) = world().await;
    history(&app, &mia, 6_000).await;
    let mut body = start(&app, &mia).await.into_body();
    let mut file = body
        .frame()
        .await
        .unwrap()
        .unwrap()
        .into_data()
        .unwrap()
        .to_vec();
    // One before the plays sent already, one after all.
    sql(
        &app,
        format!(
            "INSERT INTO play (member_id, played_at, song_id, source)
             VALUES ({0}, 1600000000, 1, 2), ({0}, 1800000000, 1, 2)",
            mia.id
        ),
    )
    .await;
    file.extend(body.collect().await.unwrap().to_bytes());
    let file: Value = serde_json::from_slice(&file).unwrap();
    assert_eq!(file["payload"].as_array().unwrap().len(), 6_001);
}

#[tokio::test]
async fn an_export_overtaken_by_deleting_the_history_breaks_off() {
    let (app, mia, _) = world().await;
    history(&app, &mia, 6_000).await;
    let mut body = start(&app, &mia).await.into_body();
    body.frame().await.unwrap().unwrap();
    let res = Req::new(axum::http::Method::DELETE, "/api/v1/me/plays", None)
        .cookie(&mia.cookie)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    // As many new ones do not hide that the old ones are missing.
    sql(
        &app,
        format!(
            "WITH RECURSIVE n(i) AS (SELECT 10001 UNION ALL SELECT i + 1 FROM n WHERE i < 17000)
             INSERT INTO song (id, artist, title) SELECT i, 'Sample Trio', 'Later ' || i FROM n;
             INSERT INTO play (member_id, played_at, song_id, source)
             SELECT {}, 1700000000 + 60 * id, id, 1 FROM song WHERE id > 10000;",
            mia.id
        ),
    )
    .await;
    assert!(body.collect().await.is_err());
    // The export that broke off is over.
    let res = get(EXPORT).cookie(&mia.cookie).send(&app).await;
    assert_eq!(res.status, StatusCode::OK);
}

/// Everything a client gets over a real connection before it is closed.
async fn download(app: &TestApp, member: &Member, accept_encoding: &str) -> Vec<u8> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(starr_server::serve(
        listener,
        app.state.clone(),
        std::future::pending(),
    ));
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let request = format!(
        "GET {EXPORT} HTTP/1.1\r\nHost: {addr}\r\nCookie: {}\r\n\
         Accept-Encoding: {accept_encoding}\r\nConnection: close\r\n\r\n",
        member.cookie
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = Vec::new();
    // A connection that is broken off may also be reset.
    let _ = stream.read_to_end(&mut response).await;
    server.abort();
    response
}

#[tokio::test]
async fn an_error_half_way_is_a_failed_download() {
    // Ends a response whose length was not known in advance.
    const LAST_CHUNK: &[u8] = b"\r\n0\r\n\r\n";
    let (app, mia, _) = world().await;
    history(&app, &mia, 6_000).await;
    for encoding in ["identity", "gzip"] {
        let whole = download(&app, &mia, encoding).await;
        assert!(whole.starts_with(b"HTTP/1.1 200"));
        assert!(whole.ends_with(LAST_CHUNK), "{encoding}");
    }
    sql(
        &app,
        "UPDATE song SET artist_names = '[1]' WHERE id = 4500".to_owned(),
    )
    .await;
    for encoding in ["identity", "gzip"] {
        let broken = download(&app, &mia, encoding).await;
        assert!(broken.starts_with(b"HTTP/1.1 200"), "it began well");
        assert!(!broken.ends_with(LAST_CHUNK), "{encoding}");
        if encoding == "identity" {
            let text = String::from_utf8_lossy(&broken);
            assert!(
                text.contains("\"Track 1\"") && !text.contains("]}"),
                "{text}"
            );
        }
    }
}
