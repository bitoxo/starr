//! Runs with a source and a child that are played, a clock that is set, and
//! the real database.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use starr_core::adapters::SecretClass;
use starr_core::audio::AnalysisSetting;
use starr_core::jobs::JobKind;
use starr_core::plays::Song;
use starr_core::tracks::Track;
use starr_db::services::{NewServiceInstance, StoredCredential};
use starr_db::track_sound::{Pace, SoundCounts};
use starr_db::tracks::TrackWrite;

use super::super::{State, enqueue, has_work, nights_left, status};
use super::*;
use crate::services_tests::TempDir;

const LATER: Outcome = Outcome::Later(Later::Failed);
/// 200 seconds, as the library says.
const RESULT: &str =
    r#"{"duration_secs":200.4,"loudness_lufs":-14.0,"tempo":null,"key":null,"features":null}"#;

/// What the server does with a track.
#[derive(Clone, Copy, PartialEq)]
enum Gives {
    /// The first word of the "file" is the exit code or a signal.
    File(&'static str),
    /// A file that never ends.
    Endless,
    Refuses,
    Fails,
    /// Breaks off half way.
    Breaks,
}

/// A music server by the IDs of its tracks; every other one is a good file.
#[derive(Default)]
struct Server {
    gives: HashMap<&'static str, Gives>,
    /// Every request.
    asked: Mutex<Vec<String>>,
    /// Answers nothing.
    down: std::sync::atomic::AtomicBool,
}

fn transient() -> AdapterError {
    AdapterError::Transient("POST rest/stream: Subsonic error 0".into())
}

impl Server {
    fn answer(&self, id: &str) -> Result<(Gives, u32), AdapterError> {
        self.asked.lock().unwrap().push(id.to_owned());
        if self.down.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(transient());
        }
        match self.gives.get(id).copied().unwrap_or(Gives::File("good")) {
            Gives::Refuses => Err(AdapterError::CredentialsInvalid),
            Gives::Fails => Err(transient()),
            gives => Ok((gives, 0)),
        }
    }
}

impl AudioSource for Server {
    type Transfer = (Gives, u32);

    fn audio(&self, id: &str) -> impl Future<Output = Result<(Gives, u32), AdapterError>> + Send {
        std::future::ready(self.answer(id))
    }

    async fn next(transfer: &mut Self::Transfer) -> Result<Option<Vec<u8>>, AdapterError> {
        transfer.1 += 1;
        match (transfer.0, transfer.1) {
            (Gives::File(text), 1) => Ok(Some(format!("{text}\n").into_bytes())),
            (Gives::File(_), _) => Ok(None),
            (Gives::Breaks, 2) => Err(transient()),
            (Gives::Endless | Gives::Breaks, 1) => Ok(Some(b"sleep\n".to_vec())),
            _ => std::future::pending().await,
        }
    }
}

/// Reads the "file" and does what it says.
const CHILD: &str = r#"read -r what; cat >/dev/null
case $what in
  good) echo '{"analysis":{"duration_secs":200.4,"loudness_lufs":-14.0,"tempo":null,"key":null,"features":null},"vector":null}' ;;
  heard) n() { printf '15360'; i=1; while [ $i -lt $1 ]; do printf ',15360'; i=$((i+1)); done; }
    echo '{"analysis":{"duration_secs":200.4,"loudness_lufs":-14.0,"tempo":null,"key":null,"features":null},"vector":{"vector":['"$(n 200)"'],"logits":['"$(n 50)"'],"probabilities":['"$(n 50)"'],"pooled":['"$(n 1506)"']}}' ;;
  short) echo '{"analysis":{"duration_secs":90,"loudness_lufs":-14.0,"tempo":null,"key":null,"features":null},"vector":null}' ;;
  kill) kill -KILL $$ ;;
  *) echo 'unreadable audio' >&2; exit "$what" ;;
esac"#;

struct World {
    dir: TempDir,
    db: Database,
    service: i64,
    server: Server,
    clock: Arc<Mutex<DateTime<Utc>>>,
    cancel: CancellationToken,
}

fn at(text: &str) -> DateTime<Utc> {
    text.parse().unwrap()
}

fn night() -> DateTime<Utc> {
    at("2026-12-25T01:00:00Z")
}

fn on() -> AnalysisSetting {
    AnalysisSetting {
        on: true,
        time_zone: Some("UTC".into()),
        ..AnalysisSetting::default()
    }
}

fn track(id: &str) -> Track {
    Track {
        remote_id: id.into(),
        library_id: "1".into(),
        path: format!("Secret/{id}.flac"),
        song: Song {
            artist: "Secret Artist".into(),
            title: format!("Secret {id}"),
            album: None,
            track_number: None,
            duration_ms: Some(200_000),
            recording_mbid: None,
            release_mbid: None,
            release_group_mbid: None,
            artist_names: Vec::new(),
            artist_mbids: Vec::new(),
        },
        disc_number: None,
        album_artist: None,
        year: None,
        genres: Vec::new(),
        compilation: false,
        file: Some("1 2026".into()),
    }
}

/// It is one o'clock at night, and the analysis is on.
async fn world(name: &str, tracks: &[&str], gives: &[(&'static str, Gives)]) -> World {
    let dir = TempDir::new(&format!("analysis-{name}"));
    let (path, backups) = (dir.0.join("starr.db"), dir.0.join("backups"));
    let db = Database::open(&path, &backups).await.unwrap();
    let credential = StoredCredential {
        ciphertext: b"sealed".to_vec(),
        recipient: "age1test".into(),
        class: SecretClass::ServiceCredential,
    };
    let new = NewServiceInstance {
        adapter_type: "navidrome",
        name: "Music",
        base_url: "http://nd:4533",
        public_url: None,
        credential: &credential,
    };
    let service = db.create_service(&new, night()).await.unwrap().id;
    sqlx::query(
        "INSERT INTO service_role (category, kind, service_instance_id, created_at, updated_at)
         VALUES ('music', 'consume', ?1, '2026-11-01T00:00:00.000Z', '2026-11-01T00:00:00.000Z')",
    )
    .bind(service)
    .execute(db.pool())
    .await
    .unwrap();
    let tracks: Vec<Track> = tracks.iter().map(|id| track(id)).collect();
    let writes: Vec<TrackWrite<'_>> = tracks
        .iter()
        .map(|track| TrackWrite { id: None, track })
        .collect();
    db.store_tracks(service, &writes).await.unwrap();
    db.set_analysis_setting(&on()).await.unwrap();
    World {
        dir,
        db,
        service,
        server: Server {
            gives: gives.iter().copied().collect(),
            ..Server::default()
        },
        clock: Arc::new(Mutex::new(night())),
        cancel: CancellationToken::new(),
    }
}

impl World {
    fn set_clock(&self, text: &str) {
        *self.clock.lock().unwrap() = at(text);
    }

    /// These were measured before, in this order.
    async fn measured(&self, ids: &[&str]) {
        for (id, second) in ids.iter().zip(0..) {
            sqlx::query(
                "INSERT INTO track_sound (track_id, analysis, analysis_version, file, version,
                     state, failures, tried_at, model, model_version)
                 SELECT id, ?2, 1, file, ?3, 'measured', 0, ?4, ?5, ?6 FROM track
                 WHERE remote_id = ?1
                 ON CONFLICT DO UPDATE SET analysis = ?2, analysis_version = 1,
                     state = 'measured', reason = NULL",
            )
            .bind(id)
            .bind(RESULT)
            .bind(starr_audio::VERSION)
            .bind(format!("2026-12-24T01:00:0{second}.000Z"))
            .bind(starr_audio::MODEL)
            .bind(starr_audio::MODEL_VERSION)
            .execute(self.db.pool())
            .await
            .unwrap();
        }
    }

    async fn try_run(&self) -> (Result<Ended, JobError>, Counts) {
        let analyser = AudioAnalyser::for_tests(CHILD, &self.dir.0);
        let clock = Arc::clone(&self.clock);
        let mut counts = Counts::default();
        let mut pass = Pass {
            db: &self.db,
            service: self.service,
            source: &self.server,
            analyser: &analyser,
            cancel: &self.cancel,
            clock: move || *clock.lock().unwrap(),
            until: Instant::now() + RUN_FOR,
            counts: &mut counts,
        };
        (pass.run().await, counts)
    }

    async fn run(&self) -> (Ended, Counts) {
        let (ended, counts) = self.try_run().await;
        (ended.unwrap(), counts)
    }

    /// Per track: state, failures of its own, reason.
    async fn rows(&self) -> Vec<(String, String, u32, Option<String>)> {
        sqlx::query_as(
            "SELECT remote_id, state, failures, reason FROM track_sound
             JOIN track ON track.id = track_id ORDER BY remote_id",
        )
        .fetch_all(self.db.pool())
        .await
        .unwrap()
    }

    async fn counts(&self) -> SoundCounts {
        let length = on().length();
        let counts = self.db.sound_counts(self.service, ANALYSER, length);
        counts.await.unwrap()
    }
}

fn row(
    id: &str,
    state: &str,
    failures: u32,
    reason: Option<&str>,
) -> (String, String, u32, Option<String>) {
    (id.into(), state.into(), failures, reason.map(Into::into))
}

#[tokio::test]
async fn every_track_is_measured_once_and_each_outcome_kept() {
    let gives = [
        ("b", Gives::File("3")),
        ("c", Gives::File("101")),
        ("d", Gives::File("1")),
        ("e", Gives::File("kill")),
        ("f", Gives::File("short")),
    ];
    let world = world("outcomes", &["a", "b", "c", "d", "e", "f"], &gives).await;
    let (ended, counts) = world.run().await;
    assert_eq!(ended, Ended::Through);
    assert_eq!(
        (counts.measured, counts.unreadable, counts.failed),
        (1, 2, 3)
    );
    assert_eq!(
        world.rows().await,
        [
            row("a", "measured", 0, None),
            row("b", "unreadable", 0, Some("refused")),
            row("c", "unreadable", 0, Some("crashed")),
            row("d", "waiting", 1, Some("failed")),
            row("e", "waiting", 1, Some("stopped")),
            row("f", "waiting", 1, Some("duration")),
        ]
    );
    let (stored,): (String,) =
        sqlx::query_as("SELECT analysis FROM track_sound WHERE analysis NOTNULL")
            .fetch_one(world.db.pool())
            .await
            .unwrap();
    let measured: starr_audio::Analysis = serde_json::from_str(&stored).unwrap();
    assert_eq!(measured, serde_json::from_str(RESULT).unwrap());

    // Nothing twice in one night; two more nights and the failed ones rest.
    assert_eq!(world.run().await.1.failed, 0);
    for day in ["26", "27"] {
        world.set_clock(&format!("2026-12-{day}T01:00:00Z"));
        assert_eq!(world.run().await.1.failed, 3, "{day}");
    }
    world.set_clock("2026-12-28T01:00:00Z");
    assert_eq!(world.run().await.1.failed, 0);
    let counts = world.counts().await;
    assert_eq!(
        (counts.measured, counts.unreadable, counts.waiting()),
        (1, 5, 0)
    );
}

/// With more tracks measured there may be enough for the mixes for an
/// occasion: a member without one gets another look, but not when nothing was.
#[tokio::test]
async fn a_run_that_measures_asks_for_the_mixes_that_had_too_little() {
    let world = world("mixes", &["a"], &[]).await;
    sqlx::raw_sql(
        "INSERT INTO member (id, username, email, display_name, created_at)
         VALUES (5, 'mia', 'mia@example.org', 'Mia', 't');
         INSERT INTO mix_setting (member_id, time_zone, since, build_after)
         VALUES (5, 'UTC', '2026-12-20T10:00:00.000Z', '2099-01-01T00:00:00.000Z');
         INSERT INTO mix_target (member_id, family, service_instance_id, owner_id, shortage)
         SELECT 5, 'party', id, 'id-mia', '{}' FROM service_instance;",
    )
    .execute(world.db.pool())
    .await
    .unwrap();
    let due = async || world.db.members_with_due_mixes(night()).await.unwrap();
    assert_eq!(due().await, [0; 0]);
    assert_eq!(world.run().await.1.measured, 1);
    assert_eq!(due().await, [5]);

    sqlx::raw_sql("UPDATE mix_setting SET build_after = '2099-01-01T00:00:00.000Z'")
        .execute(world.db.pool())
        .await
        .unwrap();
    assert_eq!(world.run().await.1.measured, 0);
    assert_eq!(due().await, [0; 0]);
}

/// The model runs in the same process: if its code does not get along with the
/// machine, that is no file's fault, and nothing is given up.
#[tokio::test]
async fn a_crash_is_the_files_fault_only_if_others_still_work() {
    let crash = Gives::File("101");
    let ids = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let world = world("crash", &ids, &ids.map(|id| (id, crash))).await;
    let none_given_up = async |(ended, counts): (Ended, Counts)| {
        assert_eq!((counts.unreadable, counts.failed), (0, 0));
        assert_eq!(world.counts().await.unreadable, 0);
        assert_eq!(ended, Ended::Problem(Problem::Analysis));
    };
    // None worked yet that could tell.
    none_given_up(world.run().await).await;
    // One did, and crashes now as well.
    world.measured(&["h"]).await;
    world.set_clock("2026-12-26T01:00:00Z");
    none_given_up(world.run().await).await;
}

/// Of tracks measured before there was a model, those left when the window
/// closes go on the next night; each is measured again once.
#[tokio::test]
async fn old_results_get_their_vector_and_stay_in_use_until_then() {
    let gives = [
        ("a", Gives::File("heard")),
        ("b", Gives::File("good")),
        ("c", Gives::File("1")),
    ];
    let world = world("vector", &["a", "b", "c"], &gives).await;
    world.measured(&["a", "b", "c"]).await;
    sqlx::query("UPDATE track_sound SET model = NULL, model_version = NULL")
        .execute(world.db.pool())
        .await
        .unwrap();
    assert_eq!(world.counts().await.waiting(), 3);
    let (ended, counts) = world.run().await;
    assert_eq!((ended, counts.measured), (Ended::Through, 2));

    let vectors: Vec<(String, String, u32, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT remote_id, model, model_version, length(vector), length(tag_logits),
             length(tag_probabilities), length(pooled)
         FROM track_vector JOIN track ON track.id = track_id",
    )
    .fetch_all(world.db.pool())
    .await
    .unwrap();
    // "b" is too quiet for the model, and done.
    assert_eq!(
        vectors,
        [(
            "a".into(),
            "MSD_musicnn".into(),
            starr_audio::MODEL_VERSION,
            400,
            100,
            100,
            3012
        )]
    );
    assert_eq!(world.rows().await[1], row("b", "measured", 0, None));
    let (kept,): (u32,) = sqlx::query_as("SELECT COUNT(*) FROM track_sound WHERE analysis NOTNULL")
        .fetch_one(world.db.pool())
        .await
        .unwrap();
    assert_eq!(kept, 3, "the one that failed keeps its old figures");

    world.set_clock("2026-12-26T01:00:00Z");
    world.server.asked.lock().unwrap().clear();
    world.run().await;
    let first = world.server.asked.lock().unwrap()[0].clone();
    assert_eq!(first, "c", "and no other but as a witness");
    assert_eq!(world.counts().await.measured, 2);
}

#[tokio::test]
async fn nothing_is_asked_for_outside_the_window_or_while_it_is_off() {
    let world = world("closed", &["a"], &[]).await;
    world.set_clock("2026-12-25T12:00:00Z");
    assert_eq!(world.run().await.0, Ended::Closed);
    world.set_clock("2026-12-25T01:00:00Z");
    let off = AnalysisSetting { on: false, ..on() };
    world.db.set_analysis_setting(&off).await.unwrap();
    assert_eq!(world.run().await.0, Ended::Closed);
    assert_eq!(world.server.asked.lock().unwrap().len(), 0);
}

#[tokio::test]
async fn a_server_that_goes_down_ends_the_run_and_counts_against_no_track() {
    let world = world("down", &["a", "b", "c", "d"], &[]).await;
    world.measured(&["a", "b"]).await;
    let down = &world.server.down;
    down.store(true, std::sync::atomic::Ordering::SeqCst);
    let (ended, counts) = world.run().await;
    assert_eq!(ended, Ended::Problem(Problem::Server));
    assert_eq!((counts.failed, counts.put_off), (0, 1));
    let asked = std::mem::take(&mut *world.server.asked.lock().unwrap());
    assert_eq!(asked, ["c", "a", "b"], "those that worked as well");
    assert_eq!(world.rows().await[2], row("c", "waiting", 0, Some("fetch")));

    // Back in the same night, it goes on; the next night with the first one.
    down.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(world.run().await.1.measured, 1);
    world.set_clock("2026-12-26T01:00:00Z");
    assert_eq!(world.run().await.1.measured, 1);
}

/// It answers, but no transfer comes to its end.
#[tokio::test]
async fn a_server_that_breaks_every_transfer_counts_against_no_track() {
    let ids = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let gives = ids.map(|id| (id, Gives::Breaks));
    let world = world("breaks", &ids, &gives).await;
    world.measured(&["a"]).await;
    for _ in 0..3 {
        assert_eq!(world.run().await.0, Ended::Problem(Problem::Server));
    }
    assert!(world.rows().await.iter().all(|row| row.2 == 0));
}

/// Two files are gone, one of them of a track that worked: the others get
/// their turn.
#[tokio::test]
async fn a_known_track_that_is_gone_too_does_not_stop_the_others() {
    let gives = [("a", Gives::Fails), ("b", Gives::Fails)];
    let world = world("gone", &["a", "b", "c", "d"], &gives).await;
    world.measured(&["a"]).await;
    assert_eq!(world.run().await.0, Ended::Problem(Problem::Server));
    let (ended, counts) = world.run().await;
    assert_eq!((ended, counts.measured), (Ended::Through, 2));
    // With those as witnesses it is the track's fault.
    world.set_clock("2026-12-26T01:00:00Z");
    assert_eq!(world.run().await.0, Ended::Through);
    assert_eq!(world.rows().await[1], row("b", "waiting", 1, Some("fetch")));
}

#[tokio::test]
async fn a_track_only_the_server_cannot_hand_out_is_the_tracks_failure() {
    let gives = [("b", Gives::Fails), ("c", Gives::Breaks)];
    let world = world("fetch", &["a", "b", "c", "d"], &gives).await;
    let (ended, counts) = world.run().await;
    assert_eq!(ended, Ended::Through);
    assert_eq!((counts.measured, counts.failed), (2, 2));
    assert_eq!(world.rows().await[1], row("b", "waiting", 1, Some("fetch")));
    assert_eq!(world.rows().await[2], row("c", "waiting", 1, Some("fetch")));
}

#[tokio::test]
async fn without_a_track_that_worked_a_few_are_tried_and_none_is_blamed() {
    let ids = ["a", "b", "c", "d", "e", "f", "g"];
    let world = world("never", &ids, &[]).await;
    let down = &world.server.down;
    down.store(true, std::sync::atomic::Ordering::SeqCst);
    let (ended, counts) = world.run().await;
    assert_eq!(ended, Ended::Problem(Problem::Server));
    assert_eq!((counts.failed, counts.put_off), (0, 5));
    assert!(world.rows().await.iter().all(|row| row.2 == 0));
    // The next night they all get their turn.
    down.store(false, std::sync::atomic::Ordering::SeqCst);
    world.set_clock("2026-12-26T01:00:00Z");
    assert_eq!(world.run().await.1.measured, 7);
}

#[tokio::test]
async fn a_refused_login_ends_the_run_at_the_first_track() {
    let world = world("login", &["a", "b"], &[("a", Gives::Refuses)]).await;
    assert_eq!(world.run().await.0, Ended::Problem(Problem::Login));
    assert_eq!(world.server.asked.lock().unwrap().len(), 1);
    assert_eq!(world.rows().await, []);
}

/// Exit code 4 asks for a file, and there is no folder to put it in.
#[tokio::test]
async fn a_disk_that_cannot_be_written_ends_the_run_and_the_others_get_their_turn_next() {
    let world = world("disk", &["a", "b"], &[("a", Gives::File("4"))]).await;
    std::fs::write(world.dir.0.join("audio-tmp"), "in the way").unwrap();
    let (ended, _) = world.run().await;
    assert_eq!(ended, Ended::Problem(Problem::Disk));
    assert_eq!(world.rows().await, [row("a", "waiting", 0, Some("disk"))]);
    assert_eq!(world.run().await.1.measured, 1);
}

#[tokio::test]
async fn failures_without_end_are_not_about_the_tracks() {
    let ids = ["a", "b", "c", "d", "e", "f", "g"];
    let gives = ids.map(|id| (id, Gives::File("kill")));
    let world = world("broken", &ids, &gives).await;
    let (ended, counts) = world.run().await;
    assert_eq!(ended, Ended::Problem(Problem::Analysis));
    assert_eq!((counts.failed, counts.put_off), (0, 5));
    // Nor if they worked before, as with less memory than then.
    world.measured(&["a"]).await;
    let (ended, counts) = world.run().await;
    assert_eq!(ended, Ended::Problem(Problem::Analysis));
    assert_eq!((counts.failed, counts.put_off), (0, 1));
    assert!(world.rows().await.iter().all(|row| row.2 == 0));
}

#[tokio::test]
async fn many_bad_tracks_are_no_problem_of_the_analysis() {
    let ids = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let gives = ids.map(|id| (id, Gives::File(if id < "e" { "short" } else { "1" })));
    let world = world("bad", &ids, &gives[1..]).await;
    let (ended, counts) = world.run().await;
    assert_eq!((ended, counts.failed), (Ended::Through, 7));
}

#[test]
fn whose_fault_an_outcome_is() {
    let later = |later| match verdict(Outcome::Later(later), None) {
        Verdict::Failed(reason) => (reason, None),
        Verdict::PutOff(reason, problem) => (reason, Some(problem)),
        Verdict::Unfetched(_) => ("fetch", None),
        Verdict::Measured(..) | Verdict::Crashed | Verdict::Unreadable(_) => panic!("later"),
    };
    let disk = Some(Problem::Disk);
    assert_eq!(later(Later::TooSlow), ("too_slow", None));
    assert_eq!(later(Later::Stopped), ("stopped", None));
    assert_eq!(later(Later::Failed), ("failed", None));
    assert_eq!(later(Later::Fetch(transient())), ("fetch", None));
    assert_eq!(later(Later::DiskFull), ("disk_full", disk));
    let full = Later::Store(ErrorKind::StorageFull);
    assert_eq!(later(full), ("disk_full", disk));
    let denied = ErrorKind::PermissionDenied;
    assert_eq!(later(Later::Store(denied)), ("disk", disk));
    let start = later(Later::Start(denied));
    assert_eq!(start, ("start", Some(Problem::Analysis)));
}

/// The whole job, for two servers whose logins cannot be opened, while writes
/// are paused.
#[tokio::test]
async fn the_job_goes_on_to_the_next_server_and_names_each_problem() {
    let world = world("job", &["a"], &[]).await;
    let credential = StoredCredential {
        ciphertext: b"sealed".to_vec(),
        recipient: "age1test".into(),
        class: SecretClass::ServiceCredential,
    };
    let new = NewServiceInstance {
        adapter_type: "navidrome",
        name: "Second",
        base_url: "http://nd2:4533",
        public_url: None,
        credential: &credential,
    };
    let second = world.db.create_service(&new, night()).await.unwrap().id;
    sqlx::query(
        "INSERT INTO service_role (category, kind, service_instance_id, created_at, updated_at)
         VALUES ('music', 'consume', ?1, '2026-11-01T00:00:00.000Z', '2026-11-01T00:00:00.000Z')",
    )
    .bind(second)
    .execute(world.db.pool())
    .await
    .unwrap();
    sqlx::query("UPDATE service_instance SET writes_paused_at = '2026-11-01T00:00:00.000Z'")
        .execute(world.db.pool())
        .await
        .unwrap();
    // Around now, for the job has the real clock.
    let hour = |hours| {
        let at = Utc::now() + TimeDelta::hours(hours);
        u16::try_from(chrono::Timelike::hour(&at) * 60).unwrap()
    };
    let setting = AnalysisSetting {
        start: hour(-1),
        end: hour(2),
        ..on()
    };
    world.db.set_analysis_setting(&setting).await.unwrap();
    let run = async |jobs: crate::SystemJobs| {
        let ctx = JobContext {
            db: world.db.clone(),
            payload: serde_json::json!({}),
            cancel: CancellationToken::new(),
        };
        let report = crate::JobHandler::run(&jobs, JobKind::AudioAnalyse, ctx).await;
        serde_json::to_value(report.unwrap()).unwrap()["items"].clone()
    };
    let item = |name: &str, code: &str| {
        serde_json::json!({ "target": format!("{name} (navidrome)"), "outcome": "failed",
            "code": code })
    };
    let jobs = || crate::SystemJobs::new(crate::secrets::CredentialKey::ephemeral());
    let analyser = AudioAnalyser::for_tests(CHILD, &world.dir.0);
    let items = run(jobs().with_audio_analyser(analyser)).await;
    assert_eq!(
        items,
        serde_json::json!([item("Music", "login"), item("Second", "login")])
    );
    let items = run(jobs()).await;
    assert_eq!(items[0], item("Music", "analysis"), "no binary");
}

/// Waits until the first track is on its way, then does `what`.
async fn meanwhile(world: &World, what: impl AsyncFnOnce()) -> (Result<Ended, JobError>, Counts) {
    let interrupt = async {
        while world.server.asked.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        what().await;
    };
    tokio::join!(world.try_run(), interrupt).0
}

#[tokio::test]
async fn a_track_still_running_when_the_window_closes_is_first_the_next_night() {
    let world = world("window", &["a", "b"], &[("a", Gives::Endless)]).await;
    world.set_clock("2026-12-25T05:59:00Z");
    let close = async || world.set_clock("2026-12-25T06:00:00Z");
    let (ended, counts) = meanwhile(&world, close).await;
    assert_eq!(ended.unwrap(), Ended::Closed);
    assert_eq!(counts.put_off, 1);
    assert_eq!(world.rows().await, [row("a", "waiting", 0, Some("window"))]);

    world.set_clock("2026-12-26T01:00:00Z");
    world.server.asked.lock().unwrap().clear();
    // The whole window is not enough either.
    let close = async || world.set_clock("2026-12-26T06:00:00Z");
    meanwhile(&world, close).await.0.unwrap();
    assert_eq!(*world.server.asked.lock().unwrap(), ["a"]);
    // So it does not begin again and keeps nobody waiting.
    world.set_clock("2026-12-27T01:00:00Z");
    world.server.asked.lock().unwrap().clear();
    assert_eq!(world.run().await.0, Ended::Through);
    assert_eq!(*world.server.asked.lock().unwrap(), ["b"]);
    let counts = world.counts().await;
    assert_eq!(
        (counts.measured, counts.too_long, counts.waiting()),
        (1, 1, 0)
    );
    let status = status(&world.db, at("2026-12-27T02:00:00Z")).await.unwrap();
    assert_eq!(status.state, State::Done);
}

#[tokio::test]
async fn turning_it_off_drops_the_track_in_progress_and_notes_nothing() {
    let world = world("off", &["a"], &[("a", Gives::Endless)]).await;
    let off = AnalysisSetting { on: false, ..on() };
    let turn_off = async || world.db.set_analysis_setting(&off).await.unwrap();
    let (ended, _) = meanwhile(&world, turn_off).await;
    assert_eq!(ended.unwrap(), Ended::Closed);
    assert_eq!(world.rows().await, []);
}

#[tokio::test]
async fn a_shutdown_drops_the_track_in_progress_and_notes_nothing() {
    let world = world("shutdown", &["a"], &[("a", Gives::Endless)]).await;
    let started = Instant::now();
    let stop = async || world.cancel.cancel();
    let (ended, _) = meanwhile(&world, stop).await;
    assert!(matches!(ended, Err(JobError::Cancelled)), "{ended:?}");
    assert!(started.elapsed() < Duration::from_secs(4));
    assert_eq!(world.rows().await, []);
}

/// A signal to the whole process group ends the child as well.
#[tokio::test]
async fn a_child_that_ends_with_the_worker_is_no_failure() {
    let world = world("group", &["a"], &[("a", Gives::File("kill"))]).await;
    let analyser = AudioAnalyser::for_tests(CHILD, &world.dir.0);
    let outcome = analyser.measure(&world.server, "a").await;
    assert_eq!(outcome, Outcome::Later(Later::Stopped));
    world.cancel.cancel();
    let (ended, _) = world.try_run().await;
    assert!(matches!(ended, Err(JobError::Cancelled)), "{ended:?}");
    assert_eq!(world.rows().await, []);
}

async fn finish_a_run(world: &World, report: &Report, now: DateTime<Utc>) {
    run_of(world, report, now, TimeDelta::zero()).await;
}

async fn run_of(world: &World, report: &Report, now: DateTime<Utc>, long: TimeDelta) {
    let run = start_a_run(world, now).await;
    end_a_run(world, run, report, now + long).await;
}

/// The job and its run.
async fn start_a_run(world: &World, now: DateTime<Utc>) -> (i64, i64) {
    enqueue(&world.db).await.unwrap();
    let kinds = [JobKind::AudioAnalyse.name()];
    let job = world
        .db
        .claim_job("w", &kinds, Utc::now(), Duration::from_secs(9));
    let job = job.await.unwrap().unwrap();
    (job.id, world.db.start_run(&job, now).await.unwrap())
}

async fn end_a_run(world: &World, (job, run): (i64, i64), report: &Report, now: DateTime<Utc>) {
    let end = starr_db::runs::RunEnd::Succeeded(report);
    world.db.finish_run(run, end, now).await.unwrap();
    world.db.complete_job(job, "w").await.unwrap();
}

#[tokio::test]
async fn the_state_says_what_it_does_and_why_not() {
    let world = world("state", &["a", "b"], &[]).await;
    let db = &world.db;
    let open = night();
    let state = async |now| status(db, now).await.unwrap();

    let off = AnalysisSetting { on: false, ..on() };
    db.set_analysis_setting(&off).await.unwrap();
    assert_eq!(state(open).await.state, State::Off);
    assert_eq!(state(open).await.window, None);
    assert!(!has_work(db, open).await.unwrap());
    db.set_analysis_setting(&on()).await.unwrap();

    let noon = at("2026-12-25T12:00:00Z");
    let waits = state(noon).await;
    assert_eq!((waits.state, waits.counts.waiting()), (State::Waiting, 2));
    assert_eq!(waits.window.unwrap().from, at("2026-12-26T01:00:00Z"));
    assert!(!has_work(db, noon).await.unwrap());
    assert!(has_work(db, open).await.unwrap());
    assert_eq!(state(open).await.window.unwrap().from, open);

    // The last run could not reach the server.
    let item = |code: Problem| ReportItem {
        target: "Music (navidrome)".into(),
        outcome: ItemOutcome::Failed,
        code: Some(code.code().into()),
        detail: None,
    };
    let stuck = Ended::Problem(Problem::Server);
    let failed = report(&Counts::default(), vec![item(Problem::Server)], stuck).unwrap();
    assert_eq!(failed.expectation().status(), "unmet");
    finish_a_run(&world, &failed, open).await;
    let now = state(open).await;
    assert_eq!(
        (now.state, now.problem),
        (State::Stuck, Some(Problem::Server))
    );
    let now = state(noon).await;
    assert_eq!(
        (now.state, now.problem),
        (State::Waiting, Some(Problem::Server))
    );

    // Then it goes on.
    let (ended, counts) = world.run().await;
    let done = report(&counts, vec![], ended).unwrap();
    finish_a_run(&world, &done, open).await;
    let now = state(open).await;
    assert_eq!((now.state, now.problem), (State::Done, None));
    assert_eq!(now.counts.measured, 2);
    assert!(!has_work(db, open).await.unwrap());

    sqlx::query("DELETE FROM service_role")
        .execute(db.pool())
        .await
        .unwrap();
    assert_eq!(state(open).await.state, State::NoServer);
}

#[tokio::test]
async fn what_was_tried_tonight_waits_for_the_next_night() {
    let world = world("tonight", &["a"], &[("a", Gives::File("1"))]).await;
    world.run().await;
    let now = status(&world.db, night()).await.unwrap();
    assert_eq!(now.state, State::Waiting);
    assert_eq!(now.window.unwrap().from, at("2026-12-26T01:00:00Z"));
}

#[test]
fn the_nights_left_are_whole_ones_and_never_none() {
    let hours = TimeDelta::hours;
    let night = hours(5);
    // Ten hours of music in one hour.
    let pace = |running, music| Pace { running, music };
    let fast = pace(hours(2), hours(20));
    let nights = |left, open, pace| nights_left(left, open, night, pace);
    for (left, open, expected) in [
        (hours(150), None, 3),
        (hours(151), None, 4),
        (TimeDelta::minutes(4), None, 1),
        // Tracks of an unknown length.
        (hours(0), None, 1),
        // Two hours of this night are left: it counts as one.
        (hours(20), Some(hours(2)), 1),
        (hours(21), Some(hours(2)), 2),
        (hours(170), Some(hours(2)), 4),
        // From ten on in steps of five.
        (hours(50 * 10), None, 10),
        (hours(50 * 11), None, 15),
        (hours(50 * 31), None, 35),
    ] {
        assert_eq!(nights(left, open, fast), Some(expected), "{left} {open:?}");
    }
    // Not enough to go by, or nothing.
    let left = hours(150);
    assert_eq!(nights(left, None, Pace::default()), None);
    assert_eq!(nights(left, None, pace(hours(3), hours(0))), None);
    let half = TimeDelta::minutes(30);
    assert_eq!(nights(left, None, pace(half, hours(5))), None);
    // It is where the hours are that short.
    let short = nights_left(left, None, half, pace(half, hours(5)));
    assert_eq!(short, Some(30));
}

#[tokio::test]
async fn the_remaining_nights_are_told_once_a_night_was_measured_and_nothing_is_wrong() {
    let ids: Vec<String> = (0..12).map(|i| format!("{i:02}")).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let world = world("nights", &ids, &[]).await;
    let noon = at("2026-12-25T12:00:00Z");
    let nights = async |now| status(&world.db, now).await.unwrap().nights_left;
    assert_eq!(nights(noon).await, None, "nothing measured yet");

    // Two tracks in the five hours of the night before.
    world.measured(&ids[..2]).await;
    let two = Counts {
        measured: 2,
        ..Counts::default()
    };
    let through = report(&two, vec![], Ended::Closed).unwrap();
    let before = at("2026-12-24T01:00:00Z");
    run_of(&world, &through, before, TimeDelta::hours(5)).await;
    assert_eq!(nights(noon).await, Some(5));
    // Other hours count from the next look on.
    let set = async |setting| world.db.set_analysis_setting(&setting).await.unwrap();
    let longer = AnalysisSetting {
        end: 11 * 60,
        ..on()
    };
    set(longer).await;
    assert_eq!(nights(noon).await, Some(3));
    set(AnalysisSetting { on: false, ..on() }).await;
    assert_eq!(nights(noon).await, None, "it is off");
    set(on()).await;

    // A night without the server: nobody knows when it goes on.
    let item = ReportItem {
        target: "Music (navidrome)".into(),
        outcome: ItemOutcome::Failed,
        code: Some(Problem::Server.code().into()),
        detail: None,
    };
    let stuck = Ended::Problem(Problem::Server);
    let failed = report(&Counts::default(), vec![item], stuck).unwrap();
    finish_a_run(&world, &failed, night()).await;
    assert_eq!(nights(noon).await, None);
    // Nor while the next run tries whether it does.
    let run = start_a_run(&world, night()).await;
    let trying = status(&world.db, night()).await.unwrap();
    assert_eq!((trying.state, trying.nights_left), (State::Running, None));
    end_a_run(&world, run, &failed, night()).await;
    // And as before once it works again.
    let nothing = report(&Counts::default(), vec![], Ended::Through).unwrap();
    finish_a_run(&world, &nothing, night()).await;
    assert_eq!(nights(noon).await, Some(5));

    world.measured(&ids).await;
    assert_eq!(nights(noon).await, None, "done");
}

#[test]
fn a_length_may_differ_a_little_from_the_librarys() {
    for (measured, expected_ms) in [(200.4, 200_000), (1.0, 2_900), (28_300.0, 28_800_000)] {
        assert!(fits(measured, expected_ms), "{measured} {expected_ms}");
    }
    for (measured, expected_ms) in [(150.0, 200_000), (0.0, 30_000), (260.0, 200_000)] {
        assert!(!fits(measured, expected_ms), "{measured} {expected_ms}");
    }
}

/// Neither the report nor the debug output names what is measured.
#[tokio::test]
async fn a_report_has_counts_only() {
    let gives = [("b", Gives::File("3")), ("c", Gives::File("1"))];
    let world = world("report", &["a", "b", "c"], &gives).await;
    let (ended, counts) = world.run().await;
    let text = serde_json::to_string(&report(&counts, vec![], ended).unwrap()).unwrap();
    assert!(text.contains(r#""because_refused":1"#), "{text}");
    assert!(!text.contains("Secret"), "{text}");
    assert!(matches!(verdict(LATER, None), Verdict::Failed("failed")));
}
