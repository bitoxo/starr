use starr_core::jobs::{Expectation, JobKind, Report, Trigger};
use starr_core::tracks::Track;

use super::*;
use crate::jobs::NewJob;
use crate::plays::tests::{MIA_TOKEN, play, song, world};
use crate::runs::RunEnd;
use crate::test_support::t0;
use crate::tracks::TrackWrite;
use crate::tracks::tests::service;

const V1: Analyser = Analyser {
    version: 1,
    model: "ear",
    model_version: 1,
};
const RESULT: &str = r#"{"duration_secs":1.0}"#;
/// Figures alone.
const fn measured() -> Sound<'static> {
    Sound::Measured(RESULT, None)
}

const NIGHT: TimeDelta = TimeDelta::hours(5);

/// The first night's window, just opened.
fn turn() -> Turn {
    Turn {
        analyser: V1,
        since: t0(),
        left: NIGHT,
    }
}

/// The night after.
fn next_night() -> Turn {
    Turn {
        since: t0() + TimeDelta::days(1),
        ..turn()
    }
}

fn track(remote_id: &str, minutes: u32) -> Track {
    Track {
        remote_id: remote_id.into(),
        library_id: "1".into(),
        path: format!("{remote_id}.flac"),
        song: starr_core::plays::Song {
            duration_ms: Some(minutes * 60_000),
            ..song(remote_id)
        },
        disc_number: None,
        album_artist: None,
        year: None,
        genres: Vec::new(),
        compilation: false,
        file: Some("1 2026".into()),
    }
}

struct Tracks {
    db: Database,
    service: i64,
}

/// Tracks of these lengths in minutes, named "0", "1", …
async fn tracks(minutes: &[u32]) -> Tracks {
    let (db, ..) = world().await;
    let service = service(&db, "nd").await;
    let this = Tracks { db, service };
    for (i, minutes) in minutes.iter().enumerate() {
        this.write(None, &track(&i.to_string(), *minutes)).await;
    }
    this
}

/// In the sizes of the real one.
fn vector(value: u8) -> Vector {
    Vector {
        vector: vec![value; 400],
        tag_logits: vec![value; 100],
        tag_probabilities: vec![value; 100],
        pooled: vec![value; 3012],
    }
}

impl Tracks {
    /// Every vector with its model.
    async fn vectors(&self) -> Vec<(String, u32, Vector)> {
        let rows = sqlx::query_as::<_, (String, u32, Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>)>(
            "SELECT model, model_version, vector, tag_logits, tag_probabilities, pooled
             FROM track_vector ORDER BY model <> 'ear'",
        );
        let rows = rows.fetch_all(self.db.pool()).await.unwrap().into_iter();
        rows.map(
            |(model, version, vector, tag_logits, tag_probabilities, pooled)| {
                let vector = Vector {
                    vector,
                    tag_logits,
                    tag_probabilities,
                    pooled,
                };
                (model, version, vector)
            },
        )
        .collect()
    }

    async fn write(&self, id: Option<i64>, track: &Track) {
        let write = [TrackWrite { id, track }];
        assert!(self.db.store_tracks(self.service, &write).await.unwrap());
    }

    async fn row(&self, remote_id: &str) -> i64 {
        let ids = self.db.track_ids(self.service).await.unwrap();
        ids.iter().find(|(_, id)| id == remote_id).unwrap().0
    }

    async fn next(&self, turn: Turn) -> Option<TrackToMeasure> {
        let next = self.db.next_track_to_measure(self.service, turn).await;
        next.unwrap()
    }

    async fn store(&self, turn: Turn, sound: Sound<'_>) -> String {
        let track = self.next(turn).await.unwrap();
        let stored = self
            .db
            .store_sound(&track, turn.analyser, sound, turn.since);
        assert!(stored.await.unwrap());
        track.remote_id
    }

    async fn counts(&self) -> (u64, u64, u64, u64) {
        self.counts_with(V1, NIGHT).await
    }

    async fn counts_with(&self, analyser: Analyser, length: TimeDelta) -> (u64, u64, u64, u64) {
        let counts = self.db.sound_counts(self.service, analyser, length);
        let counts = counts.await.unwrap();
        let waiting = counts.waiting();
        (counts.measured, waiting, counts.unreadable, counts.too_long)
    }

    async fn music_left(&self) -> TimeDelta {
        let counts = self.db.sound_counts(self.service, V1, NIGHT);
        counts.await.unwrap().music_left
    }

    /// Of the row with a result: the result and its version.
    async fn results(&self) -> Vec<(String, u32)> {
        sqlx::query_as("SELECT analysis, analysis_version FROM track_sound WHERE analysis NOTNULL")
            .fetch_all(self.db.pool())
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn played_tracks_come_first_and_long_ones_last_the_longest_at_the_very_end() {
    let this = tracks(&[480, 4, 90, 5, 6]).await;
    let play = play(0, song("4"));
    this.db.record_plays(&MIA_TOKEN, &[play]).await.unwrap();
    let played = this.row("4").await;
    let find = |_: &_| {
        Some(starr_core::matching::Match {
            track: played,
            method: starr_core::matching::Method::Names,
        })
    };
    let all = crate::tracks::Songs::All;
    let matched = this.db.match_songs(this.service, all, 0, 9, find);
    matched.await.unwrap();
    let mut order = Vec::new();
    while this.next(turn()).await.is_some() {
        order.push(this.store(turn(), measured()).await);
    }
    assert_eq!(order, ["4", "1", "3", "2", "0"]);
    assert_eq!(this.counts().await, (5, 0, 0, 0));
}

#[tokio::test]
async fn a_track_is_measured_again_once_its_file_changed_but_not_under_a_new_id() {
    let this = tracks(&[4]).await;
    this.store(turn(), measured()).await;
    let row = this.row("0").await;

    let mut renamed = track("0", 4);
    renamed.remote_id = "new".into();
    this.write(Some(row), &renamed).await;
    assert_eq!(this.next(next_night()).await, None);

    renamed.file = Some("2 2026".into());
    this.write(Some(row), &renamed).await;
    assert_eq!(this.counts().await, (0, 1, 0, 0));
    assert_eq!(this.results().await, [(RESULT.into(), 1)], "still in use");
    let again = this.store(turn(), Sound::Measured("{}", None)).await;
    assert_eq!(again, "new");
    assert_eq!(this.results().await, [("{}".into(), 1)]);
}

#[tokio::test]
async fn another_analyser_or_model_measures_again_and_keeps_the_old_result_until_then() {
    let v2 = Analyser { version: 2, ..V1 };
    let other_model = Analyser {
        model: "nose",
        ..V1
    };
    let better_model = Analyser {
        model_version: 2,
        ..V1
    };
    for analyser in [v2, other_model, better_model] {
        let this = tracks(&[4]).await;
        this.store(turn(), Sound::Measured(RESULT, Some(&vector(1))))
            .await;
        let old = [("ear".into(), 1, vector(1))];
        assert_eq!(this.counts_with(analyser, NIGHT).await, (0, 1, 0, 0));
        let again = |turn: Turn| Turn { analyser, ..turn };
        this.store(again(turn()), Sound::Failed("stopped")).await;
        assert_eq!(this.results().await, [(RESULT.into(), 1)]);
        assert_eq!(this.vectors().await, old);

        let new = Sound::Measured("{}", Some(&vector(2)));
        this.store(again(next_night()), new).await;
        assert_eq!(this.results().await, [("{}".into(), analyser.version)]);
        assert_eq!(this.counts_with(analyser, NIGHT).await, (1, 0, 0, 0));
        let mut vectors = this.vectors().await;
        let new = (analyser.model.to_owned(), analyser.model_version, vector(2));
        assert_eq!(vectors.pop(), Some(new));
        // One row per model.
        let kept = if analyser.model == "ear" {
            &[][..]
        } else {
            &old
        };
        assert_eq!(vectors, kept);
    }
}

#[tokio::test]
async fn vectors_are_read_of_the_tracks_asked_for_and_of_one_model() {
    let this = tracks(&[4, 4, 4]).await;
    for value in 1..=3 {
        let sound = vector(value);
        this.store(turn(), Sound::Measured(RESULT, Some(&sound)))
            .await;
    }
    let (first, second) = (this.row("0").await, this.row("1").await);
    let read = async |tracks: &[i64], analyser| {
        let mut read = this.db.sound_vectors(tracks, analyser).await.unwrap();
        read.sort_unstable();
        read
    };
    let both = [(first, vec![1; 400]), (second, vec![2; 400])];
    assert_eq!(read(&[second, first, 999], V1).await, both);
    assert_eq!(read(&[], V1).await, []);

    // Figures of another version say nothing about the vector.
    let v2 = Analyser { version: 2, ..V1 };
    assert_eq!(read(&[first, second], v2).await, both);
    for other in [
        Analyser {
            model: "nose",
            ..V1
        },
        Analyser {
            model_version: 2,
            ..V1
        },
    ] {
        assert_eq!(read(&[first, second], other).await, []);
    }

    // Until it is measured again.
    let changed = Track {
        file: Some("2 2026".into()),
        ..track("0", 4)
    };
    this.write(Some(first), &changed).await;
    assert_eq!(read(&[first], V1).await, both[..1]);
}

impl Tracks {
    /// The first byte of each vector and of its tags, and the tempo.
    async fn heard(&self, service: i64, analyser: Analyser) -> Vec<(i64, u8, u8, Option<f32>)> {
        let first = |heard: HeardTrack| {
            let sizes = (heard.vector.len(), heard.tag_probabilities.len());
            assert_eq!(sizes, (400, 100));
            let tags = heard.tag_probabilities[0];
            Some((heard.track, heard.vector[0], tags, heard.bpm))
        };
        let read = self.db.reduce_sounds(service, analyser, first).await;
        read.unwrap()
    }
}

#[tokio::test]
async fn the_sounds_of_a_service_are_read_with_their_tempo() {
    let this = tracks(&[4, 4, 4, 4]).await;
    for (value, analysis) in (1..).zip([
        r#"{"tempo":{"bpm":120.5,"confidence":0.5}}"#,
        r#"{"tempo":{"bpm":90,"confidence":0.5}}"#,
        r#"{"tempo":null}"#,
    ]) {
        let sound = Vector {
            tag_probabilities: vec![value + 10; 100],
            ..vector(value)
        };
        this.store(turn(), Sound::Measured(analysis, Some(&sound)))
            .await;
    }
    // Too little to hear.
    this.store(turn(), measured()).await;
    let mut rows = Vec::new();
    for remote_id in ["0", "1", "2"] {
        rows.push(this.row(remote_id).await);
    }
    let all = [
        (rows[0], 1, 11, Some(120.5)),
        (rows[1], 2, 12, Some(90.0)),
        (rows[2], 3, 13, None),
    ];
    assert_eq!(this.heard(this.service, V1).await, all);
    let none = this
        .db
        .reduce_sounds(this.service, V1, |_| None::<()>)
        .await;
    assert_eq!(none.unwrap(), []);

    // Figures of another version say nothing about the vector.
    let v2 = Analyser { version: 2, ..V1 };
    assert_eq!(this.heard(this.service, v2).await, all);
    for other in [
        Analyser {
            model: "nose",
            ..V1
        },
        Analyser {
            model_version: 2,
            ..V1
        },
    ] {
        assert_eq!(this.heard(this.service, other).await, []);
    }
    let elsewhere = service(&this.db, "nd2").await;
    assert_eq!(this.heard(elsewhere, V1).await, []);

    // Gone, and missing from the last listing.
    for (row, gone) in [
        (rows[0], "gone_since = '2026-11-01T12:00:00Z'"),
        (rows[1], "missing_runs = 1"),
    ] {
        let sql = format!("UPDATE track SET {gone} WHERE id = ?");
        let update = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(row);
        update.execute(this.db.pool()).await.unwrap();
    }
    assert_eq!(this.heard(this.service, V1).await, all[2..]);
}

/// They are read in parts.
#[tokio::test]
async fn no_sound_is_left_out_or_read_twice() {
    let count = SOUNDS_AT_ONCE as usize * 2;
    let this = tracks(&vec![4; count + 1]).await;
    let model = "INSERT INTO track_vector SELECT id, 'ear', 1, zeroblob(400), x'', x'', x''
         FROM track WHERE id <= ?";
    for count in [count, count + 1] {
        sqlx::query("DELETE FROM track_vector")
            .execute(this.db.pool())
            .await
            .unwrap();
        sqlx::query(model)
            .bind(i64::try_from(count).unwrap())
            .execute(this.db.pool())
            .await
            .unwrap();
        let track = |heard: HeardTrack| Some(heard.track);
        let read = this.db.reduce_sounds(this.service, V1, track).await;
        let expected: Vec<i64> = (1..=i64::try_from(count).unwrap()).collect();
        assert_eq!(read.unwrap(), expected);
    }
}

/// Measured by a Starr that had no model yet.
#[tokio::test]
async fn a_result_from_before_the_model_is_measured_again_once() {
    let this = tracks(&[4]).await;
    this.store(turn(), measured()).await;
    sqlx::query("UPDATE track_sound SET model = NULL, model_version = NULL")
        .execute(this.db.pool())
        .await
        .unwrap();
    assert_eq!(this.counts().await, (0, 1, 0, 0));
    this.store(turn(), Sound::Measured("{}", Some(&vector(1))))
        .await;
    assert_eq!(this.next(next_night()).await, None);
    assert_eq!(this.counts().await, (1, 0, 0, 0));
    assert_eq!(this.vectors().await.len(), 1);
}

/// It is done without one, and an outdated one does not stay.
#[tokio::test]
async fn a_track_the_model_cannot_hear_is_done_without_a_vector() {
    let this = tracks(&[4]).await;
    this.store(turn(), Sound::Measured(RESULT, Some(&vector(1))))
        .await;
    let mut silent = track("0", 4);
    silent.file = Some("2 2026".into());
    this.write(Some(this.row("0").await), &silent).await;
    this.store(turn(), measured()).await;
    assert_eq!(this.vectors().await, []);
    assert_eq!(this.next(next_night()).await, None);
    assert_eq!(this.counts().await, (1, 0, 0, 0));
}

#[tokio::test]
async fn three_failures_of_its_own_put_a_track_aside_until_its_file_changes() {
    let this = tracks(&[4]).await;
    for night in 0..3 {
        assert_eq!(this.counts().await, (0, 1, 0, 0), "{night}");
        let turn = Turn {
            since: t0() + TimeDelta::days(night),
            ..turn()
        };
        this.store(turn, Sound::Failed("too_slow")).await;
        assert_eq!(this.next(turn).await, None, "once a night");
        // What is not its fault does not count.
        let later = Turn {
            since: turn.since + TimeDelta::hours(12),
            ..turn
        };
        if night < 2 {
            this.store(later, Sound::PassedOver("server")).await;
        }
    }
    let later = Turn {
        since: t0() + TimeDelta::days(9),
        ..turn()
    };
    assert_eq!(this.next(later).await, None);
    assert_eq!(this.counts().await, (0, 0, 1, 0));

    let mut repaired = track("0", 4);
    repaired.file = Some("1 2027".into());
    this.write(Some(this.row("0").await), &repaired).await;
    this.store(turn(), Sound::Failed("too_slow")).await;
    assert_eq!(this.counts().await, (0, 1, 0, 0), "counted anew");
}

#[tokio::test]
async fn an_unreadable_track_is_left_alone_at_once_and_new_ones_come_before_failed_ones() {
    let this = tracks(&[4, 4, 4]).await;
    this.store(turn(), Sound::Unreadable("refused")).await;
    this.store(turn(), Sound::Failed("stopped")).await;
    assert_eq!(this.counts().await, (0, 2, 1, 0));
    assert_eq!(this.next(next_night()).await.unwrap().remote_id, "2");
}

#[tokio::test]
async fn a_stopped_track_goes_first_the_next_night_but_only_with_more_time() {
    let this = tracks(&[4, 480]).await;
    this.store(turn(), measured()).await;
    // It had four of the five hours.
    this.store(turn(), Sound::Stopped(TimeDelta::hours(4)))
        .await;
    assert_eq!(this.next(turn()).await, None, "not in the same window");
    this.write(None, &track("2", 4)).await;
    assert_eq!(this.next(next_night()).await.unwrap().remote_id, "1");
    let late = Turn {
        left: NIGHT - TimeDelta::seconds(1),
        ..next_night()
    };
    assert_eq!(this.next(late).await.unwrap().remote_id, "2");

    // The whole window was not enough: never again in one of this length.
    this.store(next_night(), Sound::Stopped(NIGHT)).await;
    let third = Turn {
        since: t0() + TimeDelta::days(2),
        ..turn()
    };
    assert_eq!(this.next(third).await.unwrap().remote_id, "2");
    assert_eq!(this.counts().await, (1, 1, 0, 1));
    let longer = TimeDelta::hours(8);
    assert_eq!(this.counts_with(V1, longer).await, (1, 2, 0, 0));
    let third = Turn {
        left: longer,
        ..third
    };
    assert_eq!(this.next(third).await.unwrap().remote_id, "1");

    // That it needs so long is still known after a failure for another reason.
    this.store(third, Sound::PassedOver("fetch")).await;
    assert_eq!(this.counts().await, (1, 1, 0, 1));
    // But then it is not the first any more.
    let fourth = Turn {
        since: t0() + TimeDelta::days(3),
        ..third
    };
    assert_eq!(this.next(fourth).await.unwrap().remote_id, "2");
}

#[tokio::test]
async fn only_tracks_that_are_there_and_whose_file_is_known_are_measured() {
    let this = tracks(&[4]).await;
    let row = this.row("0").await;
    let mut unknown = track("0", 4);
    unknown.file = None;
    this.write(Some(row), &unknown).await;
    assert_eq!(this.next(turn()).await, None);
    assert_eq!(this.counts().await, (0, 1, 0, 0));
    assert!(this.db.tracks_lack_files(this.service).await.unwrap());

    this.write(Some(row), &track("0", 4)).await;
    assert!(!this.db.tracks_lack_files(this.service).await.unwrap());
    let next = this.next(turn()).await.unwrap();
    let missing = crate::tracks::Absence {
        missing_runs: 1,
        missing_since: Some(t0()),
        gone_since: None,
    };
    let missing = [(row, missing)];
    let absences = this.db.store_track_absences(this.service, &missing);
    absences.await.unwrap();
    assert_eq!(this.next(turn()).await, None);
    assert_eq!(this.counts().await, (0, 0, 0, 0));

    // Deleted while it was measured: no error, and nothing is left.
    this.db.delete_service(this.service, t0()).await.unwrap();
    let stored = this
        .db
        .store_sound(&next, V1, Sound::Measured("{}", None), t0());
    assert!(!stored.await.unwrap());
}

#[tokio::test]
async fn a_result_goes_with_its_track() {
    let this = tracks(&[4, 4]).await;
    this.store(turn(), Sound::Measured(RESULT, Some(&vector(1))))
        .await;
    let other = this.next(turn()).await.unwrap();
    let last = this.db.proven_tracks(this.service, &other).await;
    assert_eq!(last.unwrap(), [("0".to_owned(), Some(4 * 60_000))]);
    assert_eq!(this.vectors().await.len(), 1);
    this.db.delete_service(this.service, t0()).await.unwrap();
    assert_eq!(this.results().await, []);
    assert_eq!(this.vectors().await, []);
}

/// A run of `minutes` that reports `measured` tracks.
async fn run(db: &Database, from: DateTime<Utc>, minutes: i64, measured: u64) {
    let kind = JobKind::AudioAnalyse.name();
    let job = NewJob {
        kind,
        payload: "{}",
        unique_key: None,
        trigger: Trigger::Schedule,
        run_after: from,
        max_attempts: 1,
    };
    db.enqueue_job(&job, from).await.unwrap();
    let lease = std::time::Duration::from_hours(4);
    let job = db.claim_job("w", &[kind], from, lease).await.unwrap();
    let job = job.unwrap();
    let id = db.start_run(&job, from).await.unwrap();
    let report = Report::new(measured, measured, 0, 0, Expectation::Met("ok".into())).unwrap();
    let report = report.with_counter("measured", measured);
    let until = from + TimeDelta::minutes(minutes);
    let end = RunEnd::Succeeded(&report);
    assert!(db.finish_run(id, end, until).await.unwrap());
    assert!(db.complete_job(job.id, "w").await.unwrap());
}

#[tokio::test]
async fn the_pace_is_the_music_measured_in_the_time_of_the_runs_that_measured_some() {
    let this = tracks(&[4, 6, 30, 5, 7]).await;
    assert_eq!(this.db.sound_pace().await.unwrap(), Pace::default());
    let at = |minutes| t0() + TimeDelta::minutes(minutes);
    let settle = async |minutes, sound| {
        let since = at(minutes);
        this.store(Turn { since, ..turn() }, sound).await
    };
    settle(1, measured()).await;
    settle(2, Sound::Unreadable("refused")).await;
    run(&this.db, at(0), 30, 1).await;
    // Neither a run that brought nothing counts, nor what no run explains.
    run(&this.db, at(30), 90, 0).await;
    assert_eq!(settle(300, measured()).await, "3");
    // What is only put off is not measured, nor what no one could read.
    assert_eq!(settle(301, Sound::PassedOver("fetch")).await, "4");
    let pace = Pace {
        running: TimeDelta::minutes(30),
        music: TimeDelta::minutes(4),
    };
    assert_eq!(this.db.sound_pace().await.unwrap(), pace);

    assert_eq!(
        this.music_left().await,
        TimeDelta::minutes(37),
        "the long one and the one put off"
    );
}

/// Once all is measured, a night brings a minute for what is new.
#[tokio::test]
async fn short_runs_do_not_push_out_the_long_ones_that_tell_the_pace() {
    let this = tracks(&[4]).await;
    let at = |hours| t0() + TimeDelta::hours(hours);
    run(&this.db, at(0), 60 * 8, 1).await;
    run(&this.db, at(24), 60 * 9, 1).await;
    for night in 2..32 {
        run(&this.db, at(24 * night), 1, 1).await;
    }
    // Ten hours are enough: the run before those does not count.
    let running = this.db.sound_pace().await.unwrap().running;
    assert_eq!(running, TimeDelta::minutes(60 * 17 + 30));
    run(&this.db, at(24 * 32), 60 * 10, 1).await;
    let running = this.db.sound_pace().await.unwrap().running;
    assert_eq!(running, TimeDelta::hours(10));
}

#[tokio::test]
async fn a_track_the_window_is_too_short_for_is_not_left() {
    let this = tracks(&[4, 90]).await;
    let left = async || this.music_left().await;
    assert_eq!(left().await, TimeDelta::minutes(94));
    this.store(turn(), measured()).await;
    this.store(turn(), Sound::Stopped(NIGHT)).await;
    assert_eq!(left().await, TimeDelta::zero());
}

/// `cargo test --release -p starr-db next_track_speed -- --ignored --nocapture`
#[tokio::test]
#[ignore = "a measurement"]
async fn next_track_speed() {
    let this = tracks(&[]).await;
    let all: Vec<Track> = (0..100_000).map(|i| track(&i.to_string(), 4)).collect();
    let writes: Vec<_> = all
        .iter()
        .map(|track| TrackWrite { id: None, track })
        .collect();
    this.db.store_tracks(this.service, &writes).await.unwrap();
    let started = std::time::Instant::now();
    this.next(turn()).await;
    println!("next of 100,000: {:?}", started.elapsed());
    let started = std::time::Instant::now();
    this.counts().await;
    println!("counts of 100,000: {:?}", started.elapsed());
    let started = std::time::Instant::now();
    for _ in 0..7_238 {
        this.store(turn(), Sound::Measured(RESULT, Some(&vector(1))))
            .await;
    }
    println!("7,238 stored, each found first: {:?}", started.elapsed());
    let (bytes,): (i64,) =
        sqlx::query_as("SELECT sum(pgsize) FROM dbstat WHERE name LIKE '%track_vector%'")
            .fetch_one(this.db.pool())
            .await
            .unwrap();
    println!("7,238 vectors: {bytes} bytes");
}

/// Also where there are long ones only.
#[tokio::test]
async fn the_shortest_that_worked_tell_whether_all_is_in_order() {
    let this = tracks(&[90, 0, 5, 3, 60]).await;
    for _ in 0..4 {
        this.store(turn(), measured()).await;
    }
    let left = this.next(turn()).await.unwrap();
    assert_eq!(left.remote_id, "0");
    let proven = this.db.proven_tracks(this.service, &left).await.unwrap();
    let ids: Vec<&str> = proven.iter().map(|(id, _)| &**id).collect();
    assert_eq!(ids, ["3", "2", "4"]);
}
