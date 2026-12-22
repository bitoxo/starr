use std::time::Instant;

use super::*;
use crate::members::NewMember;
use crate::plays::{SOURCE_RECEIVED, SOURCE_SERVER};
use crate::test_support::{TempDir, t0};
use crate::tracks::tests::service;
use starr_core::listening::FORGOTTEN_MIN_RECENT_SONGS;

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
    artist_mbids: Option<&'a str>,
}

const SONG: Song<'_> = Song {
    artist: "The Placeholders",
    title: "Blank Page",
    album: None,
    duration_ms: None,
    artist_names: None,
    artist_mbids: None,
};

async fn song(db: &Database, song: Song<'_>) -> i64 {
    let (id,): (i64,) = sqlx::query_as(
        "INSERT INTO song (artist, title, album, duration_ms, artist_names, artist_mbids)
         VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(song.artist)
    .bind(song.title)
    .bind(song.album)
    .bind(song.duration_ms)
    .bind(song.artist_names)
    .bind(song.artist_mbids)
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

const SCOPE: SummaryScope<'static> = SummaryScope {
    artists: 8,
    forgotten: 6,
    missing: 6,
    track_services: &[],
};

async fn summary(db: &Database, member: i64, zone: &TimeZone) -> ListeningSummary {
    db.listening_summary(member, zone, t0(), SCOPE)
        .await
        .unwrap()
}

fn utc(rfc3339: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(rfc3339).unwrap().to_utc()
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
    assert_eq!(summary(&db, mia, &utc).await, ListeningSummary::default());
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
    let summary = summary(&db, mia, &zone("UTC")).await;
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
        summary(&db, mia, &zone(name))
            .await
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
            artist_mbids: None,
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
    let summary = summary(&db, mia, &utc).await;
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

#[tokio::test]
async fn an_artist_has_an_id_only_where_name_and_id_belong_together() {
    let db = Database::open_in_memory().await.unwrap();
    let mia = member(&db, "mia").await;
    let a = "00000000-0000-4000-8000-00000000000a";
    let b = "00000000-0000-4000-8000-00000000000b";
    let songs = [
        // Names and IDs pair up: the first ID is the first artist's.
        ("Alpha", r#"["Alpha","Guest"]"#, format!(r#"["{a}","{b}"]"#)),
        // No single names, one ID: it is the artist's.
        ("Beta", "", format!(r#"["{b}"]"#)),
        // No single names, two IDs: whose is which is not known.
        ("Gamma", "", format!(r#"["{a}","{b}"]"#)),
        // Lists of different length cannot be paired.
        ("Delta", r#"["Delta"]"#, format!(r#"["{a}","{b}"]"#)),
        // The first artist's ID is missing: none, not the guest's.
        (
            "Epsilon",
            r#"["Epsilon","Guest"]"#,
            format!(r#"[null,"{b}"]"#),
        ),
        // The first single name is unusable: the credit stands for the artist, with the first ID.
        (
            "Zeta & Guest",
            r#"[null,"Guest"]"#,
            format!(r#"["{a}","{b}"]"#),
        ),
    ];
    for (place, (artist, names, mbids)) in songs.iter().enumerate() {
        let id = song(
            &db,
            Song {
                artist,
                title: "Song",
                artist_names: Some(*names).filter(|names| !names.is_empty()),
                artist_mbids: Some(mbids),
                ..SONG
            },
        )
        .await;
        for day in 0..(9 - place) {
            minute(&db, mia, &format!("2021-01-0{}T10:00:00Z", day + 1), id).await;
        }
    }
    let utc = zone("UTC");
    let period = db.listening_period(mia, &utc, None, 9).await.unwrap();
    let ids: Vec<_> = period
        .artists
        .iter()
        .map(|artist| (&*artist.name, artist.artist_mbid.as_deref()))
        .collect();
    assert_eq!(
        ids,
        [
            ("Alpha", Some(a)),
            ("Beta", Some(b)),
            ("Gamma", None),
            ("Delta", None),
            ("Epsilon", None),
            ("Zeta & Guest", Some(a))
        ]
    );
    assert_eq!(period.songs[0].artist_mbid.as_deref(), Some(a));
    let summary = summary(&db, mia, &utc).await;
    let ids: Vec<_> = summary
        .artist_years
        .iter()
        .map(|artist| (&*artist.name, artist.mbid.as_deref()))
        .collect();
    assert_eq!(ids[..2], [("Alpha", Some(a)), ("Beta", Some(b))]);
}

#[tokio::test]
async fn artists_are_followed_through_the_members_years() {
    let db = Database::open_in_memory().await.unwrap();
    let mia = member(&db, "mia").await;
    let noah = member(&db, "noah").await;
    let by = async |artist, title, duration_ms, artist_names| {
        let described = Song {
            artist,
            title,
            duration_ms,
            artist_names,
            ..SONG
        };
        song(&db, described).await
    };
    let first = by("Sample Trio", "One", None, None).await;
    let again = by("SAMPLE  TRIO", "Two", Some(200_000), None).await;
    let guests = by(
        "Sample Trio feat. Guest",
        "Three",
        Some(90_000),
        Some(r#"["Sample Trio","Guest"]"#),
    )
    .await;
    let other = by("The Placeholders", "One", None, None).await;
    let untimed = by("Unknown Length", "One", None, None).await;
    // The last minute of 2019 in Vienna, then the first of 2020.
    minute(&db, mia, "2019-12-31T22:59:59Z", first).await;
    minute(&db, mia, "2019-12-31T23:00:00Z", first).await;
    play(&db, mia, "2020-07-01T10:00:00Z", again, SOURCE_SERVER, None).await;
    play(
        &db,
        mia,
        "2022-07-01T10:00:00Z",
        guests,
        SOURCE_RECEIVED,
        None,
    )
    .await;
    for at in ["2022-07-01T11:00:00Z", "2022-07-01T12:00:00Z"] {
        minute(&db, mia, at, other).await;
        play(&db, mia, at, untimed, SOURCE_RECEIVED, None).await;
    }
    // Skipped, and somebody else's: neither counts.
    play(
        &db,
        mia,
        "2021-07-01T10:00:00Z",
        first,
        SOURCE_SPOTIFY,
        Some(29_999),
    )
    .await;
    minute(&db, noah, "2021-07-01T10:00:00Z", first).await;

    let vienna = zone("Europe/Vienna");
    let told = summary(&db, mia, &vienna).await;
    assert_eq!(told.years.len(), 4);
    let lines: Vec<(&str, &[u64])> = told
        .artist_years
        .iter()
        .map(|artist| (&*artist.name, &*artist.milliseconds))
        .collect();
    assert_eq!(
        lines,
        [
            ("Sample Trio", &[60_000, 260_000, 0, 90_000][..]),
            ("The Placeholders", &[0, 0, 0, 120_000][..]),
        ]
    );
    let one = db
        .listening_summary(
            mia,
            &vienna,
            t0(),
            SummaryScope {
                artists: 1,
                ..SCOPE
            },
        )
        .await;
    assert_eq!(one.unwrap().artist_years, told.artist_years[..1]);
    // What a member listens to stays out of logs.
    assert!(!format!("{told:?}").contains("Sample Trio"));
}

#[tokio::test]
async fn a_favourite_is_forgotten_after_two_years_without_a_play() {
    let db = Database::open_in_memory().await.unwrap();
    let mia = member(&db, "mia").await;
    let noah = member(&db, "noah").await;
    let titled = async |title: &str| song(&db, Song { title, ..SONG }).await;
    let gone = titled("Gone").await;
    let gone_too = titled("GONE").await;
    let back = titled("Back").await;
    let back_too = titled("back").await;
    let seldom = titled("Seldom").await;
    let skipped = titled("Skipped").await;
    for n in 10..30 {
        let at = |hour| format!("2020-05-{n}T{hour}:00:00Z");
        minute(&db, mia, &at(10), if n % 2 == 0 { gone } else { gone_too }).await;
        minute(&db, mia, &at(11), back).await;
        minute(&db, mia, &at(12), skipped).await;
        if n > 10 {
            minute(&db, mia, &at(13), seldom).await;
        }
    }
    let forgotten = async |now| -> Vec<(String, u64, i64)> {
        db.listening_summary(mia, &zone("Europe/Vienna"), utc(now), SCOPE)
            .await
            .unwrap()
            .forgotten
            .into_iter()
            .map(|song| (song.name, song.heard.plays, song.last_played_at))
            .collect()
    };
    let last = |at| utc(at).timestamp();
    // The history ends there: nobody knows what came after.
    assert_eq!(forgotten("2024-06-01T10:00:00Z").await, []);
    // Another spelling of it was played again; the other one only begun.
    minute(&db, mia, "2024-06-01T10:00:00Z", back_too).await;
    assert_eq!(forgotten("2024-07-01T10:00:00Z").await, []);
    for n in 1..FORGOTTEN_MIN_RECENT_SONGS {
        let new = titled(&format!("New {n}")).await;
        minute(&db, mia, "2024-06-01T09:00:00Z", new).await;
    }
    play(
        &db,
        mia,
        "2024-06-01T11:00:00Z",
        skipped,
        SOURCE_SPOTIFY,
        Some(5_000),
    )
    .await;
    // Somebody else's plays change nothing.
    minute(&db, noah, "2024-06-01T10:00:00Z", gone).await;
    assert_eq!(
        forgotten("2024-07-01T10:00:00Z").await,
        [
            ("GONE".to_owned(), 20, last("2020-05-29T10:00:00Z")),
            ("Skipped".to_owned(), 20, last("2020-05-29T12:00:00Z")),
        ]
    );
    // To the second, two years after the last play.
    let names = async |now| -> Vec<String> {
        let found = forgotten(now).await;
        found.into_iter().map(|(name, ..)| name).collect()
    };
    assert_eq!(names("2022-05-29T10:00:00Z").await, [""; 0]);
    assert_eq!(names("2022-05-29T10:00:01Z").await, ["GONE"]);
}

#[tokio::test]
async fn on_this_day_goes_by_the_members_date() {
    let db = Database::open_in_memory().await.unwrap();
    let mia = member(&db, "mia").await;
    let noah = member(&db, "noah").await;
    let a = song(&db, SONG).await;
    let a_too = song(
        &db,
        Song {
            title: "blank page",
            duration_ms: Some(200_000),
            ..SONG
        },
    )
    .await;
    let b = song(
        &db,
        Song {
            title: "Other",
            ..SONG
        },
    )
    .await;
    for (at, song) in [
        // January 1, 2020 in Vienna, from its first second to its last.
        ("2019-12-31T22:59:59Z", b),
        ("2019-12-31T23:00:00Z", a),
        ("2020-01-01T12:00:00Z", b),
        ("2020-01-01T22:59:59Z", a),
        ("2020-01-01T23:00:00Z", b),
        // Summer time: two hours ahead of UTC.
        ("2021-06-30T21:59:59Z", b),
        ("2021-06-30T22:00:00Z", a),
        ("2020-02-28T12:00:00Z", b),
        ("2020-02-29T12:00:00Z", a),
        ("2020-03-01T12:00:00Z", b),
        // Today itself is no earlier year.
        ("2023-01-01T09:00:00Z", b),
    ] {
        minute(&db, mia, at, song).await;
    }
    play(&db, mia, "2022-01-01T10:00:00Z", a_too, SOURCE_SERVER, None).await;
    play(
        &db,
        mia,
        "2021-01-01T10:00:00Z",
        a,
        SOURCE_SPOTIFY,
        Some(29_999),
    )
    .await;
    minute(&db, noah, "2021-01-01T10:00:00Z", a).await;

    let days = async |now| {
        db.listening_summary(mia, &zone("Europe/Vienna"), utc(now), SCOPE)
            .await
            .unwrap()
            .on_this_day
    };
    // Still December 31 in UTC.
    let new_year = days("2022-12-31T23:30:00Z").await;
    assert_eq!(
        new_year.iter().map(|d| d.year).collect::<Vec<_>>(),
        [2022, 2020]
    );
    assert_eq!(
        new_year[0].heard,
        Heard {
            plays: 1,
            milliseconds: 200_000
        }
    );
    let of_2020 = &new_year[1];
    assert_eq!(of_2020.heard.plays, 3);
    assert_eq!(
        (&*of_2020.top.name, of_2020.top.heard.plays),
        ("Blank Page", 2)
    );
    assert_eq!(of_2020.first_played_at, utc("2019-12-31T23:00:00Z"));
    assert_eq!(of_2020.last_played_at, utc("2020-01-01T22:59:59Z"));
    assert!(!format!("{new_year:?}").contains("Blank"));

    let found = async |now| -> Vec<(i32, u64, String)> {
        let found = days(now).await;
        let told = |d: DayHeard| (d.year, d.heard.plays, d.top.name);
        found.into_iter().map(told).collect()
    };
    let (blank, other) = ("Blank Page".to_owned(), "Other".to_owned());
    assert_eq!(
        found("2022-07-01T10:00:00Z").await,
        [(2021, 1, blank.clone())]
    );
    assert_eq!(found("2024-02-29T10:00:00Z").await, [(2020, 1, blank)]);
    // A common year: February 29 belongs to neither neighbour.
    assert_eq!(
        found("2022-02-28T10:00:00Z").await,
        [(2020, 1, other.clone())]
    );
    assert_eq!(found("2022-03-01T10:00:00Z").await, [(2020, 1, other)]);
    assert_eq!(found("2022-03-02T10:00:00Z").await, []);
}

/// A music server whose tracks were listed and matched.
async fn listed(db: &Database, name: &str) -> i64 {
    let id = service(db, name).await;
    db.finish_track_listing(id, t0(), true).await.unwrap();
    db.finish_matching(id).await.unwrap();
    id
}

async fn sql(db: &Database, sql: &str) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(db.pool())
        .await
        .unwrap();
}

/// No server has the song.
async fn not_found(db: &Database, service: i64, song: i64) {
    sql(
        db,
        &format!("INSERT INTO song_track VALUES ({service}, {song}, NULL, NULL)"),
    )
    .await;
}

/// A song of `album`, played four times a day on the first `days` days of
/// May 2020.
async fn often(db: &Database, member: i64, artist: &str, album: &str, days: u32) -> i64 {
    let id = song(
        db,
        Song {
            artist,
            title: &format!("Song of {album}"),
            album: Some(album),
            ..SONG
        },
    )
    .await;
    for day in 1..=days {
        for hour in 10..14 {
            minute(db, member, &format!("2020-05-{day:02}T{hour}:00:00Z"), id).await;
        }
    }
    id
}

async fn missing(db: &Database, member: i64, services: &[i64]) -> Vec<(String, u64, u64)> {
    let scope = SummaryScope {
        track_services: services,
        ..SCOPE
    };
    let vienna = zone("Europe/Vienna");
    let summary = db.listening_summary(member, &vienna, t0(), scope).await;
    let missing = summary.unwrap().missing.into_iter();
    missing
        .map(|(album, days)| (album.title, album.plays, days))
        .collect()
}

#[tokio::test]
async fn albums_no_server_has_are_missing_once_all_were_looked_at() {
    let db = Database::open_in_memory().await.unwrap();
    let mia = member(&db, "mia").await;
    let noah = member(&db, "noah").await;
    let lorem = often(&db, mia, "A", "Lorem", 6).await;
    let ipsum = often(&db, mia, "B", "Ipsum", 5).await;
    let nothing = Vec::<(String, u64, u64)>::new();
    let both = vec![("Lorem".to_owned(), 24, 6), ("Ipsum".to_owned(), 20, 5)];

    let one = service(&db, "one").await;
    assert_eq!(missing(&db, mia, &[]).await, nothing, "no server");
    assert_eq!(missing(&db, mia, &[one]).await, nothing, "never listed");
    db.finish_track_listing(one, t0(), true).await.unwrap();
    not_found(&db, one, lorem).await;
    assert_eq!(missing(&db, mia, &[one]).await, nothing, "half matched");
    not_found(&db, one, ipsum).await;
    assert_eq!(missing(&db, mia, &[one]).await, both);
    db.finish_matching(one).await.unwrap();

    // A song heard since is not missing yet, the others still are.
    often(&db, mia, "C", "Dolor", 9).await;
    assert_eq!(missing(&db, mia, &[one]).await, both);
    assert_eq!(missing(&db, noah, &[one]).await, nothing, "not theirs");

    // A second server may have it.
    let two = service(&db, "two").await;
    assert_eq!(missing(&db, mia, &[one, two]).await, nothing);
    db.finish_track_listing(two, t0(), true).await.unwrap();
    db.finish_matching(two).await.unwrap();
    not_found(&db, two, ipsum).await;
    assert_eq!(missing(&db, mia, &[one, two]).await, both[1..]);
    sql(
        &db,
        &format!(
            "INSERT INTO track (id, service_instance_id, remote_id, library_id, path, artist,
                 title, album, compilation)
             VALUES (1, {two}, 'a', '1', 'a.flac', 'Z', 'Z', 'Z', 0);
             INSERT INTO song_track VALUES ({two}, {lorem}, 1, 4)"
        ),
    )
    .await;
    assert_eq!(missing(&db, mia, &[one, two]).await, both[1..]);
}

#[tokio::test]
async fn days_are_the_members_and_only_plays_that_count_make_them() {
    let db = Database::open_in_memory().await.unwrap();
    let mia = member(&db, "mia").await;
    let one = listed(&db, "one").await;
    let id = often(&db, mia, "A", "Lorem", 5).await;
    not_found(&db, one, id).await;
    // 00:30 on May 6 in Vienna, still May 5 in UTC; then a skipped one.
    minute(&db, mia, "2020-05-05T22:30:00Z", id).await;
    let skipped = Some(5_000);
    play(
        &db,
        mia,
        "2020-05-20T12:00:00Z",
        id,
        SOURCE_SPOTIFY,
        skipped,
    )
    .await;
    play(
        &db,
        mia,
        "2020-05-21T12:00:00Z",
        id,
        SOURCE_SPOTIFY,
        Some(30_000),
    )
    .await;
    // Days in winter and summer, 23:30 and 00:30 on the local clock.
    minute(&db, mia, "2020-12-31T22:30:00Z", id).await;
    minute(&db, mia, "2020-12-31T23:30:00Z", id).await;
    assert_eq!(
        missing(&db, mia, &[one]).await,
        [("Lorem".to_owned(), 24, 9)]
    );
}

#[tokio::test]
async fn what_the_library_or_a_request_settles_is_not_missing() {
    let db = Database::open_in_memory().await.unwrap();
    let mia = member(&db, "mia").await;
    let noah = member(&db, "noah").await;
    let one = listed(&db, "one").await;
    let other = service(&db, "other").await;
    for album in [
        "Owned",
        "Gone",
        "Mine",
        "Theirs",
        "Coming",
        "Asked",
        "Failed",
        "Elsewhere",
    ] {
        let id = often(&db, mia, album, album, 5).await;
        not_found(&db, one, id).await;
    }
    // Their songs are on another album each. What comes brings them along.
    for album in ["Mine", "Coming", "Asked"] {
        let id = song(
            &db,
            Song {
                artist: album,
                title: &format!("Song of {album}"),
                album: Some(&format!("{album} Too")),
                ..SONG
            },
        )
        .await;
        minute(&db, mia, "2020-06-01T10:00:00Z", id).await;
        not_found(&db, one, id).await;
    }
    sql(
        &db,
        &format!(
            "INSERT INTO track (service_instance_id, remote_id, library_id, path, artist,
                 album_artist, title, album, compilation, gone_since)
             VALUES ({one}, 'a', '1', 'a.flac', 'Guest', 'Owned', 'Other', 'Owned', 0, NULL),
                    ({one}, 'b', '1', 'b.flac', 'Gone', 'Gone', 'Other', 'Gone', 0, '2026');
             INSERT INTO service_role (category, kind, service_instance_id, created_at, updated_at)
             VALUES ('music', 'consume', {one}, '2026', '2026'),
                    ('music', 'consume', {other}, '2026', '2026');
             INSERT INTO inventory (service_instance_id, natural_key, kind, remote_id, title,
                 present_since, last_seen, gone_since)
             VALUES ({other}, 'album:mbrg:1', 'album', '1', 'ELSEWHERE', '2026', '2026', NULL),
                    ({other}, 'album:mbrg:2', 'album', '2', 'Gone', NULL, '2026', '2026'),
                    ({one}, 'album:mbrg:3', 'album', '3', 'Failed', '2026', '2026', NULL),
                    ({one}, 'album:mbrg:4', 'album', '4', 'Theirs', '2026', '2026', NULL),
                    ({other}, 'album:mbrg:4', 'album', '4', 'Theirs', '2026', '2026', NULL);
             INSERT INTO catalog_item (id, kind, title, created_at, updated_at)
             SELECT value, 'artist', 'Artist ' || value, '2026', '2026'
             FROM json_each('[1, 2, 3, 4, 5]');"
        ),
    )
    .await;
    // Stored under another artist than the one credited first.
    for (id, album) in [
        (1, "Mine"),
        (2, "Theirs"),
        (3, "Coming"),
        (4, "Failed"),
        (5, "Asked"),
    ] {
        sql(
            &db,
            &format!(
                r#"INSERT INTO catalog_item (id, kind, parent_id, title, metadata, metadata_source,
                       metadata_fetched_at, metadata_expires_at, created_at, updated_at)
                   VALUES ({id} + 10, 'album', {id}, '{album} (Deluxe Edition)',
                       '{{"artistCredit": "{album} & Guest"}}', 'musicbrainz',
                       '2026-01-01', '2026-01-02', '2026', '2026')"#
            ),
        )
        .await;
    }
    sql(
        &db,
        &format!(
            "INSERT INTO request (id, member_id, catalog_item_id, category, state, created_at,
                 updated_at)
             VALUES (1, {mia}, 1, 'music', 'rejected', '2026', '2026'),
                    (2, {noah}, 2, 'music', 'pending_approval', '2026', '2026'),
                    (3, {mia}, 5, 'music', 'pending_approval', '2026', '2026');
             INSERT INTO request_item (request_id, member_id, catalog_item_id, decision)
             VALUES (1, {mia}, 11, 'rejected'), (2, {noah}, 12, 'pending_approval'),
                    (3, {mia}, 15, 'pending_approval');
             INSERT INTO acquisition (catalog_item_id, category, state, quality_profile_id,
                 root_folder_path, last_error, created_at, updated_at)
             VALUES (13, 'music', 'downloading', 1, '/music', NULL, '2026', '2026'),
                    (14, 'music', 'failed', 1, '/music', 'x', '2026', '2026');"
        ),
    )
    .await;
    let mut left: Vec<String> = missing(&db, mia, &[one])
        .await
        .into_iter()
        .map(|(title, ..)| title)
        .collect();
    left.sort();
    assert_eq!(left, ["Failed", "Gone", "Mine Too", "Theirs"]);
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
            let summary = summary(&db, mia, &vienna).await;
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
