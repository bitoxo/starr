//! Nothing of a Deezer album somebody notes in logs, runs, jobs, the audit
//! log or notifications, in its own test binary (the capture is
//! process-wide): noting, joining, looking for it, outages of either side,
//! a request, even at TRACE.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;

use axum::http::StatusCode;
use common::get;
use common::missing_albums::{
    ADMIN_NOTES, ARTIST, DEEZER_ARTIST, DEEZER_NAME, DEEZER_STRANGER, MbAlbum, NOTES, setup,
};
use serde_json::json;

const TITLE: &str = "Secretharbour";
const UPC: &str = "0000000080008";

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
async fn what_deezer_says_never_reaches_logs_runs_or_the_audit_log() {
    let capture = Capture(Arc::default());
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // Global, not for this thread only: SQLite works on threads of its own.
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let s = setup().await;
    for (id, artist) in [(7, DEEZER_ARTIST), (8, DEEZER_STRANGER)] {
        let album = (id, TITLE.to_owned(), UPC.to_owned(), artist);
        s.world.state().deezer.push(album);
    }
    let noah = &s.noah;
    for url in [
        format!("{NOTES}/similar?deezerId=7"),
        format!("{NOTES}/similar?deezerId=8"),
        format!("{NOTES}/artists?deezerId=8"),
        format!("{NOTES}/similar?deezerId=8&artistId={ARTIST}"),
    ] {
        let res = s.as_member(noah, get(&url)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    }
    let id = s.note(noah, json!({ "deezerId": 7 })).await;
    s.note(&s.m.mia, json!({ "deezerId": 7, "joinNote": id }))
        .await;
    s.admin(get(ADMIN_NOTES)).await;
    s.check().await;
    s.world.state().mb_down = true;
    s.check().await;
    s.as_member(noah, get(&format!("{NOTES}/similar?deezerId=7")))
        .await;
    s.world.state().mb_down = false;
    s.world.state().deezer_down = true;
    s.as_member(noah, get(NOTES)).await;
    s.check().await;
    s.world.state().deezer_down = false;
    s.world.state().albums.push(MbAlbum {
        barcode: Some(UPC),
        ..MbAlbum::new(1, "Night Harbour")
    });
    s.check().await;
    assert_eq!(s.requested(noah).await, ["Night Harbour"]);
    s.run("notifications.deliver").await;

    let logs = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("INTO album_entry"), "the capture must work");
    let secrets = [TITLE, UPC, DEEZER_NAME].map(str::to_lowercase);
    for secret in &secrets {
        let found = logs.lines().find(|l| l.to_lowercase().contains(secret));
        assert_eq!(found, None, "{secret} reached the logs");
    }
    let db = s.m.env.app.state.db.pool();
    for sql in [
        "SELECT COUNT(*), COALESCE(group_concat(COALESCE(report, '') || COALESCE(error, '')), '') FROM run",
        "SELECT COUNT(*), COALESCE(group_concat(payload), '') FROM job",
        "SELECT COUNT(*), COALESCE(group_concat(COALESCE(target, '') || COALESCE(details, '')), '') FROM audit_log",
        "SELECT COUNT(*), COALESCE(group_concat(payload), '') FROM notification",
    ] {
        let (rows, text): (i64, String) = sqlx::query_as(sql).fetch_one(db).await.unwrap();
        assert!(rows > 0, "{sql}");
        for secret in &secrets {
            assert!(!text.to_lowercase().contains(secret), "{sql}: {text}");
        }
    }
}
