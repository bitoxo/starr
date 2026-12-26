use starr_core::auth::SubjectKind;

use super::*;
use crate::mix_statements::StatementKind;
use crate::plays::tests::world;
use crate::remote_accounts::{AccountScan, MissingAccount, ObservedAccount};
use crate::service_accounts::{DecideOutcome, DecisionChange};
use crate::test_support::t0;
use crate::tracks::tests::service;

const FAMILIES: [&str; 2] = ["on_repeat", "your_day"];

pub(crate) struct World {
    pub(crate) db: Database,
    pub(crate) mia: i64,
    pub(crate) noah: i64,
    pub(crate) nd: i64,
    pub(crate) account: MixAccount,
}

pub(crate) fn at(minutes: i64) -> DateTime<Utc> {
    t0() + TimeDelta::minutes(minutes)
}

/// Mia has mixes on and an account; Noah has neither.
pub(crate) async fn mixes() -> World {
    let (db, mia, noah) = world().await;
    let nd = service(&db, "nd").await;
    let observed = ["r-1", "r-2"].map(|id| ObservedAccount {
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
    db.store_account_scan(nd, &scan, t0()).await.unwrap();
    let w = World {
        account: MixAccount {
            service_id: nd,
            owner_id: "r-1".into(),
        },
        db,
        mia,
        noah,
        nd,
    };
    w.link(w.mia, "r-1").await;
    let on = w.db.turn_mixes_on(mia, "Europe/Vienna", &FAMILIES, t0());
    assert_eq!(on.await.unwrap(), TurnedOn::Now);
    w
}

impl World {
    async fn decide(&self, member: i64, change: DecisionChange<'_>) {
        let done = self
            .db
            .decide_service_account(member, self.nd, change, "root", at(1));
        assert!(matches!(done.await.unwrap(), DecideOutcome::Changed { .. }));
    }

    async fn link(&self, member: i64, remote_id: &str) {
        self.decide(member, DecisionChange::Link { remote_id })
            .await;
    }

    async fn store(&self, family: &str, built: Built<'_>, minute: i64) -> bool {
        self.db
            .store_mix(self.mia, family, &self.account, built, at(minute))
            .await
            .unwrap()
    }

    async fn look_again(&self, minute: i64) {
        let setting = self.db.mix_setting(self.mia).await.unwrap().unwrap();
        let put_off = self
            .db
            .build_mixes_after(self.mia, &setting.build_after, at(minute));
        assert!(put_off.await.unwrap());
    }

    async fn build(&self, family: &str, minute: i64) {
        assert!(self.store(family, edition(), minute).await);
    }

    async fn claim(&self, minute: i64) -> Option<MixTarget> {
        self.db.claim_mix_target(&[], at(minute)).await.unwrap()
    }

    /// Build a mix and note that its playlist is there.
    async fn written(&self, family: &str, playlist: &str) {
        self.build(family, 2).await;
        let mut target = self.claim(2).await.unwrap();
        target.playlist_id = Some(playlist.into());
        target.written_edition_id = target.edition_id;
        target.written = Some(Content {
            name: "Title".into(),
            tracks: vec![3, 1, 2],
        });
        let next = Some(at(60 * 24));
        assert!(self.db.finish_mix_target(&target, next).await.unwrap());
    }

    async fn count(&self, table: &str) -> i64 {
        let sql = format!("SELECT count(*) FROM {table}");
        let (n,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .fetch_one(self.db.pool())
            .await
            .unwrap();
        n
    }
}

fn edition() -> Built<'static> {
    Built::Edition(NewEdition {
        seed: -5,
        engine_version: 1,
        about: "{}",
        tracks: "[]",
        keep_earlier: false,
    })
}

#[tokio::test]
async fn turning_mixes_on_again_brings_back_the_same_ones() {
    let w = mixes().await;
    let db = &w.db;
    let mut families = db.mix_families(w.mia).await.unwrap();
    families.sort();
    assert_eq!(families, FAMILIES);
    assert!(db.has_due_mixes(t0()).await.unwrap());

    let off = db.set_mix_family(w.mia, &["your_day"], false, at(1)).await;
    assert!(off.unwrap());
    assert!(db.turn_mixes_off(w.mia, at(2)).await.unwrap());
    assert!(!db.turn_mixes_off(w.mia, at(2)).await.unwrap());
    assert_eq!(db.mix_setting(w.mia).await.unwrap(), None);
    assert!(!db.has_due_mixes(at(9)).await.unwrap());
    // Single ones cannot be switched while mixes are off.
    let alone = db.set_mix_family(w.mia, &["your_day"], true, at(2)).await;
    assert!(!alone.unwrap());

    db.turn_mixes_on(w.mia, "UTC", &FAMILIES, at(3))
        .await
        .unwrap();
    assert_eq!(db.mix_families(w.mia).await.unwrap(), ["on_repeat"]);

    // Somebody who turned off the last one gets all of them.
    let last = db.set_mix_family(w.mia, &["on_repeat"], false, at(4)).await;
    assert!(last.unwrap());
    db.turn_mixes_off(w.mia, at(5)).await.unwrap();
    db.turn_mixes_on(w.mia, "UTC", &FAMILIES, at(6))
        .await
        .unwrap();
    assert_eq!(db.mix_families(w.mia).await.unwrap().len(), 2);

    // Also if there is a new one by then.
    let both = db.set_mix_family(w.mia, &FAMILIES, false, at(7)).await;
    assert!(both.unwrap());
    db.turn_mixes_off(w.mia, at(8)).await.unwrap();
    let families = [FAMILIES[0], FAMILIES[1], "party"];
    db.turn_mixes_on(w.mia, "UTC", &families, at(9))
        .await
        .unwrap();
    assert_eq!(db.mix_families(w.mia).await.unwrap().len(), 3);
}

#[tokio::test]
async fn another_time_zone_asks_for_a_look_and_the_same_one_does_not() {
    let w = mixes().await;
    w.look_again(60).await;
    let same = w.db.turn_mixes_on(w.mia, "Europe/Vienna", &FAMILIES, at(5));
    assert_eq!(same.await.unwrap(), TurnedOn::Unchanged);
    assert!(!w.db.has_due_mixes(at(5)).await.unwrap());
    let other = w.db.turn_mixes_on(w.mia, "Asia/Tokyo", &FAMILIES, at(5));
    assert_eq!(other.await.unwrap(), TurnedOn::OtherTimeZone);
    assert_eq!(w.db.members_with_due_mixes(at(5)).await.unwrap(), [w.mia]);
    let setting = w.db.mix_setting(w.mia).await.unwrap().unwrap();
    assert_eq!(setting.time_zone, "Asia/Tokyo");
    assert_eq!(setting.since, t0());
}

#[tokio::test]
async fn what_happened_during_a_build_is_not_put_off() {
    let w = mixes().await;
    // The build began at minute 5 and the member changed something at 6.
    let seen = w.db.mix_setting(w.mia).await.unwrap().unwrap().build_after;
    w.db.set_mix_family(w.mia, &["on_repeat"], true, at(6))
        .await
        .unwrap();
    let put_off = w.db.build_mixes_after(w.mia, &seen, at(300));
    assert!(!put_off.await.unwrap());
    assert!(w.db.has_due_mixes(at(6)).await.unwrap());
}

#[tokio::test]
async fn a_claimed_target_is_nobody_elses_until_its_time_is_up() {
    let w = mixes().await;
    w.build("on_repeat", 2).await;
    let first = w.claim(2).await.unwrap();
    assert_eq!(first.owner_id, "r-1");
    assert!(w.claim(3).await.is_none());
    assert!(!w.db.has_due_playlists(at(3)).await.unwrap());

    let second = w.claim(13).await.unwrap();
    assert_eq!(second.id, first.id);
    assert!(!w.db.save_mix_target(&first).await.unwrap());
    assert!(!w.db.finish_mix_target(&first, None).await.unwrap());
    let ended = w.db.end_mix_target(&first, TargetState::LetGo).await;
    assert!(!ended.unwrap());
    assert!(!w.db.mix_playlist_removed(&first, at(13)).await.unwrap());
    assert!(w.db.save_mix_target(&second).await.unwrap());
}

#[tokio::test]
async fn a_decision_during_a_write_wins() {
    let w = mixes().await;
    w.build("on_repeat", 2).await;
    let mut target = w.claim(2).await.unwrap();
    w.db.turn_mixes_off(w.mia, at(3)).await.unwrap();
    target.playlist_id = Some("p".into());
    assert!(
        w.db.finish_mix_target(&target, Some(at(900)))
            .await
            .unwrap()
    );
    let again = w.claim(4).await.unwrap();
    assert_eq!(again.playlist_id.as_deref(), Some("p"));
    assert_eq!(again.edition_id, None);
    assert!(w.db.mix_playlist_removed(&again, at(4)).await.unwrap());
    assert_eq!(w.count("mix_target").await, 0);
}

#[tokio::test]
async fn what_is_written_is_read_back_the_same() {
    let w = mixes().await;
    w.build("on_repeat", 2).await;
    let mut target = w.claim(2).await.unwrap();
    target.pending = Some(Content {
        name: "Next".into(),
        tracks: vec![9, 8],
    });
    target.namesakes = vec!["x".into()];
    target.differs_since = Some(at(1));
    target.trouble = Some("transient".into());
    let finished = w.db.finish_mix_target(&target, Some(at(3))).await;
    assert!(finished.unwrap());
    let read = w.claim(3).await.unwrap();
    assert!(read.pending == target.pending && read.written.is_none());
    assert_eq!(read.namesakes, ["x"]);
    assert_eq!(read.differs_since, Some(at(1)));
    assert_eq!(read.trouble.as_deref(), Some("transient"));
}

#[tokio::test]
async fn a_family_the_member_took_over_is_off_until_they_turn_it_on_again() {
    for state in [TargetState::LetGo, TargetState::Deleted] {
        let w = mixes().await;
        w.written("on_repeat", "p").await;
        w.build("on_repeat", 5).await;
        let target = w.claim(5).await.unwrap();
        assert!(w.db.end_mix_target(&target, state).await.unwrap());
        assert_eq!(w.db.mix_families(w.mia).await.unwrap(), ["your_day"]);
        assert!(!w.store("on_repeat", edition(), 6).await);
        assert!(w.claim(9_999).await.is_none());
        let view = w.db.mix_views(w.mia).await.unwrap().remove(0);
        assert_eq!((view.state, view.in_app), (state, false));
        assert_eq!(view.written_name.as_deref(), Some("Title"));

        let on =
            w.db.set_mix_family(w.mia, &["on_repeat"], true, at(7))
                .await;
        assert!(on.unwrap());
        w.build("on_repeat", 8).await;
        let fresh = w.claim(8).await.unwrap();
        assert_eq!(fresh.playlist_id, None);
    }
}

#[tokio::test]
async fn turning_off_leaves_behind_only_what_is_to_be_removed() {
    let w = mixes().await;
    w.written("on_repeat", "p").await;
    w.build("your_day", 3).await;
    w.db.turn_mixes_off(w.mia, at(4)).await.unwrap();
    let left = w.claim(4).await.unwrap();
    assert_eq!(left.playlist_id.as_deref(), Some("p"));
    assert_eq!(left.edition_id, None);
    assert!(w.claim(4).await.is_none());
}

/// Whoever deletes the member, this release or an older one that knows
/// nothing of mixes: the playlist stays known until it is removed.
#[tokio::test]
async fn a_playlist_outlives_its_member() {
    let w = mixes().await;
    w.written("on_repeat", "p").await;
    sqlx::query("DELETE FROM member WHERE id = ?")
        .bind(w.mia)
        .execute(w.db.pool())
        .await
        .unwrap();
    for table in ["mix", "mix_setting", "mix_edition"] {
        assert_eq!(w.count(table).await, 0, "{table}");
    }
    let left = w.claim(60 * 24).await.unwrap();
    assert_eq!((left.member_id, left.edition_id), (None, None));
    assert_eq!(left.playlist_id.as_deref(), Some("p"));
    let owner = w.db.mix_target_owner(&left).await.unwrap();
    assert!(owner.ended && owner.account == AccountOwner::Nobodys);
    assert!(w.db.mix_playlist_removed(&left, at(0)).await.unwrap());
    assert_eq!(w.count("mix_target").await, 0);
}

#[tokio::test]
async fn a_tombstoned_member_has_no_mixes_and_their_playlist_is_to_be_removed() {
    let w = mixes().await;
    w.written("on_repeat", "p").await;
    let order = w.db.schedule_member_deletion(w.mia, "root", at(5), at(4));
    assert!(order.await.unwrap());
    // Until then the member can come back.
    w.db.delete_tombstoned_plays().await.unwrap();
    assert_eq!(w.count("mix_setting").await, 1);

    for member in [w.mia, w.noah] {
        w.db.state_about_artist(member, StatementKind::Phase, "[]", "A", at(4))
            .await
            .unwrap();
    }
    w.db.tombstone_due_members(at(5)).await.unwrap();
    w.db.delete_tombstoned_plays().await.unwrap();
    assert_eq!(w.count("mix_statement").await, 1);
    assert_eq!(w.db.mix_statements(w.noah).await.unwrap().len(), 1);
    for table in ["mix", "mix_setting", "mix_edition"] {
        assert_eq!(w.count(table).await, 0, "{table}");
    }
    let left = w.db.claim_mix_target(&[], Utc::now()).await.unwrap();
    let left = left.unwrap();
    assert_eq!(left.edition_id, None);
    assert!(w.db.mix_target_owner(&left).await.unwrap().ended);
}

#[tokio::test]
async fn an_account_taken_away_is_left_alone_and_taken_up_again_when_it_comes_back() {
    let w = mixes().await;
    w.written("on_repeat", "p").await;
    w.link(w.mia, "r-2").await;
    assert!(w.claim(60 * 48).await.is_none());
    assert_eq!(w.db.mix_views(w.mia).await.unwrap().len(), 0);
    let accounts = w.db.mix_accounts(w.mia).await.unwrap();
    assert_eq!(accounts[0].owner_id, "r-2");

    // Noah gets the account: the playlist in it is not to be touched.
    w.link(w.noah, "r-1").await;
    w.db.turn_mixes_off(w.mia, at(9)).await.unwrap();
    let old = w.claim(9).await.unwrap();
    assert!(old.released);
    let owner = w.db.mix_target_owner(&old).await.unwrap();
    assert_eq!(owner.account, AccountOwner::SomebodyElses);

    let w = mixes().await;
    w.written("on_repeat", "p").await;
    w.decide(w.mia, DecisionChange::NoAccount).await;
    assert!(w.claim(60 * 48).await.is_none());
    w.link(w.mia, "r-1").await;
    let back = w.claim(1).await.unwrap();
    assert!(!back.released);
    let owner = w.db.mix_target_owner(&back).await.unwrap();
    assert_eq!(owner.account, AccountOwner::Theirs);
}

#[tokio::test]
async fn deleting_a_service_forgets_its_playlists_and_keeps_the_choice() {
    let w = mixes().await;
    w.written("on_repeat", "p").await;
    assert!(w.db.delete_service(w.nd, at(9)).await.unwrap());
    for table in ["mix_target", "mix_edition"] {
        assert_eq!(w.count(table).await, 0, "{table}");
    }
    assert_eq!(w.count("mix").await, 2);
    assert_eq!(w.db.mix_accounts(w.mia).await.unwrap(), []);
}

#[tokio::test]
async fn editions_go_after_a_while_except_those_in_use_and_those_still_needed() {
    let w = mixes().await;
    w.written("on_repeat", "p").await;
    let days = |n: i64| n * 24 * 60;
    w.build("on_repeat", days(1)).await;
    w.build("on_repeat", days(10)).await;
    w.build("on_repeat", days(11)).await;
    let MixEditions {
        editions, current, ..
    } =
        w.db.mix_editions(w.mia, "on_repeat", &w.account)
            .await
            .unwrap()
            .unwrap();
    let built: Vec<_> = editions.iter().map(|e| e.built_at).collect();
    // The first is the one in the app.
    assert_eq!(built, [at(2), at(days(10)), at(days(11))]);
    assert_eq!(current, Some(editions[2].id));

    for day in [1, 30, 60] {
        let keep = Built::Edition(NewEdition {
            seed: 1,
            engine_version: 1,
            about: "{}",
            tracks: "[]",
            keep_earlier: true,
        });
        assert!(w.store("your_day", keep, days(day)).await);
    }
    let kept = w.db.mix_editions(w.mia, "your_day", &w.account).await;
    assert_eq!(kept.unwrap().unwrap().editions.len(), 3);
}

#[tokio::test]
async fn a_withdrawn_mix_tells_why_and_its_playlist_goes() {
    let w = mixes().await;
    assert!(w.store("your_day", Built::Withdrawn("{\"a\":1}"), 2).await);
    assert!(w.claim(2).await.is_none());
    w.written("on_repeat", "p").await;
    assert!(w.store("on_repeat", Built::Withdrawn("{\"a\":1}"), 3).await);
    let views = w.db.mix_views(w.mia).await.unwrap();
    assert!(views.iter().all(|view| view.shortage.is_some()));
    assert_eq!(views.iter().filter(|view| view.in_app).count(), 1);
    let target = w.claim(3).await.unwrap();
    assert!(w.db.mix_playlist_removed(&target, at(4)).await.unwrap());
    // It stays known why there is none.
    assert_eq!(w.db.mix_views(w.mia).await.unwrap().len(), 2);

    // New matches may be what was missing.
    w.look_again(400).await;
    w.db.rebuild_short_mixes(w.nd, &["party"], at(5))
        .await
        .unwrap();
    assert!(!w.db.has_due_mixes(at(5)).await.unwrap(), "another kind");
    w.db.rebuild_short_mixes(w.nd, &FAMILIES, at(5))
        .await
        .unwrap();
    assert!(w.db.has_due_mixes(at(5)).await.unwrap());
}

#[tokio::test]
async fn a_server_that_is_down_puts_off_all_of_its_playlists() {
    let w = mixes().await;
    w.build("on_repeat", 2).await;
    w.build("your_day", 2).await;
    let first = w.claim(2).await.unwrap();
    let put_off =
        w.db.postpone_playlists(w.nd, "transient", at(2), at(32))
            .await;
    assert_eq!(put_off.unwrap(), 1);
    let finished = w.db.finish_mix_target(&first, Some(at(32))).await;
    assert!(finished.unwrap());
    assert!(!w.db.has_due_playlists(at(31)).await.unwrap());
    let except = w.db.claim_mix_target(&[w.nd], at(32)).await.unwrap();
    assert!(except.is_none());
    assert!(w.db.has_due_playlists(at(32)).await.unwrap());
}

#[tokio::test]
async fn what_waited_for_a_pause_is_due_as_soon_as_it_ends() {
    let w = mixes().await;
    w.build("on_repeat", 2).await;
    w.build("your_day", 2).await;
    let pause = async |by| w.db.pause_playlists(w.nd, by, at(2)).await.unwrap();
    pause(Some("root")).await;
    let mut first = w.claim(2).await.unwrap();
    first.trouble = Some(PAUSED.into());
    assert!(w.db.finish_mix_target(&first, Some(at(32))).await.unwrap());
    w.db.postpone_playlists(w.nd, PAUSED, at(2), at(32))
        .await
        .unwrap();
    assert!(!w.db.has_due_playlists(at(3)).await.unwrap());
    assert!(w.claim(3).await.is_none());

    pause(None).await;
    assert!(w.db.has_due_playlists(at(3)).await.unwrap());
    // An interrupted run leaves it due, not waiting for the old time.
    w.claim(3).await.unwrap();
    sqlx::query("UPDATE mix_target SET busy_until = NULL")
        .execute(w.db.pool())
        .await
        .unwrap();
    // Each of them once, also one there is nothing to do for.
    for _ in 0..2 {
        let target = w.claim(3).await.unwrap();
        assert_eq!(target.trouble, None);
        assert!(w.db.finish_mix_target(&target, Some(at(99))).await.unwrap());
    }
    assert!(w.claim(3).await.is_none());

    // Other trouble keeps its time.
    let mut other = w.claim(99).await.unwrap();
    other.trouble = Some("transient".into());
    assert!(w.db.finish_mix_target(&other, Some(at(129))).await.unwrap());
    let rest = w.claim(99).await.unwrap();
    assert!(w.db.finish_mix_target(&rest, None).await.unwrap());
    assert!(!w.db.has_due_playlists(at(100)).await.unwrap());
}

#[tokio::test]
async fn a_server_that_is_down_when_a_pause_ends_puts_off_all_that_waited() {
    let w = mixes().await;
    w.build("on_repeat", 2).await;
    w.build("your_day", 2).await;
    let postpone = async |code, minute, next| {
        let postponed = w.db.postpone_playlists(w.nd, code, at(minute), at(next));
        postponed.await.unwrap()
    };
    w.db.pause_playlists(w.nd, Some("root"), at(2))
        .await
        .unwrap();
    assert_eq!(postpone(PAUSED, 2, 32).await, 2);
    w.db.pause_playlists(w.nd, None, at(5)).await.unwrap();
    assert_eq!(postpone("transient", 5, 35).await, 2);
    assert!(!w.db.has_due_playlists(at(34)).await.unwrap());
    assert!(w.db.has_due_playlists(at(35)).await.unwrap());
}

#[tokio::test]
async fn playlists_to_write_are_counted_per_service() {
    let w = mixes().await;
    let open = async || w.db.playlists_to_write(w.nd).await.unwrap();
    assert_eq!(open().await, None, "nobody has any there");
    w.written("on_repeat", "p-1").await;
    assert_eq!(open().await, Some(0));
    w.build("on_repeat", 3).await;
    w.build("your_day", 3).await;
    assert_eq!(open().await, Some(2), "one to renew, one to make");
    assert!(w.db.suspend_member(w.mia).await.is_ok());
    assert_eq!(open().await, Some(0), "not while suspended");
    // The one that was never made needs no removing.
    assert!(w.db.turn_mixes_off(w.mia, at(4)).await.unwrap());
    assert_eq!(open().await, Some(1), "one to remove");
    assert_eq!(w.db.playlists_to_write(w.nd + 1).await.unwrap(), None);
}

#[tokio::test]
async fn a_new_language_and_a_complete_track_list_ask_for_a_look() {
    let w = mixes().await;
    w.build("on_repeat", 2).await;
    let mut target = w.claim(2).await.unwrap();
    target.differs_since = Some(at(2));
    let far = Utc::now() + TimeDelta::days(2);
    assert!(w.db.finish_mix_target(&target, Some(far)).await.unwrap());
    assert_eq!(w.db.playlists_wait_for_tracks().await.unwrap(), [w.nd]);
    w.db.finish_track_listing(w.nd, at(5), false).await.unwrap();
    assert!(!w.db.has_due_playlists(at(6)).await.unwrap());
    assert_eq!(w.db.playlists_wait_for_tracks().await.unwrap(), [w.nd]);
    w.db.finish_track_listing(w.nd, at(6), true).await.unwrap();
    assert_eq!(w.db.playlists_wait_for_tracks().await.unwrap().len(), 0);
    let target = w.claim(6).await.unwrap();
    assert!(w.db.finish_mix_target(&target, Some(far)).await.unwrap());

    let german = w.db.set_ui_language(SubjectKind::Member, w.mia, "de");
    assert!(german.await.unwrap());
    assert!(w.db.has_due_playlists(Utc::now()).await.unwrap());
}

#[tokio::test]
async fn debug_output_names_nothing() {
    let w = mixes().await;
    w.written("on_repeat", "p").await;
    let views = w.db.mix_views(w.mia).await.unwrap();
    let target = w.claim(60 * 24).await.unwrap();
    let shown = format!("{views:?} {target:?} {:?}", edition());
    assert!(!shown.contains("Title"), "{shown}");
}

/// The history is deleted while a run is at the playlist.
#[tokio::test]
async fn a_write_goes_on_after_its_edition_was_deleted() {
    let w = mixes().await;
    w.build("on_repeat", 2).await;
    let mut target = w.claim(2).await.unwrap();
    target.playlist_id = Some("p".into());
    target.written_edition_id = target.edition_id;
    target.written = Some(Content {
        name: "Title".into(),
        tracks: vec![1],
    });
    assert!(w.db.save_mix_target(&target).await.unwrap());
    w.db.delete_mixes(w.mia, at(3)).await.unwrap();
    assert!(w.db.save_mix_target(&target).await.unwrap());
    let next = Some(at(60 * 24));
    assert!(w.db.finish_mix_target(&target, next).await.unwrap());
    // Deleting wins: it is to be removed now, not tomorrow.
    let left = w.claim(4).await.unwrap();
    assert_eq!((left.edition_id, left.written_edition_id), (None, None));
    assert_eq!(left.playlist_id.as_deref(), Some("p"));
}

/// Its creation was never confirmed, so Starr only knows the name it meant.
#[tokio::test]
async fn a_playlist_let_go_keeps_the_name_it_was_to_have() {
    let w = mixes().await;
    w.build("on_repeat", 2).await;
    let mut target = w.claim(2).await.unwrap();
    target.pending = Some(Content {
        name: "Title".into(),
        tracks: vec![1],
    });
    assert!(w.db.save_mix_target(&target).await.unwrap());
    let ended = w.db.end_mix_target(&target, TargetState::LetGo);
    assert!(ended.await.unwrap());
    let views = w.db.mix_views(w.mia).await.unwrap();
    assert_eq!(views[0].written_name.as_deref(), Some("Title"));
}

#[tokio::test]
async fn nothing_stays_of_a_deleted_member_who_had_no_playlist() {
    let w = mixes().await;
    assert!(w.store("your_day", Built::Withdrawn("{}"), 2).await);
    w.written("on_repeat", "p").await;
    sqlx::query("DELETE FROM member WHERE id = ?")
        .bind(w.mia)
        .execute(w.db.pool())
        .await
        .unwrap();
    w.db.delete_tombstoned_plays().await.unwrap();
    // Only the one whose playlist is still to be removed.
    assert_eq!(w.count("mix_target").await, 1);
}

#[tokio::test]
async fn an_account_the_server_no_longer_lists_is_unlisted() {
    // Missing once, gone, or no longer known at all.
    for change in [
        "UPDATE remote_account SET missing_runs = 1 WHERE remote_id = 'r-1'",
        "UPDATE remote_account SET missing_runs = 2, gone_since = '2026-11-01T00:00:00.000Z'
             WHERE remote_id = 'r-1'",
        "DELETE FROM remote_account WHERE remote_id = 'r-1'",
    ] {
        let w = mixes().await;
        w.written("on_repeat", "p").await;
        sqlx::query(change).execute(w.db.pool()).await.unwrap();
        let target = w.claim(60 * 24).await.unwrap();
        let owner = w.db.mix_target_owner(&target).await.unwrap();
        assert_eq!(owner.account, AccountOwner::Unlisted, "{change}");
    }
}

#[tokio::test]
async fn what_is_known_of_a_cover_lasts_as_long_as_the_playlist() {
    for removed in [false, true] {
        let w = mixes().await;
        w.build("on_repeat", 2).await;
        let mut target = w.claim(2).await.unwrap();
        assert_eq!(target.cover, TargetCover::default());
        target.cover = TargetCover {
            set: Some("picture".into()),
            failures: 3,
            not_before: Some(at(90)),
        };
        assert!(w.db.save_mix_target(&target).await.unwrap());
        let held = w.claim(30).await.unwrap();
        assert_eq!(held.cover, target.cover);

        if removed {
            w.db.mix_playlist_removed(&held, at(31)).await.unwrap();
            let next = w.claim(31).await.unwrap();
            assert_eq!(next.cover, TargetCover::default());
        } else {
            w.db.end_mix_target(&held, TargetState::LetGo)
                .await
                .unwrap();
            let (left,): (i64,) = sqlx::query_as(
                "SELECT count(*) FROM mix_target WHERE cover IS NOT NULL
                     OR cover_failures > 0 OR cover_after IS NOT NULL",
            )
            .fetch_one(w.db.pool())
            .await
            .unwrap();
            assert_eq!(left, 0);
        }
    }
}

/// While the server is down the old mix stays in the app; one that is in no
/// playlist yet is the one on its way.
#[tokio::test]
async fn a_view_tells_the_mix_in_the_app_from_the_next_one() {
    let w = mixes().await;
    w.written("on_repeat", "p").await;
    let view = || async { w.db.mix_views(w.mia).await.unwrap().remove(0) };
    let first = view().await;
    assert!(first.in_app && !first.newer);
    w.build("on_repeat", 3).await;
    let second = view().await;
    assert!(second.in_app && second.newer);
    assert_eq!(second.edition, first.edition);
    // As after all plays were deleted, and mixes turned on again: what the
    // playlist holds is not the next mix.
    sqlx::query("UPDATE mix_target SET written_edition_id = NULL")
        .execute(w.db.pool())
        .await
        .unwrap();
    let forgotten = view().await;
    assert!(forgotten.in_app && forgotten.newer);
    assert_eq!(forgotten.edition, None);
    // As after the account came back under another ID.
    sqlx::query("UPDATE mix_target SET playlist_id = NULL")
        .execute(w.db.pool())
        .await
        .unwrap();
    let moved = view().await;
    assert!(!moved.in_app && !moved.newer);
    assert_ne!(moved.edition, first.edition);
}

#[tokio::test]
async fn an_edition_keeps_all_bits_of_its_seed() {
    let w = mixes().await;
    w.written("on_repeat", "p").await;
    let view = w.db.mix_views(w.mia).await.unwrap().remove(0);
    let edition = view.edition.unwrap();
    assert_eq!(edition.seed, u64::MAX - 4);
    let same = w.db.mix_edition(edition.id).await.unwrap();
    assert_eq!(same, Some(edition));
}

/// One listing of `nd`'s accounts at `minute` with these, complete or not.
async fn listing(w: &World, observed: &[&str], missing: &[&str], complete: bool, minute: i64) {
    let scan = AccountScan {
        complete,
        service_user: None,
        observed: observed
            .iter()
            .map(|&id| ObservedAccount {
                remote_id: id.into(),
                username: id.into(),
                enabled: true,
                privileged: false,
                locked_by_service: false,
                libraries: None,
            })
            .collect(),
        missing: missing
            .iter()
            .map(|&id| MissingAccount {
                remote_id: id.into(),
                missing_runs: 1,
                gone: false,
            })
            .collect(),
    };
    assert!(
        w.db.store_account_scan(w.nd, &scan, at(minute))
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn an_owner_counts_as_listed_only_by_a_listing_after_the_question() {
    let w = mixes().await;
    w.build("on_repeat", 2).await;
    let target = w.claim(2).await.unwrap();
    let listed_since = async |minute| w.db.owner_listed_since(&target, at(minute)).await.unwrap();

    // The listing at t0 had r-1: it answers questions before t0, not at or
    // after it.
    assert_eq!(listed_since(-1).await, Some(true));
    assert_eq!(listed_since(0).await, Some(false));
    assert_eq!(listed_since(10).await, Some(false));

    // A later complete listing with it answers a question before it.
    listing(&w, &["r-1", "r-2"], &[], true, 20).await;
    assert_eq!(listed_since(10).await, Some(true));
    assert_eq!(listed_since(20).await, Some(false));

    // An incomplete listing that has it shows it there under its ID too.
    listing(&w, &["r-1"], &[], false, 30).await;
    assert_eq!(listed_since(25).await, Some(true));
    // One without it says nothing about it: still unclear, not gone.
    listing(&w, &["r-2"], &[], false, 40).await;
    assert_eq!(listed_since(35).await, Some(false));
    assert!(w.db.is_listed(w.nd, "r-1").await.unwrap());

    // A complete listing without it: not listed the last time, whenever
    // asked.
    listing(&w, &["r-2"], &["r-1"], true, 50).await;
    for minute in [-1, 45, 60] {
        assert_eq!(listed_since(minute).await, None, "{minute}");
    }
    // Back again, under the same ID.
    listing(&w, &["r-1", "r-2"], &[], true, 70).await;
    assert_eq!(listed_since(60).await, Some(true));
}

#[tokio::test]
async fn an_owner_gone_or_never_known_is_not_listed() {
    for change in [
        "UPDATE remote_account SET missing_runs = 2, gone_since = '2026-11-01T00:00:00.000Z'
             WHERE remote_id = 'r-1'",
        "DELETE FROM remote_account WHERE remote_id = 'r-1'",
    ] {
        let w = mixes().await;
        w.build("on_repeat", 2).await;
        let target = w.claim(2).await.unwrap();
        sqlx::query(change).execute(w.db.pool()).await.unwrap();
        let listed = w.db.owner_listed_since(&target, at(-60)).await.unwrap();
        assert_eq!(listed, None, "{change}");
    }
    // An account of the same ID on another service is not the owner's.
    let w = mixes().await;
    w.build("on_repeat", 2).await;
    let mut target = w.claim(2).await.unwrap();
    target.service_id = service(&w.db, "nd-2").await;
    let listed = w.db.owner_listed_since(&target, at(-60)).await.unwrap();
    assert_eq!(listed, None);
}

#[tokio::test]
async fn a_listing_makes_due_only_what_waited_for_the_accounts() {
    let w = mixes().await;
    for family in FAMILIES {
        w.build(family, 2).await;
    }
    let other = service(&w.db, "nd-2").await;
    // A target's trouble, when it is to be checked (minutes; `None`: not
    // at all, as once released) and its service.
    let set = async |family: &str, trouble: Option<&str>, minute: Option<i64>, service: i64| {
        sqlx::query(
            "UPDATE mix_target SET trouble = ?, check_after = ?, service_instance_id = ?,
                 busy_until = NULL
             WHERE family = ?",
        )
        .bind(trouble)
        .bind(minute.map(|m| ts(at(m))))
        .bind(service)
        .bind(family)
        .execute(w.db.pool())
        .await
        .unwrap();
    };
    let due_at = async |family: &str| {
        let (check_after,): (Option<String>,) =
            sqlx::query_as("SELECT check_after FROM mix_target WHERE family = ?")
                .bind(family)
                .fetch_one(w.db.pool())
                .await
                .unwrap();
        check_after.map(|c| parse_ts(&c).unwrap())
    };

    // Both questions about the accounts are answered by a listing.
    set("on_repeat", Some(ACCOUNT_UNLISTED), Some(600), w.nd).await;
    set("your_day", Some(ACCOUNT_UNCLEAR), Some(600), w.nd).await;
    assert_eq!(w.db.accounts_listed(w.nd, at(60)).await.unwrap(), 2);
    for family in FAMILIES {
        assert_eq!(due_at(family).await, Some(at(60)), "{family}");
    }
    // Nothing left to make due: what is due already stays as it is.
    assert_eq!(w.db.accounts_listed(w.nd, at(90)).await.unwrap(), 0);
    assert_eq!(due_at("on_repeat").await, Some(at(60)));

    // Other troubles, none, and other services wait on.
    for (trouble, minute, service) in [
        (Some(PAUSED), Some(600), w.nd),
        (Some("unreachable"), Some(600), w.nd),
        (None, Some(600), w.nd),
        // Released: never to be checked again.
        (Some(ACCOUNT_UNLISTED), None, w.nd),
        (Some(ACCOUNT_UNLISTED), Some(600), other),
    ] {
        set("on_repeat", trouble, minute, service).await;
        assert_eq!(
            w.db.accounts_listed(w.nd, at(60)).await.unwrap(),
            0,
            "{trouble:?} on {service}"
        );
        assert_eq!(due_at("on_repeat").await, minute.map(at));
    }
    // That one waited only for a listing of its own service.
    assert_eq!(w.db.accounts_listed(other, at(60)).await.unwrap(), 1);
    assert_eq!(due_at("on_repeat").await, Some(at(60)));
}

/// What replaces an edition before its time points to it, and restored it is
/// the one to show again; what was made in its place goes, but for one in
/// the app.
#[tokio::test]
async fn an_edition_can_be_shortened_replaced_and_restored() {
    let w = mixes().await;
    let editions = async || {
        let found = w.db.mix_editions(w.mia, "on_repeat", &w.account).await;
        let found = found.unwrap().unwrap();
        (found.editions, found.current)
    };
    let new = |tracks| NewEdition {
        seed: -7,
        engine_version: 1,
        about: r#"{"a":1}"#,
        tracks,
        keep_earlier: true,
    };
    assert!(w.store("on_repeat", Built::Edition(new("[1,2]")), 0).await);
    let first = editions().await.1.unwrap();
    let shortened = |tracks| Built::Shortened {
        replaces: first,
        about: r#"{"b":1}"#,
        tracks,
    };
    assert!(w.store("on_repeat", shortened("[2]"), 5).await);
    let (all, current) = editions().await;
    let short = all.iter().find(|e| Some(e.id) == current).unwrap();
    assert_eq!((short.replaces, short.shortened), (Some(first), true));
    assert_eq!((short.built_at, short.seed), (all[0].built_at, all[0].seed));
    assert_eq!(
        (short.about.as_str(), short.tracks.as_str()),
        (r#"{"b":1}"#, "[2]")
    );
    assert_eq!((all[0].replaces, all[0].shortened), (None, false));
    // As it was built, not as it was left.
    let last = w.db.last_mix_edition(w.mia, "on_repeat", w.nd).await;
    assert_eq!(last.unwrap().unwrap().id, first);
    // Its playlist is to be written.
    assert!(w.claim(5).await.is_some());

    // The shortened one is in the app by the time another takes its place.
    sqlx::query("UPDATE mix_target SET written_edition_id = edition_id, busy_until = NULL")
        .execute(w.db.pool())
        .await
        .unwrap();
    let instead = Built::Instead {
        replaces: first,
        edition: new("[3]"),
    };
    assert!(w.store("on_repeat", instead, 6).await);
    let (all, current) = editions().await;
    let third = &all[2];
    assert_eq!(current, Some(third.id));
    assert_eq!((third.replaces, third.shortened), (Some(first), false));
    assert_eq!(third.built_at, at(6));

    assert!(w.store("on_repeat", Built::Restored(first), 7).await);
    let (all, current) = editions().await;
    assert_eq!(current, Some(first));
    let ids: Vec<i64> = all.iter().map(|e| e.id).collect();
    assert_eq!(ids, [first, short_id(&all)]);
    assert!(w.claim(7).await.is_some());

    // Neither one that is gone nor one of another mix.
    assert!(!w.store("on_repeat", Built::Restored(999), 8).await);
    assert!(!w.store("your_day", Built::Restored(first), 8).await);
    assert!(!w.store("your_day", shortened("[2]"), 8).await);
    assert_eq!(editions().await.1, Some(first));
}

fn short_id(editions: &[StoredEdition]) -> i64 {
    editions.iter().find(|e| e.shortened).unwrap().id
}

/// A shortened edition outlives the one it was made of.
#[tokio::test]
async fn an_edition_goes_though_another_replaced_it() {
    let w = mixes().await;
    w.build("on_repeat", 0).await;
    let MixEditions { editions: all, .. } =
        w.db.mix_editions(w.mia, "on_repeat", &w.account)
            .await
            .unwrap()
            .unwrap();
    let shortened = Built::Shortened {
        replaces: all[0].id,
        about: "{}",
        tracks: "[]",
    };
    assert!(w.store("on_repeat", shortened, 1).await);
    w.claim(1).await.unwrap();
    sqlx::query("UPDATE mix_target SET written_edition_id = edition_id, busy_until = NULL")
        .execute(w.db.pool())
        .await
        .unwrap();
    w.build("on_repeat", 10 * 24 * 60).await;
    let MixEditions { editions: left, .. } =
        w.db.mix_editions(w.mia, "on_repeat", &w.account)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(left.len(), 2);
    assert_eq!((left[0].replaces, left[0].shortened), (None, true));
}

/// Which edition a statement emptied is known until there is one again, the
/// mix is withdrawn for another reason or is turned off.
#[tokio::test]
async fn the_edition_a_statement_emptied_is_remembered() {
    let w = mixes().await;
    let emptied = async || {
        let found = w.db.mix_editions(w.mia, "on_repeat", &w.account).await;
        let found = found.unwrap().unwrap();
        (found.current, found.emptied)
    };
    w.build("on_repeat", 0).await;
    let first = emptied().await.0.unwrap();
    let empty = Built::Emptied {
        edition: first,
        shortage: "{}",
    };
    assert!(w.store("on_repeat", empty, 1).await);
    assert_eq!(emptied().await, (None, Some(first)));
    assert!(w.store("on_repeat", Built::Restored(first), 2).await);
    assert_eq!(emptied().await, (Some(first), None));
    assert!(w.store("on_repeat", empty, 3).await);
    assert!(w.store("on_repeat", Built::Withdrawn("{}"), 4).await);
    assert_eq!(emptied().await, (None, None));
    assert!(w.store("on_repeat", empty, 5).await);
    for on in [false, true] {
        let set = w.db.set_mix_family(w.mia, &["on_repeat"], on, at(6));
        assert!(set.await.unwrap());
    }
    assert_eq!(emptied().await, (None, None));
}
