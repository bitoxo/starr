//! Several services at once, on a database file with connections of its own
//! for each of them.

use chrono::TimeDelta;
use starr_core::service_report::{ReportStatus, ServiceReport};
use starr_core::turns::ServiceRole;

use crate::Database;
use crate::acquisition_interface::OrderState;
use crate::acquisition_services::Caller;
use crate::acquisition_sorting::{SorterWord, move_past};
use crate::test_support::{TempDir, t0};

const ALBUMS: i64 = 20;

/// A list with [`ALBUMS`] albums and nobody to bring them.
async fn wishlist(dir: &TempDir) -> Database {
    let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO service_instance (id, adapter_type, name, base_url, credential_sealed,
             credential_recipient, created_at, updated_at)
         VALUES (1, 'wishlist', 'List', 'http://a', x'', '', 't', 't');
         INSERT INTO member (id, username, display_name, created_at) VALUES (1, 'm', 'M', 't');
         INSERT INTO catalog_item (id, kind, title, created_at, updated_at)
         VALUES (100, 'artist', 'X', 't', 't');
         INSERT INTO request (id, member_id, catalog_item_id, category, state, created_at,
             updated_at)
         VALUES (1, 1, 100, 'music', 'submitted', 't', 't');
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20)
         INSERT INTO catalog_item (id, kind, parent_id, title, created_at, updated_at)
         SELECT i, 'album', 100, 'Album ' || i, 't', 't' FROM n;
         INSERT INTO acquisition (id, catalog_item_id, category, service_instance_id, state,
             created_at, updated_at, submitted_at, quality_profile_id, root_folder_path)
         SELECT id, id, 'music', 1, 'submitted', '2026-10-01T00:00:00.000Z', 't',
                '2026-10-01T00:00:00.000Z', 0, 'wishlist'
         FROM catalog_item WHERE kind = 'album';
         INSERT INTO request_item (request_id, member_id, catalog_item_id, decision,
             acquisition_id)
         SELECT 1, 1, id, 'approved', id FROM acquisition;",
    )
    .execute(db.pool())
    .await
    .unwrap();
    db
}

async fn adapter(db: &Database, name: &str) -> Caller {
    let id = db
        .add_acquisition_service(name, ServiceRole::Adapter, name.as_bytes(), t0())
        .await
        .unwrap();
    Caller {
        id,
        role: ServiceRole::Adapter,
        paused: false,
    }
}

/// An hour after the day in which the first said nothing, all call at the
/// same moment, and the first reports: every album ends with one of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn services_that_call_at_once_never_share_an_album() {
    let dir = TempDir::new();
    let db = wishlist(&dir).await;
    let first = adapter(&db, "first").await;
    let second = adapter(&db, "second").await;
    let now = t0() + TimeDelta::hours(25);
    let report = |status| ServiceReport::new(status, None, None, None, now).unwrap();
    let mut calls = tokio::task::JoinSet::new();
    for order in 1..=ALBUMS {
        let own = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        let delivered = report(ReportStatus::Delivered);
        calls.spawn(async move {
            if order % 2 == 0 {
                let page = own.wanted_albums(second, 0, now).await.unwrap();
                (
                    second.id,
                    page.albums.iter().map(|a| a.id).collect::<Vec<_>>(),
                )
            } else {
                let state = own
                    .report_on_order(first, order, &delivered, &SorterWord::default())
                    .await
                    .unwrap();
                let taken = state == Some(OrderState::Open);
                (first.id, taken.then_some(order).into_iter().collect())
            }
        });
    }
    let calls = calls.join_all().await;
    let holders: Vec<(i64, i64)> =
        sqlx::query_as("SELECT acquisition_id, service_id FROM acquisition_offer")
            .fetch_all(db.pool())
            .await
            .unwrap();
    assert_eq!(holders.len(), 20, "each once");
    for (service, orders) in calls {
        for order in orders {
            assert!(holders.contains(&(order, service)), "{order} of {service}");
        }
    }
}

/// Orders for one album become one, one after the other: what was delivered
/// for each is still told apart, and stands before that of the one that
/// stays.
#[tokio::test]
async fn deliveries_of_joined_orders_never_share_a_number() {
    let dir = TempDir::new();
    let db = wishlist(&dir).await;
    sqlx::raw_sql(
        r#"INSERT INTO sorter_delivery (acquisition_id, delivery, service, brought_at,
               delivered, at)
           SELECT a.id, n.value, 'S' || a.id || n.value, '2026-10-01T00:00:00.000Z',
                  '{"count":0,"files":[]}', '2026-10-01T00:00:00.000Z'
           FROM acquisition a, json_each('[1, 2]') n WHERE a.id <= 3 ORDER BY a.id, n.value;
           INSERT INTO sorter_decision (acquisition_id, delivery, kind, detail, at)
           SELECT acquisition_id, delivery, 'too_little',
                  json_object('kind', 'too_little', 'files', acquisition_id * 10 + delivery,
                              'allKnown', json('true')), at
           FROM sorter_delivery ORDER BY id;"#,
    )
    .execute(db.pool())
    .await
    .unwrap();
    let mut conn = db.pool().acquire().await.unwrap();
    for from in [2, 3] {
        move_past(&mut conn, from, 1).await.unwrap();
    }
    drop(conn);
    let past = db.past_deliveries(&[1]).await.unwrap();
    let told: Vec<_> = past
        .iter()
        .map(|d| (d.service.as_deref().unwrap(), d.decisions[0].0.files))
        .collect();
    assert_eq!(
        told,
        [
            ("S31", 31),
            ("S32", 32),
            ("S21", 21),
            ("S22", 22),
            ("S11", 11),
            ("S12", 12)
        ]
    );
}

/// What an admin said of an order that goes stays in the history of the
/// other one, and nothing of it is carried out any more: its deliveries have
/// other numbers there.
#[tokio::test]
async fn what_was_said_of_a_joined_order_goes_along() {
    let dir = TempDir::new();
    let db = wishlist(&dir).await;
    let run = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO acquisition_sorting (acquisition_id, delivery, run, bin)
         VALUES (2, 1, ?, '{\"day\":\"2026-10-01\",\"files\":{\"count\":1,\"first\":[\"a.flac\"]}}')",
    )
    .bind(&run)
    .execute(db.pool())
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO sorter_correction (id, acquisition_id, kind, delivery, run, by_name, at, state)
         VALUES ('a', 2, 'put_back', NULL, ?1, 'admin', '2026-10-01T00:00:00.000Z', 'done'),
                ('b', 2, 'take', 1, ?1, 'admin', '2026-10-02T00:00:00.000Z', 'open'),
                ('c', 2, 'wrong', 1, NULL, 'admin', '2026-10-03T00:00:00.000Z', 'done'),
                ('d', 2, 'wrong', NULL, ?1, 'admin', '2026-10-04T00:00:00.000Z', 'done')",
    )
    .bind(&run)
    .execute(db.pool())
    .await
    .unwrap();
    let mut conn = db.pool().acquire().await.unwrap();
    move_past(&mut conn, 2, 1).await.unwrap();
    drop(conn);
    let said = db.past_corrections(&[1]).await.unwrap();
    let said: Vec<_> = said
        .iter()
        .map(|c| (c.id.as_str(), c.state.as_str(), c.delivery))
        .collect();
    // Sent back is still told apart from wrong in the folder.
    assert_eq!(
        said,
        [
            ("a", "done", None),
            ("b", "ended", None),
            ("c", "done", Some(0)),
            ("d", "done", None)
        ]
    );
    let there = db.files_in_place(&[1]).await.unwrap();
    assert_eq!(there[0].run.to_string(), run);
    assert_eq!(there[0].bin.as_ref().unwrap().files.count, 1);
}

/// What the sorter's rules refused is refused for 30 days, what an admin did
/// not want for good. More files than are on record are never compared.
#[tokio::test]
async fn the_word_of_an_admin_lasts_longer_than_a_rule() {
    let dir = TempDir::new();
    let db = wishlist(&dir).await;
    let day = |days| crate::ts(t0() - TimeDelta::days(days));
    let file = |audio: &str| {
        format!(
            r#"{{"path":"a","format":"flac","lengthMs":1,"whole":true,"audio":"{audio}","track":null}}"#
        )
    };
    for (delivery, reason, days, count) in [
        (1, "wrong", 300, 1),
        (2, "wrong_album", 31, 1),
        (3, "incomplete", 29, 1),
        (4, "poor", 1, 2),
    ] {
        let audio = file(&format!("{delivery:064}"));
        sqlx::query(
            "INSERT INTO sorter_delivery (acquisition_id, delivery, service, brought_at,
                 delivered, at, refused) VALUES (1, ?1, 'S', ?2, ?3, ?2, ?4)",
        )
        .bind(delivery)
        .bind(day(days))
        .bind(format!(r#"{{"count":{count},"files":[{audio}]}}"#))
        .bind(reason)
        .execute(db.pool())
        .await
        .unwrap();
    }
    let brief = db.sorter_brief(1, t0()).await.unwrap();
    let mut refused: Vec<_> = brief.refused.iter().map(|r| r.reason.as_str()).collect();
    refused.sort_unstable();
    assert_eq!(refused, ["incomplete", "wrong"]);
}
