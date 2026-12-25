//! The recurring check of all services: when it runs, what a failure does
//! and does not change, and what stays in the run list.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use secrecy::SecretString;
use serde_json::json;
use starr_core::adapters::SecretClass;
use starr_core::jobs::{ItemOutcome, RunState};
use starr_db::runs::RunFilter;
use starr_db::services::{NewServiceInstance, ServiceInstance, StoredCredential};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::secrets::CredentialKey;

const STATUS: &str = "/api/v3/system/status";

struct World {
    db: Database,
    jobs: SystemJobs,
}

/// A Radarr that answers as `reply` says from now on.
async fn answers(server: &MockServer, reply: ResponseTemplate) {
    server.reset().await;
    Mock::given(path(STATUS))
        .respond_with(reply)
        .mount(server)
        .await;
}

fn fine() -> ResponseTemplate {
    ResponseTemplate::new(200)
        .set_body_json(json!({ "appName": "Radarr", "version": "6.4.4.10685" }))
}

fn down() -> ResponseTemplate {
    ResponseTemplate::new(502)
}

impl World {
    async fn new() -> Self {
        Self {
            db: Database::open_in_memory().await.unwrap(),
            jobs: SystemJobs::new(CredentialKey::ephemeral()),
        }
    }

    async fn add(&self, name: &str, server: &MockServer) -> i64 {
        let sealer =
            starr_secrets::CredentialSealer::parse(self.jobs.credentials.recipient()).unwrap();
        let (recipient, ciphertext) = sealer
            .seal(&SecretString::from("a-key-of-some-length".to_owned()))
            .unwrap()
            .into_parts();
        let new = NewServiceInstance {
            adapter_type: "radarr",
            name,
            base_url: &server.uri(),
            public_url: None,
            credential: &StoredCredential {
                ciphertext,
                recipient,
                class: SecretClass::ServiceCredential,
            },
        };
        self.db.create_service(&new, Utc::now()).await.unwrap().id
    }

    async fn check(&self, payload: serde_json::Value) -> Report {
        let ctx = JobContext {
            db: self.db.clone(),
            payload,
            cancel: CancellationToken::new(),
        };
        self.jobs.run(JobKind::ServicesCheck, ctx).await.unwrap()
    }

    async fn check_all(&self) -> Report {
        self.check(json!({})).await
    }

    async fn check_one(&self, id: i64) -> Report {
        self.check(json!({ "instanceId": id })).await
    }

    async fn look_again(&self, id: i64) -> Report {
        self.check(json!({ "instanceId": id, "again": true })).await
    }

    async fn service(&self, id: i64) -> ServiceInstance {
        self.db.get_service(id).await.unwrap().unwrap()
    }

    /// Queued checks: payload and in how many seconds they are due.
    async fn queued(&self) -> Vec<(String, i64)> {
        let rows: Vec<(String, chrono::DateTime<Utc>)> = sqlx::query_as(
            "SELECT payload, run_after FROM job WHERE kind = 'services.check' ORDER BY id",
        )
        .fetch_all(self.db.pool())
        .await
        .unwrap();
        rows.into_iter()
            .map(|(payload, at)| (payload, (at - Utc::now()).num_seconds()))
            .collect()
    }
}

#[tokio::test]
async fn all_services_are_checked_every_quarter_of_an_hour_once_there_are_some() {
    let w = World::new().await;
    assert_eq!(
        JobKind::ServicesCheck.spec().schedule,
        Some(Duration::from_mins(15))
    );
    assert!(
        !w.jobs
            .has_work(JobKind::ServicesCheck, &w.db)
            .await
            .unwrap()
    );
    w.jobs.on_lease_acquired(&w.db).await.unwrap();
    assert_eq!(w.queued().await, vec![]);

    let server = MockServer::start().await;
    w.add("Movies", &server).await;
    assert!(
        w.jobs
            .has_work(JobKind::ServicesCheck, &w.db)
            .await
            .unwrap()
    );
}

/// After an update the new release's capabilities count at once, not when
/// the check left over from the old one comes due.
#[tokio::test]
async fn a_starting_worker_checks_at_once() {
    let w = World::new().await;
    let server = MockServer::start().await;
    w.add("Movies", &server).await;
    let kind = JobKind::ServicesCheck;
    let later = Utc::now() + chrono::TimeDelta::minutes(14);
    w.db.enqueue_job(
        &NewJob {
            kind: kind.name(),
            payload: "{}",
            unique_key: Some(&kind.unique_key()),
            trigger: Trigger::Schedule,
            run_after: later,
            max_attempts: 1,
        },
        Utc::now(),
    )
    .await
    .unwrap();

    w.jobs.on_lease_acquired(&w.db).await.unwrap();

    let queued = w.queued().await;
    assert_eq!(queued.len(), 1, "{queued:?}");
    assert_eq!(queued[0].0, "{}");
    assert!(queued[0].1 <= 0, "{queued:?}");
}

#[tokio::test]
async fn a_blip_hides_nothing_and_is_looked_at_again_after_a_minute() {
    let w = World::new().await;
    let server = MockServer::start().await;
    let id = w.add("Movies", &server).await;
    answers(&server, fine()).await;
    w.check_all().await;

    for reply in [
        down(),
        ResponseTemplate::new(404),
        ResponseTemplate::new(200).set_body_string("starting up"),
    ] {
        let before = w.service(id).await;
        assert_eq!(before.capabilities, vec!["requests"]);
        answers(&server, reply).await;
        let report = w.check_all().await;
        // The run says what happened, the service stays as it was: also
        // the time, which is that of the last answer.
        assert_eq!(report.items()[0].outcome, ItemOutcome::Failed);
        let during = w.service(id).await;
        assert_eq!(during.last_error, None);
        assert_eq!(during.last_check_at, before.last_check_at);
        assert_eq!(during.capabilities, before.capabilities);
        let queued = w.queued().await;
        assert_eq!(queued.len(), 1, "{queued:?}");
        assert_eq!(
            queued[0].0,
            json!({ "instanceId": id, "again": true }).to_string()
        );
        assert!((50..=60).contains(&queued[0].1), "{queued:?}");

        // Back a minute later: nobody noticed.
        answers(&server, fine()).await;
        w.look_again(id).await;
        assert_eq!(w.service(id).await.last_error, None);
    }
}

#[tokio::test]
async fn two_failures_in_a_row_are_an_outage_since_the_first_until_it_answers() {
    let w = World::new().await;
    let server = MockServer::start().await;
    let id = w.add("Movies", &server).await;
    answers(&server, fine()).await;
    w.check_all().await;

    answers(&server, down()).await;
    let first = Utc::now();
    w.check_all().await;
    let second = Utc::now();
    w.look_again(id).await;
    let broken = w.service(id).await;
    assert_eq!(broken.last_error.as_deref(), Some("transient"));
    let since = broken.failing_since.unwrap();
    assert!(since <= second && (since - first).num_seconds() >= -1);
    assert!(broken.last_check_at.unwrap() >= since);
    // What it can do is still known.
    assert_eq!(broken.capabilities, vec!["requests"]);
    assert_eq!(broken.detected_version.as_deref(), Some("6.4.4.10685"));

    w.check_all().await;
    assert_eq!(w.service(id).await.failing_since, Some(since));

    answers(&server, fine()).await;
    w.check_all().await;
    let back = w.service(id).await;
    assert_eq!((back.last_error, back.failing_since), (None, None));
}

/// A refusal is an answer: nothing to wait for. What the service was good
/// for is no longer known, and an outage afterwards does not bring it back.
#[tokio::test]
async fn a_refused_key_counts_at_once_and_an_outage_does_not_undo_it() {
    let w = World::new().await;
    let server = MockServer::start().await;
    let id = w.add("Movies", &server).await;
    answers(&server, fine()).await;
    w.check_all().await;
    assert!(w.service(id).await.accepted());

    answers(&server, ResponseTemplate::new(401)).await;
    w.check_all().await;
    let refused = w.service(id).await;
    assert_eq!(refused.last_error.as_deref(), Some("credentials_invalid"));
    assert!(refused.failing_since.is_some());
    assert!(!refused.accepted());

    answers(&server, down()).await;
    w.check_all().await;
    let away = w.service(id).await;
    assert_eq!(away.last_error.as_deref(), Some("transient"));
    assert!(!away.accepted());
}

/// The look that confirms an outage may be due in the minute of the look
/// that asks for it, which still holds its own key.
#[tokio::test]
async fn the_confirming_look_is_not_mistaken_for_the_running_one() {
    let w = World::new().await;
    let server = MockServer::start().await;
    let id = w.add("Movies", &server).await;
    answers(&server, ResponseTemplate::new(401)).await;
    w.check_all().await;
    let looks = w.queued().await.len();
    // Due in a second: within this minute or the next, both are taken.
    let since = Utc::now() - chrono::TimeDelta::seconds(299);
    sqlx::query("UPDATE service_instance SET failing_since = ?")
        .bind(since.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .execute(w.db.pool())
        .await
        .unwrap();
    for minutes in 0..=1 {
        let minute = Utc::now().timestamp() / 60 + minutes;
        let key = format!("services.check:{id}:again:{minute}");
        let job = NewJob {
            kind: JobKind::ServicesCheck.name(),
            payload: "{}",
            unique_key: Some(&key),
            trigger: Trigger::Schedule,
            run_after: Utc::now(),
            max_attempts: 1,
        };
        w.db.enqueue_job(&job, Utc::now()).await.unwrap();
    }
    let taken = w.queued().await.len();
    assert!(taken > looks);
    w.look_again(id).await;
    assert_eq!(w.queued().await.len(), taken + 1);
}

#[tokio::test]
async fn an_old_version_counts_at_once() {
    let w = World::new().await;
    let server = MockServer::start().await;
    let id = w.add("Movies", &server).await;
    let old = json!({ "appName": "Radarr", "version": "3.0.0.0" });
    answers(&server, ResponseTemplate::new(200).set_body_json(old)).await;
    w.check_all().await;
    let s = w.service(id).await;
    assert_eq!(s.last_error.as_deref(), Some("version_unsupported"));
    assert_eq!(s.detected_version.as_deref(), Some("3.0.0.0"));
}

#[tokio::test]
async fn check_now_shows_its_result_at_once() {
    let w = World::new().await;
    let server = MockServer::start().await;
    let id = w.add("Movies", &server).await;
    answers(&server, fine()).await;
    w.check_one(id).await;
    answers(&server, down()).await;
    w.check_one(id).await;
    let s = w.service(id).await;
    assert_eq!(s.last_error.as_deref(), Some("transient"));
    assert!(s.failing_since.is_some());
    assert!(s.accepted(), "still what the last answer said");
    // It may only be starting: looked at again soon.
    assert_eq!(w.queued().await.len(), 1);
}

/// A second look that is not the second failure in a row (the service
/// answered in between) shows nothing.
#[tokio::test]
async fn a_second_look_after_a_success_is_a_first_failure_again() {
    let w = World::new().await;
    let server = MockServer::start().await;
    let id = w.add("Movies", &server).await;
    answers(&server, down()).await;
    w.check_all().await;
    answers(&server, fine()).await;
    w.check_all().await;
    answers(&server, down()).await;
    w.look_again(id).await;
    assert_eq!(w.service(id).await.last_error, None);
    w.look_again(id).await;
    assert_eq!(w.service(id).await.last_error.as_deref(), Some("transient"));
}

/// The second look asks for the third one while it still runs itself.
#[tokio::test]
async fn a_new_outage_is_looked_at_every_minute_through_the_queue() {
    let w = World::new().await;
    let server = MockServer::start().await;
    let id = w.add("Movies", &server).await;
    answers(&server, down()).await;
    w.check_all().await;
    let db = w.db.clone();
    let worker = Worker::new(
        db.clone(),
        w.jobs,
        std::sync::Arc::new(Notify::new()),
        WorkerConfig::default(),
    );
    let stop = CancellationToken::new();
    for _ in 0..3 {
        // Due now, with the key of an earlier minute.
        let looks = sqlx::query(
            "UPDATE job SET run_after = created_at, unique_key = unique_key || '-'
             WHERE unique_key LIKE '%:again:%'",
        )
        .execute(db.pool())
        .await
        .unwrap();
        assert!(looks.rows_affected() >= 1);
        while worker.tick(&stop).await.unwrap() {}
        let s = db.get_service(id).await.unwrap().unwrap();
        assert_eq!(s.last_error.as_deref(), Some("transient"));
    }
}

/// The hanging service is first in line; the others have their result long
/// before it runs into its own limit.
#[tokio::test]
async fn a_service_that_hangs_does_not_delay_the_others() {
    let w = std::sync::Arc::new(World::new().await);
    let (stuck, broken, healthy) = (
        MockServer::start().await,
        MockServer::start().await,
        MockServer::start().await,
    );
    answers(&stuck, fine().set_delay(Duration::from_mins(1))).await;
    answers(&broken, ResponseTemplate::new(401)).await;
    answers(&healthy, fine()).await;
    w.add("Stuck", &stuck).await;
    let broken = w.add("Broken", &broken).await;
    let healthy = w.add("Healthy", &healthy).await;

    let run = {
        let w = w.clone();
        tokio::spawn(async move { w.check_all().await })
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        while w.service(healthy).await.last_check_at.is_none()
            || w.service(broken).await.last_check_at.is_none()
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(!run.is_finished());
    assert_eq!(w.service(healthy).await.last_error, None);
    run.abort();
}

/// A quarter-hourly run that found everything as before leaves the list
/// with the next one; what changed something stays.
#[tokio::test]
async fn the_run_list_keeps_changes_and_only_the_newest_uneventful_run() {
    let w = World::new().await;
    let server = MockServer::start().await;
    let id = w.add("Movies", &server).await;
    let kind = JobKind::ServicesCheck;
    let db = w.db.clone();
    let worker = Worker::new(
        db.clone(),
        w.jobs,
        std::sync::Arc::new(Notify::new()),
        WorkerConfig::default(),
    );
    let stop = CancellationToken::new();
    let sweep = async || {
        let job = NewJob {
            kind: kind.name(),
            payload: "{}",
            unique_key: Some(&kind.unique_key()),
            trigger: Trigger::Schedule,
            run_after: Utc::now() - chrono::TimeDelta::seconds(1),
            max_attempts: 1,
        };
        db.enqueue_job(&job, Utc::now()).await.unwrap();
        while worker.tick(&stop).await.unwrap() {}
        // The next one comes a quarter of an hour later.
        sqlx::query("UPDATE run SET finished_at = '2026-01-01T00:00:00.000Z'")
            .execute(db.pool())
            .await
            .unwrap();
    };
    let changes = async || {
        let runs = db
            .list_runs(RunFilter {
                kind: Some(kind.name()),
                limit: 50,
                ..RunFilter::default()
            })
            .await
            .unwrap();
        assert!(runs.iter().all(|r| r.state == RunState::Succeeded));
        runs.iter()
            .rev()
            .map(|r| r.report.as_ref().unwrap()["counters"]["changed"].as_u64())
            .collect::<Vec<_>>()
    };

    answers(&server, fine()).await;
    for _ in 0..5 {
        sweep().await;
    }
    assert_eq!(changes().await, vec![Some(1), Some(0)]);

    // An outage: when it began, when it was certain, and the newest run.
    answers(&server, down()).await;
    for _ in 0..5 {
        sweep().await;
    }
    assert_eq!(changes().await, vec![Some(1), Some(1), Some(1), Some(0)]);
    assert_eq!(
        db.get_service(id)
            .await
            .unwrap()
            .unwrap()
            .last_error
            .as_deref(),
        Some("transient")
    );
    answers(&server, fine()).await;
    sweep().await;
    assert_eq!(changes().await, vec![Some(1), Some(1), Some(1), Some(1)]);
}
