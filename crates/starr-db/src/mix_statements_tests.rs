use chrono::TimeDelta;

use super::*;
use crate::mixes::{Built, MixAccount, NewEdition};
use crate::plays::tests::world;
use crate::test_support::t0;
use crate::tracks::tests::service;

fn at(minutes: i64) -> DateTime<Utc> {
    t0() + TimeDelta::minutes(minutes)
}

const LOREM: &str = r#"["lorem"]"#;
const IPSUM: &str = r#"["ipsum"]"#;

async fn due(db: &Database, minute: i64) -> bool {
    db.has_due_mixes(at(minute)).await.unwrap()
}

/// Nothing to look at until much later.
async fn settle(db: &Database, member: i64) {
    let seen = db.mix_setting(member).await.unwrap().unwrap().build_after;
    let put_off = db.build_mixes_after(member, &seen, at(9_000));
    assert!(put_off.await.unwrap());
}

#[tokio::test]
async fn a_statement_is_noted_once_and_taken_back_by_its_member_alone() {
    let (db, mia, noah) = world().await;
    db.turn_mixes_on(mia, "UTC", &["on_repeat"], t0())
        .await
        .unwrap();
    settle(&db, mia).await;

    let say = |member, kind, artist, minute| {
        db.state_about_artist(member, kind, artist, "Name", at(minute))
    };
    let (not, new) = say(mia, StatementKind::NotArtist, LOREM, 1).await.unwrap();
    assert!(new && due(&db, 1).await);
    settle(&db, mia).await;
    let (again, new) = say(mia, StatementKind::NotArtist, LOREM, 2).await.unwrap();
    assert_eq!((again, new), (not.clone(), false));
    assert!(!due(&db, 2).await);

    // A phase counts from the next edition: nothing to do now. Said again,
    // it lasted longer.
    let (phase, new) = say(mia, StatementKind::Phase, LOREM, 3).await.unwrap();
    assert!(new);
    let (longer, new) = say(mia, StatementKind::Phase, LOREM, 4).await.unwrap();
    assert!(!new);
    assert_eq!((longer.id, longer.stated_at), (phase.id, at(4)));
    say(noah, StatementKind::NotArtist, IPSUM, 5).await.unwrap();
    assert!(!due(&db, 5).await);

    let said = db.mix_statements(mia).await.unwrap();
    assert_eq!(said, [longer.clone(), not.clone()]);
    let shown = format!("{said:?}");
    assert!(
        !shown.contains("lorem") && !shown.contains("Name"),
        "{shown}"
    );

    // Noah cannot take back what Mia said.
    let back = db.take_back_statement(noah, not.id, at(6)).await.unwrap();
    assert_eq!(back, None);
    let back = db.take_back_statement(mia, longer.id, at(6)).await.unwrap();
    assert_eq!(back, Some(StatementKind::Phase));
    assert!(!due(&db, 6).await);
    let back = db.take_back_statement(mia, not.id, at(7)).await.unwrap();
    assert_eq!(back, Some(StatementKind::NotArtist));
    assert!(due(&db, 7).await);
    let back = db.take_back_statement(mia, not.id, at(8)).await.unwrap();
    assert_eq!(back, None);
    assert_eq!(db.mix_statements(mia).await.unwrap(), []);
    assert_eq!(db.mix_statements(noah).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_statement_outlives_the_mixes_and_the_history_but_not_the_member() {
    let (db, mia, _) = world().await;
    db.state_about_artist(mia, StatementKind::Phase, LOREM, "Name", t0())
        .await
        .unwrap();
    // A kind a newer release added is left alone.
    sqlx::query(
        "INSERT INTO mix_statement (member_id, kind, artist, artist_name, stated_at)
         VALUES (?, 'less', '[]', 'Other', '2026-11-01T00:00:00.000Z')",
    )
    .bind(mia)
    .execute(db.pool())
    .await
    .unwrap();
    db.delete_mixes(mia, at(1)).await.unwrap();
    db.delete_plays(mia).await.unwrap();
    assert_eq!(db.mix_statements(mia).await.unwrap().len(), 1);
    sqlx::query("DELETE FROM member WHERE id = ?")
        .bind(mia)
        .execute(db.pool())
        .await
        .unwrap();
    let (left,): (i64,) = sqlx::query_as("SELECT count(*) FROM mix_statement")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_track_is_found_in_the_members_own_mixes_only() {
    let (db, mia, noah) = world().await;
    let nd = service(&db, "nd").await;
    db.turn_mixes_on(mia, "UTC", &["on_repeat", "your_day"], t0())
        .await
        .unwrap();
    let account = MixAccount {
        service_id: nd,
        owner_id: "r-1".into(),
    };
    for (family, tracks) in [
        ("on_repeat", r#"[{"track":7},{"track":8}]"#),
        ("your_day", r#"[{"track":8}]"#),
    ] {
        let edition = Built::Edition(NewEdition {
            seed: 1,
            engine_version: 1,
            about: "{}",
            tracks,
            keep_earlier: false,
        });
        assert!(
            db.store_mix(mia, family, &account, edition, t0())
                .await
                .unwrap()
        );
    }
    let find = async |member, track| {
        let found = db.mix_edition_with(member, track).await.unwrap();
        found.map(|(edition, service)| (edition.tracks.len(), service))
    };
    assert_eq!(find(mia, 7).await, Some((25, nd)));
    assert_eq!(find(mia, 8).await, Some((13, nd)));
    assert_eq!(find(mia, 9).await, None);
    assert_eq!(find(noah, 7).await, None);
}
