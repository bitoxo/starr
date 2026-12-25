//! Editions a member keeps, against the same fake Navidrome as the playlists
//! of the mixes: one playlist each, whatever is interrupted, and none that
//! Starr ever touches again.

use starr_db::kept_mixes::{KeptState, NewKept};
use starr_db::mixes::StoredEdition;

use super::*;

/// The edition of [`built`], kept.
const KEPT: &str = "On repeat (kept)";

impl World {
    /// Keep the current edition; whether that is news.
    async fn keep(&self) -> bool {
        self.keep_as(KEPT).await
    }

    async fn keep_as(&self, name: &str) -> bool {
        let edition = self.view().await.edition.unwrap();
        self.keep_edition(&edition, name).await
    }

    async fn keep_edition(&self, edition: &StoredEdition, name: &str) -> bool {
        let tracks = crate::mixes::track_ids(edition).unwrap();
        let new = NewKept {
            family: "on_repeat",
            account: &self.account(),
            built_at: edition.built_at,
            name,
            language: "en",
            seed: edition.seed,
            about: &edition.about,
            tracks: &tracks,
        };
        self.db.keep_mix(self.mia, new, Utc::now()).await.unwrap()
    }

    /// The kept playlists there, as their tracks.
    fn copies(&self) -> Vec<String> {
        let mut there = self.there();
        there.retain(|(name, _)| name == KEPT);
        there.into_iter().map(|(_, tracks)| tracks).collect()
    }

    fn copy(&self) -> FakePlaylist {
        let state = self.fake.state();
        let mut copies = state.playlists.iter().filter(|p| p.name == KEPT);
        let copy = copies.next().unwrap().clone();
        assert!(copies.next().is_none(), "there are two");
        copy
    }

    /// Everything put off is due, and an interrupted run holds nothing.
    async fn go_on(&self) -> Report {
        sqlx::query(
            "UPDATE kept_mix SET busy_until = NULL, check_after =
                 iif(check_after IS NULL, NULL, '2026-01-01T00:00:00.000Z')",
        )
        .execute(self.db.pool())
        .await
        .unwrap();
        self.write_later().await
    }

    async fn stands(&self) -> Vec<(KeptState, Option<String>)> {
        let kept = self.db.kept_mixes(self.mia).await.unwrap();
        kept.into_iter().map(|k| (k.state, k.trouble)).collect()
    }

    /// Writes since `before` that name the playlist.
    fn writes_to(&self, id: &str, before: usize) -> Vec<String> {
        let state = self.fake.state();
        let writes = state.writes[before..].iter();
        writes.filter(|w| w.contains(id)).cloned().collect()
    }
}

#[tokio::test]
async fn a_kept_edition_is_a_second_private_playlist_with_the_same_tracks_and_cover() {
    let w = written().await;
    assert!(w.keep().await);
    assert_eq!(w.stands().await, [(KeptState::Waiting, None)]);
    assert_eq!(w.db.playlists_to_write(w.service).await.unwrap(), Some(1));
    assert!(w.db.has_due_playlists(Utc::now()).await.unwrap());
    let report = w.write().await;
    assert_eq!(report.counter("playlists_created"), Some(1), "{report:?}");
    assert_eq!(report.counter("covers_set"), Some(1));

    let copy = w.copy();
    assert_eq!(copy.tracks.concat(), "abc");
    assert!(!copy.public && !copy.comment.contains("renewed"));
    assert_eq!(copy.cover, w.cover());
    assert_eq!(w.stands().await, [(KeptState::Kept, None)]);
    assert_eq!(w.db.playlists_to_write(w.service).await.unwrap(), Some(0));
    // It is no mix.
    assert_eq!(w.db.mix_views(w.mia).await.unwrap().len(), 1);
    assert_eq!(w.targets().await, 1);
}

#[tokio::test]
async fn it_is_the_edition_seen_also_if_the_mix_is_renewed_before_it_is_written() {
    let w = written().await;
    w.keep().await;
    w.build(&["d", "e"]).await;
    w.write().await;
    assert_eq!(w.copies(), ["abc"]);
    assert!(w.there().contains(&("On repeat".into(), "de".into())));
    // Another edition is another playlist.
    assert!(w.keep_as("On repeat (another)").await);
    w.write().await;
    assert_eq!(w.there().len(), 3);
}

#[tokio::test]
async fn asked_twice_or_written_by_two_runs_there_is_one() {
    let w = written().await;
    let (one, two) = tokio::join!(w.keep(), w.keep());
    assert_ne!(one, two);
    tokio::join!(w.write(), w.write());
    assert_eq!(w.copies(), ["abc"]);
    assert!(!w.keep().await);
    w.go_on().await;
    assert_eq!(w.copies(), ["abc"]);
}

/// Every request of making it fails once, with and without effect.
#[tokio::test]
async fn whatever_request_fails_there_is_one_in_the_end() {
    for (method, path) in [
        ("GET", "/api/playlist"),
        ("POST", "/api/playlist"),
        ("POST", "/tracks"),
        ("PUT", "/made-2"),
        ("GET", "/tracks"),
        ("GET", "/api/song"),
        ("POST", "/image"),
    ] {
        for applied in [false, true] {
            let what = format!("{method} {path} {applied}");
            let w = written().await;
            w.keep().await;
            w.fail(method, path, applied);
            w.write().await;
            assert!(w.fake.state().faults.is_empty(), "{what}");
            w.go_on().await;
            w.go_on().await;
            let copy = w.copy();
            assert_eq!(copy.tracks.concat(), "abc", "{what}");
            assert_eq!(copy.cover, w.cover(), "{what}");
            assert_eq!(w.stands().await, [(KeptState::Kept, None)], "{what}");
            assert_eq!(w.there().len(), 2, "{what}");
        }
    }
}

/// Starr stopped after the server made it and before noting that.
#[tokio::test]
async fn after_a_crash_the_playlist_is_found_and_not_made_again() {
    for edited in [false, true] {
        let w = written().await;
        // One of that name was there before, with the same tracks.
        let mut own = w.fake.state().playlists[0].clone();
        own.id = "own".into();
        own.name = KEPT.into();
        w.fake.state().playlists.push(own.clone());
        w.keep().await;
        w.write().await;
        assert_eq!(w.copies(), ["abc", "abc"]);
        sqlx::query(
            "UPDATE kept_mix SET state = 'waiting', playlist_id = NULL,
                 tracks = (SELECT json_group_array(id) FROM track WHERE remote_id IN ('a','b','c')),
                 check_after = '2026-01-01T00:00:00.000Z'",
        )
        .execute(w.db.pool())
        .await
        .unwrap();
        if edited {
            w.fake.state().playlist("made-2").tracks.reverse();
        }
        let covers = w.uploads();
        w.go_on().await;
        assert_eq!(w.stands().await, [(KeptState::Kept, None)]);
        assert_eq!(w.copies(), ["abc", if edited { "cba" } else { "abc" }]);
        // The member may have given it another cover since.
        assert_eq!(w.uploads(), covers);
        assert_eq!(w.fake.state().playlist("own"), &own);
        let (id,): (String,) = sqlx::query_as("SELECT playlist_id FROM kept_mix")
            .fetch_one(w.db.pool())
            .await
            .unwrap();
        assert_eq!(id, "made-2");
    }
}

/// Starr is killed right after any of its writes reached the server.
#[tokio::test]
async fn killed_after_any_write_it_still_makes_exactly_one() {
    let mut killed = 0;
    for step in 1.. {
        let w = written().await;
        w.keep().await;
        let last = w.fake.state().writes.len() + step;
        let reached = async {
            while w.fake.state().writes.len() < last {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
        };
        tokio::select! {
            biased;
            () = reached => killed += 1,
            _ = w.write() => break,
        }
        w.go_on().await;
        assert_eq!(w.copy().tracks.concat(), "abc", "after write {step}");
        assert_eq!(w.stands().await, [(KeptState::Kept, None)]);
        // The mix, the kept one, and nothing half made.
        assert_eq!(w.fake.state().playlists.len(), 2, "after write {step}");
    }
    assert!(killed >= 3, "{killed}");
}

/// Two editions of one day have the same name.
#[tokio::test]
async fn one_kept_playlist_is_not_taken_for_another() {
    // The first request of the first one was lost before or after it took
    // effect; the second one is made before Starr gets back to it.
    for applied in [false, true] {
        let w = written().await;
        let first = w.view().await.edition.unwrap();
        w.build(&["d", "e"]).await;
        w.write().await;
        assert!(w.keep_edition(&first, KEPT).await);
        w.fail("PUT", "/made-2", applied);
        w.fail("GET", "/tracks", false);
        w.write().await;
        assert!(w.keep().await);
        let due = |sql: &'static str| sqlx::query(sql).execute(w.db.pool());
        due("UPDATE kept_mix SET check_after = '2099-01-01T00:00:00.000Z' WHERE id = 1")
            .await
            .unwrap();
        w.write().await;
        assert!(w.copies().contains(&"de".to_owned()));
        w.go_on().await;
        let mut copies = w.copies();
        copies.sort();
        assert_eq!(copies, ["abc", "de"], "{applied}");
        assert_eq!(w.stands().await, vec![(KeptState::Kept, None); 2]);
    }
}

#[tokio::test]
async fn nothing_starr_does_later_touches_it() {
    for what in [
        "mixes off",
        "kind off",
        "history",
        "unlinked",
        "relinked",
        "deleted",
        "tombstoned",
        "language",
        "emptied",
    ] {
        let w = written().await;
        w.keep().await;
        w.write().await;
        let copy = w.copy();
        let before = w.writes();
        let now = Utc::now();
        match what {
            "mixes off" => w.off().await,
            "kind off" => {
                let off = w.db.set_mix_family(w.mia, &["on_repeat"], false, now);
                assert!(off.await.unwrap());
            }
            "history" => {
                assert!(w.db.delete_mixes(w.mia, now).await.unwrap());
                assert_eq!(w.stands().await, []);
            }
            "unlinked" => w.decide(w.mia, DecisionChange::NoAccount).await,
            "relinked" => {
                w.decide(w.mia, DecisionChange::NoAccount).await;
                w.link(w.noah, "id-mia").await;
            }
            "deleted" => {
                sqlx::query("DELETE FROM member WHERE id = ?")
                    .bind(w.mia)
                    .execute(w.db.pool())
                    .await
                    .unwrap();
            }
            "tombstoned" => {
                sqlx::query(
                    "INSERT INTO member_deletion (member_id, requested_at, requested_by, grace_until,
                         tombstoned_at)
                     VALUES (?1, ?2, 'root', ?2, ?2)",
                )
                .bind(w.mia)
                .bind("2026-01-01T00:00:00.000Z")
                .execute(w.db.pool())
                .await
                .unwrap();
                w.db.delete_tombstoned_plays().await.unwrap();
                assert_eq!(w.stands().await, []);
            }
            "language" => {
                let german = w.db.set_ui_language(SubjectKind::Member, w.mia, "de");
                assert!(german.await.unwrap());
            }
            _ => {
                let shortage = r#"{"tracks":{"found":0,"needed":20}}"#;
                let account = w.account();
                let stored = w.db.store_mix(
                    w.mia,
                    "on_repeat",
                    &account,
                    Built::Withdrawn(shortage),
                    now,
                );
                assert!(stored.await.unwrap());
            }
        }
        for _ in 0..2 {
            w.go_on().await;
        }
        assert_eq!(w.copy(), copy, "{what}");
        assert_eq!(w.writes_to("made-2", before), [""; 0], "{what}");
        let mix_goes = !matches!(what, "unlinked" | "relinked" | "language");
        assert_eq!(w.there().len(), if mix_goes { 1 } else { 2 }, "{what}");
    }
}

#[tokio::test]
async fn what_the_member_does_to_it_is_never_undone() {
    type Edit = fn(&mut FakePlaylist);
    let edits: [Edit; 4] = [
        |p| p.name = "Mine".into(),
        |p| p.public = true,
        |p| p.tracks.reverse(),
        |p| p.owner_id = "id-noah".into(),
    ];
    for edit in edits {
        let w = written().await;
        w.keep().await;
        w.write().await;
        edit(w.fake.state().playlist("made-2"));
        let edited = w.fake.state().playlist("made-2").clone();
        let before = w.writes();
        w.go_on().await;
        assert!(!w.keep().await);
        w.go_on().await;
        assert_eq!(w.fake.state().playlist("made-2"), &edited);
        assert_eq!(w.writes(), before);
    }
    // Deleted, it stays deleted.
    let w = written().await;
    w.keep().await;
    w.write().await;
    w.fake.state().playlists.retain(|p| p.id != "made-2");
    w.keep().await;
    w.go_on().await;
    assert_eq!(w.there(), mix("abc"));
}

/// Named like the mix whose playlist is gone, it would pass for that.
#[tokio::test]
async fn a_mix_never_takes_a_kept_playlist_for_its_own() {
    let w = written().await;
    w.keep().await;
    w.write().await;
    w.fake.state().playlist("made-2").name = "On repeat".into();
    w.fake.state().playlists.retain(|p| p.id != "made-1");
    w.build(&["d", "e"]).await;
    w.write().await;
    w.scan().await;
    w.go_on().await;
    w.off().await;
    w.go_on().await;
    assert_eq!(w.there(), mix("abc"));
    assert_eq!(w.fake.state().playlist("made-2").id, "made-2");
}

/// The same, when Starr forgets what they kept along with their plays.
#[tokio::test]
async fn a_kept_playlist_outlives_the_history_also_under_the_name_of_the_mix() {
    let w = written().await;
    w.keep().await;
    w.write().await;
    w.fake.state().playlist("made-2").name = "On repeat".into();
    w.fake.state().playlists.retain(|p| p.id != "made-1");
    w.db.delete_mixes(w.mia, Utc::now()).await.unwrap();
    for _ in 0..3 {
        w.scan().await;
        w.go_on().await;
    }
    assert_eq!(w.there(), mix("abc"));
}

/// The cover belongs to the making: later it might replace the member's own.
#[tokio::test]
async fn a_cover_is_set_when_it_is_made_or_never() {
    for faults in [1, 2] {
        let w = written().await;
        w.keep().await;
        for _ in 0..faults {
            w.fail("POST", "/image", false);
        }
        w.write().await;
        assert!(w.fake.state().faults.is_empty());
        assert_eq!(w.stands().await, [(KeptState::Kept, None)]);
        // The second attempt right after the first one, and no third.
        let cover = if faults == 1 { w.cover() } else { Vec::new() };
        assert_eq!(w.copy().cover, cover);
        let before = w.writes();
        w.go_on().await;
        assert_eq!(w.writes_to("made-2", before), [""; 0]);
    }
}

#[tokio::test]
async fn killed_at_its_cover_it_is_left_alone() {
    let w = written().await;
    w.keep().await;
    w.write().await;
    sqlx::query(
        "UPDATE kept_mix SET busy_until = '2026-01-01T00:00:00.000Z',
             check_after = '2026-01-01T00:00:00.000Z'",
    )
    .execute(w.db.pool())
    .await
    .unwrap();
    let before = w.writes();
    w.write().await;
    assert_eq!(w.writes_to("made-2", before), [""; 0]);
    assert!(!w.db.has_due_playlists(Utc::now()).await.unwrap());
    assert_eq!(w.copies(), ["abc"]);
}

/// While a run is at the playlist of the mix, the member deletes their plays.
#[tokio::test]
async fn a_run_under_way_does_not_forget_what_was_kept() {
    let w = written().await;
    w.keep().await;
    w.write().await;
    sqlx::query("UPDATE mix_target SET check_after = '2026-01-01T00:00:00.000Z'")
        .execute(w.db.pool())
        .await
        .unwrap();
    let now = Utc::now();
    let held = w.db.claim_mix_target(&[], now).await.unwrap().unwrap();
    w.db.delete_mixes(w.mia, now).await.unwrap();
    assert!(!w.db.save_mix_target(&held).await.unwrap());
    let next = w.db.claim_mix_target(&[], now).await.unwrap().unwrap();
    assert_eq!(next.namesakes, ["made-2"]);
}

/// Two editions of one day, both interrupted, and only the second is there.
#[tokio::test]
async fn one_interrupted_edition_leaves_the_playlist_to_the_other() {
    let w = written().await;
    let first = w.view().await.edition.unwrap();
    w.build(&["d", "e"]).await;
    w.write().await;
    w.keep_edition(&first, KEPT).await;
    w.write().await;
    w.keep().await;
    w.write().await;
    w.fake.state().playlists.retain(|p| p.id != "made-2");
    sqlx::query(
        "UPDATE kept_mix SET state = 'waiting', playlist_id = NULL, tracks =
             (SELECT json_group_array(id) FROM track
              WHERE instr(iif(kept_mix.id = 1, 'abc', 'de'), remote_id)),
             check_after = '2026-01-01T00:00:00.000Z'",
    )
    .execute(w.db.pool())
    .await
    .unwrap();
    w.go_on().await;
    let mut copies = w.copies();
    copies.sort();
    assert_eq!(copies, ["abc", "de"]);
}

#[tokio::test]
async fn it_waits_like_every_other_playlist() {
    for what in ["paused", "entitlement", "category", "suspended", "down"] {
        let w = written().await;
        let music = w.db.entitlements(w.mia).await.unwrap();
        let now = Utc::now();
        let before = w.writes();
        w.keep().await;
        match what {
            "paused" => {
                let by = Some("root");
                w.db.set_writes_paused(w.service, by, now).await.unwrap();
            }
            "entitlement" => {
                w.db.replace_entitlements(w.mia, &[], now).await.unwrap();
            }
            "category" => {
                let off = w.db.set_category_enabled(Category::Music, false, now);
                off.await.unwrap();
            }
            "suspended" => {
                w.db.suspend_member(w.mia).await.unwrap();
            }
            _ => w.fail("GET", "/api/playlist", false),
        }
        w.write().await;
        assert_eq!(w.writes(), before, "{what}");
        let stands = w.stands().await;
        assert!(
            matches!(stands.as_slice(), [(KeptState::Waiting, Some(_))]),
            "{what}: {stands:?}"
        );
        assert!(!w.db.has_due_playlists(now).await.unwrap(), "{what}");
        match what {
            "paused" => {
                w.db.set_writes_paused(w.service, None, now).await.unwrap();
                // Due at once, not in half an hour.
                w.write().await;
            }
            "entitlement" => {
                w.db.replace_entitlements(w.mia, &music, now).await.unwrap();
            }
            "category" => {
                let on = w.db.set_category_enabled(Category::Music, true, now);
                on.await.unwrap();
            }
            "suspended" => {
                sqlx::query("UPDATE member SET status = 'active'")
                    .execute(w.db.pool())
                    .await
                    .unwrap();
            }
            _ => {}
        }
        if what != "paused" {
            w.go_on().await;
        }
        assert_eq!(w.copies(), ["abc"], "{what}");
    }
}

#[tokio::test]
async fn mixes_turned_off_meanwhile_it_is_made_all_the_same() {
    let w = written().await;
    w.keep().await;
    w.off().await;
    w.write().await;
    assert_eq!(w.there(), [(KEPT.to_owned(), "abc".to_owned())]);
}

#[tokio::test]
async fn an_account_taken_away_first_gets_nothing() {
    let w = written().await;
    w.keep().await;
    w.decide(w.mia, DecisionChange::NoAccount).await;
    w.go_on().await;
    assert_eq!(w.there(), mix("abc"));
    assert_eq!(w.stands().await, []);
}

/// An update of the server gave the account another ID.
#[tokio::test]
async fn it_goes_along_to_the_account_under_its_new_id() {
    let w = written().await;
    w.keep().await;
    w.fake.state().give_new_ids(true);
    w.scan().await;
    w.write().await;
    assert_eq!(w.stands().await[0].0, KeptState::Waiting);
    w.link(w.mia, "id-mia-new").await;
    w.go_on().await;
    let all = w.all();
    let copies: Vec<_> = all.iter().filter(|(_, name, _)| name == KEPT).collect();
    assert_eq!(
        copies,
        [&("id-mia-new".to_owned(), KEPT.to_owned(), "abc".to_owned())]
    );
}

#[tokio::test]
async fn it_fails_with_a_reason_and_can_be_asked_for_again() {
    // None of its tracks is there any more.
    let w = written().await;
    w.keep().await;
    let gone = "UPDATE track SET missing_since = ?";
    for (missing, state) in [
        (Some("2026-01-01T00:00:00.000Z"), KeptState::Failed),
        (None, KeptState::Kept),
    ] {
        sqlx::query(gone)
            .bind(missing)
            .execute(w.db.pool())
            .await
            .unwrap();
        w.go_on().await;
        assert_eq!(w.stands().await[0].0, state);
        assert_eq!(w.keep().await, state == KeptState::Failed);
    }
    assert_eq!(w.copies(), ["abc"]);

    // The account can play none of them.
    let w = written().await;
    w.keep().await;
    w.fake.state().elsewhere = ["a", "b", "c"].map(str::to_owned).into();
    for left in (0..3).rev() {
        let report = w.go_on().await;
        assert_eq!(report.failed(), 1);
        let waits = w.stands().await[0].0 == KeptState::Waiting;
        assert_eq!(waits, left > 0);
    }
    assert_eq!(
        w.stands().await,
        [(KeptState::Failed, Some("rejected".into()))]
    );
    w.fake.state().elsewhere.clear();
    assert!(w.keep().await);
    w.write().await;
    assert_eq!(w.copies(), ["abc"]);
}

#[tokio::test]
async fn reports_and_debug_output_name_nothing() {
    let w = written().await;
    w.keep().await;
    let kept = w.db.claim_kept_mix(&[], Utc::now()).await.unwrap().unwrap();
    let views = w.db.kept_mixes(w.mia).await.unwrap();
    let report = w.go_on().await;
    let shown = format!("{kept:?} {views:?} {report:?}");
    assert!(!shown.contains("On repeat"), "{shown}");
}
