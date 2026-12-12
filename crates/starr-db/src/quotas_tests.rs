#![allow(clippy::unwrap_used)]

use chrono::TimeDelta;
use starr_core::adapters::SecretClass;
use starr_core::members::{Entitlement, RequestMode};
use starr_core::quotas::OverQuota;
use starr_core::requests::RequestState;

use super::*;
use crate::members::NewMember;
use crate::requests::{
    Actor, Created, DecisionTarget, EventTrigger, NewRequest, RequestFollow, SourceTarget, Unit,
};
use crate::services::{NewServiceInstance, StoredCredential};
use crate::test_support::{keys_from_columns, t0};

const MEMBER: Actor<'static> = Actor {
    trigger: EventTrigger::Member,
    name: "mia",
};
const ADMIN: Actor<'static> = Actor {
    trigger: EventTrigger::Admin,
    name: "root",
};

struct Fixture {
    db: Database,
    mia: i64,
    noah: i64,
    radarr: i64,
    sonarr: i64,
    movies: Vec<i64>,
    series: i64,
    /// Season items by number 1..=5.
    seasons: Vec<i64>,
}

async fn member(db: &Database, name: &str) -> i64 {
    db.create_member(
        &NewMember {
            username: name,
            email: &format!("{name}@example.com"),
            display_name: name,
            password_hash: None,
        },
        &[] as &[Entitlement],
        t0(),
    )
    .await
    .unwrap()
}

async fn instance(db: &Database, adapter_type: &str) -> i64 {
    db.create_service(
        &NewServiceInstance {
            adapter_type,
            name: adapter_type,
            base_url: "http://x",
            public_url: None,
            credential: &StoredCredential {
                ciphertext: b"c".to_vec(),
                recipient: "age1x".to_owned(),
                class: SecretClass::ServiceCredential,
            },
        },
        t0(),
    )
    .await
    .unwrap()
    .id
}

async fn item(db: &Database, sql: String) -> i64 {
    let (id,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(ts(t0()))
        .fetch_one(db.pool())
        .await
        .unwrap();
    id
}

async fn fixture() -> Fixture {
    let db = Database::open_in_memory().await.unwrap();
    let mia = member(&db, "mia").await;
    let noah = member(&db, "noah").await;
    let radarr = instance(&db, "radarr").await;
    let sonarr = instance(&db, "sonarr").await;
    let mut movies = Vec::new();
    for n in 1..=8 {
        movies.push(
            item(
                &db,
                format!(
                    "INSERT INTO catalog_item (kind, tmdb_id, title, year, created_at, updated_at)
                     VALUES ('movie', {n}, 'Movie {n}', 2000, ?1, ?1) RETURNING id"
                ),
            )
            .await,
        );
    }
    let series = item(
        &db,
        "INSERT INTO catalog_item (kind, tmdb_id, tvdb_id, title, created_at, updated_at)
         VALUES ('series', 1399, 121361, 'Series S', ?1, ?1) RETURNING id"
            .to_owned(),
    )
    .await;
    let mut seasons = Vec::new();
    for n in 1..=5 {
        seasons.push(
            item(
                &db,
                format!(
                    "INSERT INTO catalog_item (kind, parent_id, season_number, title,
                         created_at, updated_at)
                     VALUES ('season', {series}, {n}, 'Season {n}', ?1, ?1) RETURNING id"
                ),
            )
            .await,
        );
    }
    keys_from_columns(&db).await;
    Fixture {
        db,
        mia,
        noah,
        radarr,
        sonarr,
        movies,
        series,
        seasons,
    }
}

fn q(limit: i64, days: i64) -> Quota {
    Quota::new(limit, days).unwrap()
}

fn day(n: i64) -> DateTime<Utc> {
    t0() + TimeDelta::days(n)
}

impl Fixture {
    fn movie_source(&self) -> SourceTarget {
        SourceTarget {
            category: Category::Movies,
            service_instance_id: self.radarr,
            quality_profile_id: 4,
            root_folder_path: "/movies".into(),
            minimum_availability: None,
            metadata_profile_id: None,
        }
    }

    /// `member` asks for movie `n` (index into `movies`) at `at`.
    async fn movie(&self, member: i64, n: usize, mode: RequestMode, at: DateTime<Utc>) -> Created {
        let source = self.movie_source();
        self.db
            .create_request(
                &NewRequest {
                    member_id: member,
                    catalog_item_id: self.movies[n],
                    follow: RequestFollow::No,
                    units: &[Unit {
                        catalog_item_id: self.movies[n],
                        season_number: None,
                    }],
                    mode,
                    source: &source,
                },
                MEMBER,
                at,
            )
            .await
            .unwrap()
    }

    async fn seasons(&self, member: i64, numbers: &[u32], at: DateTime<Utc>) -> Created {
        let source = SourceTarget {
            category: Category::Series,
            service_instance_id: self.sonarr,
            quality_profile_id: 6,
            root_folder_path: "/tv".into(),
            minimum_availability: None,
            metadata_profile_id: None,
        };
        let units: Vec<Unit> = numbers
            .iter()
            .map(|n| Unit {
                catalog_item_id: self.seasons[*n as usize - 1],
                season_number: Some(*n),
            })
            .collect();
        self.db
            .create_request(
                &NewRequest {
                    member_id: member,
                    catalog_item_id: self.series,
                    follow: RequestFollow::No,
                    units: &units,
                    mode: RequestMode::Auto,
                    source: &source,
                },
                MEMBER,
                at,
            )
            .await
            .unwrap()
    }

    async fn usage(&self, member: i64, category: Category, at: DateTime<Utc>) -> QuotaUsage {
        self.db.quota_usage(member, category, at).await.unwrap()
    }

    /// Decisions of the request's items, in order.
    async fn decisions(&self, request: i64) -> Vec<String> {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT decision FROM request_item WHERE request_id = ? ORDER BY id")
                .bind(request)
                .fetch_all(self.db.pool())
                .await
                .unwrap();
        rows.into_iter().map(|(d,)| d).collect()
    }
}

#[tokio::test]
async fn quotas_default_to_unlimited_and_resolve_override_then_default() {
    let f = fixture().await;
    for category in Category::ALL {
        assert_eq!(f.db.category_quota(category).await.unwrap(), None);
        assert_eq!(
            f.db.member_quota(f.mia, category).await.unwrap(),
            QuotaOverride::Inherit
        );
        let usage = f.usage(f.mia, category, t0()).await;
        assert_eq!(
            (usage.quota, usage.used, usage.next_free_at),
            (None, 0, None)
        );
    }

    // A category switched on with the operator statement keeps it valid.
    f.db.enable_with_statement(Category::Adult, "root", t0())
        .await
        .unwrap();
    f.db.set_category_quota(Category::Adult, Some(q(5, 7)))
        .await
        .unwrap();
    let adult = f.db.category_state(Category::Adult).await.unwrap();
    assert!(adult.enabled_with_statement());

    f.db.set_category_quota(Category::Movies, Some(q(5, 7)))
        .await
        .unwrap();
    assert_eq!(
        f.db.category_quota(Category::Movies).await.unwrap(),
        Some(q(5, 7))
    );
    assert_eq!(
        f.usage(f.mia, Category::Movies, t0()).await.quota,
        Some(q(5, 7))
    );
    // Other categories keep theirs.
    assert_eq!(f.db.category_quota(Category::Series).await.unwrap(), None);

    f.db.set_member_quota(f.mia, Category::Movies, QuotaOverride::Unlimited, t0())
        .await
        .unwrap();
    assert_eq!(f.usage(f.mia, Category::Movies, t0()).await.quota, None);
    assert_eq!(
        f.usage(f.noah, Category::Movies, t0()).await.quota,
        Some(q(5, 7)),
        "Noah still inherits"
    );
    let own = QuotaOverride::Limited(q(2, 30));
    f.db.set_member_quota(f.mia, Category::Movies, own, t0())
        .await
        .unwrap();
    assert_eq!(
        f.db.member_quota(f.mia, Category::Movies).await.unwrap(),
        own
    );
    assert_eq!(
        f.usage(f.mia, Category::Movies, t0()).await.quota,
        Some(q(2, 30))
    );
    // An override without a category default applies as well.
    f.db.set_member_quota(f.mia, Category::Series, own, t0())
        .await
        .unwrap();
    assert_eq!(
        f.usage(f.mia, Category::Series, t0()).await.quota,
        Some(q(2, 30))
    );

    // Editing entitlements keeps the member's quota settings, and setting a
    // quota leaves "on since" alone.
    let (since,): (String,) = sqlx::query_as(
        "SELECT updated_at FROM entitlement WHERE member_id = ? AND category = 'movies'",
    )
    .bind(f.mia)
    .fetch_one(f.db.pool())
    .await
    .unwrap();
    assert_eq!(since, ts(t0()));
    let mut entitlements = f.db.entitlements(f.mia).await.unwrap();
    for e in &mut entitlements {
        e.request_mode = RequestMode::Auto;
    }
    f.db.replace_entitlements(f.mia, &entitlements, day(1))
        .await
        .unwrap();
    assert_eq!(
        f.db.member_quota(f.mia, Category::Movies).await.unwrap(),
        own
    );
    assert_eq!(
        f.db.member_quota(f.mia, Category::Series).await.unwrap(),
        own
    );

    // Back to inherit; unlimited again for the category.
    f.db.set_member_quota(f.mia, Category::Movies, QuotaOverride::Inherit, t0())
        .await
        .unwrap();
    assert_eq!(
        f.usage(f.mia, Category::Movies, t0()).await.quota,
        Some(q(5, 7))
    );
    f.db.set_category_quota(Category::Movies, None)
        .await
        .unwrap();
    assert_eq!(f.usage(f.mia, Category::Movies, t0()).await.quota, None);
}

#[tokio::test]
async fn a_member_without_an_entitlement_row_gets_one_for_the_override() {
    let f = fixture().await;
    sqlx::query("DELETE FROM entitlement WHERE member_id = ? AND category = 'podcasts'")
        .bind(f.mia)
        .execute(f.db.pool())
        .await
        .unwrap();
    assert_eq!(
        f.db.member_quota(f.mia, Category::Podcasts).await.unwrap(),
        QuotaOverride::Inherit
    );
    f.db.set_member_quota(f.mia, Category::Podcasts, QuotaOverride::Unlimited, t0())
        .await
        .unwrap();
    assert_eq!(
        f.db.member_quota(f.mia, Category::Podcasts).await.unwrap(),
        QuotaOverride::Unlimited
    );
    let e = f.db.entitlements(f.mia).await.unwrap();
    let podcasts = e.iter().find(|e| e.category == Category::Podcasts).unwrap();
    assert_eq!(*podcasts, Entitlement::default_for(Category::Podcasts));
}

#[tokio::test]
async fn the_schema_refuses_invalid_quotas() {
    let f = fixture().await;
    for sql in [
        "UPDATE category SET quota_limit = 0, quota_days = 7 WHERE name = 'movies'",
        "UPDATE category SET quota_limit = 1000, quota_days = 7 WHERE name = 'movies'",
        "UPDATE category SET quota_limit = 5, quota_days = 366 WHERE name = 'movies'",
        "UPDATE category SET quota_limit = 5 WHERE name = 'movies'",
        "UPDATE entitlement SET quota_days = 7",
        "UPDATE entitlement SET quota_unlimited = 1, quota_limit = 5, quota_days = 7",
        "UPDATE entitlement SET quota_unlimited = 2",
    ] {
        assert!(
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .execute(f.db.pool())
                .await
                .is_err(),
            "{sql}"
        );
    }
}

#[tokio::test]
async fn usage_counts_own_new_units_in_the_rolling_window() {
    let f = fixture().await;
    f.db.set_category_quota(Category::Movies, Some(q(3, 7)))
        .await
        .unwrap();
    // Noah starts movie 0; Mia attaching to it costs her nothing.
    f.movie(f.noah, 0, RequestMode::Auto, t0()).await;
    f.movie(f.mia, 0, RequestMode::Auto, t0()).await;
    assert_eq!(f.usage(f.mia, Category::Movies, t0()).await.used, 0);
    assert_eq!(f.usage(f.noah, Category::Movies, t0()).await.used, 1);

    // Pending (approval mode) and approved units count, from their request.
    f.movie(f.mia, 1, RequestMode::Approval, t0()).await;
    f.movie(f.mia, 2, RequestMode::Auto, day(1)).await;
    let usage = f.usage(f.mia, Category::Movies, day(1)).await;
    assert_eq!((usage.used, usage.next_free_at), (2, None));

    // Rejected, withdrawn and revoked units do not.
    let rejected = f.movie(f.mia, 3, RequestMode::Approval, day(1)).await;
    let withdrawn = f.movie(f.mia, 4, RequestMode::Approval, day(1)).await;
    let revoked = f.movie(f.mia, 5, RequestMode::Approval, day(1)).await;
    assert_eq!(f.usage(f.mia, Category::Movies, day(1)).await.used, 5);
    let target = |request_id| DecisionTarget {
        request_id,
        member_id: f.mia,
    };
    f.db.reject_requests(&[target(rejected.request_id)], "No", ADMIN, day(1))
        .await
        .unwrap();
    f.db.withdraw_request(f.mia, withdrawn.request_id, MEMBER, day(1))
        .await
        .unwrap();
    f.db.approve_requests(
        &[target(revoked.request_id)],
        &[f.movie_source()],
        ADMIN,
        day(1),
    )
    .await
    .unwrap();
    f.db.revoke_requests(&[target(revoked.request_id)], "No", ADMIN, day(1))
        .await
        .unwrap();
    let usage = f.usage(f.mia, Category::Movies, day(1)).await;
    assert_eq!(usage.used, 2);
    assert_eq!(usage.next_free_at, None, "one more fits");

    // Removed after it was there: still counted (it was downloaded).
    f.movie(f.mia, 6, RequestMode::Auto, day(2)).await;
    sqlx::query(
        "UPDATE request_item SET decision = 'removed', ended_at = ?
         WHERE member_id = ? AND catalog_item_id = ?",
    )
    .bind(ts(day(3)))
    .bind(f.mia)
    .bind(f.movies[6])
    .execute(f.db.pool())
    .await
    .unwrap();
    let usage = f.usage(f.mia, Category::Movies, day(3)).await;
    assert_eq!(usage.used, 3);
    // Full: the slot of the oldest (day 0) frees a week later.
    assert_eq!(usage.next_free_at, Some(day(7)));
    // Other categories and members are not affected.
    assert_eq!(f.usage(f.mia, Category::Series, day(3)).await.used, 0);

    // Window edges: a unit leaves the window exactly D days after its
    // request.
    let just_before = day(7) - TimeDelta::milliseconds(1);
    assert_eq!(f.usage(f.mia, Category::Movies, just_before).await.used, 3);
    let usage = f.usage(f.mia, Category::Movies, day(7)).await;
    assert_eq!((usage.used, usage.next_free_at), (2, None));
    assert_eq!(f.usage(f.mia, Category::Movies, day(8)).await.used, 1);
    assert_eq!(f.usage(f.mia, Category::Movies, day(9)).await.used, 0);
}

#[tokio::test]
async fn over_quota_an_auto_request_waits_for_an_admin() {
    let f = fixture().await;
    f.db.set_category_quota(Category::Movies, Some(q(5, 7)))
        .await
        .unwrap();
    for n in 0..5 {
        let created = f.movie(f.noah, n, RequestMode::Auto, day(0)).await;
        assert_eq!(created.state, RequestState::Approved, "movie {n}");
    }
    // The sixth within the week waits; nothing is refused.
    let sixth = f.movie(f.noah, 5, RequestMode::Auto, day(1)).await;
    assert_eq!(sixth.state, RequestState::PendingApproval);
    assert!(!sixth.submit);
    let usage = f.usage(f.noah, Category::Movies, day(1)).await;
    // Two of the first five must leave the window before one more fits.
    assert_eq!((usage.used, usage.next_free_at), (6, Some(day(7))));

    // Attaching to a running acquisition is approved over quota too.
    f.movie(f.mia, 6, RequestMode::Auto, day(1)).await;
    let attached = f.movie(f.noah, 6, RequestMode::Auto, day(1)).await;
    assert_eq!(attached.state, RequestState::Approved);
    assert_eq!(f.usage(f.noah, Category::Movies, day(1)).await.used, 6);

    // A trusted member is exempt.
    f.db.set_member_quota(f.noah, Category::Movies, QuotaOverride::Unlimited, day(1))
        .await
        .unwrap();
    assert_eq!(
        f.movie(f.noah, 7, RequestMode::Auto, day(1)).await.state,
        RequestState::Approved
    );
    // A week after the first five, slots are free again.
    f.db.set_member_quota(f.noah, Category::Movies, QuotaOverride::Inherit, day(1))
        .await
        .unwrap();
    assert_eq!(f.usage(f.noah, Category::Movies, day(7)).await.used, 2);
}

/// The over-quota markers of a request's items, in order.
async fn markers(db: &Database, request: i64) -> Vec<Option<OverQuota>> {
    db.get_request(request)
        .await
        .unwrap()
        .unwrap()
        .items
        .into_iter()
        .map(|i| i.over_quota)
        .collect()
}

#[tokio::test]
async fn an_item_held_by_the_quota_says_so() {
    let f = fixture().await;
    f.db.set_category_quota(Category::Movies, Some(q(2, 7)))
        .await
        .unwrap();
    let first = f.movie(f.noah, 0, RequestMode::Auto, day(0)).await;
    f.movie(f.noah, 1, RequestMode::Auto, day(0)).await;
    // Within the quota: no marker.
    assert_eq!(markers(&f.db, first.request_id).await, [None]);

    // The third waits because of the quota, with the usage then.
    let third = f.movie(f.noah, 2, RequestMode::Auto, day(1)).await;
    assert_eq!(third.state, RequestState::PendingApproval);
    let over = |used| {
        Some(OverQuota {
            used,
            limit: 2,
            days: 7,
        })
    };
    assert_eq!(markers(&f.db, third.request_id).await, [over(2)]);
    // A pending item counts: the next one is further over.
    let fourth = f.movie(f.noah, 3, RequestMode::Auto, day(1)).await;
    assert_eq!(markers(&f.db, fourth.request_id).await, [over(3)]);

    // Attaching is approved over quota and carries no marker.
    f.movie(f.mia, 4, RequestMode::Auto, day(1)).await;
    let attached = f.movie(f.noah, 4, RequestMode::Auto, day(1)).await;
    assert_eq!(attached.state, RequestState::Approved);
    assert_eq!(markers(&f.db, attached.request_id).await, [None]);

    // In mode `approval` it would wait anyway: no marker.
    let approval = f.movie(f.noah, 5, RequestMode::Approval, day(1)).await;
    assert_eq!(approval.state, RequestState::PendingApproval);
    assert_eq!(markers(&f.db, approval.request_id).await, [None]);

    // Approving keeps the marker: why it waited stays readable.
    f.db.approve_requests(
        &[DecisionTarget {
            request_id: third.request_id,
            member_id: f.noah,
        }],
        &[f.movie_source()],
        ADMIN,
        day(2),
    )
    .await
    .unwrap();
    assert_eq!(markers(&f.db, third.request_id).await, [over(2)]);
}

#[tokio::test]
async fn only_the_items_over_the_quota_are_marked() {
    let f = fixture().await;
    f.db.set_category_quota(Category::Series, Some(q(1, 30)))
        .await
        .unwrap();
    let created = f.seasons(f.mia, &[1, 2, 3], t0()).await;
    let over = |used| {
        Some(OverQuota {
            used,
            limit: 1,
            days: 30,
        })
    };
    assert_eq!(
        markers(&f.db, created.request_id).await,
        [None, over(1), over(2)]
    );
}

/// The over-quota usage the admin notification about `request` names.
async fn notified_quota(db: &Database, request: i64) -> Option<OverQuota> {
    db.list_notifications(crate::notifications::Stream::Admin, None, 100)
        .await
        .unwrap()
        .into_iter()
        .find(|n| n.payload.request_id == Some(request))
        .unwrap()
        .payload
        .quota
}

#[tokio::test]
async fn the_notification_names_the_quota_only_when_it_alone_holds_the_request() {
    let f = fixture().await;
    f.db.set_category_quota(Category::Series, Some(q(1, 30)))
        .await
        .unwrap();
    f.seasons(f.noah, &[5], t0()).await;
    // Both seasons are held by the quota: the least used one is named.
    let held = f.seasons(f.noah, &[1, 2], t0()).await;
    assert_eq!(
        notified_quota(&f.db, held.request_id).await,
        Some(OverQuota {
            used: 1,
            limit: 1,
            days: 30,
        })
    );

    // Mia was refused season 3: asking again waits for an admin whatever
    // the quota, so it carries no marker, and the notification of a
    // request mixing it with a season the quota holds names no quota.
    f.db.set_category_quota(Category::Series, None)
        .await
        .unwrap();
    let refused = f.seasons(f.mia, &[3], t0()).await;
    f.db.revoke_requests(
        &[DecisionTarget {
            request_id: refused.request_id,
            member_id: f.mia,
        }],
        "No",
        ADMIN,
        day(1),
    )
    .await
    .unwrap();
    f.db.set_category_quota(Category::Series, Some(q(1, 30)))
        .await
        .unwrap();
    let mixed = f.seasons(f.mia, &[3, 4], day(1)).await;
    assert_eq!(
        f.decisions(mixed.request_id).await,
        ["pending_approval", "pending_approval"]
    );
    let over = Some(OverQuota {
        used: 1,
        limit: 1,
        days: 30,
    });
    assert_eq!(markers(&f.db, mixed.request_id).await, [None, over]);
    assert_eq!(notified_quota(&f.db, mixed.request_id).await, None);
}

#[tokio::test]
async fn units_of_one_request_are_admitted_in_order() {
    let f = fixture().await;
    f.db.set_category_quota(Category::Series, Some(q(2, 7)))
        .await
        .unwrap();
    // Noah starts season 2: Mia attaches to it for free.
    f.seasons(f.noah, &[2], t0()).await;
    let created = f.seasons(f.mia, &[1, 2, 3], t0()).await;
    assert_eq!(
        f.decisions(created.request_id).await,
        ["approved", "approved", "approved"],
        "season 2 attached, 1 and 3 fill the quota"
    );
    let usage = f.usage(f.mia, Category::Series, t0()).await;
    assert_eq!(usage.used, 2);

    // Noah has used one; of two new seasons the second waits.
    let created = f.seasons(f.noah, &[4, 5], t0()).await;
    assert_eq!(
        f.decisions(created.request_id).await,
        ["approved", "pending_approval"]
    );
    assert_eq!(created.state, RequestState::PendingApproval);
    assert_eq!(f.usage(f.noah, Category::Series, t0()).await.used, 3);
}

#[tokio::test]
async fn the_migration_marks_earlier_attachments() {
    let f = fixture().await;
    f.movie(f.noah, 0, RequestMode::Auto, t0()).await;
    // Mia attaches a day later; then asks for a new one.
    f.movie(f.mia, 0, RequestMode::Auto, day(1)).await;
    f.movie(f.mia, 1, RequestMode::Auto, day(1)).await;
    // A request whose acquisition failed and that Mia's request restarted
    // is not an attachment.
    f.movie(f.noah, 2, RequestMode::Auto, t0()).await;
    sqlx::query(
        "UPDATE acquisition SET state = 'failed', last_error = 'x' WHERE catalog_item_id = ?",
    )
    .bind(f.movies[2])
    .execute(f.db.pool())
    .await
    .unwrap();
    f.movie(f.mia, 2, RequestMode::Auto, day(1)).await;
    // One request attaching to season 1 and restarting season 2; another
    // attaching to seasons 3 and 4.
    f.seasons(f.noah, &[1, 2], t0()).await;
    sqlx::query(
        "UPDATE acquisition SET state = 'failed', last_error = 'x' WHERE catalog_item_id = ?",
    )
    .bind(f.seasons[1])
    .execute(f.db.pool())
    .await
    .unwrap();
    f.seasons(f.mia, &[1, 2], day(1)).await;
    f.seasons(f.noah, &[3, 4], t0()).await;
    f.seasons(f.mia, &[3, 4], day(1)).await;
    let marked = || async {
        let rows: Vec<(i64, i64, bool)> = sqlx::query_as(
            "SELECT member_id, catalog_item_id, attached FROM request_item ORDER BY id",
        )
        .fetch_all(f.db.pool())
        .await
        .unwrap();
        rows
    };
    let written = marked().await;
    assert_eq!(
        written,
        [
            (f.noah, f.movies[0], false),
            (f.mia, f.movies[0], true),
            (f.mia, f.movies[1], false),
            (f.noah, f.movies[2], false),
            (f.mia, f.movies[2], false),
            (f.noah, f.seasons[0], false),
            (f.noah, f.seasons[1], false),
            (f.mia, f.seasons[0], true),
            (f.mia, f.seasons[1], false),
            (f.noah, f.seasons[2], false),
            (f.noah, f.seasons[3], false),
            (f.mia, f.seasons[2], true),
            (f.mia, f.seasons[3], true),
        ]
    );

    // As written before the migration: nothing marked. The migration's
    // backfill marks the same items, except where a request mixes an
    // attachment with a restart: it cannot tell them apart and leaves both
    // counted.
    sqlx::query("UPDATE request_item SET attached = 0")
        .execute(f.db.pool())
        .await
        .unwrap();
    let migration = include_str!("../migrations/20261211225647_request_quotas.sql");
    let start = migration
        .find("UPDATE request_item SET attached = 1")
        .unwrap();
    let backfill = &migration[start..start + migration[start..].find(";\n").unwrap()];
    sqlx::query(sqlx::AssertSqlSafe(backfill.to_owned()))
        .execute(f.db.pool())
        .await
        .unwrap();
    let mut expected = written;
    expected[7].2 = false;
    assert_eq!(marked().await, expected);
}

#[tokio::test]
async fn only_members_still_here_get_an_override() {
    let f = fixture().await;
    let own = QuotaOverride::Limited(q(2, 7));
    // Unknown: nothing written, no foreign key error.
    assert!(
        !f.db
            .set_member_quota(9999, Category::Movies, own, t0())
            .await
            .unwrap()
    );
    let (rows,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM entitlement WHERE member_id = 9999")
        .fetch_one(f.db.pool())
        .await
        .unwrap();
    assert_eq!(rows, 0);

    // Retired (deletion pending) and tombstoned: refused, no row created.
    f.db.schedule_member_deletion(f.mia, "root", day(30), t0())
        .await
        .unwrap();
    sqlx::query("DELETE FROM entitlement WHERE member_id = ? AND category = 'podcasts'")
        .bind(f.mia)
        .execute(f.db.pool())
        .await
        .unwrap();
    assert!(
        !f.db
            .set_member_quota(f.mia, Category::Podcasts, own, t0())
            .await
            .unwrap()
    );
    f.db.tombstone_due_members(day(30)).await.unwrap();
    assert!(
        !f.db
            .set_member_quota(f.mia, Category::Podcasts, own, t0())
            .await
            .unwrap()
    );
    assert_eq!(
        f.db.member_quota(f.mia, Category::Podcasts).await.unwrap(),
        QuotaOverride::Inherit
    );

    // An active member is written.
    assert!(
        f.db.set_member_quota(f.noah, Category::Movies, own, t0())
            .await
            .unwrap()
    );
}
