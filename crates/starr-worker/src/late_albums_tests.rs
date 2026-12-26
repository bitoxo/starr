//! Albums Lidarr's metadata does not know yet, against a fake Lidarr: the
//! submission waits and is tried again daily, quietly, until Lidarr knows
//! the album or the days are over; only then do the admins hear of it.

use chrono::TimeDelta;
use starr_core::notifications::NotificationKind;
use starr_core::requests::METADATA_WAIT_DAYS;
use starr_db::notifications::Stream;

use super::*;

const RADIOHEAD: &str = "a74b1b7f-71a5-4011-9441-d0b5e4122711";
const OK_COMPUTER: &str = "b1392450-e666-3926-a536-22c65f834433";
/// In `MusicBrainz`, not (yet) in Lidarr's metadata.
const LATE: &str = "0bad0000-0000-4000-8000-000000000001";
/// Another one, ordered after OK Computer (written only after it).
const LATER: &str = "fbad0000-0000-4000-8000-000000000002";
const ARTIST_ID: i64 = 9;

fn lidarr(name: &str) -> Value {
    fixture("lidarr", "3.1.6.5079", name)
}

/// What the fake Lidarr holds and was asked.
#[derive(Default)]
struct LidarrState {
    artist: Option<Value>,
    albums: Vec<Value>,
    /// Lidarr's metadata knows the late album now.
    late_known: bool,
    /// Release groups posted (`POST /album`).
    posted: Vec<String>,
    /// Answer everything but the status with this.
    fail_with: Option<u16>,
    /// Other albums Lidarr's metadata knows.
    known: Vec<String>,
    /// Entries of the queue.
    queue: Vec<Value>,
    /// Commands (searches) posted, the refused ones included.
    commands: Vec<Value>,
    /// Answer commands with this.
    fail_commands: Option<u16>,
    /// Refuse the commands for these albums with a 400.
    refuse: Vec<i64>,
    /// Another version than the recorded one.
    version: Option<&'static str>,
    /// Switch the album off once its queue was read, as an admin might
    /// between a sync's look at it and the search.
    switch_off_after_queue: bool,
}

/// A small stateful Lidarr: the add creates the embedded artist, album
/// lookups answer from the derived fixture, the late album with `[]` until
/// its metadata arrives.
#[derive(Clone, Default)]
struct FakeLidarr(Arc<Mutex<LidarrState>>);

impl FakeLidarr {
    fn with(&self, f: impl FnOnce(&mut LidarrState)) {
        f(&mut self.0.lock().unwrap());
    }

    async fn start(&self) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(self.clone())
            .mount(&server)
            .await;
        server
    }
}

/// Lidarr's metadata for album `rg` (OK Computer's, renamed).
fn lookup(rg: &str) -> Value {
    let mut found = lidarr("album_lookup_ok_computer.json");
    found[0]["foreignAlbumId"] = json!(rg);
    found
}

impl Respond for FakeLidarr {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        if request
            .headers
            .get("x-api-key")
            .and_then(|v| v.to_str().ok())
            != Some(KEY)
        {
            return ResponseTemplate::new(401);
        }
        let ok = |v: Value| ResponseTemplate::new(200).set_body_json(v);
        let query = |name: &str| {
            request
                .url
                .query_pairs()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.into_owned())
        };
        let mut state = self.0.lock().unwrap();
        if let Some(status) = state.fail_with
            && request.url.path() != "/api/v1/system/status"
        {
            return ResponseTemplate::new(status);
        }
        let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        match (request.method.as_str(), request.url.path()) {
            ("GET", "/api/v1/system/status") => {
                let mut status = lidarr("recorded/system_status.json");
                if let Some(version) = state.version {
                    status["version"] = json!(version);
                }
                ok(status)
            }
            ("GET", "/api/v1/artist") => ok(json!(state.artist.iter().collect::<Vec<_>>())),
            ("GET", "/api/v1/album") => ok(json!(state.albums)),
            ("GET", "/api/v1/album/lookup") => {
                let term = query("term").unwrap_or_default();
                let rg = term.trim_start_matches("lidarr:");
                if rg == OK_COMPUTER
                    || (rg == LATE && state.late_known)
                    || state.known.iter().any(|k| k == rg)
                {
                    ok(lookup(rg))
                } else {
                    ok(json!([]))
                }
            }
            ("POST", "/api/v1/album") => {
                let rg = body["foreignAlbumId"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                if state.artist.is_none() {
                    let mut artist = body["artist"].clone();
                    artist["id"] = json!(ARTIST_ID);
                    state.artist = Some(artist);
                }
                let id = 100 + i64::try_from(state.albums.len()).unwrap();
                state.albums.push(json!({
                    "id": id,
                    "foreignAlbumId": rg,
                    "monitored": true,
                    "statistics": { "trackFileCount": 0, "trackCount": 12 }
                }));
                state.posted.push(rg);
                ok(json!({ "id": id }))
            }
            ("GET", "/api/v1/queue/details") => {
                if state.switch_off_after_queue {
                    state.albums[0]["monitored"] = json!(false);
                }
                ok(json!(state.queue))
            }
            ("POST", "/api/v1/command") => {
                let refused = state.refuse.iter().any(|id| body["albumIds"][0] == *id);
                state.commands.push(body);
                if refused {
                    return ResponseTemplate::new(400);
                }
                match state.fail_commands {
                    Some(status) => ResponseTemplate::new(status),
                    None => ok(json!({ "id": 1 })),
                }
            }
            _ => ResponseTemplate::new(404),
        }
    }
}

impl Env {
    /// Mia requests albums `release_groups` of Radiohead in auto mode at
    /// Lidarr `lidarr`, in one request.
    pub(super) async fn request_albums(&self, lidarr: i64, release_groups: &[&str]) -> i64 {
        let artist = self
            .item(
                "INSERT INTO catalog_item (kind, title, created_at, updated_at)
                 VALUES ('artist', 'Radiohead', ?1, ?1) RETURNING id",
            )
            .await;
        let mut units = Vec::new();
        for (n, rg) in release_groups.iter().enumerate() {
            let album = self
                .item(&format!(
                    "INSERT INTO catalog_item (kind, parent_id, title, created_at, updated_at)
                     VALUES ('album', {artist}, 'Album {n}', ?1, ?1) RETURNING id"
                ))
                .await;
            sqlx::query(
                "INSERT INTO catalog_key (catalog_item_id, scheme, value)
                 VALUES (?1, 'mb_release_group', ?2)",
            )
            .bind(album)
            .bind(rg)
            .execute(self.db.pool())
            .await
            .unwrap();
            units.push(Unit {
                catalog_item_id: album,
                season_number: None,
            });
        }
        sqlx::query(
            "INSERT INTO catalog_key (catalog_item_id, scheme, value) VALUES (?1, 'mb_artist', ?2)",
        )
        .bind(artist)
        .bind(RADIOHEAD)
        .execute(self.db.pool())
        .await
        .unwrap();
        let source = SourceTarget {
            category: Category::Music,
            service_instance_id: lidarr,
            quality_profile_id: 2,
            root_folder_path: "/music".into(),
            minimum_availability: None,
            metadata_profile_id: Some(1),
        };
        self.db
            .create_request(
                &NewRequest {
                    member_id: self.member,
                    catalog_item_id: artist,
                    follow: RequestFollow::No,
                    units: &units,
                    mode: RequestMode::Auto,
                    source: &source,
                },
                MEMBER,
                Utc::now(),
            )
            .await
            .unwrap()
            .request_id
    }

    /// The acquisition of album `rg`.
    pub(super) async fn album(&self, rg: &str) -> starr_db::requests::AcquisitionRecord {
        self.db
            .list_acquisitions(None, None)
            .await
            .unwrap()
            .into_iter()
            .find(|a| a.album.as_ref().map(|al| al.release_group.to_string()) == Some(rg.into()))
            .unwrap()
    }

    /// Make every pending acquisition due now, its wait begun `days` ago.
    async fn waited(&self, days: i64) {
        let since = (Utc::now() - TimeDelta::days(days))
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string();
        sqlx::query(
            "UPDATE acquisition SET next_attempt_at = NULL, metadata_wait_since = ?
             WHERE metadata_wait_since IS NOT NULL",
        )
        .bind(since)
        .execute(self.db.pool())
        .await
        .unwrap();
    }

    pub(super) async fn run_submit(&self) -> Report {
        self.jobs
            .run(JobKind::RequestsSubmit, self.ctx())
            .await
            .unwrap()
    }

    pub(super) async fn notified(&self) -> Vec<NotificationKind> {
        let mut kinds = Vec::new();
        for stream in [Stream::Admin, Stream::Member(self.member)] {
            kinds.extend(
                self.db
                    .list_notifications(stream, None, 50)
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|n| n.kind),
            );
        }
        kinds
    }
}

#[tokio::test]
async fn an_album_lidarr_does_not_know_yet_waits_quietly_then_fails() {
    let env = env().await;
    let fake = FakeLidarr::default();
    let server = fake.start().await;
    let lidarr = env.instance("lidarr", &server.uri()).await;
    let request = env.request_albums(lidarr, &[LATE]).await;

    let before = Utc::now();
    let report = env.run_submit().await;
    // Waiting is not a failure: the run is quiet about it.
    assert_eq!(report.items()[0].outcome, ItemOutcome::Skipped);
    assert!(
        report.items()[0]
            .detail
            .as_deref()
            .unwrap()
            .contains("day 1 of 30"),
        "{report:?}"
    );
    assert_eq!(report.counter("failed"), Some(0));
    let waiting = env.album(LATE).await;
    assert_eq!(waiting.state, AcquisitionState::Pending);
    assert_eq!(waiting.error_code.as_deref(), Some("not_found"));
    let since = waiting.metadata_wait_since.unwrap();
    assert!(since >= before - TimeDelta::seconds(1));
    assert_eq!(waiting.next_attempt_at, Some(since + TimeDelta::days(1)));
    assert_eq!(env.state(request).await, RequestState::Approved);
    assert_eq!(env.notified().await, vec![]);
    // Not due before tomorrow.
    assert!(
        !env.jobs
            .has_work(JobKind::RequestsSubmit, &env.db)
            .await
            .unwrap()
    );

    // Day 30: the last try fails for good, and the admins hear of it.
    env.waited(i64::from(METADATA_WAIT_DAYS) - 1).await;
    let report = env.run_submit().await;
    assert_eq!(report.items()[0].outcome, ItemOutcome::Failed);
    let failed = env.album(LATE).await;
    assert_eq!(failed.state, AcquisitionState::Failed);
    assert!(
        failed.last_error.as_deref().unwrap().contains("metadata"),
        "{failed:?}"
    );
    assert_eq!(env.state(request).await, RequestState::Failed);
    let told = env.notified().await;
    assert!(
        told.contains(&NotificationKind::AcquisitionFailed),
        "{told:?}"
    );
    assert_eq!(fake.0.lock().unwrap().posted, Vec::<String>::new());
}

#[tokio::test]
async fn a_late_album_goes_out_once_lidarr_knows_it() {
    let env = env().await;
    let fake = FakeLidarr::default();
    let server = fake.start().await;
    let lidarr = env.instance("lidarr", &server.uri()).await;
    let request = env.request_albums(lidarr, &[LATE]).await;
    env.run_submit().await;
    assert!(env.album(LATE).await.metadata_wait_since.is_some());

    // A few days later Lidarr's metadata has it.
    fake.with(|s| s.late_known = true);
    env.waited(3).await;
    let report = env.run_submit().await;
    assert_eq!(report.items()[0].outcome, ItemOutcome::Succeeded);
    let submitted = env.album(LATE).await;
    assert_eq!(submitted.state, AcquisitionState::Submitted);
    assert_eq!(submitted.metadata_wait_since, None);
    assert_eq!(fake.0.lock().unwrap().posted, vec![LATE.to_owned()]);
    assert_eq!(env.state(request).await, RequestState::Submitted);
    assert_eq!(env.notified().await, vec![]);
}

/// One unknown album of several by one artist does not hold the others
/// back: they go out alone in the same run, only the unknown one waits,
/// whichever is read first.
#[tokio::test]
async fn a_late_album_does_not_hold_back_its_siblings() {
    for late in [LATE, LATER] {
        let env = env().await;
        let fake = FakeLidarr::default();
        let server = fake.start().await;
        let lidarr = env.instance("lidarr", &server.uri()).await;
        env.request_albums(lidarr, &[OK_COMPUTER, late]).await;

        let report = env.run_submit().await;
        // Each album reported once.
        assert_eq!(report.items().len(), 2, "{report:?}");
        let known = env.album(OK_COMPUTER).await;
        assert_eq!(known.state, AcquisitionState::Submitted);
        assert_eq!(known.metadata_wait_since, None);
        // Starr added the artist with this album: a later stop knows it.
        assert_eq!(fake.0.lock().unwrap().posted, vec![OK_COMPUTER.to_owned()]);
        let waiting = env.album(late).await;
        assert_eq!(waiting.state, AcquisitionState::Pending);
        let since = waiting.metadata_wait_since.unwrap();
        assert_eq!(waiting.next_attempt_at, Some(since + TimeDelta::days(1)));
        assert_eq!(env.notified().await, vec![]);
    }
}

/// Lidarr briefly down during a wait does not end it, nor start it over.
#[tokio::test]
async fn a_transient_failure_during_a_wait_keeps_waiting() {
    let env = env().await;
    let fake = FakeLidarr::default();
    let server = fake.start().await;
    let lidarr = env.instance("lidarr", &server.uri()).await;
    env.request_albums(lidarr, &[LATE]).await;
    env.run_submit().await;
    // Enough attempts that the usual backoff would give up.
    for days in [5, 6, 7, 8, 9] {
        env.waited(days).await;
        env.run_submit().await;
    }
    let since = env.album(LATE).await.metadata_wait_since.unwrap();

    fake.with(|s| s.fail_with = Some(503));
    sqlx::query("UPDATE acquisition SET next_attempt_at = NULL")
        .execute(env.db.pool())
        .await
        .unwrap();
    env.run_submit().await;
    let waiting = env.album(LATE).await;
    assert_eq!(waiting.state, AcquisitionState::Pending, "{waiting:?}");
    assert_eq!(waiting.metadata_wait_since, Some(since));
    assert_eq!(env.notified().await, vec![]);
}

/// Other sources and other failures keep their rules: a movie Radarr
/// answers 404 for fails at once.
#[tokio::test]
async fn only_albums_wait_for_metadata() {
    let env = env().await;
    let fake = FakeServarr::new("radarr");
    fake.with(|s| s.fail_with = Some(404));
    let server = fake.start().await;
    let radarr = env.instance("radarr", &server.uri()).await;
    env.request_matrix(radarr).await;
    env.run_submit().await;
    let failed = env.acquisition().await;
    assert_eq!(failed.state, AcquisitionState::Failed);
    assert_eq!(failed.metadata_wait_since, None);
}

#[path = "album_search_tests.rs"]
mod album_search;
