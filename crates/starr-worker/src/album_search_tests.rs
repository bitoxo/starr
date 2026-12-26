//! Albums Lidarr did not find, against the fake Lidarr of the late albums:
//! `acquisitions.sync` has them searched again on the days of the schedule,
//! only while Lidarr monitors them, and never sends anything but the search.

use chrono::DateTime;
use starr_core::requests::{AlbumSearch, SEARCHES_PER_RUN};

use super::*;

/// The id the fake gives its first album.
const FIRST_ALBUM: i64 = 100;

fn iso(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

struct Searching {
    env: Env,
    fake: FakeLidarr,
    lidarr: i64,
    request: i64,
    _server: MockServer,
}

/// Albums of Radiohead Lidarr took and searched once, without finding them.
async fn searching(count: usize) -> Searching {
    let env = env().await;
    let fake = FakeLidarr::default();
    let server = fake.start().await;
    let lidarr = env.instance("lidarr", &server.uri()).await;
    let albums: Vec<String> = (1..=count)
        .map(|n| format!("0bad0000-0000-4000-8000-{n:012}"))
        .collect();
    fake.with(|s| s.known = albums.clone());
    let albums: Vec<&str> = albums.iter().map(String::as_str).collect();
    let request = env.request_albums(lidarr, &albums).await;
    env.run_submit().await;
    fake.with(|s| s.commands.clear());
    Searching {
        env,
        fake,
        lidarr,
        request,
        _server: server,
    }
}

impl Searching {
    async fn sync(&self) -> Report {
        self.env
            .jobs
            .run(JobKind::AcquisitionsSync, self.env.ctx())
            .await
            .unwrap()
    }

    /// Move everything that happened to the albums `days` into the past.
    async fn days_pass(&self, days: i64) {
        self.pass(&format!("-{days} days")).await;
    }

    async fn pass(&self, time: &str) {
        sqlx::query(
            "UPDATE acquisition SET
                 submitted_at = strftime('%Y-%m-%dT%H:%M:%fZ', submitted_at, ?1),
                 last_searched_at = strftime('%Y-%m-%dT%H:%M:%fZ', last_searched_at, ?1),
                 search_failed_at = strftime('%Y-%m-%dT%H:%M:%fZ', search_failed_at, ?1)",
        )
        .bind(time)
        .execute(self.env.db.pool())
        .await
        .unwrap();
    }

    async fn released(&self, date: &str) {
        sqlx::query(
            "UPDATE catalog_item SET metadata = json_object('releaseDate', ?),
                 metadata_source = 'musicbrainz', metadata_fetched_at = '2026-11-01T00:00:00Z',
                 metadata_expires_at = '2026-11-02T00:00:00Z' WHERE kind = 'album'",
        )
        .bind(date)
        .execute(self.env.db.pool())
        .await
        .unwrap();
    }

    /// The albums searched so far, by their id in Lidarr.
    fn searched(&self) -> Vec<i64> {
        let state = self.fake.0.lock().unwrap();
        state
            .commands
            .iter()
            .map(|c| {
                assert_eq!(c["name"], "AlbumSearch");
                assert_eq!(c["albumIds"].as_array().unwrap().len(), 1);
                c["albumIds"][0].as_i64().unwrap()
            })
            .collect()
    }

    async fn search(&self) -> AlbumSearch {
        self.env.acquisition().await.search.unwrap()
    }
}

#[tokio::test]
async fn an_album_not_found_is_searched_again_on_the_days_of_the_schedule() {
    let s = searching(1).await;
    s.sync().await;
    assert_eq!(s.searched(), Vec::<i64>::new(), "not before day 1");

    let mut day = 0;
    for (n, on) in [1, 3, 7, 14, 30, 60, 90].into_iter().enumerate() {
        s.days_pass(on - day - 1).await;
        s.sync().await;
        assert_eq!(s.searched().len(), n, "too early for day {on}");
        s.days_pass(1).await;
        let report = s.sync().await;
        assert_eq!(report.counter("searched_again"), Some(1), "{report:?}");
        // Once: the next run a moment later leaves it alone.
        s.sync().await;
        assert_eq!(s.searched(), vec![FIRST_ALBUM; n + 1], "day {on}");
        day = on;
    }
    // Stored, so a restarted worker goes on from there.
    let search = s.search().await;
    assert_eq!(search.repeats, 7);
    assert!(search.last_repeat_at.is_some());
    assert_eq!(
        s.env.state(s.request).await,
        RequestState::Submitted,
        "still searching"
    );
}

/// An album submitted before Starr searched again: one search, not one for
/// every day missed.
#[tokio::test]
async fn an_old_album_is_searched_once_to_begin_with() {
    let s = searching(1).await;
    s.days_pass(45).await;
    s.sync().await;
    s.sync().await;
    s.days_pass(14).await;
    s.sync().await;
    assert_eq!(s.searched(), vec![FIRST_ALBUM]);
    s.days_pass(1).await;
    s.sync().await;
    assert_eq!(s.searched().len(), 2, "day 60");
}

#[tokio::test]
async fn what_lidarr_does_not_monitor_is_left_alone() {
    let s = searching(1).await;
    s.days_pass(5).await;
    for unmonitored in ["album", "artist"] {
        s.fake.with(|l| {
            l.albums[0]["monitored"] = json!(unmonitored != "album");
            l.artist.as_mut().unwrap()["monitored"] = json!(unmonitored != "artist");
        });
        s.sync().await;
        assert_eq!(s.searched(), Vec::<i64>::new(), "{unmonitored}");
        assert!(s.search().await.unmonitored, "{unmonitored}");
    }
    let state = s.fake.0.lock().unwrap().albums[0]["monitored"].clone();
    assert_eq!(state, true, "nothing written: as set above");

    // Switched on again there: searched again.
    s.fake
        .with(|l| l.artist.as_mut().unwrap()["monitored"] = json!(true));
    s.sync().await;
    assert_eq!(s.searched(), vec![FIRST_ALBUM]);
    assert!(!s.search().await.unmonitored);
}

#[tokio::test]
async fn an_album_with_a_download_or_files_is_not_searched() {
    for found in ["queue", "files"] {
        let s = searching(1).await;
        s.days_pass(5).await;
        s.fake.with(|l| {
            if found == "queue" {
                l.queue = vec![json!({
                    "id": 1, "albumId": FIRST_ALBUM, "size": 100.0, "sizeleft": 50.0,
                    "status": "downloading", "trackedDownloadStatus": "ok",
                    "trackedDownloadState": "downloading", "statusMessages": [],
                })];
            } else {
                l.albums[0]["statistics"]["trackFileCount"] = json!(3);
            }
        });
        s.sync().await;
        assert_eq!(s.searched(), Vec::<i64>::new(), "{found}");
        assert_eq!(s.env.acquisition().await.search, None, "{found}");
    }
}

#[tokio::test]
async fn an_album_is_searched_again_only_after_its_release() {
    let s = searching(1).await;
    s.days_pass(20).await;
    let day = |n| (Utc::now() + TimeDelta::days(n)).date_naive().to_string();
    for (released, searches) in [(day(3), 0), (day(0), 0), (day(-1), 1)] {
        s.released(&released).await;
        s.sync().await;
        assert_eq!(s.searched().len(), searches, "{released}");
    }
}

#[tokio::test]
async fn paused_writes_hold_the_search() {
    let s = searching(1).await;
    s.days_pass(5).await;
    let pause = |by| s.env.db.set_writes_paused(s.lidarr, by, Utc::now());
    pause(Some("root")).await.unwrap();
    let report = s.sync().await;
    assert_eq!(s.searched(), Vec::<i64>::new());
    assert_eq!(report.counter("searched_again"), Some(0));
    assert!(s.search().await.writes_paused);
    pause(None).await.unwrap();
    s.sync().await;
    assert_eq!(s.searched(), vec![FIRST_ALBUM]);
}

#[tokio::test]
async fn a_cancelled_or_stopped_album_is_not_searched() {
    // Cancelled, its stop not sent yet: Lidarr still monitors it.
    let s = searching(1).await;
    s.days_pass(5).await;
    let (db, member) = (&s.env.db, s.env.member);
    db.cancel_request(member, s.request, MEMBER, Utc::now())
        .await
        .unwrap();
    assert!(s.env.acquisition().await.stop_pending);
    s.sync().await;
    assert_eq!(s.searched(), Vec::<i64>::new());
    assert_eq!(s.env.acquisition().await.search, None);
}

/// Ten per run, those due longest first; the rest with the next run.
#[tokio::test]
async fn a_run_searches_ten_albums_at_most_the_longest_due_first() {
    let s = searching(SEARCHES_PER_RUN + 2).await;
    s.days_pass(5).await;
    // The last two were submitted first.
    for n in [11, 12] {
        sqlx::query("UPDATE acquisition SET submitted_at = ? WHERE id = ?")
            .bind(iso(Utc::now() - TimeDelta::days(20 + n)))
            .bind(n)
            .execute(s.env.db.pool())
            .await
            .unwrap();
    }
    s.sync().await;
    let first = s.searched();
    assert_eq!(first.len(), SEARCHES_PER_RUN);
    assert_eq!(first[..2], [FIRST_ALBUM + 11, FIRST_ALBUM + 10]);
    s.sync().await;
    let mut all = s.searched();
    assert_eq!(all.len(), SEARCHES_PER_RUN + 2);
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), SEARCHES_PER_RUN + 2, "none twice");
}

/// A command Lidarr did not take does not count: the next run tries again.
/// While Lidarr is in trouble one try per run is enough.
#[tokio::test]
async fn a_failed_search_is_not_counted_and_tried_again_gently() {
    let s = searching(3).await;
    s.days_pass(5).await;
    s.fake.with(|l| l.fail_commands = Some(503));
    let report = s.sync().await;
    assert_eq!(s.searched().len(), 1);
    assert_eq!(report.counter("searched_again"), Some(0));
    assert_eq!(report.counter("search_failed"), Some(1));
    assert!(matches!(report.expectation(), Expectation::Unmet(_)));
    // What the sync read itself went well.
    assert_eq!(report.counter("failed"), Some(0));
    for album in s.env.db.list_acquisitions(None, None).await.unwrap() {
        let search = album.search.unwrap();
        assert_eq!((search.repeats, search.last_repeat_at), (0, None));
    }
    s.fake.with(|l| {
        l.fail_commands = None;
        l.commands.clear();
    });
    s.sync().await;
    assert_eq!(s.searched().len(), 3, "with the next run");
    assert_eq!(s.search().await.failures, 0);
}

/// Albums whose search Lidarr always refuses are tried less and less often
/// and do not keep the others from being searched.
#[tokio::test]
async fn refused_searches_do_not_hold_up_the_others() {
    let s = searching(SEARCHES_PER_RUN + 1).await;
    s.days_pass(5).await;
    let last = FIRST_ALBUM + i64::try_from(SEARCHES_PER_RUN).unwrap();
    s.fake.with(|l| l.refuse = (FIRST_ALBUM..last).collect());
    for _ in 0..2 {
        s.sync().await;
        assert!(!s.searched().contains(&last));
    }
    for _ in 0..3 {
        s.sync().await;
    }
    let searched = s.searched();
    assert_eq!(searched.iter().filter(|id| **id == last).count(), 1);
    assert_eq!(searched.len(), 2 * SEARCHES_PER_RUN + 1, "not every run");
    s.pass("-1 hours").await;
    s.sync().await;
    assert_eq!(s.searched().len(), 3 * SEARCHES_PER_RUN + 1);
}

/// A Lidarr of a version Starr does not write to gets nothing, and Starr
/// says that the search fails.
#[tokio::test]
async fn an_unsupported_version_is_not_searched() {
    let s = searching(1).await;
    s.days_pass(5).await;
    s.fake.with(|l| l.version = Some("1.0.0.0"));
    s.sync().await;
    s.sync().await;
    s.sync().await;
    assert_eq!(s.searched(), Vec::<i64>::new());
    let search = s.search().await;
    assert_eq!((search.failures, search.repeats), (2, 0));
    assert!(search.not_found(Utc::now()).unwrap().failing);
}

/// Switched off in Lidarr after sync looked at it: still nothing is sent,
/// and it stays switched off.
#[tokio::test]
async fn an_album_switched_off_meanwhile_is_not_searched() {
    let s = searching(1).await;
    s.days_pass(5).await;
    s.fake.with(|l| l.switch_off_after_queue = true);
    s.sync().await;
    assert_eq!(s.searched(), Vec::<i64>::new());
    let search = s.search().await;
    assert_eq!((search.failures, search.repeats), (0, 0));
    s.fake.with(|l| assert_eq!(l.albums[0]["monitored"], false));
}

/// Requested again after a stop, the count starts over.
#[tokio::test]
async fn a_new_submission_starts_over() {
    let s = searching(1).await;
    s.days_pass(5).await;
    s.sync().await;
    assert_eq!(s.search().await.repeats, 1);
    sqlx::query("UPDATE acquisition SET state = 'pending'")
        .execute(s.env.db.pool())
        .await
        .unwrap();
    s.env.run_submit().await;
    let search = s.search().await;
    assert_eq!((search.repeats, search.last_repeat_at), (0, None));
}
