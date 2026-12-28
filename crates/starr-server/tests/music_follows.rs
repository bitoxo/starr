//! Artist follows end to end: members follow an artist (from the artist
//! page, or while requesting albums), and `follows.check` requests every
//! album of the category's release types first released after the follow
//! date in the member's name and mode. Two members on every rule.
//! `MusicBrainz` and Lidarr are local fakes built from the recorded and
//! hand-written fixtures; nothing real is contacted.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::StatusCode;
use common::lidarr::{FakeLidarr, MOON_SHAPED_POOL, OK_COMPUTER, RADIOHEAD, fake_lidarr};
use common::media::{Member, member, put};
use common::music::{
    DiscographySearch, Music, fixture, mount_discography_search, music, music_at_wall_clock,
};
use common::navidrome::{ND_PASSWORD, ND_USER, fake_navidrome};
use common::services::{API_KEY, delete};
use common::{TestResponse, get, post};
use serde_json::{Value, json};
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const LIVE: &str = "1f0b6c3a-2e4d-4a5b-8c9d-0e1f2a3b4c5d";
const SINGLE: &str = "d1e2f3a4-b5c6-4d7e-8f9a-0b1c2d3e4f5a";
const COMPILATION: &str = "f0e1d2c3-b4a5-4f6e-8d7c-6b5a4f3e2d1c";

/// Album and EP without secondary types (the default).
fn default_types() -> Value {
    json!({
        "releaseTypes": ["album", "ep"],
        "excludedSecondaryTypes": [
            "compilation", "soundtrack", "spokenword", "interview", "audiobook",
            "audio_drama", "live", "remix", "dj_mix", "mixtape", "demo", "field_recording",
        ],
    })
}

struct Setup {
    m: Music,
    noah: Member,
    lidarr: FakeLidarr,
    _server: MockServer,
}

impl Setup {
    async fn as_member(&self, who: &Member, req: common::Req) -> TestResponse {
        req.cookie(&who.cookie).send(&self.m.env.app).await
    }

    /// Follow Radiohead from the artist page (which sends the name it
    /// shows).
    async fn follow(&self, who: &Member) -> TestResponse {
        self.as_member(
            who,
            post(
                "/api/v1/follows",
                json!({ "kind": "artist", "titleId": RADIOHEAD, "name": "Radiohead" }),
            ),
        )
        .await
    }

    /// The last run of `kind`: its state and its error or report.
    async fn last_run(&self, kind: &str) -> (String, Option<String>, Option<String>) {
        sqlx::query_as(
            "SELECT state, error, report FROM run WHERE kind = ? ORDER BY id DESC LIMIT 1",
        )
        .bind(kind)
        .fetch_one(self.m.env.app.state.db.pool())
        .await
        .unwrap()
    }

    /// How many runs of `kind` there were.
    async fn runs(&self, kind: &str) -> i64 {
        let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM run WHERE kind = ?")
            .bind(kind)
            .fetch_one(self.m.env.app.state.db.pool())
            .await
            .unwrap();
        n
    }

    async fn follows(&self, who: &Member) -> Value {
        let res = self.as_member(who, get("/api/v1/follows")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    }

    async fn requests(&self, who: &Member) -> Vec<Value> {
        let res = self.as_member(who, get("/api/v1/requests")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body.as_array().unwrap().clone()
    }

    /// Run `follows.check` (and what it leaves behind) and return its
    /// report.
    async fn check(&self) -> Value {
        let res = self
            .m
            .admin(post("/api/v1/jobs/follows.check/trigger", json!({})))
            .await;
        assert!(res.status.is_success(), "{}", res.raw);
        self.m.env.drain().await;
        let (state, report): (String, Option<String>) = sqlx::query_as(
            "SELECT state, report FROM run WHERE kind = 'follows.check' ORDER BY id DESC LIMIT 1",
        )
        .fetch_one(self.m.env.app.state.db.pool())
        .await
        .unwrap();
        assert_eq!(state, "succeeded");
        serde_json::from_str(&report.unwrap()).unwrap()
    }

    /// A day later: every follow is due again and the catalog is read
    /// again.
    async fn a_day_later(&self) {
        let db = self.m.env.app.state.db.pool();
        sqlx::query("DELETE FROM catalog_cache")
            .execute(db)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE follow SET checked_at = strftime('%Y-%m-%dT%H:%M:%fZ', checked_at, '-1 day')
             WHERE checked_at IS NOT NULL",
        )
        .execute(db)
        .await
        .unwrap();
    }

    /// From now on `MusicBrainz` lists Radiohead's discography as OK
    /// Computer (1997) and, announced for 2099, a new album, a live album,
    /// a single and a compilation, plus an EP without a date; a day later.
    async fn announced(&self) {
        self.announce().await;
        self.a_day_later().await;
    }

    /// [`Self::announced`] without the day passing.
    async fn announce(&self) {
        let rg = |id: &str, title: &str, date: Option<&str>, primary: &str, secondary: &[&str]| {
            json!({
                "id": id, "title": title, "first-release-date": date,
                "primary-type": primary, "secondary-types": secondary, "disambiguation": "",
            })
        };
        let groups = [
            rg(OK_COMPUTER, "OK Computer", Some("1997-05-21"), "Album", &[]),
            rg(
                MOON_SHAPED_POOL,
                "Next Album",
                Some("2099-03-01"),
                "Album",
                &[],
            ),
            rg(
                LIVE,
                "Live at the Astoria",
                Some("2099-02"),
                "Album",
                &["Live"],
            ),
            rg(SINGLE, "Daydreaming", Some("2099-01-15"), "Single", &[]),
            rg(
                COMPILATION,
                "Best Of",
                Some("2099"),
                "Album",
                &["Compilation"],
            ),
            rg(
                "e1f2a3b4-c5d6-4e7f-8a9b-0c1d2e3f4a5b",
                "Undated EP",
                None,
                "EP",
                &[],
            ),
        ];
        self.discography(&groups).await;
    }

    /// From now on `MusicBrainz` lists `groups` as Radiohead's
    /// discography.
    async fn discography(&self, groups: &[Value]) {
        // The default view's search answers from the same discography.
        mount_discography_search(&self.m.mb, DiscographySearch(groups.to_vec()), 1).await;
        Mock::given(path("/ws/2/release-group"))
            .and(query_param("artist", RADIOHEAD))
            .and(query_param("offset", "0"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "release-group-count": groups.len(),
                "release-group-offset": 0,
                "release-groups": groups,
            })))
            .with_priority(1)
            .mount(&self.m.mb)
            .await;
    }

    /// How many requests the `MusicBrainz` fake has answered so far.
    async fn musicbrainz_requests(&self) -> usize {
        self.m.mb.received_requests().await.unwrap().len()
    }
}

/// `MusicBrainz` as the music catalog with `relevance`, Lidarr (fake) as the
/// source. Mia requests music with approval, Noah automatically.
async fn setup_with(relevance: Value) -> Setup {
    setup_in(music(Some(relevance)).await).await
}

/// [`setup`] with the app's clock at the wall clock, which the worker
/// reads: for follows of recent albums, whose days both must agree on.
async fn setup_at_wall_clock() -> Setup {
    setup_at_wall_clock_with(default_types()).await
}

/// [`setup_at_wall_clock`] with `relevance`.
async fn setup_at_wall_clock_with(relevance: Value) -> Setup {
    setup_in(music_at_wall_clock(Some(relevance)).await).await
}

async fn setup_in(m: Music) -> Setup {
    let (lidarr, server) = fake_lidarr().await;
    let res = m
        .admin(post(
            "/api/v1/services",
            json!({ "adapterType": "lidarr", "name": "Lidarr", "baseUrl": server.uri(), "apiKey": API_KEY }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    let lidarr_id = res.body["service"]["id"].as_i64().unwrap();
    m.env.drain().await;
    let res = m
        .admin(put(
            "/api/v1/categories/music/source",
            json!({ "serviceId": lidarr_id }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    m.admin(post(
        &format!("/api/v1/services/{lidarr_id}/source-lists/refresh"),
        json!({}),
    ))
    .await;
    m.env.drain().await;
    let res = m
        .admin(put(
            "/api/v1/categories/music/source/settings",
            json!({ "qualityProfileId": 2, "metadataProfileId": 1, "rootFolderPath": "/music" }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let noah = member(
        &m.env,
        "noah",
        json!([{ "category": "music", "enabled": true, "requestMode": "auto" }]),
    )
    .await;
    Setup {
        m,
        noah,
        lidarr,
        _server: server,
    }
}

async fn setup() -> Setup {
    setup_with(default_types()).await
}

fn album_ids(request: &Value) -> Vec<&str> {
    request["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["album"]["id"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn two_members_follow_an_artist_each_on_their_own() {
    let s = setup().await;
    // Mia follows from the artist page without requesting.
    let mia = s.follow(&s.m.mia).await;
    assert_eq!(mia.status, StatusCode::CREATED, "{}", mia.raw);
    assert_eq!(mia.body["kind"], "artist");
    assert_eq!(mia.body["titleId"], RADIOHEAD);
    assert_eq!(mia.body["title"], "Radiohead");
    assert_eq!(mia.body["category"], "music");
    assert_eq!(mia.body["knownThrough"], artist_cutoff(&s).as_str());
    assert!(mia.body["seasonsThrough"].is_null(), "{}", mia.raw);
    let again = s.follow(&s.m.mia).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.raw);
    assert_eq!(again.body["id"], mia.body["id"]);

    // Noah follows while requesting OK Computer.
    let res = s
        .as_member(
            &s.noah,
            post(
                "/api/v1/requests",
                json!({ "kind": "artist", "titleId": RADIOHEAD, "albums": [OK_COMPUTER], "follow": true }),
            ),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    assert_eq!(res.body["request"]["follow"], true);
    let noah = s.follows(&s.noah).await;
    assert_eq!(noah.as_array().unwrap().len(), 1, "{noah}");
    assert_ne!(noah[0]["id"], mia.body["id"]);
    assert_eq!(noah[0]["knownThrough"], artist_cutoff(&s).as_str());

    // Each sees only their own; nobody ends another member's follow.
    let mine = s.follows(&s.m.mia).await;
    assert_eq!(mine.as_array().unwrap().len(), 1);
    assert!(!mine.to_string().contains("noah"), "{mine}");
    let mia_follow = mine[0]["id"].as_i64().unwrap();
    let res = s
        .as_member(&s.noah, delete(&format!("/api/v1/follows/{mia_follow}")))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    let res = s
        .as_member(&s.m.mia, delete(&format!("/api/v1/follows/{mia_follow}")))
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    assert_eq!(s.follows(&s.m.mia).await, json!([]));
    assert_eq!(s.follows(&s.noah).await.as_array().unwrap().len(), 1);
}

/// `MusicBrainz` slow and answering 503 to everything.
async fn musicbrainz_down(mb: &MockServer) {
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(503).set_delay(std::time::Duration::from_secs(3)))
        .with_priority(1)
        .mount(mb)
        .await;
}

/// A follow is stored at once, from the database alone: with
/// `MusicBrainz` slow and answering 503, it succeeds without waiting and
/// without asking `MusicBrainz` anything, listed under the name the page
/// sent until the artist is recorded.
#[tokio::test]
async fn a_follow_is_stored_at_once_while_the_catalog_is_down() {
    let s = setup().await;
    musicbrainz_down(&s.m.mb).await;
    let asked = s.musicbrainz_requests().await;

    let started = std::time::Instant::now();
    let res = s.follow(&s.m.mia).await;
    let took = started.elapsed();
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    assert!(
        took < std::time::Duration::from_millis(500),
        "took {took:?}"
    );
    assert_eq!(s.musicbrainz_requests().await, asked, "no catalog read");
    assert_eq!(res.body["titleId"], RADIOHEAD);
    assert_eq!(res.body["title"], "Radiohead");
    assert_eq!(res.body["knownThrough"], artist_cutoff(&s).as_str());

    let follows = s.follows(&s.m.mia).await;
    assert_eq!(follows.as_array().unwrap().len(), 1, "{follows}");
    assert_eq!(follows[0]["title"], "Radiohead");
    // Following again keeps the follow, still without a read.
    let again = s.follow(&s.m.mia).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.raw);
    assert_eq!(again.body["id"], res.body["id"]);
    assert_eq!(s.musicbrainz_requests().await, asked);
}

/// The artist is recorded afterwards by `follows.record`: a run while
/// `MusicBrainz` is down fails and is retried by the queue, and the retry
/// records the artist under the catalog's name. Recording again reads
/// nothing.
#[tokio::test]
async fn the_deferred_recording_retries_until_the_catalog_answers() {
    let s = setup().await;
    // MusicBrainz answers 503 for the artist.
    Mock::given(path(format!("/ws/2/artist/{RADIOHEAD}")))
        .respond_with(ResponseTemplate::new(503))
        .with_priority(1)
        .mount(&s.m.mb)
        .await;
    let res = s
        .as_member(
            &s.m.mia,
            post(
                "/api/v1/follows",
                json!({ "kind": "artist", "titleId": RADIOHEAD, "name": "  radiohead (as shown)  " }),
            ),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    s.m.env.drain().await;
    let (state, error, _) = s.last_run("follows.record").await;
    assert_eq!(state, "failed");
    assert!(
        error
            .unwrap()
            .contains("1 followed artists and labels are not recorded yet")
    );
    let follows = s.follows(&s.m.mia).await;
    assert_eq!(follows[0]["title"], "radiohead (as shown)");
    // The queue retries it after its backoff.
    let (attempts, max): (i64, i64) =
        sqlx::query_as("SELECT attempts, max_attempts FROM job WHERE kind = 'follows.record'")
            .fetch_one(s.m.env.app.state.db.pool())
            .await
            .unwrap();
    assert!(attempts < max, "{attempts} of {max}");

    // MusicBrainz answers again (the discography too); the retry comes
    // due.
    s.m.mb.reset().await;
    Mock::given(path(format!("/ws/2/artist/{RADIOHEAD}")))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(fixture("ws2/artist_radiohead.json")),
        )
        .mount(&s.m.mb)
        .await;
    s.announce().await;
    sqlx::query("UPDATE job SET run_after = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 second')")
        .execute(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    s.m.env.drain().await;
    let (state, error, report) = s.last_run("follows.record").await;
    assert_eq!(state, "succeeded", "{error:?}");
    let report: Value = serde_json::from_str(&report.unwrap()).unwrap();
    assert_eq!(report["counters"]["recorded"], 1, "{report}");
    let follows = s.follows(&s.m.mia).await;
    assert_eq!(follows[0]["title"], "Radiohead");
    assert_eq!(follows[0]["knownThrough"], res.body["knownThrough"]);

    // Idempotent: a second follow of the recorded artist reads nothing
    // and enqueues nothing.
    let asked = s.musicbrainz_requests().await;
    assert_eq!(s.follow(&s.noah).await.status, StatusCode::CREATED);
    let queued: (i64,) = sqlx::query_as("SELECT count(*) FROM job WHERE kind = 'follows.record'")
        .fetch_one(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    assert_eq!(queued.0, 0);
    s.m.env.drain().await;
    assert_eq!(s.musicbrainz_requests().await, asked);
}

/// The newest released album of the fake discography: its cover is the
/// artist's picture (no Deezer here).
const NEWEST_COVER: &str = "c4d5e6f7-0a1b-4c2d-8e3f-4a5b6c7d8e9f";

/// The deferred recording records the artist's picture too: the newest
/// album's cover, from the discography the daily check reads as well.
#[tokio::test]
async fn the_deferred_recording_stores_the_artists_picture() {
    let s = setup().await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    assert_eq!(s.follows(&s.m.mia).await[0]["poster"], Value::Null);
    // Checked today already (and the check the follow queued gone): only
    // the recording runs.
    sqlx::query("UPDATE follow SET checked_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')")
        .execute(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    sqlx::query("DELETE FROM job WHERE kind = 'follows.check'")
        .execute(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    s.m.env.drain().await;
    let checks: (i64,) = sqlx::query_as("SELECT count(*) FROM run WHERE kind = 'follows.check'")
        .fetch_one(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    assert_eq!(checks.0, 0);
    let (state, error, _) = s.last_run("follows.record").await;
    assert_eq!(state, "succeeded", "{error:?}");
    assert_eq!(s.follows(&s.m.mia).await[0]["poster"], NEWEST_COVER);
}

/// A followed artist recorded without a picture (before pictures were
/// recorded, or while the discography could not be read) gets it from
/// the next daily check, which reads the discography anyway.
#[tokio::test]
async fn a_followed_artist_without_a_picture_gets_it_from_the_daily_check() {
    let s = setup().await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    s.m.env.drain().await;
    sqlx::query("UPDATE catalog_item SET poster_path = NULL WHERE kind = 'artist'")
        .execute(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    assert_eq!(s.follows(&s.m.mia).await[0]["poster"], Value::Null);
    s.a_day_later().await;
    s.check().await;
    assert_eq!(s.follows(&s.m.mia).await[0]["poster"], NEWEST_COVER);
}

/// An MBID the catalog does not know is followed under the name sent and
/// read once: noted as unknown, it is not asked for again.
#[tokio::test]
async fn an_unknown_artist_is_read_once() {
    const UNKNOWN: &str = "0f1e2d3c-4b5a-4968-8776-655443322110";
    let s = setup().await;
    Mock::given(path(format!("/ws/2/artist/{UNKNOWN}")))
        .respond_with(ResponseTemplate::new(404).set_body_string(r#"{"error":"Not Found"}"#))
        .with_priority(1)
        .mount(&s.m.mb)
        .await;
    let res = s
        .as_member(
            &s.m.mia,
            post(
                "/api/v1/follows",
                json!({ "kind": "artist", "titleId": UNKNOWN, "name": "Placeholder\u{202e} Artist\n" }),
            ),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    assert_eq!(res.body["title"], "Placeholder Artist");
    s.m.env.drain().await;
    let (state, error, report) = s.last_run("follows.record").await;
    assert_eq!(state, "succeeded", "{error:?}");
    let report: Value = serde_json::from_str(&report.unwrap()).unwrap();
    assert_eq!(report["skipped"], 1, "{report}");
    assert_eq!(s.follows(&s.m.mia).await[0]["title"], "Placeholder Artist");

    let asked = s.musicbrainz_requests().await;
    let res =
        s.m.admin(post("/api/v1/jobs/follows.record/trigger", json!({})))
            .await;
    assert!(res.status.is_success(), "{}", res.raw);
    s.m.env.drain().await;
    let lookups = s.m.mb.received_requests().await.unwrap()[asked..]
        .iter()
        .filter(|r| r.url.path().contains(UNKNOWN))
        .count();
    assert_eq!(lookups, 0, "asked again");
}

#[tokio::test]
async fn asking_with_follow_follows_the_artist_even_when_nothing_is_left_to_request() {
    let s = setup().await;
    let body = json!({ "kind": "album", "titleId": OK_COMPUTER });
    let res = s.as_member(&s.m.mia, post("/api/v1/requests", body)).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    // From the album page again, now with "follow the artist".
    let body = json!({ "kind": "album", "titleId": OK_COMPUTER, "follow": true });
    let res = s.as_member(&s.m.mia, post("/api/v1/requests", body)).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "requests.already_requested");
    let follows = s.follows(&s.m.mia).await;
    assert_eq!(follows.as_array().unwrap().len(), 1, "{follows}");
    assert_eq!(follows[0]["titleId"], RADIOHEAD);
    assert_eq!(s.follows(&s.noah).await, json!([]));
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // one story: follow, new album, once
async fn a_new_album_becomes_a_request_in_each_members_name_once() {
    let s = setup().await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    assert_eq!(s.follow(&s.noah).await.status, StatusCode::CREATED);
    s.announced().await;

    // A new album, a live album, a single and a compilation after the
    // follow date: exactly the album, for each member; nothing from
    // before the follow date, nothing without a date.
    let report = s.check().await;
    assert_eq!(report["expectation"]["status"], "met", "{report}");
    assert_eq!(
        report["expectation"]["detail"],
        "checked 2 follows, 0 new seasons, 2 new albums, 0 new scenes, 2 requests created, 0 scenes and 0 albums over the weekly cap",
        "{report}"
    );
    assert_eq!(report["counters"]["albums_requested"], 2);

    // In each member's name with their request mode: Noah's is approved
    // and goes to Lidarr; Mia's joins the running acquisition.
    let noah = s.requests(&s.noah).await;
    assert_eq!(noah.len(), 1, "{noah:?}");
    assert_eq!(album_ids(&noah[0]), [MOON_SHAPED_POOL]);
    assert_eq!(noah[0]["titleId"], RADIOHEAD);
    assert_eq!(noah[0]["follow"], true);
    assert_ne!(noah[0]["state"], "pending_approval", "{noah:?}");
    assert_eq!(
        noah[0]["items"][0]["journey"]["steps"][0]["note"],
        "by_follow"
    );
    let mia = s.requests(&s.m.mia).await;
    assert_eq!(mia.len(), 1, "{mia:?}");
    assert_eq!(album_ids(&mia[0]), [MOON_SHAPED_POOL]);
    let added: Vec<String> = s
        .lidarr
        .state()
        .writes
        .iter()
        .filter(|(method, path, _)| method == "POST" && path == "/api/v1/album")
        .map(|(_, _, body)| body["foreignAlbumId"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(added, [MOON_SHAPED_POOL], "one add, for both members");

    let (actor, detail): (String, Option<String>) = sqlx::query_as(
        "SELECT trigger || ':' || actor, detail FROM request_event WHERE request_id = ?
         ORDER BY id LIMIT 1",
    )
    .bind(noah[0]["id"].as_i64().unwrap())
    .fetch_one(s.m.env.app.state.db.pool())
    .await
    .unwrap();
    assert_eq!(actor, "system:follows.check");
    assert!(
        detail
            .as_deref()
            .unwrap()
            .starts_with("new album of a followed artist"),
        "{detail:?}"
    );

    // Both are told (follow_requested), with "Artist – Album".
    for who in [&s.m.mia, &s.noah] {
        let res = s.as_member(who, get("/api/v1/notifications")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        let found = res.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["kind"] == "follow_requested")
            .unwrap_or_else(|| panic!("{}", res.raw))
            .clone();
        assert_eq!(found["title"], "Radiohead – Next Album", "{found}");
    }

    // Both are noted as checked when the run started, however far into
    // the run each came, so each is due again exactly a day later.
    let (stamps,): (i64,) = sqlx::query_as(
        "SELECT count(DISTINCT checked_at) FROM follow WHERE checked_at IS NOT NULL",
    )
    .fetch_one(s.m.env.app.state.db.pool())
    .await
    .unwrap();
    assert_eq!(stamps, 1);

    // Checked today: not again until a day has passed (spread).
    let report = s.check().await;
    assert_eq!(report["total"], 0, "{report}");

    // The next day nothing is asked again; the follow date stays.
    s.a_day_later().await;
    let report = s.check().await;
    assert_eq!(
        report["expectation"]["detail"],
        "checked 2 follows, 0 new seasons, 0 new albums, 0 new scenes, 0 requests created, 0 scenes and 0 albums over the weekly cap",
        "{report}"
    );
    assert_eq!(s.requests(&s.noah).await.len(), 1);
    assert_eq!(s.requests(&s.m.mia).await.len(), 1);
    assert_eq!(
        s.follows(&s.m.mia).await[0]["knownThrough"],
        artist_cutoff(&s).as_str()
    );
}

/// The music server (a fake Navidrome) and the wishlist as the source: a
/// new album of a followed artist stands on the list, approved by itself
/// for whom music is automatic, and Lidarr hears nothing of it.
#[tokio::test]
async fn a_followed_artists_new_album_goes_on_the_wishlist() {
    let s = setup().await;
    let (_navidrome, server) = fake_navidrome().await;
    let res =
        s.m.admin(post(
            "/api/v1/services",
            json!({ "adapterType": "navidrome", "name": "Navidrome", "baseUrl": server.uri(),
                    "username": ND_USER, "password": ND_PASSWORD }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    let res =
        s.m.admin(post(
            "/api/v1/categories/music/roles",
            json!({ "kind": "consume", "serviceId": res.body["service"]["id"] }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let res =
        s.m.admin(put(
            "/api/v1/categories/music/source/wishlist?confirm=true",
            json!({}),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    s.m.env.drain().await;

    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    assert_eq!(s.follow(&s.noah).await.status, StatusCode::CREATED);
    s.announced().await;
    s.lidarr.state().writes.clear();
    let report = s.check().await;
    assert_eq!(report["counters"]["albums_requested"], 2, "{report}");

    for who in [&s.m.mia, &s.noah] {
        let requests = s.requests(who).await;
        assert_eq!(requests.len(), 1, "{requests:?}");
        assert_eq!(album_ids(&requests[0]), [MOON_SHAPED_POOL]);
        assert_eq!(requests[0]["state"], "submitted", "{requests:?}");
        assert_eq!(requests[0]["items"][0]["journey"]["wishlist"], true);
    }
    let list = s.m.admin(get("/api/v1/admin/wishlist")).await;
    let list = list.body.as_array().unwrap();
    assert_eq!(list.len(), 1, "one entry for both: {list:?}");
    assert_eq!(list[0]["title"], "Next Album");
    assert_eq!(list[0]["released"], false);
    assert_eq!(list[0]["requests"].as_array().unwrap().len(), 2);
    assert_eq!(s.lidarr.state().writes.len(), 0);
}

#[tokio::test]
async fn a_withdrawn_album_is_not_asked_for_again() {
    let s = setup().await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    s.announced().await;
    s.check().await;
    let mia = s.requests(&s.m.mia).await;
    assert_eq!(mia[0]["state"], "pending_approval", "{mia:?}");
    let id = mia[0]["id"].as_i64().unwrap();
    let res = s
        .as_member(
            &s.m.mia,
            post(&format!("/api/v1/requests/{id}/withdraw"), json!({})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);

    s.a_day_later().await;
    let report = s.check().await;
    assert_eq!(report["counters"]["requests_created"], 0, "{report}");
    // Noah follows now: the album is new for him (his follow, his date).
    assert_eq!(s.follow(&s.noah).await.status, StatusCode::CREATED);
    let report = s.check().await;
    assert_eq!(report["counters"]["requests_created"], 1, "{report}");
    assert_eq!(album_ids(&s.requests(&s.noah).await[0]), [MOON_SHAPED_POOL]);
    assert_eq!(s.lidarr.state().forbidden, Vec::<String>::new());
}

#[tokio::test]
async fn the_categorys_release_types_decide_what_counts() {
    // The admin also wants singles (one per-category setting).
    let mut relevance = default_types();
    relevance["releaseTypes"] = json!(["album", "ep", "single"]);
    let s = setup_with(relevance).await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    s.announced().await;
    let report = s.check().await;
    assert_eq!(report["counters"]["albums_requested"], 2, "{report}");
    let mia = s.requests(&s.m.mia).await;
    assert_eq!(mia.len(), 1, "one request with both");
    let mut ids = album_ids(&mia[0]);
    ids.sort_unstable();
    let mut expected = vec![MOON_SHAPED_POOL, SINGLE];
    expected.sort_unstable();
    assert_eq!(ids, expected);
}

#[tokio::test]
async fn members_without_music_are_skipped_and_keep_their_follow_date() {
    let s = setup().await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    assert_eq!(s.follow(&s.noah).await.status, StatusCode::CREATED);
    let res =
        s.m.admin(put(
            &format!("/api/v1/members/{}/entitlements", s.noah.id),
            json!({ "entitlements": [
                { "category": "music", "enabled": false, "requestMode": "auto" },
            ] }),
        ))
        .await;
    assert!(res.status.is_success(), "{}", res.raw);
    s.announced().await;
    let report = s.check().await;
    assert_eq!(report["skipped"], 1, "{report}");
    assert_eq!(report["counters"]["requests_created"], 1, "{report}");
    assert_eq!(s.requests(&s.noah).await.len(), 0);

    // Entitled again: the album that came meanwhile is asked for.
    let res =
        s.m.admin(put(
            &format!("/api/v1/members/{}/entitlements", s.noah.id),
            json!({ "entitlements": [
                { "category": "music", "enabled": true, "requestMode": "approval" },
            ] }),
        ))
        .await;
    assert!(res.status.is_success(), "{}", res.raw);
    s.a_day_later().await;
    s.check().await;
    let noah = s.requests(&s.noah).await;
    assert_eq!(noah.len(), 1, "{noah:?}");
    assert_eq!(album_ids(&noah[0]), [MOON_SHAPED_POOL]);
}

#[tokio::test]
async fn only_series_and_artists_of_an_entitled_member_can_be_followed() {
    let s = setup().await;
    let res = s
        .as_member(
            &s.m.mia,
            post(
                "/api/v1/follows",
                json!({ "kind": "album", "titleId": OK_COMPUTER }),
            ),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
    assert_eq!(res.code(), "follows.not_followable");

    let lea = member(
        &s.m.env,
        "lea",
        json!([{ "category": "movies", "enabled": true, "requestMode": "auto" }]),
    )
    .await;
    let res = s.follow(&lea).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
    assert_eq!(res.code(), "requests.not_entitled");

    let res = s
        .as_member(
            &s.m.mia,
            post(
                "/api/v1/follows",
                json!({ "kind": "artist", "titleId": "not-an-mbid" }),
            ),
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
}

/// The artist page keeps a stored discography for a month, but the daily
/// check never takes one fetched more than a day ago: an album announced
/// since is found even though the stale copy is still stored.
#[tokio::test]
async fn the_daily_check_never_reads_a_stale_discography() {
    let s = setup().await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    assert_eq!(s.follow(&s.noah).await.status, StatusCode::CREATED);
    s.announce().await;
    let db = s.m.env.app.state.db.pool();
    sqlx::query(
        "UPDATE catalog_cache SET fetched_at = strftime('%Y-%m-%dT%H:%M:%fZ', fetched_at, '-25 hours')
         WHERE request LIKE '%release-group%'",
    )
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE follow SET checked_at = strftime('%Y-%m-%dT%H:%M:%fZ', checked_at, '-1 day')
         WHERE checked_at IS NOT NULL",
    )
    .execute(db)
    .await
    .unwrap();
    let report = s.check().await;
    assert_eq!(report["counters"]["albums_requested"], 2, "{report}");
    assert_eq!(album_ids(&s.requests(&s.noah).await[0]), [MOON_SHAPED_POOL]);
}

/// The cost of artist follows towards `MusicBrainz` per daily check: the
/// artist page's default view, one search per 100 relevant release groups
/// (fresh for a day, shared by every follower and the artist page), and
/// the artist itself at most weekly (cached for seven days). Following
/// reads nothing; `follows.record` looks the artist up once for both, and
/// the check finds that lookup in the cache.
#[tokio::test]
async fn a_daily_check_reads_the_discography_once_for_every_follower() {
    let s = setup().await;
    let at_start = s.musicbrainz_requests().await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    assert_eq!(s.follow(&s.noah).await.status, StatusCode::CREATED);
    assert_eq!(
        s.musicbrainz_requests().await,
        at_start,
        "following reads nothing"
    );
    // Recording looks the artist up once; the first check right after
    // takes the artist from the cache and reads its default view (one
    // search; the unfiltered discography has 103 release groups, two
    // browse pages), once for both.
    let report = s.check().await;
    assert_eq!(report["total"], 2, "{report}");
    let followed = s.musicbrainz_requests().await;
    let requests = s.m.mb.received_requests().await.unwrap();
    assert_eq!(
        followed - at_start,
        2,
        "the artist and the default view's search"
    );
    assert!(
        requests[at_start..]
            .iter()
            .all(|r| !r.url.query().unwrap_or("").contains("artist=")),
        "no browse"
    );

    // A day later the stored default view is stale (still kept for the
    // artist page, not fresh enough for follows), the artist is not: one
    // search, once for both followers.
    sqlx::query(
        "UPDATE catalog_cache SET fetched_at = strftime('%Y-%m-%dT%H:%M:%fZ', fetched_at, '-25 hours')
         WHERE request LIKE '%release-group%'",
    )
    .execute(s.m.env.app.state.db.pool())
    .await
    .unwrap();
    sqlx::query(
        "UPDATE follow SET checked_at = strftime('%Y-%m-%dT%H:%M:%fZ', checked_at, '-1 day')",
    )
    .execute(s.m.env.app.state.db.pool())
    .await
    .unwrap();
    let report = s.check().await;
    assert_eq!(report["total"], 2, "{report}");
    assert_eq!(s.musicbrainz_requests().await - followed, 1);
    // Following and checking never read listens: only the artist page does.
    let listens = s.m.lb.received_requests().await.unwrap();
    assert!(
        listens
            .iter()
            .all(|r| !r.url.path().contains("top-release-groups-for-artist")),
        "no listens read"
    );
}

/// A placeholder label: Nordlicht Records.
const NORDLICHT: &str = "4e0b1ab3-5c1d-4f2e-9a3b-6c7d8e9f0a1b";
/// A second new album on it, by an artist Starr has not recorded yet.
const LATER: &str = "7a8b9c0d-1e2f-4a3b-8c4d-5e6f7a8b9c0d";
const PLACEHOLDER_ARTIST: &str = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d";
const VARIOUS_ARTISTS: &str = "89ad4ac3-39f7-470e-963a-56509c546377";

/// A release on the label of release group `id` by `artist`, first
/// released on `date`.
fn on_label(
    id: &str,
    title: &str,
    date: Option<&str>,
    artist: (&str, &str),
    secondary: &[&str],
) -> Value {
    let credit = json!([{ "name": artist.1, "joinphrase": "",
        "artist": { "id": artist.0, "name": artist.1, "sort-name": artist.1 } }]);
    json!({
        "id": format!("{}-release", &id[..8]),
        "title": title,
        "status": "Official",
        "date": "2026-12-01",
        "artist-credit": credit,
        "release-group": {
            "id": id, "title": title, "primary-type": "Album", "secondary-types": secondary,
            "first-release-date": date, "disambiguation": "", "artist-credit": credit,
        },
    })
}

impl Setup {
    /// `MusicBrainz` lists Nordlicht Records with `releases` (one browse
    /// page), ahead of lists mounted with a higher `priority` number.
    async fn label_lists(&self, releases: &[Value], priority: u8) {
        Mock::given(path(format!("/ws/2/label/{NORDLICHT}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": NORDLICHT, "name": "Nordlicht Records", "sort-name": "Nordlicht Records",
                "disambiguation": "", "type": "Original Production", "country": "DE",
                "life-span": { "begin": "2004", "end": null, "ended": false },
            })))
            .mount(&self.m.mb)
            .await;
        Mock::given(path("/ws/2/release"))
            .and(query_param("label", NORDLICHT))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "release-count": releases.len(),
                "release-offset": 0,
                "releases": releases,
            })))
            .with_priority(priority)
            .mount(&self.m.mb)
            .await;
    }

    /// The label lists, released after any follow date: a new album by
    /// Radiohead, a reissue of OK Computer (first released 1997), a live
    /// album and a "Various Artists" sampler; with `later`, a second new
    /// album by another artist released after the first.
    async fn label_announces(&self, later: bool) {
        let radiohead = (RADIOHEAD, "Radiohead");
        let mut releases = vec![
            on_label(
                OK_COMPUTER,
                "OK Computer",
                Some("1997-05-21"),
                radiohead,
                &[],
            ),
            on_label(
                MOON_SHAPED_POOL,
                "Next Album",
                Some("2099-03-01"),
                radiohead,
                &[],
            ),
            on_label(
                LIVE,
                "Live at the Astoria",
                Some("2099-02"),
                radiohead,
                &["Live"],
            ),
            on_label(
                COMPILATION,
                "Nordlicht Sampler",
                Some("2099-01-15"),
                (VARIOUS_ARTISTS, "Various Artists"),
                &[],
            ),
        ];
        if later {
            releases.push(on_label(
                LATER,
                "Placeholder Album",
                Some("2099-06-01"),
                (PLACEHOLDER_ARTIST, "Placeholder Artist"),
                &[],
            ));
        }
        self.label_lists(&releases, 1).await;
    }

    async fn follow_label(&self, who: &Member) -> TestResponse {
        self.as_member(
            who,
            post(
                "/api/v1/follows",
                json!({ "kind": "label", "titleId": NORDLICHT }),
            ),
        )
        .await
    }

    async fn notifications(&self, who: &Member, kind: &str) -> Vec<Value> {
        let res = self.as_member(who, get("/api/v1/notifications")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["kind"] == kind)
            .cloned()
            .collect()
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // one story: follow a label, its new album, once
async fn a_new_album_on_a_followed_label_is_requested_under_its_artist_once() {
    let s = setup().await;
    let today = s.m.env.app.clock.now().date_naive().to_string();
    s.label_lists(&[], 3).await;
    // The label page offers the follow.
    let page = s
        .as_member(&s.m.mia, get(&format!("/api/v1/labels/{NORDLICHT}")))
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.raw);
    assert_eq!(page.body["followable"], true);

    let mia = s.follow_label(&s.m.mia).await;
    assert_eq!(mia.status, StatusCode::CREATED, "{}", mia.raw);
    assert_eq!(mia.body["kind"], "label");
    assert_eq!(mia.body["titleId"], NORDLICHT);
    // Stored before Starr read the label, without a name: listed under
    // its id until `follows.record` has read it.
    assert_eq!(mia.body["title"], NORDLICHT);
    assert_eq!(mia.body["knownThrough"], today.as_str());
    assert_eq!(mia.body["weeklyCap"], 10);
    assert!(mia.body["cappedAlbums"].is_null(), "{}", mia.raw);
    let again = s.follow_label(&s.m.mia).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.raw);
    assert_eq!(again.body["id"], mia.body["id"]);
    s.m.env.drain().await;
    assert_eq!(s.follows(&s.m.mia).await[0]["title"], "Nordlicht Records");
    assert_eq!(s.follow_label(&s.noah).await.status, StatusCode::CREATED);
    // The follows page lists the label beside artists; an artist follow
    // has no weekly cap.
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    let mine = s.follows(&s.m.mia).await;
    let kinds: Vec<&str> = mine
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["artist", "label"], "{mine}");
    assert!(mine[0]["weeklyCap"].is_null(), "{mine}");
    let artist_follow = mine[0]["id"].as_i64().unwrap();
    let res = s
        .as_member(
            &s.m.mia,
            delete(&format!("/api/v1/follows/{artist_follow}")),
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);

    // The label lists a new album, a reissue of an old one, a live album
    // and a sampler: only the new album counts, for each member.
    s.label_announces(false).await;
    s.a_day_later().await;
    let report = s.check().await;
    assert_eq!(report["expectation"]["status"], "met", "{report}");
    assert_eq!(
        report["expectation"]["detail"],
        "checked 2 follows, 0 new seasons, 2 new albums, 0 new scenes, 2 requests created, 0 scenes and 0 albums over the weekly cap",
        "{report}"
    );

    // Requested under the album's artist, in each member's name and mode,
    // naming the label it is new on.
    let noah = s.requests(&s.noah).await;
    assert_eq!(noah.len(), 1, "{noah:?}");
    assert_eq!(noah[0]["kind"], "artist");
    assert_eq!(noah[0]["titleId"], RADIOHEAD);
    assert_eq!(album_ids(&noah[0]), [MOON_SHAPED_POOL]);
    assert_eq!(noah[0]["followLabel"], "Nordlicht Records");
    assert_eq!(noah[0]["followLabelId"], NORDLICHT);
    assert_ne!(noah[0]["state"], "pending_approval", "{noah:?}");
    let step = &noah[0]["items"][0]["journey"]["steps"][0];
    assert_eq!(step["note"], "new_on_label", "{step}");
    assert_eq!(step["detail"], "Nordlicht Records", "{step}");
    let mia = s.requests(&s.m.mia).await;
    assert_eq!(mia.len(), 1, "{mia:?}");
    assert_eq!(album_ids(&mia[0]), [MOON_SHAPED_POOL]);
    // Mia's joins the acquisition Noah's started.
    assert_eq!(mia[0]["followLabel"], "Nordlicht Records");
    // Lidarr adds it under its artist, once.
    let added: Vec<String> = s
        .lidarr
        .state()
        .writes
        .iter()
        .filter(|(method, path, _)| method == "POST" && path == "/api/v1/album")
        .map(|(_, _, body)| body["foreignAlbumId"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(added, [MOON_SHAPED_POOL]);
    let (detail,): (Option<String>,) =
        sqlx::query_as("SELECT detail FROM request_event WHERE request_id = ? ORDER BY id LIMIT 1")
            .bind(noah[0]["id"].as_i64().unwrap())
            .fetch_one(s.m.env.app.state.db.pool())
            .await
            .unwrap();
    assert!(
        detail
            .as_deref()
            .unwrap()
            .starts_with("new album on a followed label"),
        "{detail:?}"
    );
    // Both are told, with the label.
    for who in [&s.m.mia, &s.noah] {
        let found = s.notifications(who, "follow_requested").await;
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0]["title"], "Radiohead – Next Album");
        assert_eq!(found[0]["label"], "Nordlicht Records");
    }

    // The next day nothing is asked again.
    s.a_day_later().await;
    let report = s.check().await;
    assert_eq!(report["counters"]["requests_created"], 0, "{report}");
    assert_eq!(s.requests(&s.m.mia).await.len(), 1);
}

#[tokio::test]
async fn a_busy_label_asks_for_its_oldest_new_albums_up_to_the_weekly_cap() {
    let s = setup().await;
    s.label_lists(&[], 3).await;
    // The admin lowers the music category's weekly cap to one.
    let categories = s.m.admin(get("/api/v1/categories")).await;
    let music = categories
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category"] == "music")
        .unwrap()
        .clone();
    assert_eq!(music["catalogs"][0]["followCapPerWeek"], 10, "{music}");
    let res =
        s.m.admin(put(
            &format!(
                "/api/v1/categories/music/roles/{}/follow-cap",
                s.m.catalog_role
            ),
            json!({ "perWeek": 1 }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["catalogs"][0]["followCapPerWeek"], 1);

    assert_eq!(s.follow_label(&s.m.mia).await.status, StatusCode::CREATED);
    s.label_announces(true).await;
    s.a_day_later().await;
    let report = s.check().await;
    assert_eq!(report["counters"]["albums_requested"], 1, "{report}");
    assert_eq!(report["counters"]["albums_capped"], 1, "{report}");

    // The oldest new album now; the other shows on the follow.
    let mia = s.requests(&s.m.mia).await;
    assert_eq!(mia.len(), 1, "{mia:?}");
    assert_eq!(album_ids(&mia[0]), [MOON_SHAPED_POOL]);
    let follows = s.follows(&s.m.mia).await;
    assert_eq!(follows[0]["weeklyCap"], 1, "{follows}");
    assert_eq!(follows[0]["cappedAlbums"], 1, "{follows}");
    let capped = s.notifications(&s.m.mia, "follow_capped").await;
    assert_eq!(capped.len(), 1, "{capped:?}");
    assert_eq!(capped[0]["title"], "Nordlicht Records");
    assert_eq!(capped[0]["category"], "music");
    // A music member can have it sent by email too.
    let prefs = s
        .as_member(&s.m.mia, get("/api/v1/me/notification-preferences"))
        .await;
    assert_eq!(prefs.status, StatusCode::OK, "{}", prefs.raw);
    assert!(
        prefs.body["kinds"]
            .as_array()
            .unwrap()
            .contains(&json!("follow_capped")),
        "{}",
        prefs.raw
    );

    // A day later the week is used up: nothing more, told once a week.
    s.a_day_later().await;
    let report = s.check().await;
    assert_eq!(report["counters"]["albums_requested"], 0, "{report}");
    assert_eq!(report["counters"]["albums_capped"], 1, "{report}");
    assert_eq!(s.requests(&s.m.mia).await.len(), 1);
    assert_eq!(s.notifications(&s.m.mia, "follow_capped").await.len(), 1);
}

#[tokio::test]
async fn an_album_whose_artist_cannot_be_read_waits_without_holding_up_the_label() {
    let s = setup().await;
    s.label_lists(&[], 3).await;
    assert_eq!(s.follow_label(&s.m.mia).await.status, StatusCode::CREATED);
    // The oldest new album's artist cannot be read (gone from MusicBrainz
    // for now); the next one is by Radiohead, whom Starr has not recorded
    // yet.
    Mock::given(path(format!("/ws/2/artist/{PLACEHOLDER_ARTIST}")))
        .respond_with(ResponseTemplate::new(404))
        .mount(&s.m.mb)
        .await;
    s.announce().await;
    s.label_lists(
        &[
            on_label(
                LATER,
                "Placeholder Album",
                Some("2099-02-01"),
                (PLACEHOLDER_ARTIST, "Placeholder Artist"),
                &[],
            ),
            on_label(
                MOON_SHAPED_POOL,
                "Next Album",
                Some("2099-03-01"),
                (RADIOHEAD, "Radiohead"),
                &[],
            ),
        ],
        1,
    )
    .await;
    s.a_day_later().await;
    let report = s.check().await;
    assert_eq!(report["expectation"]["status"], "met", "{report}");
    assert_eq!(report["counters"]["albums_requested"], 1, "{report}");
    assert_eq!(report["counters"]["albums_capped"], 0, "{report}");
    let mia = s.requests(&s.m.mia).await;
    assert_eq!(mia.len(), 1, "{mia:?}");
    assert_eq!(mia[0]["titleId"], RADIOHEAD);
    assert_eq!(album_ids(&mia[0]), [MOON_SHAPED_POOL]);
    // The album that waited is still new on the next check.
    s.a_day_later().await;
    let report = s.check().await;
    assert_eq!(report["counters"]["new_albums"], 1, "{report}");
}

/// The ids of "New from your artists" as `who` sees it.
async fn from_your_artists(s: &Setup, who: &Member) -> Vec<Value> {
    let res = s
        .as_member(who, get("/api/v1/discover/music/from_your_artists"))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["next"], Value::Null);
    res.body["items"].as_array().unwrap().clone()
}

/// "New from your artists" shows what the daily check reads and asks
/// for: the recent albums of the category's release types (nothing live,
/// no single, no compilation, nothing undated or old), with their status
/// (requested in the member's name), and only to followers.
#[tokio::test]
async fn new_from_your_artists_matches_what_the_daily_check_asks_for() {
    let s = setup().await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    s.announced().await;
    let report = s.check().await;
    assert_eq!(report["counters"]["albums_requested"], 1, "{report}");
    let requested: Vec<String> = s
        .requests(&s.m.mia)
        .await
        .iter()
        .flat_map(|r| {
            album_ids(r)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();

    let lane = from_your_artists(&s, &s.m.mia).await;
    let ids: Vec<&str> = lane.iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [MOON_SHAPED_POOL], "{lane:?}");
    for album in &requested {
        assert!(ids.contains(&album.as_str()), "{album} missing");
    }
    let card = &lane[0];
    assert_eq!(card["kind"], "album");
    assert_eq!(card["title"], "Next Album");
    assert_eq!(card["releaseDate"], "2099-03-01");
    assert_eq!(card["releaseType"], "album");
    assert_eq!(card["status"], "requested");
    assert_eq!(card["requestedByMe"], true);

    // Noah follows nobody: nothing; filters and later pages are refused
    // or empty.
    assert_eq!(from_your_artists(&s, &s.noah).await, Vec::<Value>::new());
    let res = s
        .as_member(
            &s.m.mia,
            get("/api/v1/discover/music/from_your_artists?page=2"),
        )
        .await;
    assert_eq!(res.body["items"], json!([]), "{}", res.raw);
    let res = s
        .as_member(
            &s.m.mia,
            get("/api/v1/discover/music/from_your_artists?genre=rock"),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
    let res = s
        .as_member(&s.m.mia, get("/api/v1/discover/movies/from_your_artists"))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
}

/// A new follow fills "New from your artists" right away: the deferred
/// recording reads the discography for the artist's picture anyway and
/// keeps the recent albums, before any daily check (the follow's first
/// check is held back here: noted as checked). Until a check asks for
/// them, its albums show as new.
#[tokio::test]
async fn the_deferred_recording_fills_new_from_your_artists() {
    let s = setup().await;
    s.announce().await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    sqlx::query("UPDATE follow SET checked_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')")
        .execute(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    s.m.env.drain().await;
    let (state, error, _) = s.last_run("follows.record").await;
    assert_eq!(state, "succeeded", "{error:?}");
    let lane = from_your_artists(&s, &s.m.mia).await;
    let ids: Vec<&str> = lane.iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [MOON_SHAPED_POOL], "{lane:?}");
    assert_eq!(lane[0]["status"], "new");
    assert_eq!(lane[0]["requestedByMe"], false);
    // Unfollowed: gone from the lane.
    let id = s.follows(&s.m.mia).await[0]["id"].as_i64().unwrap();
    let res = s
        .as_member(&s.m.mia, delete(&format!("/api/v1/follows/{id}")))
        .await;
    assert!(res.status.is_success(), "{}", res.raw);
    assert_eq!(from_your_artists(&s, &s.m.mia).await, Vec::<Value>::new());
}

/// Released albums lead "New from your artists", newest first; the
/// announced ones follow, soonest first, and a date known only to the
/// month or year says so (`releaseDatePrecision`) instead of passing for
/// its first day.
#[tokio::test]
async fn new_from_your_artists_shows_released_first_and_partial_dates_as_known() {
    let s = setup_at_wall_clock_with(
        json!({ "releaseTypes": ["album"], "excludedSecondaryTypes": [] }),
    )
    .await;
    let today = s.m.env.app.clock.now().date_naive();
    let ago = |days| (today - chrono::TimeDelta::days(days)).to_string();
    let rg = |id: &str, title: &str, date: &str| {
        json!({
            "id": id, "title": title, "first-release-date": date,
            "primary-type": "Album", "secondary-types": [], "disambiguation": "",
        })
    };
    s.discography(&[
        rg(OK_COMPUTER, "Older", &ago(25)),
        rg(MOON_SHAPED_POOL, "Day", "2099-03-01"),
        rg(LIVE, "Month", "2099-02"),
        rg(SINGLE, "Recent", &ago(10)),
        rg(COMPILATION, "Year", "2099"),
    ])
    .await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    s.m.env.drain().await;

    let lane = from_your_artists(&s, &s.m.mia).await;
    let titles: Vec<&str> = lane.iter().map(|c| c["title"].as_str().unwrap()).collect();
    assert_eq!(
        titles,
        ["Recent", "Older", "Year", "Month", "Day"],
        "{lane:?}"
    );
    let dated = |title: &str| {
        let card = lane.iter().find(|c| c["title"] == title).unwrap();
        (
            card["releaseDate"].clone(),
            card["releaseDatePrecision"].clone(),
        )
    };
    assert_eq!(dated("Year"), (json!("2099-01-01"), json!("year")));
    assert_eq!(dated("Month"), (json!("2099-02-01"), json!("month")));
    assert_eq!(dated("Day"), (json!("2099-03-01"), Value::Null));
    assert_eq!(dated("Recent"), (json!(ago(10)), Value::Null));
}

/// Following an artist Starr knows already (here from Noah's request)
/// fills "New from your artists" at once: the follow is stored from the
/// database alone, `follows.record` keeps the artist's recent albums and
/// the follow's first check asks for what is new right away.
#[tokio::test]
async fn following_a_known_artist_fills_new_from_your_artists_at_once() {
    let s = setup().await;
    s.announce().await;
    let res = s
        .as_member(
            &s.noah,
            post(
                "/api/v1/requests",
                json!({ "kind": "artist", "titleId": RADIOHEAD, "albums": [OK_COMPUTER] }),
            ),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    // The daily check ran just now: the next one is an hour away.
    s.check().await;
    s.m.env.drain().await;
    let checks = s.runs("follows.check").await;
    let records = s.runs("follows.record").await;

    let asked = s.musicbrainz_requests().await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    assert_eq!(s.musicbrainz_requests().await, asked, "no catalog read");
    s.m.env.drain().await;

    assert_eq!(s.runs("follows.record").await, records + 1);
    let (state, error, _) = s.last_run("follows.record").await;
    assert_eq!(state, "succeeded", "{error:?}");
    // The new follow is checked at once, not at the next hourly run.
    assert_eq!(s.runs("follows.check").await, checks + 1, "checked at once");
    let lane = from_your_artists(&s, &s.m.mia).await;
    let ids: Vec<&str> = lane.iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [MOON_SHAPED_POOL], "{lane:?}");
    assert_eq!(lane[0]["status"], "requested");
    let mia = s.requests(&s.m.mia).await;
    assert_eq!(mia.len(), 1, "{mia:?}");
    assert_eq!(album_ids(&mia[0]), [MOON_SHAPED_POOL]);

    // Following again changes nothing, reads and checks nothing.
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::OK);
    s.m.env.drain().await;
    assert_eq!(s.runs("follows.record").await, records + 1);
    assert_eq!(s.runs("follows.check").await, checks + 1);
}

/// The same for a follow started while requesting albums: the request
/// records the artist, the follow keeps its recent albums at once.
#[tokio::test]
async fn following_while_requesting_fills_new_from_your_artists_at_once() {
    let s = setup().await;
    s.announce().await;
    s.check().await;
    let records = s.runs("follows.record").await;
    let res = s
        .as_member(
            &s.noah,
            post(
                "/api/v1/requests",
                json!({ "kind": "artist", "titleId": RADIOHEAD, "albums": [OK_COMPUTER], "follow": true }),
            ),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    s.m.env.drain().await;
    assert_eq!(s.runs("follows.record").await, records + 1);
    let lane = from_your_artists(&s, &s.noah).await;
    let ids: Vec<&str> = lane.iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [MOON_SHAPED_POOL], "{lane:?}");
}

/// "New from your artists" whole: whether it is still catching up and
/// its albums.
async fn from_your_artists_page(s: &Setup, who: &Member) -> (bool, Vec<Value>) {
    let res = s
        .as_member(who, get("/api/v1/discover/music/from_your_artists"))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let catching_up = res.body.get("catchingUp").is_some_and(|v| v == true);
    (catching_up, res.body["items"].as_array().unwrap().clone())
}

/// The last `follows.record` run started over an hour ago: the schedule
/// enqueues the next one at the worker's next tick.
async fn record_due(s: &Setup) {
    sqlx::query("UPDATE run SET started_at = '2000-01-01T00:00:00Z' WHERE kind = 'follows.record'")
        .execute(s.m.env.app.state.db.pool())
        .await
        .unwrap();
}

/// After an upgrade, follows from before Starr kept recent albums (checked
/// daily, nothing kept) fill "New from your artists" with the next
/// scheduled `follows.record`, without waiting for their next check and
/// without asking for anything; until then the lane says it is catching
/// up instead of "nothing new".
#[tokio::test]
async fn follows_from_before_the_upgrade_fill_new_from_your_artists_at_once() {
    let s = setup().await;
    s.announce().await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    s.m.env.drain().await;
    s.check().await;
    let requests = s.requests(&s.m.mia).await;
    let checks = s.runs("follows.check").await;
    let records = s.runs("follows.record").await;
    // As the release before kept it: nothing.
    let db = s.m.env.app.state.db.pool();
    sqlx::query("DELETE FROM artist_release")
        .execute(db)
        .await
        .unwrap();
    sqlx::query("DELETE FROM artist_release_read")
        .execute(db)
        .await
        .unwrap();
    assert_eq!(
        from_your_artists_page(&s, &s.m.mia).await,
        (true, Vec::new())
    );

    record_due(&s).await;
    s.m.env.drain().await;

    assert_eq!(s.runs("follows.record").await, records + 1);
    let (state, error, report) = s.last_run("follows.record").await;
    assert_eq!(state, "succeeded", "{error:?}");
    let report: Value = serde_json::from_str(&report.unwrap()).unwrap();
    assert_eq!(report["counters"]["recent_albums_kept"], 1, "{report}");
    let (catching_up, lane) = from_your_artists_page(&s, &s.m.mia).await;
    assert!(!catching_up);
    let ids: Vec<&str> = lane.iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [MOON_SHAPED_POOL], "{lane:?}");
    assert_eq!(s.requests(&s.m.mia).await, requests, "nothing asked for");
    assert_eq!(s.runs("follows.check").await, checks, "no check ran");

    // Read once: the schedule has nothing more to do.
    record_due(&s).await;
    s.m.env.drain().await;
    assert_eq!(s.runs("follows.record").await, records + 1);
}

/// An artist whose discography the catalog no longer answers holds up
/// neither the lane nor the schedule: it is noted as read without albums
/// (its daily check keeps them once the catalog answers again).
#[tokio::test]
async fn an_artist_whose_albums_cannot_be_read_does_not_keep_the_lane_catching_up() {
    let s = setup().await;
    s.announce().await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    s.m.env.drain().await;
    let db = s.m.env.app.state.db.pool();
    for delete in [
        "DELETE FROM artist_release",
        "DELETE FROM artist_release_read",
        "DELETE FROM catalog_cache",
    ] {
        sqlx::query(delete).execute(db).await.unwrap();
    }
    // Nothing mounted any more: every discography read is refused.
    s.m.mb.reset().await;
    assert_eq!(
        from_your_artists_page(&s, &s.m.mia).await,
        (true, Vec::new())
    );
    let records = s.runs("follows.record").await;

    record_due(&s).await;
    s.m.env.drain().await;
    assert_eq!(s.runs("follows.record").await, records + 1);
    let (state, error, _) = s.last_run("follows.record").await;
    assert_eq!(state, "succeeded", "{error:?}");
    assert_eq!(
        from_your_artists_page(&s, &s.m.mia).await,
        (false, Vec::new())
    );
    record_due(&s).await;
    s.m.env.drain().await;
    assert_eq!(s.runs("follows.record").await, records + 1);
}

/// An artist with nothing recent is read all the same: the lane says
/// "nothing new" once it was, "catching up" before.
#[tokio::test]
async fn an_artist_with_nothing_recent_is_read_all_the_same() {
    let s = setup().await;
    let rg = json!({
        "id": OK_COMPUTER, "title": "OK Computer", "first-release-date": "1997-05-21",
        "primary-type": "Album", "secondary-types": [], "disambiguation": "",
    });
    s.discography(&[rg]).await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    assert_eq!(
        from_your_artists_page(&s, &s.m.mia).await,
        (true, Vec::new())
    );
    s.m.env.drain().await;
    assert_eq!(
        from_your_artists_page(&s, &s.m.mia).await,
        (false, Vec::new())
    );
    // Noah follows nobody: nothing to catch up on.
    assert_eq!(
        from_your_artists_page(&s, &s.noah).await,
        (false, Vec::new())
    );
}

/// `MusicBrainz` down from now on: every request answers 503 at once, and
/// what the catalog cache held has expired.
async fn outage(s: &Setup) {
    s.m.mb.reset().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(503))
        .mount(&s.m.mb)
        .await;
    sqlx::query("DELETE FROM catalog_cache")
        .execute(s.m.env.app.state.db.pool())
        .await
        .unwrap();
}

/// While `MusicBrainz` is down (and no Deezer stands in), the page of an
/// artist Starr has stored answers from what it stored: the name, the
/// picture and the recent albums it keeps, marked `stored`, so the member
/// can follow (albums are not requested from it). An artist Starr has
/// stored nothing of fails as before.
#[tokio::test]
async fn a_stored_artist_page_answers_while_the_catalog_is_down() {
    const UNKNOWN: &str = "0f1e2d3c-4b5a-4968-8776-655443322110";
    let s = setup().await;
    s.announce().await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    sqlx::query("UPDATE follow SET checked_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')")
        .execute(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    s.m.env.drain().await;
    let (state, error, _) = s.last_run("follows.record").await;
    assert_eq!(state, "succeeded", "{error:?}");
    let poster = s.follows(&s.m.mia).await[0]["poster"].clone();
    assert!(poster.is_string(), "{poster}");
    outage(&s).await;

    for url in [
        format!("/api/v1/artists/{RADIOHEAD}"),
        format!("/api/v1/artists/{RADIOHEAD}?all=true"),
    ] {
        let res = s.as_member(&s.noah, get(&url)).await;
        assert_eq!(res.status, StatusCode::OK, "{url}: {}", res.raw);
        let artist = &res.body;
        assert_eq!(artist["id"], RADIOHEAD);
        assert_eq!(artist["fallback"], "stored");
        assert_eq!(artist["name"], "Radiohead");
        assert_eq!(artist["cover"], poster);
        let ids: Vec<&str> = artist["albums"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, [MOON_SHAPED_POOL], "{artist}");
        assert_eq!(artist["albums"][0]["inDefaultView"], true);
        // Music takes requests: the page offers Follow.
        assert_eq!(artist["requestable"], true);
        assert_eq!(artist["showAll"], false);
        assert_eq!(artist["genres"], json!([]));
        assert_eq!(artist["attributions"], json!([]));
        assert_eq!(artist["musicbrainzMatch"], Value::Null);
    }
    let res = s.follow(&s.noah).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);

    // Nothing stored: the page fails as the catalog did.
    let res = s
        .as_member(&s.noah, get(&format!("/api/v1/artists/{UNKNOWN}")))
        .await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.raw);
    assert_eq!(res.code(), "catalog.unavailable");
}

/// Only an outage brings up the stored page: an artist the catalog no
/// longer knows is "not found", stored or not.
#[tokio::test]
async fn a_stored_artist_the_catalog_no_longer_knows_is_not_found() {
    let s = setup().await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    s.m.env.drain().await;
    let (state, error, _) = s.last_run("follows.record").await;
    assert_eq!(state, "succeeded", "{error:?}");
    s.m.mb.reset().await;
    sqlx::query("DELETE FROM catalog_cache")
        .execute(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(404).set_body_string(r#"{"error":"Not Found"}"#))
        .mount(&s.m.mb)
        .await;
    let res = s
        .as_member(&s.m.mia, get(&format!("/api/v1/artists/{RADIOHEAD}")))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    assert_eq!(res.code(), "catalog.not_found");
}

/// An artist first followed during the outage is known by the name the
/// page sent: their page answers from that (no albums yet) for the member
/// who sent it, and only for them (nobody else reads a name a member
/// chose). `follows.record` records the artist once `MusicBrainz`
/// answers again.
#[tokio::test]
async fn an_artist_followed_during_the_outage_has_a_page_and_is_recorded_later() {
    let s = setup().await;
    outage(&s).await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    s.m.env.drain().await;
    let (state, _, _) = s.last_run("follows.record").await;
    assert_eq!(state, "failed");

    let res = s
        .as_member(&s.m.mia, get(&format!("/api/v1/artists/{RADIOHEAD}")))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["fallback"], "stored");
    assert_eq!(res.body["name"], "Radiohead");
    assert_eq!(res.body["albums"], json!([]));
    assert_eq!(res.body["cover"], Value::Null);
    assert_eq!(res.body["requestable"], true);
    let res = s
        .as_member(&s.noah, get(&format!("/api/v1/artists/{RADIOHEAD}")))
        .await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.raw);
    // The follow itself never needed the page.
    assert_eq!(s.follow(&s.noah).await.status, StatusCode::CREATED);

    // MusicBrainz answers again; the queue's retry records the artist.
    s.m.mb.reset().await;
    Mock::given(path(format!("/ws/2/artist/{RADIOHEAD}")))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(fixture("ws2/artist_radiohead.json")),
        )
        .mount(&s.m.mb)
        .await;
    s.announce().await;
    sqlx::query("UPDATE job SET run_after = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 second')")
        .execute(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    s.m.env.drain().await;
    let (state, error, report) = s.last_run("follows.record").await;
    assert_eq!(state, "succeeded", "{error:?}");
    let report: Value = serde_json::from_str(&report.unwrap()).unwrap();
    assert_eq!(report["counters"]["recorded"], 1, "{report}");
    for who in [&s.m.mia, &s.noah] {
        let follows = s.follows(who).await;
        assert_eq!(follows.as_array().unwrap().len(), 1, "{follows}");
        assert_eq!(follows[0]["title"], "Radiohead");
    }
}

/// An album of Radiohead's discography first released on `date`.
fn album_on(id: &str, title: &str, date: &str) -> Value {
    json!({
        "id": id, "title": title, "first-release-date": date,
        "primary-type": "Album", "secondary-types": [], "disambiguation": "",
    })
}

/// The day `days` before today (wall clock), as `MusicBrainz` writes it.
fn days_ago(days: i64) -> String {
    (chrono::Utc::now().date_naive() - chrono::TimeDelta::days(days)).to_string()
}

/// The date cutoff of an artist follow starting now on the app's clock:
/// the day before the last 30 days.
fn artist_cutoff(s: &Setup) -> String {
    (s.m.env.app.clock.now().date_naive() - chrono::TimeDelta::days(31)).to_string()
}

/// A new artist follow also asks for what was first released in the last
/// 30 days (20 days ago yes, 40 days ago no), right after following
/// rather than at a check up to an hour later, so "New from your
/// artists" shows it as requested and never offers it.
#[tokio::test]
async fn a_new_follow_asks_for_the_last_thirty_days_at_once() {
    let s = setup_at_wall_clock().await;
    s.discography(&[
        album_on(OK_COMPUTER, "Forty days", &days_ago(40)),
        album_on(MOON_SHAPED_POOL, "Twenty days", &days_ago(20)),
    ])
    .await;
    // The daily check ran just now: the next scheduled one is an hour away.
    s.check().await;
    let checks = s.runs("follows.check").await;

    let res = s.follow(&s.m.mia).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    assert_eq!(res.body["knownThrough"], artist_cutoff(&s).as_str());
    s.m.env.drain().await;

    assert_eq!(s.runs("follows.check").await, checks + 1, "checked at once");
    let mia = s.requests(&s.m.mia).await;
    assert_eq!(mia.len(), 1, "{mia:?}");
    assert_eq!(album_ids(&mia[0]), [MOON_SHAPED_POOL]);
    assert_eq!(mia[0]["follow"], true);
    let lane = from_your_artists(&s, &s.m.mia).await;
    let ids: Vec<&str> = lane.iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [MOON_SHAPED_POOL], "{lane:?}");
    assert_eq!(lane[0]["status"], "requested");
    assert_eq!(lane[0]["requestedByMe"], true);

    // Asked once: the next day's check asks for nothing again.
    s.a_day_later().await;
    let report = s.check().await;
    assert_eq!(report["counters"]["requests_created"], 0, "{report}");
}

/// Following while requesting starts the follow 30 days back as well:
/// the album asked for by hand is not asked again, the other recent one is.
#[tokio::test]
async fn following_while_requesting_asks_for_the_other_recent_albums() {
    let s = setup_at_wall_clock().await;
    s.discography(&[
        album_on(OK_COMPUTER, "Ten days", &days_ago(10)),
        album_on(MOON_SHAPED_POOL, "Twenty days", &days_ago(20)),
    ])
    .await;
    let res = s
        .as_member(
            &s.noah,
            post(
                "/api/v1/requests",
                json!({ "kind": "artist", "titleId": RADIOHEAD, "albums": [OK_COMPUTER], "follow": true }),
            ),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    assert_eq!(
        s.follows(&s.noah).await[0]["knownThrough"],
        artist_cutoff(&s).as_str()
    );
    s.m.env.drain().await;
    let noah = s.requests(&s.noah).await;
    let mut asked: Vec<&str> = noah.iter().flat_map(album_ids).collect();
    asked.sort_unstable();
    let mut expected = vec![OK_COMPUTER, MOON_SHAPED_POOL];
    expected.sort_unstable();
    assert_eq!(asked, expected, "{noah:?}");
}

/// A follow from before the update keeps its date: nothing older is asked
/// for after the fact.
#[tokio::test]
async fn a_follow_from_before_keeps_its_date() {
    let s = setup_at_wall_clock().await;
    s.discography(&[album_on(MOON_SHAPED_POOL, "Twenty days", &days_ago(20))])
        .await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    // As the release before stored it: from the day of following, a
    // week ago.
    let followed = days_ago(7);
    sqlx::query("UPDATE follow SET known_through = ?")
        .bind(&followed)
        .execute(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    s.m.env.drain().await;
    let report = s.check().await;
    assert_eq!(report["counters"]["requests_created"], 0, "{report}");
    s.a_day_later().await;
    let report = s.check().await;
    assert_eq!(report["counters"]["requests_created"], 0, "{report}");
    assert_eq!(s.requests(&s.m.mia).await, Vec::<Value>::new());
    assert_eq!(
        s.follows(&s.m.mia).await[0]["knownThrough"],
        followed.as_str()
    );
}

/// Following again after unfollowing starts 30 days back again, also
/// for a follow from before the update; what the member asked for before
/// is not asked again.
#[tokio::test]
async fn following_again_starts_thirty_days_back_and_skips_what_was_asked_for() {
    let s = setup_at_wall_clock().await;
    s.discography(&[album_on(MOON_SHAPED_POOL, "Twenty days", &days_ago(20))])
        .await;
    let unfollow = || async {
        let id = s.follows(&s.m.mia).await[0]["id"].as_i64().unwrap();
        let res = s
            .as_member(&s.m.mia, delete(&format!("/api/v1/follows/{id}")))
            .await;
        assert!(res.status.is_success(), "{}", res.raw);
    };
    // A follow from before the update (from a week ago on) asks for
    // nothing older.
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    sqlx::query("UPDATE follow SET known_through = ?")
        .bind(days_ago(7))
        .execute(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    s.m.env.drain().await;
    assert_eq!(s.requests(&s.m.mia).await, Vec::<Value>::new());

    // Following again is a new follow: 30 days back.
    unfollow().await;
    let res = s.follow(&s.m.mia).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    assert_eq!(res.body["knownThrough"], artist_cutoff(&s).as_str());
    s.m.env.drain().await;
    let mia = s.requests(&s.m.mia).await;
    assert_eq!(mia.len(), 1, "{mia:?}");
    assert_eq!(album_ids(&mia[0]), [MOON_SHAPED_POOL]);

    // And again: asked once, never again.
    unfollow().await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    s.m.env.drain().await;
    assert_eq!(s.requests(&s.m.mia).await.len(), 1);
}

/// A new follow whose immediate first check cannot read the catalog stays
/// due: the next hourly check asks for its recent albums once `MusicBrainz`
/// answers again, not a day later.
#[tokio::test]
async fn a_first_check_while_the_catalog_is_down_is_tried_again_by_the_next_run() {
    let s = setup_at_wall_clock().await;
    // MusicBrainz fails with a server error (no pause asked for).
    s.m.mb.reset().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(502))
        .mount(&s.m.mb)
        .await;
    assert_eq!(s.follow(&s.m.mia).await.status, StatusCode::CREATED);
    s.m.env.drain().await;
    let (_, _, report) = s.last_run("follows.check").await;
    let report: Value = serde_json::from_str(&report.unwrap()).unwrap();
    assert_eq!(report["failed"], 1, "{report}");
    let (checked,): (Option<String>,) = sqlx::query_as("SELECT checked_at FROM follow")
        .fetch_one(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    assert_eq!(checked, None, "still due");

    // MusicBrainz answers again; the next hourly run asks for the album.
    s.m.mb.reset().await;
    Mock::given(path(format!("/ws/2/artist/{RADIOHEAD}")))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(fixture("ws2/artist_radiohead.json")),
        )
        .mount(&s.m.mb)
        .await;
    s.discography(&[album_on(MOON_SHAPED_POOL, "Twenty days", &days_ago(20))])
        .await;
    let report = s.check().await;
    assert_eq!(report["counters"]["requests_created"], 1, "{report}");
    let mia = s.requests(&s.m.mia).await;
    assert_eq!(album_ids(&mia[0]), [MOON_SHAPED_POOL]);
    let (checked,): (Option<String>,) = sqlx::query_as("SELECT checked_at FROM follow")
        .fetch_one(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    assert!(checked.is_some(), "checked now");
}

// --------------------------------------------- starter follows (invitations)

/// An artist `MusicBrainz` (the fake) does not know.
const UNKNOWN_ARTIST: &str = "0f0e0d0c-0b0a-4908-8706-050403020100";

fn music_auto() -> Value {
    json!([{ "category": "music", "enabled": true, "requestMode": "auto" }])
}

/// Create an invitation for "kim" with `artists`; its token.
async fn invite_with(s: &Setup, artists: Value) -> String {
    let res =
        s.m.admin(post(
            "/api/v1/invitations",
            json!({ "username": "kim", "entitlements": music_auto(), "artists": artists }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let url = res.body["link"]["url"].as_str().unwrap();
    url.rsplit('/').next().unwrap().to_owned()
}

async fn accept(s: &Setup, token: &str) -> TestResponse {
    post(
        &format!("/api/v1/invitations/{token}/accept"),
        json!({ "email": "kim@example.org", "password": "a long enough password" }),
    )
    .send(&s.m.env.app)
    .await
}

async fn queued(s: &Setup, kind: &str) -> i64 {
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM job WHERE kind = ?")
        .bind(kind)
        .fetch_one(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    n
}

/// Accepting an invitation with artists follows them in the new member's
/// name like a follow made by hand: same cutoff, recent albums asked for
/// at once in the member's mode, each ended by the member. An MBID the
/// catalog does not know breaks nothing, and nothing happens twice.
#[tokio::test]
async fn accepting_an_invitation_follows_its_artists() {
    let s = setup_at_wall_clock().await;
    s.discography(&[
        album_on(OK_COMPUTER, "Forty days", &days_ago(40)),
        album_on(MOON_SHAPED_POOL, "Twenty days", &days_ago(20)),
    ])
    .await;
    // Duplicates collapse, whatever their case.
    let token = invite_with(
        &s,
        json!([
            { "id": RADIOHEAD, "name": "Radiohead" },
            { "id": UNKNOWN_ARTIST },
            { "id": RADIOHEAD.to_uppercase() },
        ]),
    )
    .await;
    let list = s.m.admin(get("/api/v1/invitations")).await;
    assert_eq!(list.body[0]["presetArtistCount"], 2, "{}", list.raw);
    let preview = get(&format!("/api/v1/invitations/{token}"))
        .send(&s.m.env.app)
        .await;
    assert_eq!(preview.body["presetArtistCount"], 2, "{}", preview.raw);

    let before = s.musicbrainz_requests().await;
    let res = accept(&s, &token).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    assert_eq!(s.musicbrainz_requests().await, before, "no catalog read");
    assert_eq!(queued(&s, "follows.record").await, 1);
    assert_eq!(queued(&s, "follows.check").await, 1);
    let kim = Member {
        id: res.body["id"].as_i64().unwrap_or_default(),
        cookie: res.session_cookie().unwrap(),
    };
    let follows = s.follows(&kim).await;
    assert_eq!(follows.as_array().unwrap().len(), 2, "{follows}");
    for follow in follows.as_array().unwrap() {
        assert_eq!(follow["kind"], "artist");
        assert_eq!(follow["knownThrough"], artist_cutoff(&s).as_str());
    }

    s.m.env.drain().await;
    let asked = s.requests(&kim).await;
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(album_ids(&asked[0]), [MOON_SHAPED_POOL]);
    assert_eq!(asked[0]["follow"], true);

    // Single use: nothing is followed twice.
    assert_eq!(accept(&s, &token).await.code(), "invitation.used");
    assert_eq!(s.follows(&kim).await.as_array().unwrap().len(), 2);

    // Ordinary follows: the member ends them.
    let id = s.follows(&kim).await[0]["id"].as_i64().unwrap();
    let res = s
        .as_member(&kim, delete(&format!("/api/v1/follows/{id}")))
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);

    // The audit log counts the artists and never names them.
    let audit: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT action, target, details FROM audit_log WHERE action LIKE 'invitation.%' OR action = 'follow.create'",
    )
    .fetch_all(s.m.env.app.state.db.pool())
    .await
    .unwrap();
    let text = format!("{audit:?}");
    assert!(
        !text.contains("Radiohead") && !text.contains(RADIOHEAD),
        "{text}"
    );
    for (action, _, details) in &audit {
        let details: Value = serde_json::from_str(details.as_deref().unwrap()).unwrap();
        let key = match action.as_str() {
            "invitation.created" => "artists",
            _ => "artistsFollowed",
        };
        assert_eq!(details[key], 2, "{action}: {details}");
    }
    assert_eq!(audit.len(), 2, "{text}");
}

/// Music switched off between invitation and acceptance: the follows are
/// stored all the same and ask for music once it is back.
#[tokio::test]
async fn starter_follows_survive_music_not_being_ready() {
    let s = setup_at_wall_clock().await;
    s.discography(&[album_on(MOON_SHAPED_POOL, "Twenty days", &days_ago(20))])
        .await;
    let token = invite_with(&s, json!([{ "id": RADIOHEAD }])).await;
    let switch = |on: bool| {
        s.m.admin(common::services::patch(
            "/api/v1/categories/music",
            json!({ "enabled": on }),
        ))
    };
    assert_eq!(switch(false).await.status, StatusCode::OK);
    let res = accept(&s, &token).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let kim = Member {
        id: 0,
        cookie: res.session_cookie().unwrap(),
    };
    s.m.env.drain().await;
    assert_eq!(s.follows(&kim).await.as_array().unwrap().len(), 1);
    assert_eq!(s.requests(&kim).await, Vec::<Value>::new());

    // Skipped while music was off, so due again a day later.
    assert_eq!(switch(true).await.status, StatusCode::OK);
    s.a_day_later().await;
    s.check().await;
    assert_eq!(s.requests(&kim).await.len(), 1);
}

/// Follows that cannot be stored never block the new member's sign-in.
#[tokio::test]
async fn a_failure_to_store_starter_follows_does_not_block_acceptance() {
    let s = setup().await;
    let token = invite_with(
        &s,
        json!([{ "id": RADIOHEAD, "name": "Refused" }, { "id": UNKNOWN_ARTIST, "name": "Kept" }]),
    )
    .await;
    // One artist's follow cannot be stored; the other's can.
    sqlx::query(
        "CREATE TRIGGER no_follow BEFORE INSERT ON follow
         WHEN (SELECT title FROM catalog_item WHERE id = NEW.catalog_item_id) = 'Refused'
         BEGIN SELECT raise(ABORT, 'no'); END",
    )
    .execute(s.m.env.app.state.db.pool())
    .await
    .unwrap();
    let res = accept(&s, &token).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let kim = Member {
        id: 0,
        cookie: res.session_cookie().unwrap(),
    };
    let follows = s.follows(&kim).await;
    assert_eq!(follows.as_array().unwrap().len(), 1, "{follows}");
    assert_eq!(follows[0]["title"], "Kept");
    let (details,): (String,) =
        sqlx::query_as("SELECT details FROM audit_log WHERE action = 'invitation.accepted'")
            .fetch_one(s.m.env.app.state.db.pool())
            .await
            .unwrap();
    let details: Value = serde_json::from_str(&details).unwrap();
    assert_eq!(details["artistsFollowed"], 1, "{details}");
}

#[tokio::test]
async fn an_invitation_with_artists_needs_music_and_valid_ids() {
    let s = setup().await;
    let many: Vec<Value> = (0..101)
        .map(|n| json!({ "id": format!("00000000-0000-4000-8000-{n:012}") }))
        .collect();
    let one = json!([{ "id": RADIOHEAD }]);
    let movies = json!([{ "category": "movies", "enabled": true, "requestMode": "auto" }]);
    let music_off = json!([{ "category": "music", "enabled": false, "requestMode": "auto" }]);
    for (entitlements, artists, code) in [
        (movies, one.clone(), "invitations.artists_not_entitled"),
        (music_off, one, "invitations.artists_not_entitled"),
        (
            music_auto(),
            json!([{ "id": RADIOHEAD }, { "id": "radiohead" }]),
            "invitations.artists_invalid",
        ),
        (music_auto(), json!(many), "invitations.artists_too_many"),
    ] {
        let res =
            s.m.admin(post(
                "/api/v1/invitations",
                json!({ "entitlements": entitlements, "artists": artists }),
            ))
            .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
        assert_eq!(res.code(), code, "{}", res.raw);
    }
    // The cap counts artists, not lines.
    let mut repeated = many[..100].to_vec();
    repeated.push(many[0].clone());
    let res =
        s.m.admin(post(
            "/api/v1/invitations",
            json!({ "entitlements": music_auto(), "artists": repeated }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    assert_eq!(res.body["invitation"]["presetArtistCount"], 100);
}

/// Admins search artists to pick for an invitation; members cannot use it.
#[tokio::test]
async fn admins_search_artists_by_name() {
    let s = setup().await;
    let path = "/api/v1/catalog/artists?query=radiohead";
    let res = s.m.admin(get(path)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body[0]["id"], RADIOHEAD, "{}", res.raw);
    assert_eq!(res.body[0]["name"], "Radiohead");
    assert!(res.body[0]["disambiguation"].is_null(), "{}", res.raw);
    assert_eq!(res.body[1]["disambiguation"], "US tribute act");
    let blank = s.m.admin(get("/api/v1/catalog/artists?query=%20")).await;
    assert_eq!(blank.body, json!([]));
    let long = format!("/api/v1/catalog/artists?query={}", "a".repeat(201));
    assert_eq!(
        s.m.admin(get(&long)).await.code(),
        "validation.search_query"
    );
    let res = s.as_member(&s.m.mia, get(path)).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);

    sqlx::query("DELETE FROM service_instance WHERE adapter_type = 'musicbrainz'")
        .execute(s.m.env.app.state.db.pool())
        .await
        .unwrap();
    let res = s.m.admin(get(path)).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "catalog.no_artist_search");
}

/// A music server (fake) with `tracks` of the 14 tracks of the album the follow
/// is about to find, read by Starr; the album's own page at `MusicBrainz`
/// answers with `status`.
async fn partly_on_the_server(s: &Setup, tracks: u32, status: u16) -> MockServer {
    let (navidrome, server) = fake_navidrome().await;
    navidrome
        .state()
        .scan("nd-1", "Next Album", Some(MOON_SHAPED_POOL), tracks);
    let res =
        s.m.admin(post(
            "/api/v1/services",
            json!({ "adapterType": "navidrome", "name": "Navidrome", "baseUrl": server.uri(),
                    "username": ND_USER, "password": ND_PASSWORD }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    let res =
        s.m.admin(post(
            "/api/v1/categories/music/roles",
            json!({ "kind": "consume", "serviceId": res.body["service"]["id"] }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    s.m.env.drain().await;
    let res =
        s.m.admin(post("/api/v1/jobs/inventory.sync/trigger", json!({})))
            .await;
    assert!(res.status.is_success(), "{}", res.raw);
    s.m.env.drain().await;
    s.album_answers(status, 2).await;
    server
}

impl Setup {
    /// `MusicBrainz` answers for the followed artist's new album alone (14
    /// tracks), which its discography says nothing of.
    async fn album_answers(&self, status: u16, priority: u8) {
        let album = fixture("ws2/release_group_ok_computer.json")
            .replace(OK_COMPUTER, MOON_SHAPED_POOL)
            .replace("OK Computer", "Next Album");
        Mock::given(path(format!("/ws/2/release-group/{MOON_SHAPED_POOL}")))
            .respond_with(ResponseTemplate::new(status).set_body_string(album))
            .with_priority(priority)
            .mount(&self.m.mb)
            .await;
    }
}

/// Two songs of a new album are on the server before the rest: the follow
/// still asks for it, as the album's page says "partly available".
#[tokio::test]
async fn a_new_album_partly_on_the_server_is_requested() {
    let s = setup().await;
    let _server = partly_on_the_server(&s, 2, 200).await;
    assert_eq!(s.follow(&s.noah).await.status, StatusCode::CREATED);
    s.announced().await;
    let report = s.check().await;
    assert_eq!(report["counters"]["albums_requested"], 1, "{report}");
    let requests = s.requests(&s.noah).await;
    assert_eq!(album_ids(&requests[0]), [MOON_SHAPED_POOL]);
}

/// All of it is there: nothing is requested, and `MusicBrainz` is asked for
/// the number of tracks once.
#[tokio::test]
async fn a_new_album_completely_on_the_server_is_not_requested() {
    let s = setup().await;
    let _server = partly_on_the_server(&s, 14, 200).await;
    assert_eq!(s.follow(&s.noah).await.status, StatusCode::CREATED);
    s.announced().await;
    for _ in 0..2 {
        let report = s.check().await;
        assert_eq!(report["counters"]["albums_requested"], 0, "{report}");
        s.a_day_later().await;
    }
    assert_eq!(s.requests(&s.noah).await.len(), 0);
    let asked = s.m.mb.received_requests().await.unwrap();
    let asked = asked
        .iter()
        .filter(|r| r.url.path().ends_with(MOON_SHAPED_POOL))
        .count();
    assert_eq!(asked, 1);
}

/// How many tracks it should have cannot be read now: nothing is ordered
/// that may be there, and nothing is forgotten either.
#[tokio::test]
async fn an_album_that_cannot_be_counted_waits_for_the_next_check() {
    let s = setup().await;
    let _server = partly_on_the_server(&s, 2, 500).await;
    assert_eq!(s.follow(&s.noah).await.status, StatusCode::CREATED);
    s.announced().await;
    let report = s.check().await;
    assert_eq!(report["counters"]["albums_requested"], 0, "{report}");
    assert_eq!(s.requests(&s.noah).await.len(), 0);
    s.album_answers(200, 1).await;
    s.a_day_later().await;
    let report = s.check().await;
    assert_eq!(report["counters"]["albums_requested"], 1, "{report}");
}

/// The same for a followed label, whose list counts no tracks either.
#[tokio::test]
async fn a_labels_new_album_partly_on_the_server_is_requested() {
    let s = setup().await;
    let _server = partly_on_the_server(&s, 2, 200).await;
    s.label_lists(&[], 3).await;
    assert_eq!(s.follow_label(&s.noah).await.status, StatusCode::CREATED);
    s.m.env.drain().await;
    s.label_announces(false).await;
    s.a_day_later().await;
    let report = s.check().await;
    assert_eq!(report["counters"]["albums_requested"], 1, "{report}");
    assert_eq!(album_ids(&s.requests(&s.noah).await[0]), [MOON_SHAPED_POOL]);
}

/// While `MusicBrainz` does not answer for it, a label's album waits too.
#[tokio::test]
async fn a_labels_album_that_cannot_be_counted_is_not_requested() {
    let s = setup().await;
    let _server = partly_on_the_server(&s, 2, 500).await;
    s.label_lists(&[], 3).await;
    assert_eq!(s.follow_label(&s.noah).await.status, StatusCode::CREATED);
    s.m.env.drain().await;
    s.label_announces(false).await;
    s.a_day_later().await;
    let report = s.check().await;
    assert_eq!(report["counters"]["new_albums"], 1, "{report}");
    assert_eq!(report["counters"]["albums_requested"], 0, "{report}");
}

#[tokio::test]
async fn a_labels_new_album_completely_on_the_server_is_not_requested() {
    let s = setup().await;
    let _server = partly_on_the_server(&s, 14, 200).await;
    s.label_lists(&[], 3).await;
    assert_eq!(s.follow_label(&s.noah).await.status, StatusCode::CREATED);
    s.m.env.drain().await;
    s.label_announces(false).await;
    s.a_day_later().await;
    for new in [1, 0] {
        let report = s.check().await;
        // Once counted, it is not even new any more.
        assert_eq!(report["counters"]["new_albums"], new, "{report}");
        assert_eq!(report["counters"]["albums_requested"], 0, "{report}");
        s.a_day_later().await;
    }
}
