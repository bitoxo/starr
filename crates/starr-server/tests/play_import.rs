//! Importing past plays from Spotify's extended streaming history: upload,
//! summary, confirmation, result, and who may do it.
#![allow(clippy::unwrap_used)]

mod common;

use std::path::PathBuf;

use axum::body::{Body, Bytes};
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use chrono::TimeDelta;
use common::{PEER, PUBLIC_URL, Req, TestApp, get, post, setup_admin, test_app};
use http_body_util::{BodyExt, channel::Channel};
use serde_json::{Value, json};
use starr_core::jobs::JobKind;
use starr_worker::play_uploads::PlayUploads;
use starr_worker::secrets::CredentialKey;
use starr_worker::{JobContext, JobHandler, SystemJobs};
use tower::ServiceExt;

const PLAYS: &str = "/api/v1/me/plays";
const IMPORT: &str = "/api/v1/me/plays/import";
const CONFIRM: &str = "/api/v1/me/plays/import/confirm";

struct World {
    app: TestApp,
    admin: String,
    mia: String,
    noah: String,
    dir: PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn member(app: &TestApp, admin: &str, username: &str) -> String {
    let res = post(
        "/api/v1/members",
        json!({ "username": username, "email": format!("{username}@example.org") }),
    )
    .cookie(admin)
    .send(app)
    .await;
    let link = res.body["setPasswordLink"]["url"].as_str().unwrap();
    let res = post(
        &format!(
            "/api/v1/password-tokens/{}",
            link.rsplit('/').next().unwrap()
        ),
        json!({ "password": "member password 1" }),
    )
    .send(app)
    .await;
    res.session_cookie().unwrap()
}

async fn world(name: &str) -> World {
    let dir = std::env::temp_dir().join(format!("starr-import-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = test_app().await;
    app.state = app
        .state
        .with_play_uploads(PlayUploads::new(dir.join("imports")));
    app.router = starr_server::app(app.state.clone());
    let admin = setup_admin(&app).await;
    let mia = member(&app, &admin, "mia").await;
    let noah = member(&app, &admin, "noah").await;
    World {
        app,
        admin,
        mia,
        noah,
        dir,
    }
}

/// A history with one play per given minute of an invented day.
fn history(minutes: &[u32]) -> Vec<u8> {
    let entries: Vec<Value> = minutes
        .iter()
        .map(|minute| {
            json!({
                "ts": format!("2020-05-01T10:{minute:02}:00Z"),
                "ms_played": 60_000,
                "ip_addr": "192.0.2.1",
                "conn_country": "ZZ",
                "master_metadata_track_name": format!("Track {minute}"),
                "master_metadata_album_artist_name": "The Placeholders",
                "master_metadata_album_album_name": "Lorem Ipsum",
                "spotify_track_uri": "spotify:track:0",
                "incognito_mode": false
            })
        })
        .collect();
    json!(entries).to_string().into_bytes()
}

impl World {
    async fn upload_from(
        &self,
        cookie: Option<&str>,
        origin: &str,
        content: impl Into<Body>,
    ) -> (StatusCode, Value) {
        let mut req = Request::post(IMPORT).header(header::ORIGIN, origin);
        if let Some(cookie) = cookie {
            req = req.header(header::COOKIE, cookie);
        }
        let mut req = req.body(content.into()).unwrap();
        req.extensions_mut()
            .insert(ConnectInfo::<std::net::SocketAddr>(PEER.parse().unwrap()));
        let res = self.app.router.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let body = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap())
    }

    async fn upload(&self, cookie: &str, content: Vec<u8>) -> (StatusCode, Value) {
        self.upload_from(Some(cookie), PUBLIC_URL, content).await
    }

    /// Upload a good file and return the import's id.
    async fn uploaded(&self, cookie: &str, minutes: &[u32]) -> i64 {
        let (status, body) = self.upload(cookie, history(minutes)).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["id"].as_i64().unwrap()
    }

    async fn confirm(&self, cookie: &str, id: i64) -> (StatusCode, Value) {
        let res = post(CONFIRM, json!({ "id": id }))
            .cookie(cookie)
            .send(&self.app)
            .await;
        (res.status, res.body)
    }

    async fn delete(&self, cookie: &str, path: &str) -> (StatusCode, String) {
        let res = Req::new(Method::DELETE, path, None)
            .cookie(cookie)
            .send(&self.app)
            .await;
        (res.status, res.code().to_owned())
    }

    async fn import(&self, cookie: &str) -> Value {
        let mut res = get(IMPORT).cookie(cookie).send(&self.app).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body["import"].take()
    }

    async fn plays(&self, cookie: &str) -> Value {
        get(PLAYS).cookie(cookie).send(&self.app).await.body
    }

    /// Run the queued job, as the worker would.
    async fn work(&self) {
        let db = &self.app.state.db;
        let kind = JobKind::ListeningImport;
        assert!(db.job_queued(&kind.unique_key()).await.unwrap());
        SystemJobs::new(CredentialKey::load(&self.dir.join("secret.key")).unwrap())
            .with_play_uploads(PlayUploads::new(self.dir.join("imports")))
            .run(
                kind,
                JobContext {
                    db: db.clone(),
                    payload: json!({}),
                    cancel: tokio_util::sync::CancellationToken::new(),
                },
            )
            .await
            .unwrap();
    }

    fn files(&self) -> usize {
        std::fs::read_dir(self.dir.join("imports")).map_or(0, Iterator::count)
    }
}

#[tokio::test]
async fn a_member_uploads_sees_what_is_in_it_confirms_and_reads_the_result() {
    let w = world("flow").await;
    assert_eq!(w.import(&w.mia).await, Value::Null);
    let (status, checked) = w.upload(&w.mia, history(&[3, 1, 2])).await;
    assert_eq!(status, StatusCode::CREATED, "{checked}");
    let id = checked["id"].as_i64().unwrap();
    assert_eq!(
        checked,
        json!({
            "id": id,
            "state": "checked",
            "source": "spotify", "service": null, "failure": null, "uploadedAt": "2026-11-01T12:00:00Z",
            "finishedAt": null,
            "plays": 3,
            "shortPlays": 0,
            "firstPlayedAt": "2020-05-01T10:00:00Z",
            "lastPlayedAt": "2020-05-01T10:02:00Z",
            "leftOut": { "privateSession": 0, "notMusic": 0, "incomplete": 0, "notHeard": 0 },
            "processed": 0,
            "result": null
        })
    );
    // Nothing is imported yet; any device sees that it waits.
    assert_eq!(w.import(&w.mia).await, checked);
    assert_eq!(w.plays(&w.mia).await["plays"], 0);

    let (status, waiting) = w.confirm(&w.mia, id).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{waiting}");
    assert_eq!(waiting["state"], "waiting");
    // A second click is the same confirmation.
    let (status, again) = w.confirm(&w.mia, id).await;
    assert_eq!((status, again), (StatusCode::ACCEPTED, waiting));
    let (status, body) = w.upload(&w.mia, history(&[9])).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "plays.import_under_way");

    w.work().await;
    let done = w.import(&w.mia).await;
    assert_eq!(done["state"], "done");
    assert_eq!(done["processed"], 3);
    assert_eq!(
        done["result"],
        json!({ "added": 3, "alreadyThere": 0, "notStored": 0, "unreadable": 0 })
    );
    let plays = w.plays(&w.mia).await;
    assert_eq!(plays["plays"], 3);
    assert_eq!(plays["spotifyUntil"], "2020-05-01T10:02:00Z");
    assert_eq!(w.files(), 0);

    // The same file and one more play: only that one is new.
    let id = w.uploaded(&w.mia, &[1, 2, 3, 4]).await;
    w.confirm(&w.mia, id).await;
    w.work().await;
    assert_eq!(
        w.import(&w.mia).await["result"],
        json!({ "added": 1, "alreadyThere": 3, "notStored": 0, "unreadable": 0 })
    );
    // The result can be put away; the plays stay.
    for _ in 0..2 {
        assert_eq!(w.delete(&w.mia, IMPORT).await.0, StatusCode::NO_CONTENT);
    }
    assert_eq!(w.import(&w.mia).await, Value::Null);
    assert_eq!(w.plays(&w.mia).await["plays"], 4);

    let audit = w.app.state.db.recent_audit(50).await.unwrap();
    let confirmed: Vec<_> = audit
        .iter()
        .filter(|e| e.action.starts_with("plays."))
        .collect();
    assert_eq!(confirmed.len(), 2);
    for entry in confirmed {
        assert_eq!(entry.action, "plays.import_confirmed");
        assert_eq!(entry.actor_name.as_deref(), Some("mia"));
        assert_eq!((&entry.target, &entry.details), (&None, &None));
    }
}

#[tokio::test]
async fn a_refused_file_has_a_code_of_its_own_and_changes_nothing() {
    let w = world("refused").await;
    let waiting = w.uploaded(&w.mia, &[1]).await;
    let account = json!([{ "endTime": "2026-01-01 10:00", "artistName": "The Placeholders",
                           "trackName": "Blank Page", "msPlayed": 200_000 }]);
    let private = json!([{ "ts": "2020-05-01T10:00:00Z", "ms_played": 5, "incognito_mode": true }]);
    for (content, code) in [
        (account.to_string(), "plays.import_wrong_package"),
        ("%PDF-1.7".to_owned(), "plays.import_unreadable"),
        (String::new(), "plays.import_unreadable"),
        ("PK\x03\x04".to_owned(), "plays.import_unreadable"),
        (private.to_string(), "plays.import_empty"),
    ] {
        let (status, body) = w.upload(&w.mia, content.into_bytes()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body, json!({ "code": code }));
    }
    assert_eq!(w.import(&w.mia).await["id"], waiting);
    assert_eq!(w.files(), 1);
}

#[tokio::test]
async fn a_new_upload_replaces_one_that_waits_and_it_can_be_discarded() {
    let w = world("replace").await;
    let first = w.uploaded(&w.mia, &[1]).await;
    let second = w.uploaded(&w.mia, &[1, 2]).await;
    assert_eq!(w.files(), 1);
    // What another device still shows can no longer be confirmed.
    let (status, body) = w.confirm(&w.mia, first).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "plays.import_not_found");
    assert_eq!(w.import(&w.mia).await["id"], second);
    assert_eq!(w.delete(&w.mia, IMPORT).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.files(), 0);
    assert_eq!(w.confirm(&w.mia, second).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn confirming_the_file_ends_the_wait_for_spotify() {
    let w = world("wait").await;
    let wait = Req::new(Method::PUT, "/api/v1/me/plays/spotify-request", None);
    let res = wait.cookie(&w.mia).send(&w.app).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let id = w.uploaded(&w.mia, &[1]).await;
    let since = w.plays(&w.mia).await["spotifyRequestedAt"].take();
    assert_eq!(since, "2026-11-01T12:00:00Z");
    w.confirm(&w.mia, id).await;
    let since = w.plays(&w.mia).await["spotifyRequestedAt"].take();
    assert_eq!(since, Value::Null);
}

#[tokio::test]
async fn a_member_ends_an_import_under_way_and_keeps_their_plays() {
    let w = world("end").await;
    let id = w.uploaded(&w.mia, &[1]).await;
    w.confirm(&w.mia, id).await;
    w.work().await;
    let id = w.uploaded(&w.mia, &[1, 2, 3]).await;
    w.confirm(&w.mia, id).await;
    assert_eq!(w.delete(&w.noah, IMPORT).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.import(&w.mia).await["state"], "waiting");
    for _ in 0..2 {
        assert_eq!(w.delete(&w.mia, IMPORT).await.0, StatusCode::NO_CONTENT);
    }
    assert_eq!(w.import(&w.mia).await, Value::Null);
    assert_eq!(w.files(), 0);
    w.work().await;
    assert_eq!(w.plays(&w.mia).await["plays"], 1);
    // Nothing is in the way of the next one.
    w.uploaded(&w.mia, &[1, 2]).await;
}

#[tokio::test]
async fn discarding_an_upload_does_not_end_the_import_confirmed_elsewhere() {
    let w = world("stale").await;
    let id = w.uploaded(&w.mia, &[1]).await;
    let discard = format!("{IMPORT}?id={id}&unconfirmed=true");
    w.confirm(&w.mia, id).await;
    let refused = w.delete(&w.mia, &discard).await;
    let under_way = (StatusCode::CONFLICT, "plays.import_under_way".to_owned());
    assert_eq!(refused, under_way);
    assert_eq!(w.import(&w.mia).await["state"], "waiting");
    // Ending this very import is a different wish.
    let end = format!("{IMPORT}?id={id}");
    assert_eq!(w.delete(&w.mia, &end).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.import(&w.mia).await, Value::Null);

    // Neither touches the one that came after it.
    let next = w.uploaded(&w.mia, &[1]).await;
    for stale in [&discard, &end] {
        assert_eq!(w.delete(&w.mia, stale).await.0, StatusCode::NO_CONTENT);
    }
    assert_eq!(w.import(&w.mia).await["id"], next);
    let discard = format!("{IMPORT}?id={next}&unconfirmed=true");
    assert_eq!(w.delete(&w.mia, &discard).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.files(), 0);
}

#[tokio::test]
async fn deleting_all_plays_also_stops_an_upload_still_arriving() {
    let w = world("arriving").await;
    let (mut sender, body) = Channel::<Bytes>::new(1);
    let content = history(&[1, 2]);
    let (start, rest) = content.split_at(10);
    let deleting = async {
        sender
            .send_data(Bytes::copy_from_slice(start))
            .await
            .unwrap();
        // There is room for this one once Starr has taken the first.
        sender.send_data(Bytes::new()).await.unwrap();
        assert_eq!(w.delete(&w.mia, PLAYS).await.0, StatusCode::NO_CONTENT);
        sender
            .send_data(Bytes::copy_from_slice(rest))
            .await
            .unwrap();
        drop(sender);
    };
    let uploading = w.upload_from(Some(&w.mia), PUBLIC_URL, Body::new(body));
    let ((status, body), ()) = tokio::join!(uploading, deleting);
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["code"], "plays.import_not_found");
    assert_eq!(w.import(&w.mia).await, Value::Null);
    assert_eq!(w.files(), 0);
    // The next one counts again.
    w.uploaded(&w.mia, &[1]).await;
}

#[tokio::test]
async fn deleting_all_plays_ends_an_import() {
    let w = world("delete").await;
    for confirmed in [false, true] {
        let id = w.uploaded(&w.mia, &[1, 2]).await;
        if confirmed {
            w.confirm(&w.mia, id).await;
        }
        assert_eq!(w.delete(&w.mia, PLAYS).await.0, StatusCode::NO_CONTENT);
        assert_eq!(w.import(&w.mia).await, Value::Null);
        assert_eq!(w.files(), 0);
    }
    w.work().await;
    assert_eq!(w.plays(&w.mia).await["plays"], 0);
}

#[tokio::test]
async fn an_import_is_its_member_s_alone() {
    let w = world("alone").await;
    let id = w.uploaded(&w.mia, &[1]).await;
    assert_eq!(w.import(&w.noah).await, Value::Null);
    assert_eq!(w.confirm(&w.noah, id).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.delete(&w.noah, IMPORT).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.import(&w.mia).await["state"], "checked");

    // An admin session has no listening history.
    let forbidden = (StatusCode::FORBIDDEN, json!({ "code": "auth.forbidden" }));
    assert_eq!(w.upload(&w.admin, history(&[1])).await, forbidden);
    assert_eq!(w.confirm(&w.admin, id).await, forbidden);
    assert_eq!(w.delete(&w.admin, IMPORT).await.0, StatusCode::FORBIDDEN);
    let res = get(IMPORT).cookie(&w.admin).send(&w.app).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);

    // Nobody, and a foreign page.
    let (status, _) = w.upload_from(None, PUBLIC_URL, history(&[1])).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = w
        .upload_from(Some(&w.noah), "https://evil.example", history(&[1]))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "auth.origin_mismatch");
    assert_eq!(w.files(), 1);
}

#[tokio::test]
async fn an_upload_takes_more_than_other_routes_do() {
    let w = world("size").await;
    // Over axum's usual 2 MB.
    let mut content = history(&[1]);
    content.resize(5_000_000, b' ');
    assert_eq!(w.upload(&w.mia, content).await.0, StatusCode::CREATED);
    let body = json!({ "id": 1, "padding": "x".repeat(5_000_000) });
    let res = post(CONFIRM, body).cookie(&w.mia).send(&w.app).await;
    assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn the_check_takes_the_time_from_starr_s_clock() {
    let w = world("clock").await;
    let soon = w.app.clock.now() + TimeDelta::hours(3);
    let entry = json!([{ "ts": soon.to_rfc3339(), "ms_played": 60_000,
        "master_metadata_track_name": "A", "master_metadata_album_artist_name": "B" }]);
    let content = entry.to_string().into_bytes();
    let (status, body) = w.upload(&w.mia, content.clone()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    w.app.clock.advance(TimeDelta::hours(3));
    assert_eq!(w.upload(&w.mia, content).await.0, StatusCode::CREATED);
}
