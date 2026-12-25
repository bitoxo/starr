//! No artist a member plays in logs, runs, jobs or the audit log, in its own
//! test binary (the capture is process-wide): matching, an outage, refused
//! names, picking, following, and what the jobs for new follows then do, even
//! at TRACE.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::http::StatusCode;
use common::heard_artists::{mbid, world};
use serde_json::json;
use wiremock::matchers::path;
use wiremock::{Mock, ResponseTemplate};

/// Every name starts so, in any case.
const SECRET: &str = "secretartist";

#[derive(Clone)]
struct Capture(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn artists_a_member_plays_never_reach_logs_runs_or_the_audit_log() {
    let capture = Capture(Arc::default());
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // Global, not for this thread only: SQLite works on threads of its own.
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let w = world().await;
    let mia = &w.m.mia;
    for (n, name) in ["One", "Two", "Three"].into_iter().enumerate() {
        let name = format!("Secretartist {name}");
        let hours = 90 - i64::try_from(n).unwrap();
        w.heard(mia, &name, hours, None).await;
    }
    w.names
        .know("secretartist one", &[(1, "Secretartist One", 100, None)]);
    w.names.know(
        "secretartist two",
        &[
            (2, "Secretartist Two", 100, None),
            (3, "Secretartist Two", 90, None),
        ],
    );
    let db = w.m.env.app.state.db.pool();
    let resume = || sqlx::query("UPDATE artist_match_request SET run_after = requested_at");
    // An outage after the first name, then a refusal of the third.
    w.names.fails_after.store(1, Ordering::SeqCst);
    w.match_artists(mia).await;
    assert_eq!(w.list(mia).await["matching"], "paused");
    w.names.fails_after.store(2, Ordering::SeqCst);
    resume().execute(db).await.unwrap();
    w.match_artists(mia).await;
    w.names.fails_after.store(usize::MAX, Ordering::SeqCst);
    w.names.refuses.store(true, Ordering::SeqCst);
    resume().execute(db).await.unwrap();
    w.match_artists(mia).await;
    assert_eq!(w.names.asked().len(), 3);

    let two = "Secretartist Two";
    let res = w.pick(mia, two, Some(mbid(9))).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    let res = w.pick(mia, two, Some(mbid(2))).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let res = w.follow(mia, &[mbid(1), mbid(2)]).await;
    assert_eq!(res.body["created"], 2, "{}", res.raw);
    // The first is recorded and checked, the second refused.
    Mock::given(path(format!("/ws/2/artist/{}", mbid(1))))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({ "id": mbid(1), "name": "Secretartist One", "type": "Person" }),
            ),
        )
        .with_priority(1)
        .mount(&w.m.mb)
        .await;
    Mock::given(path(format!("/ws/2/artist/{}", mbid(2))))
        .respond_with(ResponseTemplate::new(400).set_body_string("bad request"))
        .with_priority(1)
        .mount(&w.m.mb)
        .await;
    w.m.env.drain().await;
    let checked = "SELECT COUNT(*) FROM follow WHERE checked_at IS NOT NULL";
    let (checked,): (i64,) = sqlx::query_as(checked).fetch_one(db).await.unwrap();
    assert_eq!(checked, 2);
    // The database refuses the next pick.
    sqlx::query(
        "CREATE TRIGGER broken BEFORE UPDATE ON artist_match
         BEGIN SELECT RAISE(ABORT, 'broken'); END",
    )
    .execute(db)
    .await
    .unwrap();
    let res = w.pick(mia, two, None).await;
    assert_eq!(res.status, StatusCode::INTERNAL_SERVER_ERROR, "{}", res.raw);

    let logs = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("INTO artist_match"), "the capture must work");
    assert!(logs.contains("broken"), "the failure itself is logged");
    let found = logs.lines().find(|l| l.to_lowercase().contains(SECRET));
    assert_eq!(found, None, "a name reached the logs");
    for sql in [
        "SELECT COUNT(*), COALESCE(group_concat(COALESCE(report, '') || COALESCE(error, '')), '') FROM run",
        "SELECT COUNT(*), COALESCE(group_concat(payload), '') FROM job",
        "SELECT COUNT(*), COALESCE(group_concat(COALESCE(target, '') || COALESCE(details, '')), '') FROM audit_log",
    ] {
        let (rows, text): (i64, String) = sqlx::query_as(sql).fetch_one(db).await.unwrap();
        assert!(rows > 0, "{sql}");
        assert!(!text.to_lowercase().contains(SECRET), "{sql}: {text}");
    }
}
