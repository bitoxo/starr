//! `listening.import` from a member's account on a music server, against a
//! local fake seeded with recorded answers.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use secrecy::SecretString;
use serde_json::json;
use starr_adapter_kit::contract::navidrome_plays::NavidromePlaysFake;
use starr_core::jobs::{JobKind, Report};
use starr_core::plays::ImportFailure;
use starr_db::Database;
use starr_db::members::NewMember;
use starr_db::play_imports::{ImportState, Offered, PlayImport};
use starr_db::plays::{Play, Song};
use starr_db::services::NewServiceInstance;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::secrets::{CredentialKey, CredentialSealer, seal_play_login};
use crate::services_tests::TempDir;
use crate::{JobContext, JobError, JobHandler, SystemJobs};

const RECORDED: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../adapters/navidrome/fixtures/0.65.0/recorded"
);
const PASSWORD: &str = "throwaway-1";
const TOKEN: [u8; 32] = [7; 32];

struct World {
    _dir: TempDir,
    db: Database,
    jobs: SystemJobs,
    sealer: CredentialSealer,
    fake: NavidromePlaysFake,
    service: i64,
    mia: i64,
}

async fn world(name: &str) -> World {
    let dir = TempDir::new(&format!("server-plays-{name}"));
    let db = Database::open(&dir.0.join("starr.db"), &dir.0.join("backups"))
        .await
        .unwrap();
    let fake = NavidromePlaysFake::start(RECORDED).await;
    let key = CredentialKey::ephemeral();
    let sealer = CredentialSealer::parse(key.recipient()).unwrap();
    let (recipient, ciphertext) = sealer
        .seal(&SecretString::from("the admin's login".to_owned()))
        .unwrap()
        .into_parts();
    let credential = starr_db::services::StoredCredential {
        ciphertext,
        recipient,
        class: starr_core::adapters::SecretClass::ServiceCredential,
    };
    let new = NewServiceInstance {
        adapter_type: "navidrome",
        name: "Music",
        base_url: &fake.server.uri(),
        public_url: None,
        credential: &credential,
    };
    let service = db.create_service(&new, Utc::now()).await.unwrap().id;
    let member = NewMember {
        username: "mia",
        email: "mia@example.org",
        display_name: "mia",
        password_hash: None,
    };
    let mia = db.create_member(&member, &[], Utc::now()).await.unwrap();
    let mut jobs = SystemJobs::new(key);
    jobs.play_logins.gap = Duration::from_millis(1);
    jobs.play_logins.retry = [Duration::from_millis(10); 3];
    World {
        _dir: dir,
        db,
        jobs,
        sealer,
        fake,
        service,
        mia,
    }
}

impl World {
    async fn request_at(&self, username: &str, password: &str, now: DateTime<Utc>) -> i64 {
        let password = SecretString::from(password.to_owned());
        let url = Url::parse(&self.fake.server.uri()).unwrap();
        let login = seal_play_login(
            &self.sealer,
            self.mia,
            self.service,
            &url,
            username,
            &password,
        )
        .unwrap();
        let offered = self
            .db
            .request_server_import(self.mia, self.service, &login, now)
            .await
            .unwrap();
        let Offered::Stored { import, .. } = offered else {
            panic!("{offered:?}");
        };
        import.id
    }

    async fn request(&self, username: &str, password: &str) -> i64 {
        self.request_at(username, password, Utc::now()).await
    }

    async fn run_until(&self, cancel: CancellationToken) -> Result<Report, JobError> {
        let ctx = JobContext {
            db: self.db.clone(),
            payload: json!({}),
            cancel,
        };
        self.jobs.run(JobKind::ListeningImport, ctx).await
    }

    async fn run(&self) -> PlayImport {
        self.run_until(CancellationToken::new()).await.unwrap();
        self.import().await
    }

    async fn import(&self) -> PlayImport {
        self.db.play_import(self.mia).await.unwrap().unwrap()
    }

    /// Import the account and expect this failure.
    async fn fails(&self, username: &str, password: &str, why: ImportFailure) {
        self.request(username, password).await;
        let import = self.run().await;
        assert_eq!(
            (import.state, import.failure),
            (ImportState::Failed, Some(why))
        );
        assert_eq!(self.logins_kept().await, 0);
    }

    async fn plays(&self) -> u64 {
        self.db.play_totals(self.mia).await.unwrap().plays
    }

    async fn one(&self, sql: &'static str) -> i64 {
        let (n,): (i64,) = sqlx::query_as(sql).fetch_one(self.db.pool()).await.unwrap();
        n
    }

    async fn logins_kept(&self) -> i64 {
        self.one("SELECT COUNT(*) FROM play_import_login").await
    }
}

/// The recorded play of "Blank One" at `at` as Navidrome sent it live.
fn live(at: i64) -> Play {
    let mbid = |n: u32| Some(format!("00000000-0000-4000-8000-{n:012}"));
    Play {
        played_at: DateTime::from_timestamp(at, 0).unwrap(),
        song: Song {
            artist: "The Placeholders".into(),
            title: "Blank One".into(),
            album: Some("Lorem".into()),
            track_number: Some(1),
            duration_ms: Some(40_500),
            recording_mbid: mbid(11),
            release_mbid: mbid(21),
            release_group_mbid: mbid(31),
            artist_names: vec![Some("The Placeholders".into())],
            artist_mbids: vec![mbid(1)],
        },
    }
}

#[tokio::test]
async fn both_accounts_of_a_member_end_up_in_one_history() {
    let w = world("both").await;
    w.request("mia", PASSWORD).await;
    let import = w.run().await;
    assert_eq!((import.state, import.failure), (ImportState::Done, None));
    assert_eq!((import.summary.plays, import.processed), (10, 10));
    assert_eq!((import.added, import.already_there()), (10, 0));
    let at = |s| DateTime::from_timestamp(s, 0);
    assert_eq!(import.summary.first_played_at, at(1_790_000_100));
    assert_eq!(import.summary.last_played_at, at(1_790_001_000));
    assert_eq!(w.logins_kept().await, 0);
    let songs = w.fake.asked("/api/song").await;
    assert_eq!(songs, 1, "five songs at once, each once");

    // Again: nothing twice.
    w.request("mia", PASSWORD).await;
    let import = w.run().await;
    assert_eq!((import.added, import.already_there()), (0, 10));

    let song = w.fake.song("bare");
    w.fake.state().account("noah").play(&song, 1_790_500_000);
    w.request("noah", PASSWORD).await;
    let import = w.run().await;
    assert_eq!((import.added, import.summary.plays), (1, 1));
    assert_eq!(w.plays().await, 11);
    let unsaid = "SELECT COUNT(*) FROM play
        WHERE source = 3 AND ms_heard IS NULL AND skipped IS NULL";
    assert_eq!(w.one(unsaid).await, 11);
}

#[tokio::test]
async fn a_play_sent_live_and_read_from_the_history_is_one_play() {
    let w = world("live").await;
    w.db.set_play_token(w.mia, &TOKEN, Utc::now())
        .await
        .unwrap();
    let one = w.fake.song("Blank One");
    let times: Vec<i64> = w
        .fake
        .state()
        .account("mia")
        .plays
        .iter()
        .filter(|p| p["mediaFileId"] == *one)
        .map(|p| p["submissionTime"].as_i64().unwrap())
        .collect();
    let mut retagged = live(times[1]);
    retagged.song.album = Some("Lorem (Deluxe)".into());
    w.db.record_plays(&TOKEN, &[live(times[0]), retagged])
        .await
        .unwrap();
    w.request("mia", PASSWORD).await;
    let import = w.run().await;
    assert_eq!((import.added, import.already_there()), (8, 2));
    // The live play and the one read describe the song in the same words.
    let rows = "SELECT COUNT(*) FROM song WHERE title = 'Blank One'";
    assert_eq!(w.one(rows).await, 2);

    // The other way round: sent after it was read.
    w.fake.state().account("mia").play(&one, 1_790_002_000);
    w.request("mia", PASSWORD).await;
    assert_eq!(w.run().await.added, 1);
    w.db.record_plays(&TOKEN, &[live(1_790_002_000)])
        .await
        .unwrap();
    assert_eq!(w.plays().await, 11);
    assert_eq!(w.one(rows).await, 2);
}

#[tokio::test]
async fn plays_without_a_readable_song_are_counted() {
    let w = world("unreadable").await;
    let bare = w.fake.song("bare");
    w.fake.state().songs.retain(|s| s["id"] != *bare);
    // Without a clock a player says 1970.
    let one = w.fake.song("Blank One");
    w.fake.state().account("mia").play(&one, 12);
    w.request("mia", PASSWORD).await;
    let import = w.run().await;
    assert_eq!(import.state, ImportState::Done);
    assert_eq!((import.processed, import.added), (11, 8));
    assert_eq!((import.unreadable, import.already_there()), (3, 0));
}

#[tokio::test]
async fn a_refused_password_is_tried_once_and_every_failure_has_its_reason() {
    let w = world("refused").await;
    w.fails("mia", "wrong", ImportFailure::WrongLogin).await;
    assert_eq!(w.fake.state().logins, 1);
    // The schedule finds nothing left to try.
    w.run().await;
    assert_eq!(w.fake.state().logins, 1);

    w.fake.state().logins_locked = true;
    w.fails("mia", PASSWORD, ImportFailure::LoginLocked).await;
    w.fake.state().logins_locked = false;

    w.fails("noah", PASSWORD, ImportFailure::NoPlays).await;

    let logins = w.fake.state().logins;
    w.fake.state().version = "0.63.2 (be10f89c)".into();
    w.fails("mia", PASSWORD, ImportFailure::TooOld).await;
    w.fake.state().down = true;
    w.fails("mia", PASSWORD, ImportFailure::Unreachable).await;
    assert_eq!(w.fake.asked("/rest/ping").await, 4 + 4, "tried four times");
    assert_eq!(w.fake.state().logins, logins);
    assert_eq!(w.plays().await, 0);
}

#[tokio::test]
async fn a_server_that_stops_half_way_is_tried_again_and_then_given_up() {
    let w = world("half").await;
    let one = w.fake.song("Blank One");
    for at in 0..1_500 {
        w.fake.state().account("mia").play(&one, 1_780_000_000 + at);
    }
    // The count and two pages arrive, the songs of the second do not.
    w.fake.state().down_after = Some(2);
    w.fails("mia", PASSWORD, ImportFailure::Unreachable).await;
    assert_eq!(w.plays().await, 1_000);
    assert_eq!(w.fake.state().logins, 1);

    // Entered again: the rest arrives, nothing twice.
    w.fake.state().down = false;
    w.fake.state().down_after = None;
    w.request("mia", PASSWORD).await;
    let import = w.run().await;
    assert_eq!((import.added, import.already_there()), (510, 1_000));
}

#[tokio::test]
async fn a_history_that_changes_while_it_is_read_is_read_again() {
    let w = world("changes").await;
    let one = w.fake.song("Blank One");
    for at in 0..1_500 {
        w.fake.state().account("mia").play(&one, 1_780_000_000 + at);
    }
    w.fake.state().purge_after = Some((1, w.fake.song("bare")));
    w.request("mia", PASSWORD).await;
    let import = w.run().await;
    assert_eq!(import.state, ImportState::Done);
    assert_eq!((import.summary.plays, import.processed), (1_508, 1_508));
    assert_eq!((import.added, import.unreadable), (1_508, 0));
    assert_eq!(import.already_there(), 0);
    assert_eq!(w.fake.state().logins, 1);
}

#[tokio::test]
async fn interrupted_before_the_login_it_goes_on_and_after_it_the_password_is_gone() {
    let w = world("interrupted").await;
    let id = w.request("mia", PASSWORD).await;
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(matches!(
        w.run_until(cancelled).await,
        Err(JobError::Cancelled)
    ));
    assert_eq!(w.logins_kept().await, 1);
    assert_eq!(w.run().await.state, ImportState::Done);

    // A crash after the login was used.
    let id2 = w.request("mia", PASSWORD).await;
    assert_ne!(id, id2);
    w.db.start_play_import().await.unwrap().unwrap();
    w.db.delete_play_import_login(id2).await.unwrap();
    let import = w.run().await;
    assert_eq!(
        (import.state, import.failure),
        (ImportState::Failed, Some(ImportFailure::Interrupted))
    );
    assert_eq!(w.fake.state().logins, 1);

    // Starr was busy for an hour.
    let long_ago = Utc::now() - TimeDelta::minutes(61);
    w.request_at("mia", PASSWORD, long_ago).await;
    let import = w.run().await;
    assert_eq!(import.failure, Some(ImportFailure::Interrupted));
    assert_eq!(w.fake.state().logins, 1);
    assert_eq!(w.logins_kept().await, 0);
}

#[tokio::test]
async fn nothing_is_tried_for_an_import_that_was_ended() {
    let w = world("ended").await;
    w.request("mia", PASSWORD).await;
    w.db.end_play_import(w.mia).await.unwrap();
    assert_eq!(w.logins_kept().await, 0);
    w.run_until(CancellationToken::new()).await.unwrap();
    assert_eq!(w.fake.state().logins, 0);

    // Ended while it waits for its turn to log in.
    let mut w = world("ended-waiting").await;
    w.jobs.play_logins.gap = Duration::from_millis(300);
    w.request("mia", "wrong").await;
    w.run().await;
    w.request("mia", PASSWORD).await;
    let (report, ()) = tokio::join!(w.run_until(CancellationToken::new()), async {
        while w.import().await.state != ImportState::Running {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        w.db.end_play_import(w.mia).await.unwrap();
    });
    report.unwrap();
    assert_eq!(w.fake.state().logins, 1);
    assert_eq!(w.plays().await, 0);
}

#[tokio::test]
async fn a_full_history_keeps_the_newest_of_the_server() {
    let w = world("full").await;
    sqlx::query("UPDATE member SET play_count = 999997")
        .execute(w.db.pool())
        .await
        .unwrap();
    w.request("mia", PASSWORD).await;
    let import = w.run().await;
    assert_eq!((import.added, import.not_stored), (3, 7));
    let oldest = "SELECT MIN(played_at) FROM play";
    assert_eq!(w.one(oldest).await, 1_790_000_800);
}

#[tokio::test]
async fn a_server_that_moved_meanwhile_gets_no_password() {
    let w = world("moved").await;
    w.request("mia", PASSWORD).await;
    let other = NavidromePlaysFake::start(RECORDED).await;
    sqlx::query("UPDATE service_instance SET base_url = ?")
        .bind(other.server.uri())
        .execute(w.db.pool())
        .await
        .unwrap();
    let import = w.run().await;
    assert_eq!(import.failure, Some(ImportFailure::Interrupted));
    assert_eq!(other.state().logins, 0);
    assert_eq!(w.logins_kept().await, 0);
}

#[tokio::test]
async fn a_short_outage_goes_on_where_it_stopped() {
    let w = world("outage").await;
    let one = w.fake.song("Blank One");
    for at in 0..2_500 {
        w.fake.state().account("mia").play(&one, 1_780_000_000 + at);
    }
    w.fake.state().busy_at = vec![3, 4, 6, 7];
    w.request("mia", PASSWORD).await;
    let import = w.run().await;
    assert_eq!((import.state, import.added), (ImportState::Done, 2_510));
    assert_eq!(import.processed, 2_510);
    // The count and three pages, and four refusals: more than one page may
    // have, none of them back to the start.
    assert_eq!(w.fake.asked("/api/scrobble").await, 4 + 4);
}

#[tokio::test]
async fn one_member_s_import_leaves_the_next_to_another_run() {
    let w = world("turns").await;
    let noah = NewMember {
        username: "noah",
        email: "noah@example.org",
        display_name: "noah",
        password_hash: None,
    };
    let noah = w.db.create_member(&noah, &[], Utc::now()).await.unwrap();
    let url = Url::parse(&w.fake.server.uri()).unwrap();
    let password = SecretString::from(PASSWORD.to_owned());
    let login = seal_play_login(&w.sealer, noah, w.service, &url, "mia", &password).unwrap();
    w.request("mia", PASSWORD).await;
    w.db.request_server_import(noah, w.service, &login, Utc::now())
        .await
        .unwrap();
    let jobs = "SELECT COUNT(*) FROM job WHERE kind = 'listening.import'";
    assert_eq!(w.run().await.state, ImportState::Done);
    let state = |import: Option<PlayImport>| import.unwrap().state;
    let waiting = w.db.play_import(noah).await.unwrap();
    assert_eq!(state(waiting), ImportState::Waiting);
    assert_eq!(w.one(jobs).await, 1, "the next run is queued");
    w.run().await;
    let done = w.db.play_import(noah).await.unwrap();
    assert_eq!(state(done), ImportState::Done);
    assert_eq!(w.one(jobs).await, 1, "nothing is left to queue for");
    assert_eq!(w.db.play_totals(noah).await.unwrap().plays, 10);
}

#[tokio::test]
async fn logins_keep_their_distance() {
    let mut w = world("distance").await;
    w.jobs.play_logins.gap = Duration::from_millis(400);
    let started = std::time::Instant::now();
    for _ in 0..3 {
        w.fails("mia", "wrong", ImportFailure::WrongLogin).await;
    }
    assert!(started.elapsed() >= Duration::from_millis(800));
}

#[tokio::test]
async fn housekeeping_deletes_a_login_nobody_used() {
    let w = world("housekeeping").await;
    let long_ago = Utc::now() - TimeDelta::minutes(61);
    w.request_at("mia", PASSWORD, long_ago).await;
    let ctx = JobContext {
        db: w.db.clone(),
        payload: json!({}),
        cancel: CancellationToken::new(),
    };
    let report = w.jobs.run(JobKind::Housekeeping, ctx).await.unwrap();
    assert_eq!(report.counter("password_handoffs_expired"), Some(1));
    assert_eq!(w.logins_kept().await, 0);
}
