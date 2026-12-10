//! Podcast requests: one unit per podcast (no seasons), shared by two
//! members, keyed by iTunes ID and feed hash for the source, removed when
//! the podcasts library lists it only as gone, and a failing feed reported
//! to the admins once.

use super::*;

/// SHA-256 hex of a placeholder feed URL (only the hash is ever stored).
const FEED: &str = "5d41402abc4b2a76b9719d911017c592aa0c3d6f2f6e8b4b7b3b6c2a1d0e9f80";

const STARR_MONITORED: SourceChange = SourceChange {
    added: false,
    monitored: true,
};

struct Podcast {
    abs: i64,
    item: i64,
}

impl Fixture {
    async fn podcast(&self) -> Podcast {
        let abs = instance(&self.db, "audiobookshelf").await;
        let item = item(
            &self.db,
            "INSERT INTO catalog_item (kind, title, poster_path, created_at, updated_at)
             VALUES ('podcast', 'Placeholder Show', 'itunes-ref', ?1, ?1) RETURNING id",
        )
        .await;
        sqlx::query(
            "INSERT INTO catalog_key (catalog_item_id, scheme, value)
             VALUES (?1, 'itunes_podcast', '1000000101'), (?1, 'podcast_feed', ?2)",
        )
        .bind(item)
        .bind(FEED)
        .execute(self.db.pool())
        .await
        .unwrap();
        Podcast { abs, item }
    }

    fn podcasts(p: &Podcast) -> SourceTarget {
        SourceTarget {
            category: Category::Podcasts,
            service_instance_id: p.abs,
            quality_profile_id: 0,
            root_folder_path: "lib-podcasts/folder-1".into(),
            minimum_availability: None,
            metadata_profile_id: None,
        }
    }

    async fn request_podcast(
        &self,
        p: &Podcast,
        member: i64,
        mode: RequestMode,
        actor: Actor<'_>,
    ) -> Result<Created, DbError> {
        let source = Self::podcasts(p);
        self.db
            .create_request(
                &NewRequest {
                    member_id: member,
                    catalog_item_id: p.item,
                    follow: RequestFollow::No,
                    units: &[Unit {
                        catalog_item_id: p.item,
                        season_number: None,
                    }],
                    mode,
                    source: &source,
                },
                actor,
                t0(),
            )
            .await
    }

    async fn approve_podcast(&self, p: &Podcast, id: i64, member: i64) -> DecisionOutcome {
        self.db
            .approve_requests(
                &[DecisionTarget {
                    request_id: id,
                    member_id: member,
                }],
                &[Self::podcasts(p)],
                ADMIN,
                t0(),
            )
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn a_podcast_is_one_unit_two_members_share() {
    let f = fixture().await;
    let p = f.podcast().await;
    let mia = f
        .request_podcast(&p, f.mia, RequestMode::Approval, MIA)
        .await
        .unwrap();
    assert_eq!(mia.state, RequestState::PendingApproval);
    let facts = f.db.unit_facts(p.item, f.mia).await.unwrap();
    assert_eq!(facts.len(), 1, "{facts:?}");
    assert!(facts[0].mine && facts[0].open_requests);
    assert_eq!(facts[0].season_number, None);
    assert_eq!(facts[0].acquisition, None);
    // Noah sees someone asked, not who.
    let theirs = f.db.unit_facts(p.item, f.noah).await.unwrap();
    assert!(!theirs[0].mine && theirs[0].open_requests);

    let outcome = f.approve_podcast(&p, mia.request_id, f.mia).await;
    assert!(outcome.submit);
    // Noah attaches to the running acquisition: approved at once.
    let noah = f
        .request_podcast(&p, f.noah, RequestMode::Approval, NOAH)
        .await
        .unwrap();
    assert_eq!(noah.state, RequestState::Approved);
    let acquisitions = f.acquisitions().await;
    assert_eq!(acquisitions.len(), 1);
    assert_eq!(acquisitions[0].requests, 2);
    assert_eq!(acquisitions[0].category, Category::Podcasts);

    // The source gets the podcast by iTunes ID and feed hash.
    let due = f.db.due_submissions(t0()).await.unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].itunes_podcast, Some(1_000_000_101));
    assert_eq!(due[0].podcast_feed.as_deref(), Some(FEED));
    assert_eq!(due[0].season_number, None);
    assert_eq!(due[0].category, Category::Podcasts);
    assert_eq!(due[0].root_folder_path, "lib-podcasts/folder-1");
    // It keeps the library and folder it was approved for, whatever the
    // settings say later.
    assert_eq!(
        f.db.acquisition_podcast_folder(due[0].acquisition_id)
            .await
            .unwrap(),
        Some(("lib-podcasts".to_owned(), "folder-1".to_owned()))
    );

    // The member's request names the podcast by its iTunes ID.
    let mine =
        f.db.list_requests(RequestFilter {
            member_id: Some(f.mia),
            ..RequestFilter::default()
        })
        .await
        .unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].kind, ItemKind::Podcast);
    assert_eq!(mine[0].itunes_podcast, Some(1_000_000_101));
    assert_eq!(mine[0].poster_path.as_deref(), Some("itunes-ref"));
}

#[tokio::test]
async fn a_rejected_podcast_stays_rejected_and_waits_for_an_admin_again() {
    let f = fixture().await;
    let p = f.podcast().await;
    let first = f
        .request_podcast(&p, f.mia, RequestMode::Auto, MIA)
        .await
        .unwrap();
    // Withdrawing is for pending requests; an auto request is approved.
    assert_eq!(first.state, RequestState::Approved);
    f.db.revoke_requests(
        &[DecisionTarget {
            request_id: first.request_id,
            member_id: f.mia,
        }],
        "not this one",
        ADMIN,
        t0(),
    )
    .await
    .unwrap();
    // Asked again: even in auto mode it waits for an admin now.
    let again = f
        .request_podcast(&p, f.mia, RequestMode::Auto, MIA)
        .await
        .unwrap();
    assert_eq!(again.state, RequestState::PendingApproval);
    f.db.withdraw_request(f.mia, again.request_id, MIA, t0())
        .await
        .unwrap();
    assert_eq!(f.state(again.request_id).await, RequestState::Cancelled);
}

/// A podcasts consume role on `abs` listing the podcast as gone.
async fn podcast_gone_from_audiobookshelf(f: &Fixture, p: &Podcast) {
    sqlx::query(
        "INSERT INTO service_role (category, kind, service_instance_id, created_at, updated_at)
         VALUES ('podcasts', 'consume', ?1, ?2, ?2)",
    )
    .bind(p.abs)
    .bind(ts(t0()))
    .execute(f.db.pool())
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO inventory (service_instance_id, natural_key, kind, remote_id,
             title, last_seen, missing_runs, gone_since)
         VALUES (?1, 'podcast:itunes:1000000101', 'podcast', 'x', 'Placeholder Show', ?2, 2, ?2)",
    )
    .bind(p.abs)
    .bind(ts(t0()))
    .execute(f.db.pool())
    .await
    .unwrap();
}

async fn available_podcast(f: &Fixture, p: &Podcast) -> i64 {
    f.request_podcast(p, f.mia, RequestMode::Auto, MIA)
        .await
        .unwrap();
    let id = f.acquisitions().await[0].id;
    f.db.record_submitted(
        id,
        Some("li-1"),
        SourceChange {
            added: true,
            monitored: true,
        },
        SYSTEM,
        t0(),
    )
    .await
    .unwrap();
    let available = Observed {
        state: AcquisitionState::Available,
        progress: Some(1.0),
        message: None,
        stage: None,
    };
    f.db.record_observed(id, &available, SYSTEM, t0())
        .await
        .unwrap();
    id
}

#[tokio::test]
async fn a_podcast_gone_from_the_library_is_a_removal_candidate() {
    let f = fixture().await;
    let p = f.podcast().await;
    let id = available_podcast(&f, &p).await;
    // Looked at when it became available: due after the recheck interval.
    let later = t0() + REMOVAL_RECHECK;
    assert_eq!(f.db.removal_candidates(later).await.unwrap().len(), 0);
    podcast_gone_from_audiobookshelf(&f, &p).await;
    assert_eq!(f.db.removal_candidates(t0()).await.unwrap().len(), 0);
    let candidates = f.db.removal_candidates(later).await.unwrap();
    assert_eq!(candidates.len(), 1, "{candidates:?}");
    assert_eq!(candidates[0].acquisition_id, id);
    assert_eq!(candidates[0].itunes_podcast, Some(1_000_000_101));
    assert_eq!(candidates[0].podcast_feed.as_deref(), Some(FEED));
    // Listed as present again (under its feed): no longer a candidate.
    sqlx::query(
        "INSERT INTO inventory (service_instance_id, natural_key, kind, remote_id,
             title, last_seen, missing_runs, present_since)
         VALUES (?1, ?2, 'podcast', 'y', 'Placeholder Show', ?3, 0, ?3)",
    )
    .bind(p.abs)
    .bind(format!("podcast:feed:{FEED}"))
    .bind(ts(t0()))
    .execute(f.db.pool())
    .await
    .unwrap();
    assert_eq!(f.db.removal_candidates(later).await.unwrap().len(), 0);
}

#[tokio::test]
async fn a_failing_feed_is_told_to_the_admins_once() {
    let f = fixture().await;
    let p = f.podcast().await;
    let id = available_podcast(&f, &p).await;
    // Looked at when it became available, then after each recheck interval.
    assert_eq!(
        f.db.podcast_feed_checks(t0()).await.unwrap(),
        [] as [SyncUnit; 0]
    );
    assert!(!f.db.has_podcast_feed_checks(t0()).await.unwrap());
    let first = t0() + REMOVAL_RECHECK;
    // Enough to schedule the sync on its own.
    assert!(f.db.has_podcast_feed_checks(first).await.unwrap());
    let due = f.db.podcast_feed_checks(first).await.unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].acquisition_id, id);
    f.db.record_feed_check(id, false, first).await.unwrap();
    assert_eq!(
        f.db.podcast_feed_checks(first).await.unwrap(),
        [] as [SyncUnit; 0]
    );
    let later = first + REMOVAL_RECHECK;
    assert_eq!(f.db.podcast_feed_checks(later).await.unwrap().len(), 1);
    let admin_notes = || async {
        let (n,): (i64,) = sqlx::query_as(
            "SELECT count(*) FROM notification
             WHERE member_id IS NULL AND kind = 'acquisition_failed'",
        )
        .fetch_one(f.db.pool())
        .await
        .unwrap();
        n
    };
    assert_eq!(admin_notes().await, 0);
    f.db.record_feed_check(id, true, later).await.unwrap();
    f.db.record_feed_check(id, true, later + REMOVAL_RECHECK)
        .await
        .unwrap();
    assert_eq!(admin_notes().await, 1);
    // Still available: the member keeps listening to what is there.
    assert_eq!(f.acquisitions().await[0].state, AcquisitionState::Available);

    // Starr's own stop turned auto-download off: never looked at.
    sqlx::query("UPDATE acquisition SET stopped_at = ?1 WHERE id = ?2")
        .bind(ts(t0()))
        .bind(id)
        .execute(f.db.pool())
        .await
        .unwrap();
    let much_later = later + REMOVAL_RECHECK * 4;
    assert_eq!(
        f.db.podcast_feed_checks(much_later).await.unwrap(),
        [] as [SyncUnit; 0]
    );
    assert!(!f.db.has_podcast_feed_checks(much_later).await.unwrap());
}

#[tokio::test]
async fn a_check_racing_starrs_own_stop_tells_nobody() {
    let f = fixture().await;
    let p = f.podcast().await;
    let id = available_podcast(&f, &p).await;
    let at = t0() + REMOVAL_RECHECK;
    assert_eq!(f.db.podcast_feed_checks(at).await.unwrap().len(), 1);
    // Meanwhile the member gave it up and the stop is under way.
    sqlx::query("UPDATE acquisition SET stop_requested_at = ?1 WHERE id = ?2")
        .bind(ts(at))
        .bind(id)
        .execute(f.db.pool())
        .await
        .unwrap();
    f.db.record_feed_check(id, true, at).await.unwrap();
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM notification WHERE member_id IS NULL")
        .fetch_one(f.db.pool())
        .await
        .unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn a_request_after_starrs_own_stop_asks_for_the_auto_download_again() {
    let f = fixture().await;
    let p = f.podcast().await;
    let id = available_podcast(&f, &p).await;
    let first = f.db.list_requests(RequestFilter::default()).await.unwrap()[0].id;
    f.db.revoke_requests(
        &[DecisionTarget {
            request_id: first,
            member_id: f.mia,
        }],
        "not now",
        ADMIN,
        t0(),
    )
    .await
    .unwrap();
    assert!(f.acquisitions().await[0].stop_pending);
    assert!(f.db.unit_facts(p.item, f.noah).await.unwrap()[0].fetch_stopped);
    assert!(!f.db.record_stopped(id, true, t0()).await.unwrap());
    let facts = f.db.unit_facts(p.item, f.noah).await.unwrap();
    assert!(facts[0].fetch_stopped, "{facts:?}");

    // Noah asks: his mode decides, and the approval starts it over.
    let noah = f
        .request_podcast(&p, f.noah, RequestMode::Approval, NOAH)
        .await
        .unwrap();
    assert_eq!(noah.state, RequestState::PendingApproval);
    assert!(f.approve_podcast(&p, noah.request_id, f.noah).await.submit);
    let acquisition = &f.acquisitions().await[0];
    assert_eq!(acquisition.id, id);
    assert_eq!(acquisition.state, AcquisitionState::Pending);
    // Starr's until a submit turned the auto-download back on.
    assert!(acquisition.stopped_at.is_some());
    f.db.record_submitted(id, Some("li-1"), STARR_MONITORED, SYSTEM, t0())
        .await
        .unwrap();
    assert_eq!(f.acquisitions().await[0].stopped_at, None);
    assert!(!f.db.unit_facts(p.item, f.noah).await.unwrap()[0].fetch_stopped);
}

#[tokio::test]
async fn a_stop_that_found_the_auto_download_off_leaves_it_to_whoever_did_that() {
    let f = fixture().await;
    let p = f.podcast().await;
    let id = available_podcast(&f, &p).await;
    let first = f.db.list_requests(RequestFilter::default()).await.unwrap()[0].id;
    f.db.revoke_requests(
        &[DecisionTarget {
            request_id: first,
            member_id: f.mia,
        }],
        "not now",
        ADMIN,
        t0(),
    )
    .await
    .unwrap();
    assert!(!f.db.record_stopped(id, false, t0()).await.unwrap());
    let acquisition = &f.acquisitions().await[0];
    assert_eq!(acquisition.stopped_at, None);
    assert!(!f.db.unit_facts(p.item, f.noah).await.unwrap()[0].fetch_stopped);
    assert!(matches!(
        f.request_podcast(&p, f.noah, RequestMode::Auto, NOAH).await,
        Err(DbError::AlreadyAvailable)
    ));
}

#[tokio::test]
async fn an_approval_racing_starrs_own_stop_turns_the_auto_download_back_on() {
    let f = fixture().await;
    let p = f.podcast().await;
    let id = available_podcast(&f, &p).await;
    let first = f.db.list_requests(RequestFilter::default()).await.unwrap()[0].id;
    f.db.revoke_requests(
        &[DecisionTarget {
            request_id: first,
            member_id: f.mia,
        }],
        "not now",
        ADMIN,
        t0(),
    )
    .await
    .unwrap();
    // The stop is on its way when Noah's request is approved: it stays
    // available (nothing to submit) and the stop is called off...
    let noah = f
        .request_podcast(&p, f.noah, RequestMode::Auto, NOAH)
        .await
        .unwrap();
    assert_eq!(noah.state, RequestState::Available);
    // ...but it went out anyway: the auto-download is turned on again.
    assert!(f.db.record_stopped(id, true, t0()).await.unwrap());
    let acquisition = &f.acquisitions().await[0];
    assert_eq!(acquisition.state, AcquisitionState::Pending);
    assert_eq!(f.db.due_submissions(t0()).await.unwrap().len(), 1);
}
