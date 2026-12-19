#![allow(clippy::unwrap_used)]

use std::io::Write;

use chrono::{DateTime, TimeDelta};
use serde_json::{Value, json};
use starr_db::members::NewMember;
use starr_db::play_imports::{ImportState, Offered, PlayImport};

use super::*;
use crate::play_uploads::PlayUploads;
use crate::services_tests::TempDir;
use crate::spotify::tests::{archive, entry};

struct World {
    dir: TempDir,
    db: Database,
    uploads: PlayUploads,
    mia: i64,
    noah: i64,
}

async fn world(name: &str) -> World {
    let dir = TempDir::new(&format!("play-imports-{name}"));
    let db = Database::open(&dir.0.join("starr.db"), &dir.0.join("backups"))
        .await
        .unwrap();
    let mut ids = Vec::new();
    for username in ["mia", "noah"] {
        let member = NewMember {
            username,
            email: &format!("{username}@example.org"),
            display_name: username,
            password_hash: None,
        };
        ids.push(db.create_member(&member, &[], Utc::now()).await.unwrap());
    }
    World {
        uploads: PlayUploads::new(dir.0.join("imports")),
        dir,
        db,
        mia: ids[0],
        noah: ids[1],
    }
}

/// `count` plays, a minute apart and oldest first.
fn history(count: i64) -> Vec<u8> {
    let start: DateTime<Utc> = "2020-01-01T00:00:00Z".parse().unwrap();
    let entries: Vec<Value> = (0..count)
        .map(|i| {
            let ended = start + TimeDelta::minutes(i);
            entry(&ended.to_rfc3339(), 45_000, &format!("Track {}", i % 50))
        })
        .collect();
    json!(entries).to_string().into_bytes()
}

impl World {
    fn files(&self) -> usize {
        std::fs::read_dir(self.dir.0.join("imports")).map_or(0, Iterator::count)
    }

    /// Upload and check, as the API does.
    async fn upload(&self, member: i64, content: &[u8]) -> PlayImport {
        let (upload, mut file) = self.uploads.create().unwrap();
        file.write_all(content).unwrap();
        let summary = spotify::check(upload.open().unwrap(), Utc::now()).unwrap();
        let offered = self
            .db
            .offer_play_import(member, upload.name(), &summary, Utc::now())
            .await
            .unwrap();
        let Offered::Stored { import, .. } = offered else {
            panic!("another import is under way");
        };
        upload.keep();
        *import
    }

    async fn confirmed(&self, member: i64, content: &[u8]) -> i64 {
        let id = self.upload(member, content).await.id;
        self.db.confirm_play_import(member, id).await.unwrap();
        id
    }

    async fn run(&self) -> Result<Report, JobError> {
        self.run_until(CancellationToken::new()).await
    }

    async fn run_until(&self, cancel: CancellationToken) -> Result<Report, JobError> {
        let jobs = SystemJobs::new(secrets::CredentialKey::ephemeral())
            .with_play_uploads(self.uploads.clone());
        let ctx = JobContext {
            db: self.db.clone(),
            payload: json!({}),
            cancel,
        };
        jobs.run(JobKind::ListeningImport, ctx).await
    }

    async fn import(&self, member: i64) -> PlayImport {
        self.db.play_import(member).await.unwrap().unwrap()
    }

    async fn plays(&self, member: i64) -> u64 {
        self.db.play_totals(member).await.unwrap().plays
    }

    async fn sql(&self, sql: &'static str) {
        sqlx::query(sql).execute(self.db.pool()).await.unwrap();
    }
}

#[tokio::test]
async fn a_confirmed_upload_is_imported_once_and_deleted() {
    let w = world("once").await;
    // Never confirmed: stays as it is.
    w.upload(w.noah, &history(1)).await;
    let zip = archive(&[("a/Streaming_History_Audio_0.json", &history(12))]);
    for (added, already_there) in [(12, 0), (0, 12)] {
        w.confirmed(w.mia, &zip).await;
        let report = w.run().await.unwrap();
        assert_eq!(report.counter("plays_added"), Some(added));
        assert_eq!(report.counter("plays_already_there"), Some(already_there));
        let import = w.import(w.mia).await;
        assert_eq!(import.state, ImportState::Done);
        assert_eq!(
            (import.added, import.already_there()),
            (added, already_there)
        );
        assert_eq!(import.processed, 12);
        assert!(import.finished_at.is_some());
    }
    assert_eq!((w.plays(w.mia).await, w.plays(w.noah).await), (12, 0));
    assert_eq!(w.import(w.noah).await.state, ImportState::Checked);
    assert_eq!(w.files(), 1, "only the unconfirmed upload is left");
    let (heard, source): (i64, i64) = sqlx::query_as("SELECT DISTINCT ms_heard, source FROM play")
        .fetch_one(w.db.pool())
        .await
        .unwrap();
    assert_eq!((heard, source), (45_000, 2));
}

#[tokio::test]
async fn an_interrupted_import_runs_again_and_ends_up_complete() {
    let w = world("interrupted").await;
    w.confirmed(w.mia, &history(5_010)).await;
    // The second batch fails in the database.
    w.sql(
        "CREATE TRIGGER broken BEFORE INSERT ON play
         WHEN NEW.played_at >= unixepoch('2020-01-04T11:22:00Z')
         BEGIN SELECT RAISE(ABORT, 'broken'); END",
    )
    .await;
    assert!(matches!(w.run().await, Err(JobError::Db(_))));
    assert_eq!(w.plays(w.mia).await, 5_000);
    let import = w.import(w.mia).await;
    assert_eq!((import.state, import.added), (ImportState::Running, 5_000));
    assert_eq!(w.files(), 1);
    w.sql("DROP TRIGGER broken").await;

    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(matches!(
        w.run_until(cancelled).await,
        Err(JobError::Cancelled)
    ));

    w.run().await.unwrap();
    let import = w.import(w.mia).await;
    assert_eq!((import.state, import.attempts), (ImportState::Done, 2));
    assert_eq!((import.added, import.already_there()), (5_010, 0));
    assert_eq!(w.plays(w.mia).await, 5_010);
    assert_eq!(w.files(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_arrives_after_the_member_deleted_their_plays() {
    let w = world("deleted").await;
    w.confirmed(w.mia, &history(25_000)).await;
    let (report, ()) = tokio::join!(w.run(), async {
        while w.import(w.mia).await.processed == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        w.db.end_play_import(w.mia).await.unwrap();
        w.db.delete_plays(w.mia).await.unwrap();
    });
    report.unwrap();
    assert_eq!(w.plays(w.mia).await, 0);
    assert_eq!(w.db.play_room(w.mia).await.unwrap(), 1_000_000);
    assert_eq!(w.db.play_import(w.mia).await.unwrap(), None);
    assert_eq!(w.files(), 0);
}

#[tokio::test]
async fn a_history_that_gets_full_keeps_the_newest() {
    let w = world("full").await;
    w.confirmed(w.mia, &history(3)).await;
    w.run().await.unwrap();
    // Room for four more; the file has three known plays and seven new.
    w.sql("UPDATE member SET play_count = 999996").await;
    w.confirmed(w.mia, &history(10)).await;
    w.run().await.unwrap();
    let import = w.import(w.mia).await;
    assert_eq!(import.state, ImportState::Done);
    assert_eq!(
        (import.added, import.already_there(), import.not_stored),
        (4, 3, 3)
    );
    let minutes: Vec<(i64,)> =
        sqlx::query_as("SELECT (played_at + 45 - 1577836800) / 60 FROM play ORDER BY 1")
            .fetch_all(w.db.pool())
            .await
            .unwrap();
    let minutes: Vec<i64> = minutes.into_iter().map(|(m,)| m).collect();
    assert_eq!(minutes, [0, 1, 2, 6, 7, 8, 9]);
    // Once full, another import is told so and changes nothing.
    w.confirmed(w.mia, &history(10)).await;
    w.run().await.unwrap();
    let import = w.import(w.mia).await;
    assert_eq!(
        (import.added, import.already_there(), import.not_stored),
        (0, 7, 3)
    );
}

#[tokio::test]
async fn skipped_is_stored_as_the_file_says() {
    let w = world("skipped").await;
    let entries: Vec<Value> = [json!(true), json!(false), Value::Null]
        .into_iter()
        .enumerate()
        .map(|(i, skipped)| {
            let mut entry = entry(&format!("2020-01-01T00:0{i}:00Z"), 4_000, "Blank Page");
            entry["skipped"] = skipped;
            entry
        })
        .collect();
    w.confirmed(w.mia, json!(entries).to_string().as_bytes())
        .await;
    w.run().await.unwrap();
    let stored: Vec<(Option<bool>,)> =
        sqlx::query_as("SELECT skipped FROM play ORDER BY played_at")
            .fetch_all(w.db.pool())
            .await
            .unwrap();
    assert_eq!(stored, [(Some(true),), (Some(false),), (None,)]);
}

#[tokio::test]
async fn a_play_that_is_twice_in_the_file_needs_room_once() {
    let w = world("twice").await;
    w.sql("UPDATE member SET play_count = 999995").await;
    w.confirmed(w.mia, &history(5).repeat(2)).await;
    w.run().await.unwrap();
    let import = w.import(w.mia).await;
    assert_eq!(
        (import.added, import.already_there(), import.not_stored),
        (5, 5, 0)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_starr_does_not_use_up_the_attempts() {
    let w = world("stopped").await;
    w.confirmed(w.mia, &history(15_000)).await;
    let cancel = CancellationToken::new();
    let (result, ()) = tokio::join!(w.run_until(cancel.clone()), async {
        while w.import(w.mia).await.processed == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        cancel.cancel();
    });
    assert!(matches!(result, Err(JobError::Cancelled)));
    assert_eq!(w.import(w.mia).await.attempts, 0);
    w.run().await.unwrap();
    assert_eq!(w.plays(w.mia).await, 15_000);
}

#[tokio::test]
async fn an_upload_that_cannot_be_read_fails_without_holding_up_others() {
    let w = world("unreadable").await;
    let broken = w.upload(w.mia, &history(3)).await;
    w.db.confirm_play_import(w.mia, broken.id).await.unwrap();
    let path = w.dir.0.join("imports").join(broken.file.unwrap());
    std::fs::write(path, "damaged").unwrap();
    w.confirmed(w.noah, &history(3)).await;
    let report = w.run().await.unwrap();
    assert_eq!(report.failed(), 1);
    assert_eq!(w.import(w.mia).await.state, ImportState::Failed);
    assert_eq!(w.import(w.noah).await.state, ImportState::Done);
    assert_eq!(w.files(), 0);

    // Its file vanished.
    let lost = w.upload(w.mia, &history(3)).await;
    w.db.confirm_play_import(w.mia, lost.id).await.unwrap();
    w.uploads.delete(&lost.file.unwrap());
    w.run().await.unwrap();
    assert_eq!(w.import(w.mia).await.state, ImportState::Failed);

    // Started again and again without getting through.
    w.confirmed(w.mia, &history(3)).await;
    w.sql("UPDATE play_import SET attempts = 5 WHERE state = 'waiting'")
        .await;
    w.run().await.unwrap();
    assert_eq!(w.import(w.mia).await.state, ImportState::Failed);
    assert_eq!((w.plays(w.mia).await, w.files()), (0, 0));
}

#[tokio::test]
async fn housekeeping_deletes_unconfirmed_uploads_after_a_day_and_orphans() {
    let w = world("tidy").await;
    let now = Utc::now();
    w.upload(w.mia, &history(1)).await;
    w.confirmed(w.noah, &history(1)).await;
    let (orphan, _file) = w.uploads.create().unwrap();
    orphan.keep();
    let tidy = |now| play_imports::tidy(&w.db, &w.uploads, now);
    assert_eq!(tidy(now).await.unwrap(), 0, "nothing is old yet");
    assert_eq!(w.files(), 3);
    let old = std::time::SystemTime::now() - Duration::from_hours(2);
    for file in std::fs::read_dir(w.dir.0.join("imports")).unwrap() {
        let file = std::fs::File::options()
            .write(true)
            .open(file.unwrap().path())
            .unwrap();
        file.set_modified(old).unwrap();
    }
    assert_eq!(tidy(now).await.unwrap(), 1, "the orphan");
    assert_eq!(tidy(now + TimeDelta::hours(25)).await.unwrap(), 1);
    assert_eq!(w.db.play_import(w.mia).await.unwrap(), None);
    assert_eq!(w.files(), 1, "a confirmed upload stays");
    w.run().await.unwrap();
    assert_eq!(w.plays(w.noah).await, 1);
}

#[tokio::test]
async fn the_job_is_only_scheduled_while_an_import_is_under_way() {
    let w = world("schedule").await;
    let jobs = SystemJobs::new(secrets::CredentialKey::ephemeral());
    let has_work = || jobs.has_work(JobKind::ListeningImport, &w.db);
    w.upload(w.mia, &history(1)).await;
    assert!(!has_work().await.unwrap());
    w.confirmed(w.mia, &history(1)).await;
    assert!(has_work().await.unwrap());
    w.run().await.unwrap();
    assert!(!has_work().await.unwrap());
}
