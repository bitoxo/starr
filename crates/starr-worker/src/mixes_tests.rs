//! `mixes.build` from plays to stored mixes, and with `playlists.write` to
//! the member's account.
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::json;
use starr_core::jobs::{JobKind, Report, Trigger};
use starr_core::matching::{Match, Method};
use starr_db::Database;
use starr_db::mixes::MixAccount;
use starr_db::plays::Play;
use starr_db::tracks::Songs;
use starr_mix::{Family, Slot};
use tokio_util::sync::CancellationToken;

use crate::playlists_tests::{World, song, track, world};
use crate::services_tests::TempDir;
use crate::{JobContext, JobError, mixes};

#[path = "mix_statements_tests.rs"]
mod statements;

const TOKEN: [u8; 32] = [3; 32];

fn at(time: &str) -> DateTime<Utc> {
    time.parse().unwrap()
}

/// Friday, 18:30 in Vienna.
const FRIDAY: &str = "2026-12-18T17:30:00Z";

/// Forty artists with three tracks each, all known and matched. Mia heard
/// the first `heard` artists on each of the last eight Fridays and Sundays,
/// in the evening.
async fn heard(db: Database, heard: usize) -> World {
    let w = world(db).await;
    let names: Vec<(String, String)> = (0..40)
        .flat_map(|artist| {
            (0..3).map(move |n| (format!("Artist {artist}"), format!("T{artist}-{n}")))
        })
        .collect();
    let tracks: Vec<_> = names
        .iter()
        .map(|(artist, title)| track(title, song(artist, title)))
        .collect();
    w.store(&tracks).await;
    w.fake.state().songs = names.iter().map(|(_, title)| title.clone()).collect();
    w.db.set_play_token(w.mia, &TOKEN, Utc::now())
        .await
        .unwrap();
    let mut plays = Vec::new();
    for week in 1..=8 {
        for day in [0, 2] {
            let evening = at(FRIDAY) - TimeDelta::days(week * 7) + TimeDelta::days(day);
            for (n, (artist, title)) in (0_i64..).zip(names.iter().take(heard * 3)) {
                // A third of them each evening.
                if (n + week) % 3 == 0 {
                    plays.push(Play {
                        played_at: evening + TimeDelta::minutes(n),
                        song: song(artist, title),
                    });
                }
            }
        }
    }
    for batch in plays.chunks(500) {
        w.db.record_plays(&TOKEN, batch).await.unwrap();
    }
    w.match_all().await;
    w
}

impl World {
    pub(crate) async fn match_all(&self) {
        let now = at(FRIDAY);
        let listed = self.db.finish_track_listing(self.service, now, true);
        assert!(listed.await.unwrap());
        let tracks = self
            .db
            .present_tracks(self.service, 0, 1_000)
            .await
            .unwrap();
        let find = |song: &starr_db::plays::Song| {
            let track = tracks
                .iter()
                .find(|row| row.track.song.title == song.title)?;
            Some(Match {
                track: track.id,
                method: Method::Names,
            })
        };
        let mut after = 0;
        while let Some(last) = self
            .db
            .match_songs(self.service, Songs::All, after, 500, find)
            .await
            .unwrap()
        {
            after = last;
        }
        self.db.finish_matching(self.service).await.unwrap();
    }

    async fn try_build(&self, now: &str) -> Result<Report, JobError> {
        let ctx = JobContext {
            db: self.db.clone(),
            payload: json!({ "memberId": self.mia }),
            cancel: CancellationToken::new(),
        };
        mixes::run(&ctx, at(now)).await
    }

    pub(crate) async fn build_at(&self, now: &str) -> [u64; 3] {
        let report = self.try_build(now).await.unwrap();
        ["mixes_built", "mixes_unchanged", "mixes_withdrawn"]
            .map(|name| report.counter(name).unwrap())
    }

    async fn editions(&self, family: Family) -> usize {
        let account = MixAccount {
            service_id: self.service,
            owner_id: "id-mia".into(),
        };
        let editions = self.db.mix_editions(self.mia, family.as_str(), &account);
        editions.await.unwrap().unwrap().editions.len()
    }

    async fn due(&self, now: &str) -> bool {
        self.db.has_due_mixes(at(now)).await.unwrap()
    }

    /// Mixes were turned on at that time, with one mix of each kind.
    async fn on_since(&self, now: &str) {
        self.on_with(now, &ONE_EACH).await;
    }

    pub(crate) async fn on_with(&self, now: &str, families: &[Family]) {
        self.db.turn_mixes_off(self.mia, at(now)).await.unwrap();
        let families: Vec<&str> = families.iter().map(|family| family.as_str()).collect();
        self.db
            .turn_mixes_on(self.mia, "Europe/Vienna", &families, at(now))
            .await
            .unwrap();
    }

    async fn jobs(&self, kind: JobKind) -> i64 {
        let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM job WHERE kind = ?")
            .bind(kind.name())
            .fetch_one(self.db.pool())
            .await
            .unwrap();
        n
    }
}

/// Kinds of mix that have one each, those of the first mixes.
const ONE_EACH: [Family; 3] = [Family::OnRepeat, Family::BackThen, Family::YourDay];

async fn memory() -> Database {
    Database::open_in_memory().await.unwrap()
}

#[tokio::test]
async fn what_a_member_heard_becomes_playlists_in_their_account() {
    let w = heard(memory().await, 40).await;
    w.on_since(FRIDAY).await;
    let [built, ..] = w.build_at(FRIDAY).await;
    assert!(built >= 2, "{built}");
    assert_eq!(w.jobs(JobKind::PlaylistsWrite).await, 1);
    let due = DateTime::UNIX_EPOCH + TimeDelta::days(1);
    sqlx::query("UPDATE mix_target SET check_after = ?")
        .bind(due.to_rfc3339())
        .execute(w.db.pool())
        .await
        .unwrap();
    let report = w.write().await;
    assert_eq!(
        report.counter("playlists_created"),
        Some(built),
        "{report:?}"
    );
    let state = w.fake.state();
    assert_eq!(state.playlists.len() as u64, built);
    assert!(
        state
            .playlists
            .iter()
            .all(|p| p.owner_id == "id-mia" && !p.public && p.tracks.len() >= 20)
    );
}

#[tokio::test]
async fn your_day_follows_the_members_clock_and_the_weekly_ones_wait_for_monday() {
    let w = heard(memory().await, 40).await;
    w.on_since(FRIDAY).await;
    w.build_at(FRIDAY).await;
    let weekly = w.editions(Family::OnRepeat).await;
    assert_eq!(weekly, 1);
    // The night begins at ten, 21:00 UTC.
    assert!(!w.due("2026-12-18T20:59:00Z").await);
    assert!(w.due("2026-12-18T21:00:00Z").await);
    let night = w.build_at("2026-12-18T21:01:00Z").await;
    // "Back then", of which there is none yet, is tried again as well.
    assert_eq!(night.iter().sum::<u64>(), 2);
    assert!(!w.due("2026-12-19T03:59:00Z").await);
    assert!(w.due("2026-12-19T04:00:00Z").await);

    // Sunday evening, and then Monday, 00:00 in Vienna.
    w.build_at("2026-12-20T17:00:00Z").await;
    assert_eq!(w.editions(Family::OnRepeat).await, 1);
    assert!(w.due("2026-12-20T23:00:00Z").await);
    w.build_at("2026-12-20T23:00:00Z").await;
    assert_eq!(w.editions(Family::OnRepeat).await, 2);
}

#[tokio::test]
async fn another_time_zone_counts_at_once() {
    let w = heard(memory().await, 40).await;
    w.on_since(FRIDAY).await;
    w.build_at(FRIDAY).await;
    let families = ONE_EACH.map(Family::as_str);
    // It is Saturday, 02:40 in Tokyo.
    w.db.turn_mixes_on(w.mia, "Asia/Tokyo", &families, at("2026-12-18T17:40:00Z"))
        .await
        .unwrap();
    let looked = w.build_at("2026-12-18T17:40:00Z").await;
    // The night is the same one there, so only the missing mix is due.
    assert_eq!(looked.iter().sum::<u64>(), 1);
    // Five o'clock in Tokyo.
    assert!(!w.due("2026-12-18T19:59:00Z").await);
    assert!(w.due("2026-12-18T20:00:00Z").await);
}

/// Each corner of the member's taste is a playlist of its own, named after
/// its artists and renewed every morning; slots without a corner have none.
#[tokio::test]
async fn your_mixes_are_a_playlist_for_each_corner() {
    let w = heard(memory().await, 40).await;
    w.on_with(FRIDAY, &Family::ALL).await;
    w.build_at(FRIDAY).await;
    let slots = Slot::ALL.map(Family::YourMix);
    let mut corners = 0;
    for family in slots {
        corners += w.editions(family).await;
    }
    // Everything was heard in the same evenings: one corner.
    assert_eq!(corners, 1);
    let views = w.db.mix_views(w.mia).await.unwrap();
    let without: Vec<&str> = views
        .iter()
        .filter(|view| view.family.starts_with("your_mix_") && view.shortage.is_some())
        .map(|view| view.family.as_str())
        .collect();
    assert_eq!(
        without,
        ["your_mix_2", "your_mix_3", "your_mix_4", "your_mix_5"]
    );
    let first = views
        .iter()
        .find(|view| view.family == "your_mix_1")
        .unwrap();
    let about = mixes::about(first.edition.as_ref().unwrap()).unwrap();
    let title = about.title(starr_core::language::Language::English);
    assert!(
        title.starts_with("Artist ") && title.ends_with(" and more"),
        "{title}"
    );

    // Not again that evening; the next morning at five, Vienna time.
    let evening = w.build_at("2026-12-18T21:01:00Z").await;
    assert_eq!(w.editions(slots[0]).await, 1, "{evening:?}");
    w.build_at("2026-12-19T04:00:00Z").await;
    assert_eq!(w.editions(slots[0]).await, 2);
}

/// Whether a track is of one kind of sound or the other.
fn soft(track: i64) -> bool {
    track % 2 == 0
}

/// A sound as it is stored: 200 numbers of 16 bits from 1 to 1.5, half of them
/// about twice as large in a soft track, the other half in a loud one.
fn stored_sound(track: i64) -> Vec<u8> {
    let numbers = (0..200_u16).flat_map(|n| {
        let bits = 0x3c00 + (n * 37 + u16::try_from(track * 101 % 997).unwrap()) % 0x200;
        let larger = (n < 100) == soft(track);
        (if larger { bits + 0x400 } else { bits }).to_le_bytes()
    });
    numbers.collect()
}

impl World {
    /// All tracks were measured.
    async fn hear_all(&self) {
        for (track, _) in self.db.track_ids(self.service).await.unwrap() {
            sqlx::query(
                "INSERT OR REPLACE INTO track_vector (track_id, model, model_version, vector,
                     tag_logits, tag_probabilities, pooled) VALUES (?, ?, ?, ?, x'', x'', x'')",
            )
            .bind(track)
            .bind(starr_audio::MODEL)
            .bind(starr_audio::MODEL_VERSION)
            .bind(stored_sound(track))
            .execute(self.db.pool())
            .await
            .unwrap();
        }
    }

    /// The tracks of "On repeat" in their order.
    async fn on_repeat(&self) -> Vec<i64> {
        let views = self.db.mix_views(self.mia).await.unwrap();
        let view = views.iter().find(|view| view.family == "on_repeat");
        mixes::track_ids(view.unwrap().edition.as_ref().unwrap()).unwrap()
    }
}

/// How many tracks do not sound like the one before.
fn breaks(tracks: &[i64]) -> usize {
    let pairs = tracks.windows(2);
    pairs.filter(|w| soft(w[0]) != soft(w[1])).count()
}

/// Similar tracks follow each other in a new mix. What the member already has
/// stays until it is renewed.
#[tokio::test]
async fn a_new_mix_is_ordered_by_the_stored_sounds() {
    let w = heard(memory().await, 40).await;
    w.on_with(FRIDAY, &[Family::OnRepeat]).await;
    w.build_at(FRIDAY).await;
    let before = w.on_repeat().await;
    assert_eq!(before.len(), 40);

    w.hear_all().await;
    w.build_at("2026-12-20T17:00:00Z").await;
    assert_eq!(w.on_repeat().await, before);

    w.build_at("2026-12-20T23:00:00Z").await;
    assert_eq!(w.editions(Family::OnRepeat).await, 2);
    let mut found = breaks(&w.on_repeat().await);
    // Every build draws its own seed, so several are looked at together:
    // about 20 breaks each by chance, 6 like this.
    for _ in 1..4 {
        w.on_with("2026-12-20T23:00:00Z", &[Family::OnRepeat]).await;
        w.build_at("2026-12-20T23:00:00Z").await;
        found += breaks(&w.on_repeat().await);
    }
    assert!(found <= 4 * 13, "{found}");
}

/// A corner goes to a slot that is on; once the member let its playlist go,
/// it does not come back as another of "Your mixes".
#[tokio::test]
async fn a_corner_let_go_stays_gone() {
    let w = heard(memory().await, 40).await;
    // The first one is off.
    let [_, second, rest @ ..] = Slot::ALL.map(Family::YourMix);
    let on: Vec<Family> = ONE_EACH.into_iter().chain([second]).chain(rest).collect();
    w.on_with(FRIDAY, &on).await;
    w.build_at(FRIDAY).await;
    assert_eq!(w.editions(second).await, 1);
    sqlx::query("UPDATE mix SET enabled = 0 WHERE family = ?")
        .bind(second.as_str())
        .execute(w.db.pool())
        .await
        .unwrap();
    w.build_at("2026-12-19T04:00:00Z").await;
    for family in rest {
        assert_eq!(w.editions(family).await, 0, "{family:?}");
    }
}

/// A member who played every song there is gets no "Already here, never
/// heard", and reads why.
#[tokio::test]
async fn never_heard_says_when_every_song_was_heard() {
    let w = heard(memory().await, 40).await;
    w.on_with(FRIDAY, &[Family::NeverHeard]).await;
    w.build_at(FRIDAY).await;
    let views = w.db.mix_views(w.mia).await.unwrap();
    let view = views
        .iter()
        .find(|view| view.family == "never_heard")
        .unwrap();
    let why: mixes::Shortage = serde_json::from_str(view.shortage.as_ref().unwrap()).unwrap();
    assert!(
        matches!(
            why,
            mixes::Shortage::Tracks {
                found: 0,
                needed: 20,
                no_lead: None
            }
        ),
        "{why:?}"
    );
}

/// Thirty artists with eight tracks each, all heard in the same evening
/// sessions on the last eight Fridays and Sundays.
async fn heard_together(db: Database) -> World {
    let w = world(db).await;
    let names: Vec<(String, String)> = (0..30)
        .flat_map(|artist| {
            (0..8).map(move |n| (format!("Artist {artist}"), format!("T{artist}-{n}")))
        })
        .collect();
    let tracks: Vec<_> = names
        .iter()
        .map(|(artist, title)| track(title, song(artist, title)))
        .collect();
    w.store(&tracks).await;
    w.fake.state().songs = names.iter().map(|(_, title)| title.clone()).collect();
    w.db.set_play_token(w.mia, &TOKEN, Utc::now())
        .await
        .unwrap();
    let mut plays = Vec::new();
    for week in 1..=8 {
        for day in [0, 2] {
            let evening = at(FRIDAY) - TimeDelta::days(week * 7) + TimeDelta::days(day);
            for (n, (artist, title)) in (0_i64..).zip(&names) {
                if (n + week) % 2 == 0 {
                    plays.push(Play {
                        played_at: evening + TimeDelta::minutes(n),
                        song: song(artist, title),
                    });
                }
            }
        }
    }
    for batch in plays.chunks(500) {
        w.db.record_plays(&TOKEN, batch).await.unwrap();
    }
    w.match_all().await;
    w
}

/// Week after week another artist, though editions of other families are
/// gone after a week: none comes again before the others had their turn.
#[tokio::test]
async fn around_artist_goes_round_the_artists_week_after_week() {
    let w = heard_together(memory().await).await;
    w.on_with(FRIDAY, &[Family::AroundArtist]).await;
    let mut seen = Vec::new();
    for week in 0..5 {
        let now = (at(FRIDAY) + TimeDelta::days(7 * week)).to_rfc3339();
        w.build_at(&now).await;
        let views = w.db.mix_views(w.mia).await.unwrap();
        let view = views
            .iter()
            .find(|view| view.family == "around_artist")
            .unwrap();
        let about = mixes::about(view.edition.as_ref().unwrap()).unwrap();
        let starr_mix::About::AroundArtist { artist, .. } = about else {
            panic!("{about:?}");
        };
        seen.push(artist.0);
    }
    let different: std::collections::HashSet<&String> = seen.iter().collect();
    assert_eq!(
        different.len(),
        seen.len(),
        "{} of {}",
        different.len(),
        seen.len()
    );
}

/// A member none of whose artists has enough songs in the library gets no
/// "Around an artist", and reads why.
#[tokio::test]
async fn around_artist_says_when_no_artist_can_lead_it() {
    let w = heard(memory().await, 40).await;
    w.on_with(FRIDAY, &[Family::AroundArtist]).await;
    w.build_at(FRIDAY).await;
    let views = w.db.mix_views(w.mia).await.unwrap();
    let view = views
        .iter()
        .find(|view| view.family == "around_artist")
        .unwrap();
    let why: mixes::Shortage = serde_json::from_str(view.shortage.as_ref().unwrap()).unwrap();
    assert!(
        matches!(
            why,
            mixes::Shortage::Tracks {
                found: 0,
                needed: 20,
                no_lead: Some(starr_mix::NoLead::TooSmall)
            }
        ),
        "{why:?}"
    );
}

/// What an earlier release stored is read, and a later one's reason for a
/// track is no obstacle.
#[test]
fn what_other_releases_stored_is_read() {
    let old = r#"{"tracks":{"found":3,"needed":20}}"#;
    let old = serde_json::from_str::<mixes::Shortage>(old).unwrap();
    assert!(matches!(
        old,
        mixes::Shortage::Tracks {
            found: 3,
            no_lead: None,
            ..
        }
    ));
    let measured = mixes::Shortage::Measured {
        found: 3,
        needed: 200,
    };
    let stored = r#"{"measured":{"found":3,"needed":200}}"#;
    assert_eq!(serde_json::to_string(&measured).unwrap(), stored);
    let edition = starr_db::mixes::StoredEdition {
        id: 1,
        built_at: at(FRIDAY),
        seed: 1,
        about: "{}".into(),
        tracks: r#"[{"track":7,"reason":{"artist_played":{"plays":2}}},
            {"track":8,"reason":{"moon_phase":{}}},{"track":9}]"#
            .into(),
        replaces: None,
        shortened: false,
    };
    assert_eq!(
        mixes::picks(&edition).unwrap(),
        [
            (7, Some(starr_mix::Reason::ArtistPlayed { plays: 2 })),
            (8, None),
            (9, None)
        ]
    );
}

#[tokio::test]
async fn too_little_heard_says_what_is_missing_and_more_is_tried_soon() {
    let w = heard(memory().await, 5).await;
    w.on_since(FRIDAY).await;
    assert_eq!(w.build_at(FRIDAY).await, [0, 0, 3]);
    let views = w.db.mix_views(w.mia).await.unwrap();
    assert_eq!(views.len(), 3);
    for view in views {
        let why: mixes::Shortage = serde_json::from_str(&view.shortage.unwrap()).unwrap();
        assert!(matches!(why, mixes::Shortage::Heard { artists: 5, .. }));
    }
    assert!(w.due("2026-12-18T21:00:00Z").await);
}

#[tokio::test]
async fn nothing_is_built_before_the_songs_were_looked_for_or_without_music() {
    let w = heard(memory().await, 40).await;
    w.on_since(FRIDAY).await;
    sqlx::query("UPDATE track_listing SET matched_rules = -1")
        .execute(w.db.pool())
        .await
        .unwrap();
    assert_eq!(w.build_at(FRIDAY).await, [0, 0, 0]);
    assert!(!w.due("2026-12-18T17:44:00Z").await);
    assert!(w.due("2026-12-18T17:45:00Z").await);

    let w = heard(memory().await, 40).await;
    w.on_since(FRIDAY).await;
    w.db.suspend_member(w.mia).await.unwrap();
    assert_eq!(w.build_at(FRIDAY).await, [0, 0, 0]);
    assert!(!w.due("2026-12-18T20:00:00Z").await);
    assert_eq!(w.db.mix_views(w.mia).await.unwrap().len(), 0);
}

/// Right after an import: what came with it counts, instead of "0 plays".
#[tokio::test]
async fn songs_heard_for_the_first_time_are_looked_for_before_building() {
    let w = heard(memory().await, 40).await;
    sqlx::query("DELETE FROM song_track")
        .execute(w.db.pool())
        .await
        .unwrap();
    w.on_since(FRIDAY).await;
    let [built, ..] = w.build_at(FRIDAY).await;
    assert!(built >= 2, "{built}");
}

#[tokio::test]
async fn the_schedule_queues_each_member_once() {
    let w = heard(memory().await, 5).await;
    for _ in 0..2 {
        let report = w.run(JobKind::MixesBuild).await;
        let shown = serde_json::to_string(&report).unwrap();
        assert!(shown.contains("1 member(s) queued"), "{shown}");
        mixes::enqueue(&w.db, w.mia, Trigger::Manual).await.unwrap();
    }
    assert_eq!(w.jobs(JobKind::MixesBuild).await, 1);
}

/// As after going back from a release that knows more kinds of mixes.
#[tokio::test]
async fn an_edition_this_release_cannot_read_is_replaced() {
    let w = heard(memory().await, 40).await;
    w.on_since(FRIDAY).await;
    w.build_at(FRIDAY).await;
    sqlx::query("UPDATE mix_edition SET about = '{}'")
        .execute(w.db.pool())
        .await
        .unwrap();
    let (before,): (i64,) = sqlx::query_as("SELECT max(id) FROM mix_edition")
        .fetch_one(w.db.pool())
        .await
        .unwrap();
    w.build_at("2026-12-18T21:01:00Z").await;
    // Not due before Monday, if the one there could be read.
    let views = w.db.mix_views(w.mia).await.unwrap();
    let repeat = views.iter().find(|view| view.family == "on_repeat");
    let edition = repeat.unwrap().edition.as_ref().unwrap();
    assert!(edition.id > before);
    assert!(mixes::about(edition).is_some());
}

#[tokio::test]
async fn plays_are_received_while_mixes_are_built() {
    let dir = TempDir::new("mixes-while");
    let db = Database::open(&dir.0.join("starr.db"), &dir.0.join("backups"))
        .await
        .unwrap();
    let w = heard(db, 40).await;
    w.on_since(FRIDAY).await;
    let play = Play {
        played_at: at(FRIDAY),
        song: song("Artist 1", "T1-1"),
    };
    let receive = async {
        for _ in 0..20 {
            w.db.record_plays(&TOKEN, std::slice::from_ref(&play))
                .await
                .unwrap();
        }
    };
    let (report, ()) = tokio::join!(w.try_build(FRIDAY), receive);
    assert_eq!(report.unwrap().failed(), 0);
}

/// `cargo test --release -p starr-worker --lib mixes_speed -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "measures on a generated history, needs a release build"]
async fn mixes_speed() {
    const PLAYS: i64 = 400_000;
    const TRACKS: i64 = 50_000;
    let dir = TempDir::new("mixes-speed");
    let db = Database::open(&dir.0.join("starr.db"), &dir.0.join("backups"))
        .await
        .unwrap();
    let w = world(db).await;
    w.db.set_play_token(w.mia, &TOKEN, Utc::now())
        .await
        .unwrap();
    for (sql, count) in [
        (
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
             INSERT INTO song (id, artist, title, album, duration_ms)
             SELECT i, 'Placeholder Artist ' || (i % 3000), 'Placeholder Title ' || i,
                    'Placeholder Album ' || (i / 10), 180000 + i % 90000 FROM n",
            TRACKS,
        ),
        (
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
             INSERT INTO play (member_id, played_at, song_id, source, ms_heard)
             SELECT (SELECT min(id) FROM member), 1786000000 - i * 900,
                    1 + (i * 7919 % 50000) * (i * 104729 % 50000) / 50000,
                    iif(i % 6, 2, 1), iif(i % 6, 20000 + i * 31 % 220000, NULL) FROM n",
            PLAYS,
        ),
    ] {
        sqlx::query(sql)
            .bind(count)
            .execute(w.db.pool())
            .await
            .unwrap();
    }
    let tracks: Vec<_> = (1..=TRACKS)
        .map(|i| {
            let artist = format!("Placeholder Artist {}", i % 3000);
            let mut song = song(&artist, &format!("Placeholder Title {i}"));
            // As long as the song that was heard, or it is another recording.
            song.duration_ms = u32::try_from(180_000 + i % 90_000).ok();
            track(&format!("t{i}"), song)
        })
        .collect();
    for batch in tracks.chunks(5_000) {
        w.store(batch).await;
    }
    w.db.finish_track_listing(w.service, at(FRIDAY), true)
        .await
        .unwrap();
    crate::tracks::match_songs(&w.db, w.service, &CancellationToken::new())
        .await
        .unwrap();

    for now in [FRIDAY, "2026-12-18T21:01:00Z", "2026-12-19T04:01:00Z"] {
        let start = Instant::now();
        let songs = w.db.mix_tracks(w.service).await.unwrap().len();
        let read_tracks = start.elapsed();
        let start = Instant::now();
        let plays = w.db.track_plays(w.mia, w.service).await.unwrap().len();
        let read_plays = start.elapsed();
        assert!(plays >= 400_000, "{plays}");
        w.on_since(now).await;
        // Plays arrive all the while.
        let done = CancellationToken::new();
        let receive = async {
            let (mut slowest, mut sent) = (Duration::ZERO, 0_i64);
            while !done.is_cancelled() {
                let play = Play {
                    played_at: at(now) + TimeDelta::seconds(sent),
                    song: song("Placeholder Artist 1", "Placeholder Title 1"),
                };
                let start = Instant::now();
                w.db.record_plays(&TOKEN, &[play]).await.unwrap();
                slowest = slowest.max(start.elapsed());
                sent += 1;
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            (slowest, sent)
        };
        let build = async {
            let start = Instant::now();
            let report = w.try_build(now).await.unwrap();
            done.cancel();
            (start.elapsed(), report)
        };
        let ((slowest, sent), (took, report)) = tokio::join!(receive, build);
        let start = Instant::now();
        for _ in 0..100 {
            assert!(!w.due(now).await);
            assert!(!w.db.has_due_playlists(DateTime::UNIX_EPOCH).await.unwrap());
        }
        println!(
            "{songs} tracks in {read_tracks:?}, {plays} plays in {read_plays:?}, build {took:?} \
             ({:?} built), {sent} plays received meanwhile, the slowest in {slowest:?}, \
             both looks with nothing due {:?}",
            report.counter("mixes_built"),
            start.elapsed() / 100,
        );
    }
}

#[test]
fn a_cause_of_a_newer_release_is_no_obstacle() {
    let read = |stored: &str| serde_json::from_str::<mixes::Shortage>(stored).unwrap();
    let tracks = |no_lead| mixes::Shortage::Tracks {
        found: 0,
        needed: 20,
        no_lead,
    };
    let newer = r#"{"tracks":{"found":0,"needed":20,"no_lead":"something_else"}}"#;
    assert_eq!(read(newer), tracks(None));
    let known = r#"{"tracks":{"found":0,"needed":20,"no_lead":"alone"}}"#;
    assert_eq!(read(known), tracks(Some(starr_mix::NoLead::Alone)));
}
