use std::time::Instant;

use super::*;
use crate::members::NewMember;
use crate::plays::{SOURCE_RECEIVED, SOURCE_SERVER};
use crate::test_support::{TempDir, t0};

async fn member(db: &Database, username: &str) -> i64 {
    let new = NewMember {
        username,
        email: &format!("{username}@example.org"),
        display_name: username,
        password_hash: None,
    };
    db.create_member(&new, &[], t0()).await.unwrap()
}

struct Song<'a> {
    artist: &'a str,
    title: &'a str,
    album: Option<&'a str>,
    duration_ms: Option<i64>,
    artist_names: Option<&'a str>,
}

const SONG: Song<'_> = Song {
    artist: "The Placeholders",
    title: "Blank Page",
    album: None,
    duration_ms: None,
    artist_names: None,
};

async fn song(db: &Database, song: Song<'_>) -> i64 {
    let (id,): (i64,) = sqlx::query_as(
        "INSERT INTO song (artist, title, album, duration_ms, artist_names)
         VALUES (?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(song.artist)
    .bind(song.title)
    .bind(song.album)
    .bind(song.duration_ms)
    .bind(song.artist_names)
    .fetch_one(db.pool())
    .await
    .unwrap();
    id
}

async fn play(db: &Database, member: i64, at: &str, song: i64, source: i64, ms: Option<i64>) {
    sqlx::query(
        "INSERT INTO play (member_id, played_at, song_id, source, ms_heard) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(member)
    .bind(DateTime::parse_from_rfc3339(at).unwrap().timestamp())
    .bind(song)
    .bind(source)
    .bind(ms)
    .execute(db.pool())
    .await
    .unwrap();
}

/// A minute heard, from Spotify.
async fn minute(db: &Database, member: i64, at: &str, song: i64) {
    play(db, member, at, song, SOURCE_SPOTIFY, Some(60_000)).await;
}

fn zone(name: &str) -> TimeZone {
    TimeZone::parse(name).unwrap()
}

/// Weekday, hour and plays of every hour with plays.
fn when(period: &ListeningPeriod) -> Vec<(usize, usize, u64)> {
    let mut found = Vec::new();
    for (day, hours) in period.week.iter().enumerate() {
        for (hour, heard) in hours.iter().enumerate() {
            if heard.plays > 0 {
                found.push((day, hour, heard.plays));
            }
        }
    }
    found
}

fn named(favourites: &[Favourite]) -> Vec<(&str, &str, u64)> {
    favourites
        .iter()
        .map(|f| (&*f.name, &*f.artist, f.heard.plays))
        .collect()
}

#[tokio::test]
async fn without_plays_there_is_nothing() {
    let db = Database::open_in_memory().await.unwrap();
    let mia = member(&db, "mia").await;
    let utc = zone("UTC");
    assert_eq!(
        db.listening_summary(mia, &utc).await.unwrap(),
        ListeningSummary::default()
    );
    for year in [None, Some(2020), Some(i32::MIN)] {
        assert_eq!(
            db.listening_period(mia, &utc, year, 5).await.unwrap(),
            ListeningPeriod::default()
        );
    }
}

#[tokio::test]
async fn a_spotify_entry_counts_from_thirty_seconds_and_a_servers_play_always() {
    let db = Database::open_in_memory().await.unwrap();
    let mia = member(&db, "mia").await;
    let timed = song(
        &db,
        Song {
            duration_ms: Some(200_000),
            ..SONG
        },
    )
    .await;
    let untimed = song(
        &db,
        Song {
            title: "Untimed",
            ..SONG
        },
    )
    .await;
    for (at, song, source, ms) in [
        (
            "2018-01-01T10:00:00Z",
            untimed,
            SOURCE_SPOTIFY,
            Some(29_999),
        ),
        ("2020-02-01T10:00:00Z", timed, SOURCE_SPOTIFY, Some(30_000)),
        ("2020-03-01T10:00:00Z", timed, SOURCE_RECEIVED, None),
        ("2020-04-01T10:00:00Z", timed, SOURCE_SERVER, None),
        ("2020-05-01T10:00:00Z", untimed, SOURCE_RECEIVED, None),
        ("2022-05-01T10:00:00Z", timed, SOURCE_SPOTIFY, Some(5_000)),
    ] {
        play(&db, mia, at, song, source, ms).await;
    }
    let summary = db.listening_summary(mia, &zone("UTC")).await.unwrap();
    // The time heard, else the track's length, else nothing.
    let all = Heard {
        plays: 4,
        milliseconds: 430_000,
    };
    assert_eq!(summary.heard, all);
    assert_eq!(summary.years, [(2020, all)]);
    let first = summary.first_play.unwrap();
    assert_eq!(
        (first.played_at.to_rfc3339().as_str(), &*first.title),
        ("2020-02-01T10:00:00+00:00", "Blank Page")
    );
}

#[tokio::test]
async fn a_year_ends_at_the_members_midnight() {
    let db = Database::open_in_memory().await.unwrap();
    let mia = member(&db, "mia").await;
    let id = song(&db, SONG).await;
    // Around new year in Vienna (UTC+1), and two years later.
    for at in [
        "2019-12-31T22:59:59Z",
        "2019-12-31T23:00:00Z",
        "2022-06-01T12:00:00Z",
    ] {
        minute(&db, mia, at, id).await;
    }
    let years = async |name| -> Vec<(i32, u64)> {
        db.listening_summary(mia, &zone(name))
            .await
            .unwrap()
            .years
            .iter()
            .map(|(year, heard)| (*year, heard.plays))
            .collect()
    };
    assert_eq!(
        years("Europe/Vienna").await,
        [(2019, 1), (2020, 1), (2021, 0), (2022, 1)]
    );
    assert_eq!(
        years("UTC").await,
        [(2019, 2), (2020, 0), (2021, 0), (2022, 1)]
    );
    assert_eq!(
        years("Pacific/Auckland").await,
        [(2020, 2), (2021, 0), (2022, 1)]
    );
    let vienna = async |year| {
        db.listening_period(mia, &zone("Europe/Vienna"), Some(year), 5)
            .await
            .unwrap()
    };
    // Tuesday, the last hour; then Wednesday, the first.
    assert_eq!(when(&vienna(2019).await), [(1, 23, 1)]);
    assert_eq!(when(&vienna(2020).await), [(2, 0, 1)]);
    assert_eq!(vienna(2021).await, ListeningPeriod::default());
    assert_eq!(vienna(2020).await.songs[0].heard.plays, 1);
}

#[tokio::test]
async fn hours_follow_both_changes_of_the_clocks() {
    let db = Database::open_in_memory().await.unwrap();
    let mia = member(&db, "mia").await;
    let id = song(&db, SONG).await;
    for at in [
        // Sunday 2020-03-29: after 01:59:59 comes 03:00.
        "2020-03-29T00:59:59Z",
        "2020-03-29T01:00:00Z",
        // Sunday 2020-10-25: 02:00 to 02:59 comes twice.
        "2020-10-25T00:30:00Z",
        "2020-10-25T01:30:00Z",
        "2020-10-25T02:00:00Z",
        // Noon UTC on a Monday in winter and in summer.
        "2020-01-06T12:00:00Z",
        "2020-07-06T12:00:00Z",
    ] {
        minute(&db, mia, at, id).await;
    }
    let period = db
        .listening_period(mia, &zone("Europe/Vienna"), None, 5)
        .await
        .unwrap();
    assert_eq!(
        when(&period),
        [(0, 13, 1), (0, 14, 1), (6, 1, 1), (6, 2, 2), (6, 3, 2)]
    );
}

#[tokio::test]
async fn the_same_song_from_several_sources_is_one_and_members_stay_apart() {
    let db = Database::open_in_memory().await.unwrap();
    let mia = member(&db, "mia").await;
    let noah = member(&db, "noah").await;
    let spotify = song(
        &db,
        Song {
            album: Some("Lorem"),
            ..SONG
        },
    )
    .await;
    let server = song(
        &db,
        Song {
            artist: "The Placeholders feat. Sample Trio",
            title: "blank page",
            album: Some("Lorem"),
            duration_ms: Some(200_000),
            artist_names: Some(r#"["The Placeholders","Sample Trio"]"#),
        },
    )
    .await;
    // Its first single artist was unusable.
    let odd = song(
        &db,
        Song {
            artist: "Sample Trio",
            title: "Other",
            artist_names: Some(r#"[null,"Guest"]"#),
            ..SONG
        },
    )
    .await;
    minute(&db, mia, "2020-01-01T10:00:00Z", spotify).await;
    minute(&db, mia, "2020-01-02T10:00:00Z", spotify).await;
    play(
        &db,
        mia,
        "2021-01-01T10:00:00Z",
        server,
        SOURCE_RECEIVED,
        None,
    )
    .await;
    minute(&db, mia, "2021-01-02T10:00:00Z", odd).await;
    for day in 1..9 {
        minute(&db, noah, &format!("2021-01-0{day}T10:00:00Z"), odd).await;
    }

    let utc = zone("UTC");
    let summary = db.listening_summary(mia, &utc).await.unwrap();
    assert_eq!((summary.songs, summary.artists), (2, 2));
    assert_eq!(summary.heard.plays, 4);
    let period = db.listening_period(mia, &utc, None, 5).await.unwrap();
    assert_eq!(
        named(&period.songs),
        [
            ("Blank Page", "The Placeholders", 3),
            ("Other", "Sample Trio", 1)
        ]
    );
    assert_eq!(named(&period.albums), [("Lorem", "The Placeholders", 3)]);
    assert_eq!(
        named(&period.artists),
        [("The Placeholders", "", 3), ("Sample Trio", "", 1)]
    );
    assert_eq!(
        db.listening_period(mia, &utc, None, 1).await.unwrap().songs,
        period.songs[..1]
    );
    let of_2021 = db.listening_period(mia, &utc, Some(2021), 5).await.unwrap();
    assert_eq!(of_2021.songs[0].heard.plays, 1);
}

/// Not a check but a measurement: `cargo test --release -p starr-db
/// insights_speed -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "measures on a generated history, needs a release build"]
async fn insights_speed() {
    for plays in [300_000_i64, 1_000_000] {
        let dir = TempDir::new();
        let db = Database::open(&dir.0.join("starr.db"), &dir.0.join("backups"))
            .await
            .unwrap();
        let mia = member(&db, "mia").await;
        // One song per ten plays, a few played far more than the rest; every
        // sixth play as a music server reports it, without a time heard.
        sqlx::query(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?)
             INSERT INTO song (id, artist, title, album, duration_ms)
             SELECT i, 'Placeholder Artist ' || (i % 3000), 'Placeholder Title ' || i,
                    'Placeholder Album ' || (i / 10), 180000 + i % 90000 FROM n",
        )
        .bind(plays / 10)
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
             INSERT INTO play (member_id, played_at, song_id, source, ms_heard)
             SELECT ?2, 1420070400 + i * (378000000 / ?1),
                    1 + (i * 7919 % ?3) * (i * 104729 % ?3) / ?3,
                    iif(i % 6, 2, 1), iif(i % 6, 20000 + i * 31 % 220000, NULL) FROM n",
        )
        .bind(plays)
        .bind(mia)
        .bind(plays / 10)
        .execute(db.pool())
        .await
        .unwrap();
        let vienna = zone("Europe/Vienna");
        for run in 1..=3 {
            let start = Instant::now();
            let summary = db.listening_summary(mia, &vienna).await.unwrap();
            let took_summary = start.elapsed();
            let start = Instant::now();
            db.listening_period(mia, &vienna, None, 6).await.unwrap();
            let took_all = start.elapsed();
            let start = Instant::now();
            db.listening_period(mia, &vienna, Some(2021), 6)
                .await
                .unwrap();
            println!(
                "{plays} plays ({} songs), run {run}: summary {took_summary:?}, \
                 all years {took_all:?}, one year {:?}",
                summary.songs,
                start.elapsed()
            );
        }
    }
}
