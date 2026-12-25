//! `playlists.write` against a fake Navidrome: what it writes, what it
//! leaves alone, and what it makes of every interruption.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use chrono::{TimeDelta, Utc};
use secrecy::SecretString;
use serde_json::json;
use starr_adapter_kit::LoginCredential;
use starr_adapter_kit::contract::navidrome_playlists::{
    ADMIN, FakePlaylist, Fault, NavidromePlaylistsFake,
};
use starr_core::adapters::SecretClass;
use starr_core::auth::SubjectKind;
use starr_core::jobs::{JobKind, Report};
use starr_core::members::{Category, Entitlement, RequestMode};
use starr_core::plays::Song;
use starr_core::tracks::Track;
use starr_db::Database;
use starr_db::members::NewMember;
use starr_db::mixes::{Built, MixAccount, MixView, NewEdition, PlaylistTrack, TargetState};
use starr_db::remote_accounts::{AccountScan, ObservedAccount};
use starr_db::service_accounts::DecisionChange;
use starr_db::services::{NewServiceInstance, StoredCredential};
use starr_db::tracks::{Absence, TrackWrite};
use tokio_util::sync::CancellationToken;

#[path = "kept_mixes_tests.rs"]
mod kept;

use crate::playlists::{Verdict, whose};
use crate::secrets::{CredentialKey, CredentialSealer};
use crate::{JobContext, JobHandler, SystemJobs};

pub(crate) struct World {
    pub(crate) db: Database,
    pub(crate) jobs: SystemJobs,
    pub(crate) fake: NavidromePlaylistsFake,
    pub(crate) service: i64,
    pub(crate) mia: i64,
    pub(crate) noah: i64,
}

pub(crate) fn song(artist: &str, title: &str) -> Song {
    Song {
        artist: artist.into(),
        title: title.into(),
        album: None,
        track_number: None,
        duration_ms: Some(200_000),
        recording_mbid: None,
        release_mbid: None,
        release_group_mbid: None,
        artist_names: Vec::new(),
        artist_mbids: Vec::new(),
    }
}

pub(crate) fn track(remote_id: &str, song: Song) -> Track {
    Track {
        remote_id: remote_id.into(),
        library_id: "1".into(),
        path: format!("{remote_id}.flac"),
        song,
        disc_number: None,
        album_artist: None,
        year: None,
        genres: Vec::new(),
        compilation: false,
        file: None,
    }
}

/// A Navidrome watched for music, with an account for Mia and one that is
/// nobody's. Mia has mixes on; nothing is built.
pub(crate) async fn world(db: Database) -> World {
    let music = [Entitlement {
        category: Category::Music,
        enabled: true,
        request_mode: RequestMode::Approval,
    }];
    let now = Utc::now();
    let mut members = Vec::new();
    for name in ["mia", "noah"] {
        let member = NewMember {
            username: name,
            email: &format!("{name}@example.org"),
            display_name: name,
            password_hash: None,
        };
        members.push(db.create_member(&member, &music, now).await.unwrap());
    }
    let (mia, noah) = (members[0], members[1]);
    db.set_category_enabled(Category::Music, true, now)
        .await
        .unwrap();
    let fake = NavidromePlaylistsFake::start("0.65.0").await;
    let key = CredentialKey::ephemeral();
    let login = LoginCredential::encode(ADMIN, &SecretString::from("throwaway-1".to_owned()));
    let sealer = CredentialSealer::parse(key.recipient()).unwrap();
    let (recipient, ciphertext) = sealer.seal(&login).unwrap().into_parts();
    let new = NewServiceInstance {
        adapter_type: "navidrome",
        name: "Music",
        base_url: &fake.server.uri(),
        public_url: None,
        credential: &StoredCredential {
            ciphertext,
            recipient,
            class: SecretClass::ServiceCredential,
        },
    };
    let service = db.create_service(&new, now).await.unwrap().id;
    sqlx::query(
        "INSERT INTO service_role (category, kind, service_instance_id, created_at, updated_at)
         VALUES ('music', 'consume', ?1, '2026-11-01T00:00:00.000Z', '2026-11-01T00:00:00.000Z')",
    )
    .bind(service)
    .execute(db.pool())
    .await
    .unwrap();
    let observed = ["id-mia", "id-noah"].map(|id| ObservedAccount {
        remote_id: id.into(),
        username: id.into(),
        enabled: true,
        privileged: false,
        locked_by_service: false,
        libraries: None,
    });
    let scan = AccountScan {
        complete: true,
        service_user: None,
        observed: observed.into(),
        missing: vec![],
    };
    db.store_account_scan(service, &scan, now).await.unwrap();
    let w = World {
        db,
        jobs: SystemJobs::new(key),
        fake,
        service,
        mia,
        noah,
    };
    w.link(mia, "id-mia").await;
    let families = ["on_repeat", "back_then", "your_day"];
    w.db.turn_mixes_on(mia, "Europe/Vienna", &families, now)
        .await
        .unwrap();
    w
}

/// With the tracks `a` to `f`, and Mia's mix of `a`, `b` and `c` built.
async fn built() -> World {
    let w = world(Database::open_in_memory().await.unwrap()).await;
    let tracks = ["a", "b", "c", "d", "e", "f"].map(|id| track(id, song("Artist", id)));
    w.store(&tracks).await;
    w.build(&["a", "b", "c"]).await;
    w
}

/// And its playlist written: `made-1`.
async fn written() -> World {
    let w = built().await;
    let report = w.write().await;
    assert_eq!(report.counter("playlists_created"), Some(1), "{report:?}");
    w
}

impl World {
    pub(crate) async fn link(&self, member: i64, remote_id: &str) {
        let link = DecisionChange::Link { remote_id };
        self.decide(member, link).await;
    }

    async fn decide(&self, member: i64, change: DecisionChange<'_>) {
        self.db
            .decide_service_account(member, self.service, change, "root", Utc::now())
            .await
            .unwrap();
    }

    pub(crate) async fn store(&self, tracks: &[Track]) {
        let writes: Vec<TrackWrite<'_>> = tracks
            .iter()
            .map(|track| TrackWrite { id: None, track })
            .collect();
        assert!(self.db.store_tracks(self.service, &writes).await.unwrap());
    }

    async fn row(&self, remote_id: &str) -> i64 {
        let ids = [remote_id.to_owned()];
        self.db.track_rows(self.service, &ids).await.unwrap()[remote_id]
    }

    fn account(&self) -> MixAccount {
        MixAccount {
            service_id: self.service,
            owner_id: "id-mia".into(),
        }
    }

    async fn build(&self, remote_ids: &[&str]) {
        self.build_shade(remote_ids, 1).await;
    }

    /// Each `seed` from 0 to 2 gives the cover another shade.
    async fn build_shade(&self, remote_ids: &[&str], seed: i64) {
        self.build_about(r#"{"on_repeat":{"since":0,"plays":9}}"#, remote_ids, seed)
            .await;
    }

    pub(crate) async fn build_about(&self, about: &str, remote_ids: &[&str], seed: i64) {
        let mut picks = Vec::new();
        for id in remote_ids {
            let reason = json!({ "played_since": { "since": 0, "plays": 4 } });
            picks.push(json!({ "track": self.row(id).await, "reason": reason }));
        }
        let built = Built::Edition(NewEdition {
            seed,
            engine_version: 1,
            about,
            tracks: &json!(picks).to_string(),
            keep_earlier: false,
        });
        let account = self.account();
        let stored = self
            .db
            .store_mix(self.mia, "on_repeat", &account, built, Utc::now());
        assert!(stored.await.unwrap());
    }

    pub(crate) async fn run(&self, kind: JobKind) -> Report {
        let ctx = JobContext {
            db: self.db.clone(),
            payload: json!({}),
            cancel: CancellationToken::new(),
        };
        self.jobs.run(kind, ctx).await.unwrap()
    }

    pub(crate) async fn write(&self) -> Report {
        self.run(JobKind::PlaylistsWrite).await
    }

    /// Once everything put off is due again and an interrupted run no longer
    /// holds anything.
    pub(crate) async fn write_later(&self) -> Report {
        sqlx::query(
            "UPDATE mix_target SET busy_until = NULL, check_after =
                 iif(check_after IS NULL, NULL, '2026-01-01T00:00:00.000Z')",
        )
        .execute(self.db.pool())
        .await
        .unwrap();
        self.write().await
    }

    /// The playlists in the member's account, as name and tracks.
    fn there(&self) -> Vec<(String, String)> {
        let state = self.fake.state();
        state
            .playlists
            .iter()
            .filter(|p| p.owner_id == "id-mia")
            .map(|p| (p.name.clone(), p.tracks.concat()))
            .collect()
    }

    pub(crate) fn fail(&self, method: &'static str, path: &'static str, applied: bool) {
        let fault = Fault {
            method,
            path,
            applied,
            status: 502,
        };
        self.fake.state().faults.push(fault);
    }

    /// The bytes last uploaded as the cover of Starr's playlist.
    fn cover(&self) -> Vec<u8> {
        self.fake.state().playlist("made-1").cover.clone()
    }

    /// Covers sent so far.
    fn uploads(&self) -> usize {
        let state = self.fake.state();
        let images = state.writes.iter().filter(|w| w.ends_with("/image"));
        images.count()
    }

    /// When the next attempt at the cover is, in minutes from now.
    async fn cover_in(&self) -> Option<i64> {
        let (at,): (Option<String>,) = sqlx::query_as("SELECT cover_after FROM mix_target")
            .fetch_one(self.db.pool())
            .await
            .unwrap();
        let at: chrono::DateTime<Utc> = at?.parse().unwrap();
        Some((at - Utc::now()).num_minutes() + 1)
    }

    /// Like [`Self::write_later`], with the covers put off due as well.
    async fn write_much_later(&self) -> Report {
        sqlx::query(
            "UPDATE mix_target SET cover_after =
                 iif(cover_after IS NULL, NULL, '2026-01-01T00:00:00.000Z')",
        )
        .execute(self.db.pool())
        .await
        .unwrap();
        self.write_later().await
    }

    pub(crate) fn writes(&self) -> usize {
        self.fake.state().writes.len()
    }

    async fn view(&self) -> MixView {
        self.db.mix_views(self.mia).await.unwrap().remove(0)
    }

    async fn off(&self) {
        let off = self.db.turn_mixes_off(self.mia, Utc::now());
        assert!(off.await.unwrap());
    }

    async fn targets(&self) -> i64 {
        let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM mix_target")
            .fetch_one(self.db.pool())
            .await
            .unwrap();
        n
    }
}

fn mix(tracks: &str) -> Vec<(String, String)> {
    vec![("On repeat".to_owned(), tracks.to_owned())]
}

#[tokio::test]
async fn a_mix_becomes_a_private_playlist_and_is_renewed_in_place() {
    let w = written().await;
    assert_eq!(w.there(), mix("abc"));
    let first = w.fake.state().playlists[0].clone();
    assert!(!first.public && first.comment.contains("Starr"));
    assert!(w.view().await.in_app);

    // Nothing to do, so nothing is sent.
    let before = w.writes();
    assert_eq!(
        w.write_later().await.counter("playlists_unchanged"),
        Some(1)
    );
    assert_eq!(w.writes(), before);

    w.build(&["d", "a"]).await;
    let report = w.write().await;
    assert_eq!(report.counter("playlists_updated"), Some(1));
    assert_eq!(w.there(), mix("da"));
    assert_eq!(w.fake.state().playlists[0].id, first.id);
    assert_eq!(w.write().await, {
        use starr_core::jobs::Expectation;
        Report::new(0, 0, 0, 0, Expectation::NotApplicable).unwrap()
    });
}

#[tokio::test]
async fn whatever_the_member_changes_makes_the_playlist_theirs() {
    type Edit = fn(&mut FakePlaylist);
    let edits: [(&str, Edit); 6] = [
        ("renamed", |p| p.name = "Mine".into()),
        ("shared", |p| p.public = true),
        ("given away", |p| p.owner_id = "id-noah".into()),
        ("added to", |p| p.tracks.push("f".into())),
        ("another order", |p| p.tracks.swap(0, 1)),
        ("another track", |p| p.tracks[1] = "f".into()),
    ];
    for (what, edit) in edits {
        for off in [false, true] {
            let w = written().await;
            edit(&mut w.fake.state().playlists[0]);
            let edited = w.fake.state().playlists.clone();
            let before = w.writes();
            if off {
                w.off().await;
            } else {
                w.build(&["d", "e"]).await;
            }
            let mut report = w.write().await;
            if what == "given away" {
                // That may be an update of the server, until the accounts
                // were listed anew.
                assert_eq!(report.counter("playlists_let_go"), None, "{what}");
                assert!(w.scan_asked_for().await);
                w.scan().await;
                report = w.write_later().await;
            }
            assert_eq!(report.counter("playlists_let_go"), Some(1), "{what}");
            assert_eq!(w.fake.state().playlists, edited, "{what}");
            assert_eq!(w.writes(), before, "{what}");
            if off {
                assert_eq!(w.targets().await, 0);
                continue;
            }
            assert_eq!(w.view().await.state, TargetState::LetGo);
            let families = w.db.mix_families(w.mia).await.unwrap();
            assert!(!families.contains(&"on_repeat".to_owned()));

            // Turned on again it starts with a playlist of its own.
            let on =
                w.db.set_mix_family(w.mia, &["on_repeat"], true, Utc::now())
                    .await;
            assert!(on.unwrap());
            w.build(&["d", "e"]).await;
            w.write().await;
            assert_eq!(w.fake.state().playlists[0], edited[0], "{what}");
            assert_eq!(w.fake.state().playlists[1].tracks, ["d", "e"], "{what}");
        }
    }
}

#[tokio::test]
async fn a_removed_track_is_a_members_change_once_the_server_is_known_to_have_it() {
    let w = written().await;
    w.fake.state().playlist("made-1").tracks.remove(1);
    w.build(&["d", "e"]).await;
    let before = w.writes();
    let report = w.write().await;
    assert_eq!(report.counter("playlists_waiting"), Some(1));
    let waiting = w.db.playlists_wait_for_tracks().await.unwrap();
    assert_eq!(waiting, [w.service]);
    // Looking again does not decide it.
    let report = w.write_later().await;
    assert_eq!(report.counter("playlists_waiting"), Some(1));

    let later = Utc::now() + TimeDelta::seconds(1);
    let listed = w.db.finish_track_listing(w.service, later, true).await;
    assert!(listed.unwrap());
    let report = w.write_later().await;
    assert_eq!(report.counter("playlists_let_go"), Some(1));
    assert_eq!(w.writes(), before);
    assert_eq!(w.there(), mix("ac"));
}

#[tokio::test]
async fn a_track_the_server_lost_is_no_change_of_the_members() {
    let w = written().await;
    w.fake.state().songs.retain(|id| id != "b");
    w.fake.state().playlist("made-1").tracks.remove(1);
    w.build(&["d", "e"]).await;
    let report = w.write().await;
    assert_eq!(report.counter("playlists_waiting"), Some(1));
    // The listing that follows misses the track.
    let absence = Absence {
        missing_runs: 1,
        missing_since: Some(Utc::now()),
        gone_since: None,
    };
    let b = w.row("b").await;
    w.db.store_track_absences(w.service, &[(b, absence)])
        .await
        .unwrap();
    let later = Utc::now() + TimeDelta::seconds(1);
    w.db.finish_track_listing(w.service, later, true)
        .await
        .unwrap();
    w.write_later().await;
    assert_eq!(w.there(), mix("de"));
}

#[tokio::test]
async fn tracks_the_server_does_not_take_are_not_missed_later() {
    let w = built().await;
    w.fake.state().refused = vec!["b".into()];
    w.write().await;
    assert_eq!(w.there(), mix("ac"));
    w.build(&["d", "b", "e"]).await;
    w.write().await;
    assert_eq!(w.there(), mix("de"));
    assert_eq!(
        w.write_later().await.counter("playlists_unchanged"),
        Some(1)
    );
}

#[tokio::test]
async fn new_ids_of_the_tracks_are_no_change_of_the_members() {
    let w = written().await;
    {
        let mut state = w.fake.state();
        state.songs = ["A", "B", "C", "D", "E", "F"].map(str::to_owned).into();
        state.playlist("made-1").tracks = ["A", "B", "C"].map(str::to_owned).into();
    }
    w.build(&["d", "a"]).await;
    // The playlist is read before Starr has listed the tracks.
    let report = w.write().await;
    assert_eq!(report.counter("playlists_waiting"), Some(1));
    for (old, new) in [("a", "A"), ("b", "B"), ("c", "C"), ("d", "D")] {
        let track = track(new, song("Artist", old));
        let write = TrackWrite {
            id: Some(w.row(old).await),
            track: &track,
        };
        w.db.store_tracks(w.service, &[write]).await.unwrap();
    }
    let later = Utc::now() + TimeDelta::seconds(1);
    w.db.finish_track_listing(w.service, later, true)
        .await
        .unwrap();
    w.write_later().await;
    assert_eq!(w.there(), mix("DA"));
}

#[tokio::test]
async fn a_new_id_of_the_playlist_is_not_a_deletion() {
    let w = written().await;
    w.fake.state().playlists[0].id = "renumbered".into();
    w.build(&["d", "e"]).await;
    let report = w.write().await;
    assert_eq!(report.counter("playlists_updated"), Some(1));
    assert_eq!(w.there(), mix("de"));

    // Removing finds it as well.
    w.fake.state().playlists[0].id = "again".into();
    w.off().await;
    assert_eq!(w.write().await.counter("playlists_removed"), Some(1));
    assert_eq!(w.there(), []);
}

#[tokio::test]
async fn a_deleted_playlist_stays_deleted_until_the_mix_is_turned_on_again() {
    let w = written().await;
    w.fake.state().playlists.clear();
    w.build(&["d", "e"]).await;
    // That may be an update of the server, until the accounts were listed
    // anew; Starr asks for that.
    let report = w.write().await;
    assert_eq!(report.counter("playlists_deleted_by_member"), None);
    assert_eq!(w.view().await.state, TargetState::Kept);
    assert!(w.scan_asked_for().await);
    w.scan().await;
    let report = w.write().await;
    assert_eq!(report.counter("playlists_deleted_by_member"), Some(1));
    assert_eq!(w.view().await.state, TargetState::Deleted);
    w.write_later().await;
    assert_eq!(w.there(), []);

    w.db.set_mix_family(w.mia, &["on_repeat"], true, Utc::now())
        .await
        .unwrap();
    w.build(&["d", "e"]).await;
    w.write().await;
    assert_eq!(w.there(), mix("de"));
}

/// Every request of creating a playlist fails once, with and without taking
/// effect: in the end there is one, and it is Starr's.
#[tokio::test]
async fn an_interrupted_creation_never_makes_two() {
    for (method, path) in [
        ("POST", "/api/playlist"),
        ("POST", "/tracks"),
        ("PUT", "/made-1"),
        ("GET", "/tracks"),
        ("GET", "/api/playlist"),
        ("GET", "/api/song"),
    ] {
        for applied in [false, true] {
            let w = built().await;
            // The member's own, with the same name.
            w.fake.state().playlists.push(FakePlaylist {
                id: "own".into(),
                owner_id: "id-mia".into(),
                name: "On repeat".into(),
                tracks: vec!["a".into()],
                ..FakePlaylist::default()
            });
            w.fail(method, path, applied);
            w.write().await;
            w.write_later().await;
            w.build(&["d", "e"]).await;
            w.write_later().await;
            let what = format!("{method} {path} {applied}");
            assert!(w.fake.state().faults.is_empty(), "{what}");
            let mut there = w.there();
            there.sort();
            assert_eq!(there, [mix("a"), mix("de")].concat(), "{what}");
            // Nothing unfinished is left with the administrator.
            assert_eq!(w.fake.state().playlists.len(), 2, "{what}");
        }
    }
}

/// The finished playlist is there and Starr never learnt of it: it was
/// stopped right after the request.
#[tokio::test]
async fn a_playlist_whose_creation_was_never_confirmed_is_found_again() {
    for edit in [false, true] {
        for off in [false, true] {
            let w = written().await;
            sqlx::query(
                "UPDATE mix_target SET playlist_id = NULL, written_edition_id = NULL,
                     pending_name = written_name, pending = written, written_name = NULL,
                     written = NULL, check_after = '2026-01-01T00:00:00.000Z'",
            )
            .execute(w.db.pool())
            .await
            .unwrap();
            if edit {
                w.fake.state().playlist("made-1").tracks.reverse();
            }
            if off {
                w.off().await;
            } else {
                w.build(&["d", "e"]).await;
            }
            w.write_later().await;
            // Changed by the member in between, it is theirs, and there is
            // no second one.
            let expected = match (edit, off) {
                (true, _) => mix("cba"),
                (false, false) => mix("de"),
                (false, true) => Vec::new(),
            };
            assert_eq!(w.there(), expected);
        }
    }
}

/// Every request of renewing a playlist fails once.
#[tokio::test]
async fn an_interrupted_renewal_is_finished_and_not_taken_for_an_edit() {
    for (method, path) in [
        ("POST", "/tracks"),
        ("DELETE", "/tracks"),
        ("GET", "/tracks"),
        ("GET", "/api/song"),
    ] {
        for applied in [false, true] {
            for other in [false, true] {
                let w = written().await;
                w.build(&["d", "e", "a"]).await;
                w.fail(method, path, applied);
                w.write().await;
                let what = format!("{method} {path} {applied} {other}");
                assert!(w.fake.state().faults.is_empty(), "{what}");
                // Another mix may be due by the time the server is back.
                if other {
                    w.build(&["f", "b"]).await;
                }
                w.write_later().await;
                assert_eq!(w.there(), mix(if other { "fb" } else { "dea" }), "{what}");
                assert_eq!(w.targets().await, 1);
            }
        }
    }
}

#[tokio::test]
async fn old_tracks_followed_by_new_ones_are_removed_with_the_mix() {
    let w = written().await;
    w.build(&["d", "e"]).await;
    w.fail("DELETE", "/tracks", false);
    w.write().await;
    assert_eq!(w.there(), mix("abcde"));
    w.off().await;
    w.write_later().await;
    assert_eq!(w.there(), []);
    assert_eq!(w.targets().await, 0);
}

#[tokio::test]
async fn a_new_language_renames_the_playlist() {
    let w = written().await;
    let german = w.db.set_ui_language(SubjectKind::Member, w.mia, "de").await;
    assert!(german.unwrap());
    w.fail("PUT", "/made-1", true);
    w.write().await;
    w.write_later().await;
    let name = w.there().remove(0).0;
    assert_ne!(name, "On repeat");
    assert_eq!(w.there()[0].1, "abc");
    assert_eq!(w.view().await.written_name, Some(name));
    assert_eq!(
        w.write_later().await.counter("playlists_unchanged"),
        Some(1)
    );
}

#[tokio::test]
async fn turned_off_the_playlist_goes_later_if_the_server_is_down_or_paused() {
    let w = written().await;
    w.off().await;
    w.fail("DELETE", "/made-1", false);
    let report = w.write().await;
    assert_eq!(report.failed(), 1);
    assert_eq!(w.there(), mix("abc"));
    assert!(w.view().await.in_app && !w.view().await.wanted);
    w.write_later().await;
    assert_eq!(w.there(), []);
    assert_eq!(w.targets().await, 0);

    let w = written().await;
    let pause = |by| w.db.set_writes_paused(w.service, by, Utc::now());
    pause(Some("root")).await.unwrap();
    w.off().await;
    let before = w.writes();
    let report = w.write().await;
    assert_eq!(report.counter("playlists_waiting"), Some(1));
    assert_eq!(report.failed(), 0);
    assert_eq!(w.writes(), before);
    pause(None).await.unwrap();
    w.write_later().await;
    assert_eq!(w.there(), []);
}

/// However the pause ends, nothing waits for the next look in 30 minutes.
#[tokio::test]
async fn held_playlists_are_written_once_the_pause_is_over() {
    for live in [false, true] {
        let w = built().await;
        let since = live.then_some("2026-12-01T00:00:00.000Z");
        sqlx::query("UPDATE service_instance SET accounts_live_since = ?")
            .bind(since)
            .execute(w.db.pool())
            .await
            .unwrap();
        let pause = |by| w.db.set_writes_paused(w.service, by, Utc::now());
        pause(Some("root")).await.unwrap();
        let report = w.write().await;
        assert_eq!(report.counter("playlists_waiting"), Some(1));
        assert_eq!(report.failed(), 0);
        assert_eq!(w.db.playlists_to_write(w.service).await.unwrap(), Some(1));
        assert_eq!((w.writes(), w.there()), (0, vec![]), "live: {live}");
        pause(None).await.unwrap();
        assert!(w.db.has_due_playlists(Utc::now()).await.unwrap());
        w.write().await;
        assert_eq!(w.there(), mix("abc"), "live: {live}");
        assert_eq!(w.db.playlists_to_write(w.service).await.unwrap(), Some(0));
        assert!(!w.db.has_due_playlists(Utc::now()).await.unwrap());
    }
}

#[tokio::test]
async fn nothing_is_written_while_it_may_not_be() {
    for what in ["paused", "suspended", "entitlement", "category", "role"] {
        let w = built().await;
        let now = Utc::now();
        match what {
            "paused" => {
                let by = Some("root");
                w.db.set_writes_paused(w.service, by, now).await.unwrap();
            }
            "suspended" => {
                w.db.suspend_member(w.mia).await.unwrap();
            }
            "entitlement" => {
                w.db.replace_entitlements(w.mia, &[], now).await.unwrap();
            }
            "category" => {
                w.db.set_category_enabled(Category::Music, false, now)
                    .await
                    .unwrap();
            }
            _ => {
                sqlx::query("DELETE FROM service_role")
                    .execute(w.db.pool())
                    .await
                    .unwrap();
            }
        }
        w.write().await;
        assert_eq!(w.writes(), 0, "{what}");
        assert!(!w.db.has_due_playlists(now).await.unwrap(), "{what}");
        assert_eq!(w.targets().await, 1, "{what}");
    }
}

#[tokio::test]
async fn an_account_that_is_no_longer_the_members_is_left_alone() {
    // Unlinked, and then given to somebody else; with mixes on and off.
    for taken in [false, true] {
        for off in [false, true] {
            let w = written().await;
            w.decide(w.mia, DecisionChange::NoAccount).await;
            if taken {
                w.link(w.noah, "id-mia").await;
            }
            if off {
                w.off().await;
            }
            let before = w.writes();
            w.write_later().await;
            assert_eq!(w.writes(), before);
            assert_eq!(w.there(), mix("abc"));
            assert_eq!(w.targets().await, i64::from(!off));
        }
    }
}

#[tokio::test]
async fn the_playlist_of_a_deleted_member_is_removed() {
    let w = written().await;
    sqlx::query("DELETE FROM member WHERE id = ?")
        .bind(w.mia)
        .execute(w.db.pool())
        .await
        .unwrap();
    w.write_later().await;
    assert_eq!(w.there(), []);
    assert_eq!(w.targets().await, 0);

    // Unless somebody else has the account by then.
    let w = written().await;
    sqlx::query("DELETE FROM member WHERE id = ?")
        .bind(w.mia)
        .execute(w.db.pool())
        .await
        .unwrap();
    w.link(w.noah, "id-mia").await;
    w.write_later().await;
    assert_eq!(w.there(), mix("abc"));
    assert_eq!(w.targets().await, 0);
}

#[tokio::test]
async fn two_runs_at_once_make_one_playlist() {
    let w = built().await;
    let (one, two) = tokio::join!(w.write(), w.write());
    let made = [one, two].map(|r| r.counter("playlists_created").unwrap_or(0));
    assert_eq!(made.iter().sum::<u64>(), 1);
    assert_eq!(w.there(), mix("abc"));
}

#[tokio::test]
async fn one_playlist_in_trouble_does_not_stop_the_others() {
    let w = built().await;
    // Another mix whose tracks the account cannot see.
    w.fake.state().elsewhere = vec!["f".into()];
    let pick = json!([{ "track": w.row("f").await, "reason": null }]);
    let built = Built::Edition(NewEdition {
        seed: 1,
        engine_version: 1,
        about: r#"{"your_day":{"weekday":"Fri","part":"evening","plays":7}}"#,
        tracks: &pick.to_string(),
        keep_earlier: false,
    });
    let at = Utc::now() - TimeDelta::minutes(1);
    w.db.store_mix(w.mia, "your_day", &w.account(), built, at)
        .await
        .unwrap();
    let report = w.write().await;
    assert_eq!(report.failed(), 1);
    assert_eq!(report.counter("playlists_created"), Some(1));
    assert_eq!(w.there(), mix("abc"));
}

#[tokio::test]
async fn a_pause_during_a_run_holds_the_rest_of_it() {
    let w = built().await;
    let pick = json!([{ "track": w.row("f").await, "reason": null }]);
    let built = Built::Edition(NewEdition {
        seed: 1,
        engine_version: 1,
        about: r#"{"your_day":{"weekday":"Fri","part":"evening","plays":7}}"#,
        tracks: &pick.to_string(),
        keep_earlier: false,
    });
    w.db.store_mix(w.mia, "your_day", &w.account(), built, Utc::now())
        .await
        .unwrap();
    // An admin pauses as soon as the first playlist is there.
    sqlx::query(
        "CREATE TRIGGER pause AFTER UPDATE OF written_edition_id ON mix_target
             WHEN NEW.written_edition_id IS NOT NULL
         BEGIN UPDATE service_instance SET writes_paused_at = '2026-12-01T00:00:00.000Z'; END",
    )
    .execute(w.db.pool())
    .await
    .unwrap();
    let report = w.write().await;
    assert_eq!(report.counter("playlists_created"), Some(1));
    assert_eq!(report.counter("playlists_waiting"), Some(1));
    assert_eq!(w.there(), mix("abc"));
    assert_eq!(w.db.playlists_to_write(w.service).await.unwrap(), Some(1));

    // Its cover waits as well, and comes as soon as the pause is over.
    assert_eq!(w.uploads(), 0);
    assert!(w.view().await.in_app);
    sqlx::query("DROP TRIGGER pause")
        .execute(w.db.pool())
        .await
        .unwrap();
    w.db.set_writes_paused(w.service, None, Utc::now())
        .await
        .unwrap();
    let report = w.write().await;
    assert_eq!(report.counter("covers_set"), Some(2), "{report:?}");
}

/// Only its cover is missing: that is no playlist to write, and the cover
/// goes out when the pause ends, not at the next daily check.
#[tokio::test]
async fn a_missing_cover_waits_for_the_end_of_a_pause() {
    let w = built().await;
    w.fail("POST", "/image", false);
    w.write().await;
    let pause = |by| w.db.set_writes_paused(w.service, by, Utc::now());
    pause(Some("root")).await.unwrap();
    w.write_much_later().await;
    assert_eq!(w.uploads(), 1);
    assert_eq!(w.db.playlists_to_write(w.service).await.unwrap(), Some(0));
    pause(None).await.unwrap();
    assert_eq!(w.write().await.counter("covers_set"), Some(1));
}

#[tokio::test]
async fn reports_name_no_title_track_or_member() {
    let w = written().await;
    w.fake.state().playlists[0].name = "Mine".into();
    w.build(&["d", "e"]).await;
    let report = serde_json::to_string(&w.write().await).unwrap();
    for secret in ["On repeat", "Mine", "mia", "Artist", "on_repeat"] {
        assert!(!report.contains(secret), "{report}");
    }
}

#[tokio::test]
async fn a_playlist_gets_its_cover_and_another_one_only_when_the_picture_changes() {
    let w = built().await;
    let report = w.write().await;
    assert_eq!(report.counter("covers_set"), Some(1), "{report:?}");
    let first = w.cover();
    let png = first.windows(4).any(|bytes| bytes == b"\x89PNG");
    assert!(png, "no PNG was uploaded");

    let report = w.write_later().await;
    assert_eq!(report.counter("covers_set"), None);
    // New tracks under the same picture.
    w.build(&["d", "e"]).await;
    w.write().await;
    assert_eq!((w.uploads(), w.there()), (1, mix("de")));

    w.build_shade(&["a", "b"], 2).await;
    assert_eq!(w.write().await.counter("covers_set"), Some(1));
    assert_eq!(w.uploads(), 2);
    assert_ne!(w.cover(), first);
}

#[tokio::test]
async fn a_new_language_changes_the_cover_if_it_changes_the_word() {
    let w = built().await;
    let day = r#"{"your_day":{"weekday":"Fri","part":"evening","plays":7}}"#;
    w.build_about(day, &["a", "b"], 0).await;
    w.write().await;
    let english = w.cover();
    let german = w.db.set_ui_language(SubjectKind::Member, w.mia, "de").await;
    assert!(german.unwrap());
    w.write().await;
    assert_eq!(w.uploads(), 2);
    assert_ne!(w.cover(), english);

    // "LOOP" is the same in both.
    let w = written().await;
    w.db.set_ui_language(SubjectKind::Member, w.mia, "de")
        .await
        .unwrap();
    assert_eq!(w.write().await.counter("playlists_updated"), Some(1));
    assert_eq!(w.uploads(), 1);
}

/// As an earlier build left it, or a run that was stopped after the tracks.
#[tokio::test]
async fn a_playlist_without_a_noted_cover_gets_one() {
    let w = written().await;
    w.fake.state().playlist("made-1").cover.clear();
    sqlx::query("UPDATE mix_target SET cover = NULL")
        .execute(w.db.pool())
        .await
        .unwrap();
    let report = w.write_later().await;
    assert_eq!(report.counter("playlists_unchanged"), Some(1));
    assert_eq!(report.counter("covers_set"), Some(1));
    assert_ne!(w.cover(), [0_u8; 0]);
}

/// The server gave it a new ID, or an older release made it anew: what was
/// noted is about another playlist.
#[tokio::test]
async fn the_cover_is_noted_for_one_playlist_only() {
    let w = written().await;
    w.fake.state().playlists[0].id = "renumbered".into();
    assert_eq!(w.write_later().await.counter("covers_set"), Some(1));
    assert_eq!(w.write_later().await.counter("covers_set"), None);
}

#[tokio::test]
async fn a_cover_that_fails_is_not_the_playlists_trouble_and_is_tried_again() {
    for (status, applied) in [(502, false), (502, true), (400, false)] {
        let w = built().await;
        w.fake.state().faults.push(Fault {
            method: "POST",
            path: "/image",
            applied,
            status,
        });
        let report = w.write().await;
        assert_eq!(report.failed(), 0, "{report:?}");
        assert_eq!(report.counter("playlists_created"), Some(1));
        assert_eq!(report.counter("covers_failed"), Some(1));
        let view = w.view().await;
        assert!(view.in_app && view.trouble.is_none());

        // Not before its time, whatever else is due.
        w.build(&["d", "e"]).await;
        w.write_later().await;
        assert_eq!((w.uploads(), w.there()), (1, mix("de")));

        let report = w.write_much_later().await;
        assert_eq!(report.counter("covers_set"), Some(1));
        assert_ne!(w.cover(), [0_u8; 0]);
        assert_eq!(w.there(), mix("de"));
        assert_eq!(w.cover_in().await, None);
    }
}

/// The second picture arrived, its answer did not, and the next mix has the
/// first one again.
#[tokio::test]
async fn a_cover_is_not_taken_for_set_after_a_lost_answer() {
    let w = written().await;
    let first = w.cover();
    w.build_shade(&["d", "e"], 2).await;
    w.fail("POST", "/image", true);
    w.write().await;
    assert_ne!(w.cover(), first);
    w.build(&["a", "b"]).await;
    w.write_much_later().await;
    assert_eq!(w.cover(), first);
}

#[tokio::test]
async fn a_cover_that_keeps_failing_is_tried_less_and_less_often() {
    let w = built().await;
    for minutes in [30, 60, 120, 240, 480, 960, 1440, 1440] {
        w.fail("POST", "/image", false);
        w.write_much_later().await;
        assert_eq!(w.cover_in().await, Some(minutes));
    }
    assert_eq!(w.uploads(), 8);
    assert_eq!(w.there(), mix("abc"));
    w.write_much_later().await;
    // From the beginning the next time.
    w.build_shade(&["a"], 2).await;
    w.fail("POST", "/image", false);
    w.write().await;
    assert_eq!(w.cover_in().await, Some(30));
}

/// One more playlist, due after the first.
async fn with_a_second() -> World {
    let w = built().await;
    let pick = json!([{ "track": w.row("f").await, "reason": null }]);
    let built = Built::Edition(NewEdition {
        seed: 1,
        engine_version: 1,
        about: r#"{"your_day":{"weekday":"Fri","part":"evening","plays":7}}"#,
        tracks: &pick.to_string(),
        keep_earlier: false,
    });
    w.db.store_mix(w.mia, "your_day", &w.account(), built, Utc::now())
        .await
        .unwrap();
    w
}

/// A server that cannot store images still gets every playlist, and one
/// playlist whose cover keeps failing does not keep the others waiting.
#[tokio::test]
async fn trouble_with_covers_holds_up_neither_playlists_nor_other_covers() {
    let w = with_a_second().await;
    w.fail("POST", "/made-1/image", false);
    let report = w.write().await;
    assert_eq!(report.counter("playlists_created"), Some(2));
    assert_eq!(report.counter("covers_failed"), Some(1));
    assert_eq!((report.failed(), w.uploads()), (0, 1));

    w.fail("POST", "/made-1/image", false);
    w.write_much_later().await;
    let failures: Vec<(u32,)> = sqlx::query_as("SELECT cover_failures FROM mix_target ORDER BY id")
        .fetch_all(w.db.pool())
        .await
        .unwrap();
    assert_eq!(failures, [(2,), (0,)]);
    // So the second is due first.
    sqlx::query("UPDATE mix_target SET cover_after = NULL WHERE cover_failures = 0")
        .execute(w.db.pool())
        .await
        .unwrap();
    assert_eq!(w.write_later().await.counter("covers_set"), Some(1));
    assert_ne!(w.fake.state().playlist("made-2").cover, [0_u8; 0]);
}

/// The server wants a pause, or takes the login no more: whatever the cover
/// was told, its playlist is done, and the next request finds out.
#[tokio::test]
async fn a_server_that_refuses_a_cover_is_left_alone_after_it() {
    for status in [429, 401] {
        let w = with_a_second().await;
        for _ in 0..2 {
            w.fake.state().faults.push(Fault {
                method: "POST",
                path: "/image",
                applied: false,
                status,
            });
        }
        let report = w.write().await;
        assert_eq!(report.counter("playlists_created"), Some(1), "{status}");
        assert_eq!(report.counter("covers_failed"), Some(1), "{status}");
        assert_eq!(report.failed(), 1, "{status} {report:?}");
        assert_eq!(w.there().len(), 1, "{status}");
        assert!(w.view().await.trouble.is_none(), "{status}");
        assert!(!w.db.has_due_playlists(Utc::now()).await.unwrap());
    }
}

#[tokio::test]
async fn a_server_too_old_for_covers_is_asked_again_once_it_may_be_newer() {
    let w = built().await;
    w.fake.state().version = "0.58.5".into();
    let report = w.write().await;
    assert_eq!(report.counter("playlists_created"), Some(1));
    for counter in ["covers_set", "covers_failed"] {
        assert_eq!(report.counter(counter), None);
    }
    assert_eq!(w.cover_in().await, Some(7 * 24 * 60));
    w.fake.state().version = "0.65.0".into();
    w.build(&["d", "e"]).await;
    w.write_later().await;
    assert_eq!(w.uploads(), 0);
    w.write_much_later().await;
    assert_eq!((w.uploads(), w.there()), (1, mix("de")));
}

/// Another picture is due each time, and none is sent.
#[tokio::test]
async fn no_cover_goes_where_starr_does_not_write() {
    for what in ["edited", "deleted", "released", "paused", "unclear", "off"] {
        let w = written().await;
        w.build_shade(&["a", "b", "c"], 2).await;
        match what {
            "edited" => w.fake.state().playlist("made-1").name = "Mine".into(),
            "deleted" => w.fake.state().playlists.clear(),
            "released" => w.decide(w.mia, DecisionChange::NoAccount).await,
            "paused" => {
                let by = Some("root");
                w.db.set_writes_paused(w.service, by, Utc::now())
                    .await
                    .unwrap();
            }
            "unclear" => {
                w.fake.state().playlist("made-1").tracks.remove(1);
            }
            _ => w.off().await,
        }
        w.write().await;
        w.write_later().await;
        assert_eq!(w.uploads(), 1, "{what}");
    }
}

#[test]
fn whose_tracks_they_are() {
    let known: HashMap<i64, PlaylistTrack> = (1..=9)
        .map(|id| {
            let track = PlaylistTrack {
                id,
                remote_id: id.to_string(),
                present: id != 3,
            };
            (id, track)
        })
        .collect();
    let written = [1, 2, 3, 4];
    let pending = [5, 6, 1, 7];
    for (there, with_pending, verdict) in [
        (vec![1, 2, 3, 4], false, Verdict::Ours),
        // 3 is gone from the server.
        (vec![1, 2, 4], false, Verdict::Ours),
        (vec![1, 3, 4], false, Verdict::Unsure),
        (vec![], false, Verdict::Unsure),
        (vec![2, 1, 3, 4], false, Verdict::Theirs),
        (vec![1, 2, 3, 4, 5], false, Verdict::Theirs),
        // Unknown: a new one, or an old one under another ID.
        (vec![1, 2, 0, 4], false, Verdict::Unsure),
        (vec![1, 2, 3, 4, 5, 6, 1, 7], true, Verdict::Ours),
        (vec![1, 2, 4, 5, 1], true, Verdict::Ours),
        (vec![5, 6, 1, 7], true, Verdict::Ours),
        (vec![6, 7], true, Verdict::Ours),
        (vec![5, 6, 1, 7, 1, 2, 3, 4], true, Verdict::Theirs),
        (vec![1, 2, 3, 4, 9], true, Verdict::Theirs),
    ] {
        let there: Vec<Option<i64>> = there.iter().map(|id| (*id != 0).then_some(*id)).collect();
        let pending: &[i64] = if with_pending { &pending } else { &[] };
        assert_eq!(
            whose(&there, &written, pending, &known),
            verdict,
            "{there:?}"
        );
    }
}

/// The last plays are gone, and with them every reason to list tracks but
/// this one.
#[tokio::test]
async fn an_unclear_playlist_is_decided_after_the_history_is_deleted() {
    for role_gone in [false, true] {
        let w = written().await;
        w.fake.state().playlist("made-1").tracks.remove(1);
        w.build(&["d", "e"]).await;
        w.write().await;
        w.db.delete_mixes(w.mia, Utc::now()).await.unwrap();
        if role_gone {
            sqlx::query("DELETE FROM service_role")
                .execute(w.db.pool())
                .await
                .unwrap();
        }
        let listed = w.jobs.has_work(JobKind::TracksSync, &w.db).await.unwrap();
        assert!(listed, "role gone: {role_gone}");
        let listing = w.run(JobKind::TracksSync).await;
        assert_eq!(listing.counter("tracks"), Some(6), "{listing:?}");
        let report = w.write_later().await;
        assert_eq!(report.counter("playlists_let_go"), Some(1), "{report:?}");
        assert_eq!(w.there(), mix("ac"));
        assert_eq!(w.targets().await, 0);
        assert!(!w.jobs.has_work(JobKind::TracksSync, &w.db).await.unwrap());
    }
}

/// The server's admin deleted the account: the member did nothing.
#[tokio::test]
async fn playlists_gone_with_the_account_were_not_deleted_by_the_member() {
    let w = written().await;
    w.fake.state().playlists.clear();
    sqlx::query("UPDATE remote_account SET missing_runs = 1 WHERE remote_id = 'id-mia'")
        .execute(w.db.pool())
        .await
        .unwrap();
    let report = w.write_later().await;
    assert_eq!(report.counter("playlists_deleted_by_member"), None);
    assert_eq!(w.view().await.state, TargetState::Kept);
}

impl World {
    async fn scan(&self) {
        let report = self.run(JobKind::AccountsScan).await;
        assert_eq!(report.failed(), 0, "{report:?}");
    }

    /// Whether an `accounts.scan` is queued.
    async fn scan_asked_for(&self) -> bool {
        let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM job WHERE kind = 'accounts.scan'")
            .fetch_one(self.db.pool())
            .await
            .unwrap();
        n > 0
    }

    /// The playlists on the server, as owner, name and tracks.
    fn all(&self) -> Vec<(String, String, String)> {
        let state = self.fake.state();
        let playlists = state.playlists.iter();
        playlists
            .map(|p| (p.owner_id.clone(), p.name.clone(), p.tracks.concat()))
            .collect()
    }

    async fn state(&self) -> (TargetState, bool) {
        let view = self.view().await;
        (view.state, view.in_app)
    }
}

fn in_account(owner: &str, tracks: &str) -> Vec<(String, String, String)> {
    vec![(owner.to_owned(), "On repeat".to_owned(), tracks.to_owned())]
}

/// An update of the server gave the accounts and playlists new IDs (as
/// Navidrome 0.64.0 did), and `playlists.write` ran before or after the next
/// `accounts.scan`. Nothing is decided for the member: the mix waits until an
/// admin links the account under its new ID, and then goes on with its
/// playlist. Afterwards a deletion by the member counts again.
#[tokio::test]
async fn new_ids_after_an_update_are_no_decision_of_the_member() {
    for scan_first in [false, true] {
        for new_playlist_ids in [true, false] {
            let what = format!("scan first: {scan_first}, new playlist IDs: {new_playlist_ids}");
            let w = written().await;
            let uploads = w.uploads();
            w.fake.state().give_new_ids(new_playlist_ids);
            w.build(&["d", "e"]).await;
            if scan_first {
                w.scan().await;
            }
            let before = w.writes();
            let report = w.write_later().await;
            assert_eq!(
                report.counter("playlists_deleted_by_member"),
                None,
                "{what}"
            );
            assert_eq!(report.counter("playlists_let_go"), None, "{what}");
            assert_eq!(w.state().await, (TargetState::Kept, true), "{what}");
            assert_eq!(w.writes(), before, "{what}");
            if !scan_first {
                assert!(w.scan_asked_for().await, "{what}");
                w.scan().await;
            }
            // The old ID is gone for good, and still nothing is decided.
            w.scan().await;
            w.write_later().await;
            assert_eq!(w.state().await, (TargetState::Kept, true), "{what}");
            assert_eq!(w.all(), in_account("id-mia-new", "abc"), "{what}");

            // The admin links the account under its new ID: the same
            // playlist gets the new mix, no second one is made.
            w.link(w.mia, "id-mia-new").await;
            let report = w.write_later().await;
            assert_eq!(
                report.counter("playlists_updated"),
                Some(1),
                "{what}: {report:?}"
            );
            assert_eq!(w.all(), in_account("id-mia-new", "de"), "{what}");
            assert_eq!(w.state().await, (TargetState::Kept, true), "{what}");
            // The cover again, as the playlist has another ID.
            let sent = usize::from(new_playlist_ids);
            assert_eq!(w.uploads(), uploads + sent, "{what}");
            assert_eq!(w.targets().await, 1, "{what}");

            // Now the member deletes it, and that counts.
            w.fake.state().playlists.clear();
            w.write_later().await;
            w.scan().await;
            let report = w.write_later().await;
            assert_eq!(
                report.counter("playlists_deleted_by_member"),
                Some(1),
                "{what}"
            );
            assert_eq!(w.view().await.state, TargetState::Deleted, "{what}");
        }
    }
}

/// After the update somebody else got the member's old name: nothing is
/// written there, whatever the order.
#[tokio::test]
async fn a_stranger_with_the_old_name_gets_nothing() {
    for scan_first in [false, true] {
        let w = written().await;
        {
            let mut state = w.fake.state();
            state.give_new_ids(true);
            state.names.retain(|(id, _)| id != "id-mia-new");
            state.names.push(("id-mia-new".into(), "mia-old".into()));
            state.accounts.push("id-stranger".into());
            state.names.push(("id-stranger".into(), "id-mia".into()));
        }
        w.build(&["d", "e"]).await;
        if scan_first {
            w.scan().await;
        }
        let before = w.writes();
        for _ in 0..3 {
            w.write_later().await;
            w.scan().await;
        }
        assert_eq!(w.writes(), before, "scan first: {scan_first}");
        assert_eq!(w.all(), in_account("id-mia-new", "abc"));
        assert_eq!(w.state().await, (TargetState::Kept, true));
    }
}

/// Mixes turned off or their history deleted while the account is not
/// listed: the playlist is not forgotten, and goes once the admin linked the
/// account under its new ID.
#[tokio::test]
async fn turned_off_while_the_account_is_unlisted_the_playlist_still_goes() {
    for delete in [false, true] {
        for scan_first in [false, true] {
            let what = format!("deleted: {delete}, scan first: {scan_first}");
            let w = written().await;
            w.fake.state().give_new_ids(true);
            if scan_first {
                w.scan().await;
            }
            if delete {
                w.db.delete_mixes(w.mia, Utc::now()).await.unwrap();
            } else {
                w.off().await;
            }
            let before = w.writes();
            w.write_later().await;
            w.scan().await;
            w.write_later().await;
            assert_eq!(w.writes(), before, "{what}");
            assert_eq!(w.targets().await, 1, "{what}");
            assert_eq!(w.all(), in_account("id-mia-new", "abc"), "{what}");

            w.link(w.mia, "id-mia-new").await;
            let report = w.write_later().await;
            assert_eq!(
                report.counter("playlists_removed"),
                Some(1),
                "{what}: {report:?}"
            );
            assert_eq!(w.all(), [], "{what}");
            assert_eq!(w.targets().await, 0, "{what}");
        }
    }
}

/// An admin links another account that has none of the playlists: the
/// mixes are made there, and none is taken for deleted.
#[tokio::test]
async fn linked_to_another_account_after_one_vanished_the_mixes_go_on() {
    let w = written().await;
    {
        let mut state = w.fake.state();
        state.accounts.retain(|id| id != "id-mia");
        state.playlists.clear();
        state.accounts.push("id-mia-2".into());
    }
    w.scan().await;
    w.scan().await;
    w.link(w.mia, "id-mia-2").await;
    w.write_later().await;
    assert_eq!(w.all(), in_account("id-mia-2", "abc"));
    assert_eq!(w.state().await, (TargetState::Kept, true));
    assert_eq!(w.targets().await, 1);
}

/// The update gave the tracks new IDs as well, and Starr has not listed them
/// yet when the admin links the account anew. The member deletes the
/// playlist meanwhile: that counts, and no second one is made.
#[tokio::test]
async fn a_deletion_while_the_tracks_are_unclear_counts_after_a_relink() {
    let w = written().await;
    {
        let mut state = w.fake.state();
        state.give_new_ids(true);
        state.songs = ["A", "B", "C", "D", "E", "F"].map(str::to_owned).into();
        state.playlists[0].tracks = ["A", "B", "C"].map(str::to_owned).into();
    }
    w.scan().await;
    w.link(w.mia, "id-mia-new").await;
    let report = w.write_later().await;
    assert_eq!(report.counter("playlists_waiting"), Some(1), "{report:?}");
    w.fake.state().playlists.clear();
    let before = w.writes();
    w.write_later().await;
    w.scan().await;
    let report = w.write_later().await;
    assert_eq!(
        report.counter("playlists_deleted_by_member"),
        Some(1),
        "{report:?}"
    );
    assert_eq!(w.writes(), before);
    assert_eq!(w.view().await.state, TargetState::Deleted);
}

/// A listing of the accounts that is not complete decides nothing: the
/// playlist waits its time and is not made due again and again.
#[tokio::test]
async fn an_incomplete_listing_of_the_accounts_decides_nothing() {
    let w = written().await;
    w.fake.state().playlists.clear();
    w.build(&["d", "e"]).await;
    w.write().await;
    w.fake.state().accounts_incomplete = true;
    w.scan().await;
    assert!(!w.db.has_due_playlists(Utc::now()).await.unwrap());
    assert_eq!(w.view().await.state, TargetState::Kept);
    w.fake.state().accounts_incomplete = false;
    w.scan().await;
    let report = w.write().await;
    assert_eq!(
        report.counter("playlists_deleted_by_member"),
        Some(1),
        "{report:?}"
    );
}

/// After a new link the member has a playlist of the same name, and the
/// tracks of both are unclear: neither is taken for Starr's until the tracks
/// are listed, and then Starr's goes on and the member's stays theirs.
#[tokio::test]
async fn a_namesake_of_the_members_is_not_taken_for_starrs_after_a_relink() {
    let w = written().await;
    {
        let mut state = w.fake.state();
        state.give_new_ids(true);
        state.songs = ["A", "B", "C", "D", "E", "F"].map(str::to_owned).into();
        state.playlists[0].tracks = ["A", "B", "C"].map(str::to_owned).into();
        let mine = FakePlaylist {
            id: "mine".into(),
            owner_id: "id-mia-new".into(),
            name: "On repeat".into(),
            tracks: ["F", "E"].map(str::to_owned).into(),
            ..FakePlaylist::default()
        };
        state.playlists.insert(0, mine);
    }
    w.build(&["d", "e"]).await;
    w.scan().await;
    w.link(w.mia, "id-mia-new").await;
    w.write_later().await;
    let (id,): (Option<String>,) = sqlx::query_as("SELECT playlist_id FROM mix_target")
        .fetch_one(w.db.pool())
        .await
        .unwrap();
    assert_eq!(id, None);
    for (old, new) in [
        ("a", "A"),
        ("b", "B"),
        ("c", "C"),
        ("d", "D"),
        ("e", "E"),
        ("f", "F"),
    ] {
        let track = track(new, song("Artist", old));
        let write = TrackWrite {
            id: Some(w.row(old).await),
            track: &track,
        };
        w.db.store_tracks(w.service, &[write]).await.unwrap();
    }
    let later = Utc::now() + TimeDelta::seconds(1);
    w.db.finish_track_listing(w.service, later, true)
        .await
        .unwrap();
    let report = w.write_later().await;
    assert_eq!(report.counter("playlists_updated"), Some(1), "{report:?}");
    assert_eq!(w.view().await.state, TargetState::Kept);
    let mut state = w.fake.state();
    assert_eq!(state.playlist("mine").tracks, ["F", "E"]);
    assert_eq!(state.playlist("made-1-new").tracks, ["D", "E"]);
}
