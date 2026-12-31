//! The list of requests with thousands of albums Starr decided about.

use std::time::{Duration, Instant};

use starr_core::sorting::DecisionKind;

use crate::Database;
use crate::requests::RequestFilter;
use crate::sorter_questions::{DecidedAlbums, NewestDecision};
use crate::test_support::t0;

const REQUESTS: i64 = 5_000;

/// Each request has an album with three decisions: first files that did not
/// fit, a month before [`t0`], then at `t0` an edition an admin chose before,
/// and for every tenth also three of its own at once: that old files were
/// replaced says most.
async fn decided() -> Database {
    let db = Database::open_in_memory().await.unwrap();
    let now = crate::ts(t0());
    let before = crate::ts(t0() - chrono::TimeDelta::days(30));
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "INSERT INTO member (id, username, display_name, created_at)
             VALUES (1, 'm', 'M', '{before}');
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {REQUESTS})
         INSERT INTO catalog_item (id, kind, title, created_at, updated_at)
             SELECT i, 'artist', 'Artist ' || i, '{before}', '{before}' FROM n;
         INSERT INTO catalog_item (id, kind, parent_id, title, created_at, updated_at)
             SELECT id + 10000, 'album', id, 'Album ' || id, '{before}', '{before}'
             FROM catalog_item;
         INSERT INTO request (id, member_id, catalog_item_id, category, state, created_at,
                 updated_at)
             SELECT id, 1, id, 'music', 'available', '{before}', '{before}'
             FROM catalog_item WHERE kind = 'artist';
         INSERT INTO acquisition (id, catalog_item_id, category, state, created_at, updated_at,
                 quality_profile_id, root_folder_path)
             SELECT id, id, 'music', 'available', '{before}', '{before}', 0, 'x'
             FROM catalog_item WHERE kind = 'album';
         INSERT INTO request_item (request_id, member_id, catalog_item_id, decision,
                 acquisition_id)
             SELECT id - 10000, 1, id, 'approved', id FROM acquisition;
         INSERT INTO sorter_decision (acquisition_id, delivery, kind, detail, at)
             SELECT id, 1, 'not_all_fit', '{{}}', '{before}' FROM acquisition;
         INSERT INTO sorter_decision (acquisition_id, delivery, kind, detail, at)
             SELECT id, 2, 'edition_chosen', '{{}}', '{now}' FROM acquisition;
         INSERT INTO sorter_decision (acquisition_id, delivery, kind, detail, at)
             SELECT a.id, 2, k.value, '{{}}', '{now}' FROM acquisition a
             JOIN json_each('[\"several_editions\", \"replaced_old\", \"files_left\"]') k
             WHERE a.id % 10 = 0;"
    )))
    .execute(db.pool())
    .await
    .unwrap();
    db
}

#[tokio::test]
async fn thousands_of_decisions_are_read_with_one_quick_query() {
    let db = decided().await;
    let ids: Vec<i64> = (1..=REQUESTS).collect();
    let begun = Instant::now();
    let marks = db.decided_by_starr(&ids).await.unwrap();
    let old = |kind| NewestDecision {
        kind,
        at: t0() - chrono::TimeDelta::days(30),
    };
    assert_eq!(marks.len(), ids.len());
    assert_eq!(marks[&7], old(DecisionKind::NotAllFit));
    let newest = NewestDecision {
        kind: DecisionKind::ReplacedOld,
        at: t0(),
    };
    assert_eq!(marks[&20], newest);

    let week = t0() - chrono::TimeDelta::days(7);
    let since = |since| RequestFilter {
        decided_since: Some(since),
        limit: Some(10_000),
        ..RequestFilter::default()
    };
    let found = db.list_requests(since(week)).await.unwrap();
    assert_eq!(found.len(), 500);
    assert!(found.iter().all(|r| r.id % 10 == 0));
    let number = db.decided_since(week).await.unwrap();
    let expected = DecidedAlbums {
        albums: 500,
        replaced: 500,
    };
    assert_eq!(number, expected);
    // Without an index each of these takes minutes.
    assert!(
        begun.elapsed() < Duration::from_secs(10),
        "{:?}",
        begun.elapsed()
    );
}
