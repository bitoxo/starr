//! The key of a service the admin runs and the texts it sends stay out of
//! the logs, in its own test binary (the capture is process-wide): used,
//! refused and with a failing database, even at TRACE.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;

use axum::http::StatusCode;
use common::{Req, elevate_in_place, get, post, setup_admin, test_app};
use serde_json::json;

const TEXT: &str = "Secrettext";
const WANTED: &str = "/api/v1/acquisition/wanted";

/// One approved album on the wishlist, as acquisition 1.
const LISTED: [&str; 6] = [
    "INSERT INTO member (id, username, display_name, created_at) VALUES (1, 'mia', 'Mia', '2026-11-01')",
    "INSERT INTO service_instance (id, adapter_type, name, base_url, credential_sealed,
                                   credential_recipient, credential_class, created_at, updated_at)
     VALUES (1, 'wishlist', 'List', 'http://wishlist.invalid', x'', '', 'service',
             '2026-11-01', '2026-11-01')",
    "INSERT INTO catalog_item (id, kind, parent_id, title, created_at, updated_at)
     VALUES (1, 'artist', NULL, 'Artist', '2026-11-01', '2026-11-01'),
            (2, 'album', 1, 'Album', '2026-11-01', '2026-11-01')",
    "INSERT INTO acquisition (id, catalog_item_id, category, service_instance_id, state,
                              created_at, updated_at, quality_profile_id, root_folder_path)
     VALUES (1, 2, 'music', 1, 'submitted', '2026-11-01T00:00:00.000Z',
             '2026-11-01T00:00:00.000Z', 0, 'wishlist')",
    "INSERT INTO request (id, member_id, catalog_item_id, category, state, created_at, updated_at)
     VALUES (1, 1, 1, 'music', 'submitted', '2026-11-01', '2026-11-01')",
    "INSERT INTO request_item (request_id, member_id, catalog_item_id, decision, acquisition_id)
     VALUES (1, 1, 2, 'approved', 1)",
];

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
async fn the_key_and_the_texts_never_reach_the_logs() {
    let capture = Capture(Arc::default());
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // Global, not for this thread only: SQLite works on threads of its own.
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let app = test_app().await;
    let admin = setup_admin(&app).await;
    elevate_in_place(&app, &admin).await;
    let res = post(
        "/api/v1/admin/acquisition-services",
        json!({ "name": "First", "role": "adapter" }),
    )
    .cookie(&admin)
    .send(&app)
    .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let key = res.body["key"].as_str().unwrap().to_owned();
    let send = |req: Req| {
        req.origin(None)
            .header("authorization", &format!("Bearer {key}"))
            .send(&app)
    };
    let status = format!("{WANTED}/1/status");

    assert_eq!(send(get(WANTED)).await.status, StatusCode::OK);
    // A key someone put in the address by mistake.
    let res = send(get(&format!("{WANTED}?key={key}"))).await;
    assert_eq!(res.status, StatusCode::OK);
    let report = || json!({ "status": "failed", "message": TEXT });
    let res = send(post(&status, report())).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let hello = "/api/v1/acquisition/hello";
    let attention = json!({ "state": "attention", "message": TEXT, "version": TEXT });
    let res = send(post(hello, attention)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    // An album on the wishlist: the text is stored.
    for statement in LISTED {
        sqlx::query(statement)
            .execute(app.state.db.pool())
            .await
            .unwrap();
    }
    let res = send(post(&status, report())).await;
    assert_eq!(res.body["order"], "open", "{}", res.raw);
    for refused in [
        json!({ "status": TEXT }),
        json!({ "status": "failed", "message": TEXT.repeat(30) }),
    ] {
        let res = send(post(&status, refused)).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(!res.raw.contains(TEXT), "{}", res.raw);
    }
    sqlx::query("DROP TABLE acquisition_offer")
        .execute(app.state.db.pool())
        .await
        .unwrap();
    let one = format!("{WANTED}/1");
    for req in [get(WANTED), get(&one), post(&status, report())] {
        let res = send(req).await;
        assert_eq!(res.status, StatusCode::INTERNAL_SERVER_ERROR);
    }
    sqlx::query("DROP TABLE acquisition_service")
        .execute(app.state.db.pool())
        .await
        .unwrap();
    let res = send(get(WANTED)).await;
    assert_eq!(res.status, StatusCode::INTERNAL_SERVER_ERROR);

    let logs = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains(WANTED), "the capture works");
    assert!(!logs.contains(&key), "the key was logged");
    assert!(!logs.contains(TEXT), "a text was logged");
}
