use std::time::Instant;

use chrono::TimeDelta;
use starr_core::heard_artists::{MIN_RECENT_MS, MIN_TOTAL_MS, SentId};

use super::*;
use crate::members::NewMember;
use crate::plays::{SOURCE_RECEIVED, SOURCE_SPOTIFY};
use crate::test_support::{TempDir, t0};

const A: Uuid = Uuid::from_u128(0xa);
const B: Uuid = Uuid::from_u128(0xb);

async fn member(db: &Database, username: &str) -> i64 {
    let new = NewMember {
        username,
        email: &format!("{username}@example.org"),
        display_name: username,
        password_hash: None,
    };
    db.create_member(&new, &[], t0()).await.unwrap()
}

async fn world() -> (Database, i64, i64) {
    let db = Database::open_in_memory().await.unwrap();
    let (mia, noah) = (member(&db, "mia").await, member(&db, "noah").await);
    (db, mia, noah)
}

/// A song of `artist`, who may be listed with an ID.
async fn song(db: &Database, artist: &str, mbid: Option<Uuid>) -> i64 {
    let (id,): (i64,) = sqlx::query_as(
        "INSERT INTO song (artist, title, duration_ms, artist_names, artist_mbids)
         VALUES (?1, 'Page ' || (SELECT COUNT(*) FROM song), 60000, iif(?2 IS NULL, NULL, json_array(?1)),
             iif(?2 IS NULL, NULL, json_array(?2))) RETURNING id",
    )
    .bind(artist)
    .bind(mbid.map(|id| id.to_string()))
    .fetch_one(&db.pool)
    .await
    .unwrap();
    id
}

async fn play(db: &Database, member: i64, song: i64, at: DateTime<Utc>, source: i64, ms: u64) {
    sqlx::query(
        "INSERT INTO play (member_id, played_at, song_id, source, ms_heard) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(member)
    .bind(at.timestamp())
    .bind(song)
    .bind(source)
    .bind(i64::try_from(ms).unwrap())
    .execute(&db.pool)
    .await
    .unwrap();
}

/// One long play from Spotify, long ago.
async fn heard(db: &Database, member: i64, artist: &str, ms: u64) {
    let song = song(db, artist, None).await;
    let at = t0() - TimeDelta::days(3000);
    play(db, member, song, at, SOURCE_SPOTIFY, ms).await;
}

async fn names(db: &Database, member: i64) -> Vec<String> {
    let artists = db.often_heard_artists(member, t0()).await.unwrap();
    artists.into_iter().map(|artist| artist.name).collect()
}

async fn rows(db: &Database, table: &str) -> i64 {
    let sql = format!("SELECT COUNT(*) FROM {table}");
    let (n,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .fetch_one(&db.pool)
        .await
        .unwrap();
    n
}

#[tokio::test]
async fn the_last_fifteen_months_count_for_themselves() {
    let (db, mia, noah) = world().await;
    let start = t0().checked_sub_months(Months::new(15)).unwrap();
    let second = TimeDelta::seconds(1);
    for (artist, at, ms) in [
        ("Within", start, MIN_RECENT_MS),
        ("Too Early", start - second, MIN_RECENT_MS),
        ("Too Short", start, MIN_RECENT_MS - 1),
        ("Long Ago", start - second, MIN_TOTAL_MS),
        ("Almost", start - second, MIN_TOTAL_MS - 1),
    ] {
        let song = song(&db, artist, None).await;
        play(&db, mia, song, at, SOURCE_SPOTIFY, ms).await;
    }
    heard(&db, noah, "Noah's", MIN_TOTAL_MS).await;
    assert_eq!(names(&db, mia).await, ["Long Ago", "Within"]);
    assert_eq!(names(&db, noah).await, ["Noah's"]);
}

#[tokio::test]
async fn hours_are_those_of_your_listening() {
    let (db, mia, _) = world().await;
    let blank = song(&db, "Blank", Some(A)).await;
    let minute = |n| t0() - TimeDelta::minutes(n);
    // Skipped after a moment: counts for nothing.
    play(&db, mia, blank, minute(1), SOURCE_SPOTIFY, 29_999).await;
    // A music server decides itself what it reports.
    play(&db, mia, blank, minute(2), SOURCE_RECEIVED, 1_000).await;
    play(&db, mia, blank, minute(3), SOURCE_SPOTIFY, MIN_TOTAL_MS).await;
    // Without a time heard the length of the song counts.
    play(&db, mia, blank, minute(4), SOURCE_RECEIVED, 0).await;
    sqlx::query("UPDATE play SET ms_heard = NULL WHERE ms_heard = 0")
        .execute(&db.pool)
        .await
        .unwrap();
    let artists = db.often_heard_artists(mia, t0()).await.unwrap();
    assert_eq!(artists.len(), 1);
    let artist = &artists[0];
    assert_eq!(artist.heard.plays, 3);
    assert_eq!(artist.heard.milliseconds, MIN_TOTAL_MS + 61_000);
    assert_eq!(artist.last_played_at, minute(2).timestamp());
    assert_eq!(artist.sent, SentId::One(A));

    let zone = starr_core::listening::TimeZone::parse("UTC").unwrap();
    let period = db.listening_period(mia, &zone, None, 1).await.unwrap();
    assert_eq!(period.artists[0].heard, artist.heard);
}

/// Ask for matching, as the job then sees it.
async fn asked(db: &Database, member: i64, now: DateTime<Utc>) -> MatchRequest {
    db.request_artist_matching(member, now).await.unwrap();
    db.artist_match_request(member).await.unwrap().unwrap()
}

async fn matches(db: &Database, member: i64) -> HashMap<String, Option<StoredMatch>> {
    let known = db.known_artists(member).await.unwrap();
    known.into_iter().map(|(k, v)| (k, v.matched)).collect()
}

#[tokio::test]
async fn a_search_is_stored_and_the_members_word_stays() {
    let (db, mia, noah) = world().await;
    heard(&db, mia, "Blank", MIN_TOTAL_MS).await;
    let request = asked(&db, mia, t0()).await;
    let store = async |found| {
        db.store_artist_search(&request, "blank", found, t0())
            .await
            .unwrap();
    };
    let is = |id| HashMap::from([("blank".to_owned(), id)]);
    store(None).await;
    assert_eq!(matches(&db, mia).await, is(None));
    let known = db.known_artists(mia).await.unwrap()["blank"];
    assert!(known.asked_lately(t0() + TimeDelta::hours(23)));
    assert!(!known.asked_lately(t0() + TimeDelta::hours(24)));
    store(Some(A)).await;
    assert_eq!(matches(&db, mia).await, is(Some(StoredMatch::Found(A))));
    assert_eq!(matches(&db, noah).await, HashMap::new());

    for (said, stored) in [
        (Some(B), StoredMatch::Picked(B)),
        (None, StoredMatch::Dismissed),
    ] {
        assert!(db.pick_artist(mia, "blank", said).await.unwrap());
        store(Some(A)).await;
        assert_eq!(matches(&db, mia).await, is(Some(stored)));
    }
}

#[tokio::test]
async fn a_search_from_before_a_deletion_is_stored_nowhere() {
    let (db, mia, _) = world().await;
    heard(&db, mia, "Blank", MIN_TOTAL_MS).await;
    let old = asked(&db, mia, t0()).await;
    assert!(db.waits_for_artists(&old).await.unwrap());
    db.delete_plays(mia).await.unwrap();
    // New plays and a new request at once, while the job is still at it.
    heard(&db, mia, "Page", MIN_TOTAL_MS).await;
    let new = asked(&db, mia, t0()).await;
    assert!(!db.waits_for_artists(&old).await.unwrap());
    db.store_artist_search(&old, "blank", Some(A), t0())
        .await
        .unwrap();
    db.end_artist_matching(&old).await.unwrap();
    assert_eq!(matches(&db, mia).await, HashMap::new());
    assert!(db.waits_for_artists(&new).await.unwrap());
    // Asking again is the same request.
    assert_eq!(
        asked(&db, mia, t0() + TimeDelta::minutes(1)).await.id,
        new.id
    );
}

#[tokio::test]
async fn a_request_waits_out_a_pause_and_ends_once() {
    let (db, mia, noah) = world().await;
    let later = |minutes| t0() + TimeDelta::minutes(minutes);
    let due = async |now| {
        let due = db.due_artist_match_requests(now).await.unwrap();
        due.iter().map(|r| r.member_id).collect::<Vec<_>>()
    };
    db.request_artist_matching(mia, t0()).await.unwrap();
    assert_eq!(due(t0()).await, [0; 0], "no plays, nothing to match");

    for member in [noah, mia] {
        heard(&db, member, "Blank", MIN_TOTAL_MS).await;
    }
    db.request_artist_matching(noah, t0()).await.unwrap();
    db.request_artist_matching(mia, later(1)).await.unwrap();
    assert_eq!(due(later(1)).await, [noah, mia]);
    db.pause_artist_matching(later(10)).await.unwrap();
    // Asking again does not end the pause.
    db.request_artist_matching(noah, later(2)).await.unwrap();
    assert_eq!(due(later(9)).await, [0; 0]);
    let requests = db.due_artist_match_requests(later(10)).await.unwrap();
    assert_eq!(requests.len(), 2);

    // Asked again while the last names were searched.
    db.request_artist_matching(mia, later(11)).await.unwrap();
    for request in &requests {
        db.end_artist_matching(request).await.unwrap();
    }
    assert_eq!(due(later(11)).await, [mia]);
    assert_eq!(db.artist_match_request(noah).await.unwrap(), None);
}

/// Mia and Noah with a history, a pick and a request each.
async fn matched() -> (Database, i64, i64) {
    let (db, mia, noah) = world().await;
    for member in [mia, noah] {
        heard(&db, member, "Blank", MIN_TOTAL_MS).await;
        db.pick_artist(member, "blank", Some(A)).await.unwrap();
        db.request_artist_matching(member, t0()).await.unwrap();
    }
    (db, mia, noah)
}

#[tokio::test]
async fn matches_go_with_the_plays_and_with_the_member() {
    let (db, mia, noah) = matched().await;
    db.delete_plays(mia).await.unwrap();
    assert_eq!(matches(&db, mia).await, HashMap::new());
    assert_eq!(db.artist_match_request(mia).await.unwrap(), None);
    assert_eq!(matches(&db, noah).await.len(), 1);
    // Nothing comes after them.
    assert!(!db.pick_artist(mia, "blank", None).await.unwrap());
    db.request_artist_matching(mia, t0()).await.unwrap();
    assert_eq!(rows(&db, "artist_match").await, 1);
    assert_eq!(rows(&db, "artist_match_request").await, 1);

    db.delete_unused_member(noah).await.unwrap();
    assert_eq!(rows(&db, "artist_match").await, 0);
    assert_eq!(rows(&db, "artist_match_request").await, 0);
}

#[tokio::test]
async fn a_tombstone_keeps_no_matches() {
    let (db, mia, noah) = matched().await;
    db.schedule_member_deletion(mia, "root", t0(), t0())
        .await
        .unwrap();
    db.tombstone_due_members(t0()).await.unwrap();
    db.delete_tombstoned_plays().await.unwrap();
    assert_eq!(matches(&db, mia).await, HashMap::new());
    assert_eq!(matches(&db, noah).await.len(), 1);

    // An older release deleted the plays and does not know the matches.
    sqlx::query("DELETE FROM play")
        .execute(&db.pool)
        .await
        .unwrap();
    db.delete_tombstoned_plays().await.unwrap();
    assert_eq!(rows(&db, "artist_match").await, 0);
    assert_eq!(rows(&db, "artist_match_request").await, 0);
}

/// Not a check but a measurement: `cargo test --release -p starr-db
/// heard_artists_speed -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "measures on a generated history, needs a release build"]
async fn heard_artists_speed() {
    let plays = 300_000_i64;
    let dir = TempDir::new();
    let db = Database::open(&dir.0.join("starr.db"), &dir.0.join("backups"))
        .await
        .unwrap();
    let mia = member(&db, "mia").await;
    // As `insights_speed`: a few songs are played far more than the rest.
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?)
         INSERT INTO song (id, artist, title, album, duration_ms)
         SELECT i, 'Placeholder Artist ' || (i % 3000), 'Placeholder Title ' || i,
                'Placeholder Album ' || (i / 10), 180000 + i % 90000 FROM n",
    )
    .bind(plays / 10)
    .execute(&db.pool)
    .await
    .unwrap();
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
         INSERT INTO play (member_id, played_at, song_id, source, ms_heard)
         SELECT ?2, ?4 - i * (378000000 / ?1),
                1 + (i * 7919 % ?3) * (i * 104729 % ?3) / ?3,
                iif(i % 6, 2, 1), iif(i % 6, 20000 + i * 31 % 220000, NULL) FROM n",
    )
    .bind(plays)
    .bind(mia)
    .bind(plays / 10)
    .bind(t0().timestamp())
    .execute(&db.pool)
    .await
    .unwrap();
    for run in 1..=5 {
        let start = Instant::now();
        let artists = db.often_heard_artists(mia, t0()).await.unwrap();
        println!(
            "{plays} plays, run {run}: {} artists in {:?}",
            artists.len(),
            start.elapsed()
        );
    }
}
