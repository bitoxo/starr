#![allow(clippy::unwrap_used)]

use chrono::TimeDelta;
use serde_json::json;
use starr_core::members::{Category, Entitlement, RequestMode};
use starr_core::notifications::ChannelKind;

use super::*;
use crate::members::NewMember;
use crate::notifications::{ChannelUpdate, NewChannel, Stream};
use crate::test_support::t0;

struct Fixture {
    db: Database,
    /// Music.
    mia: i64,
    /// Movies.
    noah: i64,
    /// Nothing but the private category.
    ada: i64,
}

async fn member(db: &Database, name: &str, categories: &[Category]) -> i64 {
    let entitlements: Vec<Entitlement> = categories
        .iter()
        .map(|category| Entitlement {
            category: *category,
            enabled: true,
            request_mode: RequestMode::Auto,
        })
        .collect();
    db.create_member(
        &NewMember {
            username: name,
            email: &format!("{name}@example.org"),
            display_name: name,
            password_hash: None,
        },
        &entitlements,
        t0(),
    )
    .await
    .unwrap()
}

async fn fixture() -> Fixture {
    let db = Database::open_in_memory().await.unwrap();
    for category in [Category::Music, Category::Movies] {
        db.set_category_enabled(category, true, t0()).await.unwrap();
    }
    db.enable_with_statement(Category::Adult, "root", t0())
        .await
        .unwrap();
    Fixture {
        mia: member(&db, "mia", &[Category::Music]).await,
        noah: member(&db, "noah", &[Category::Movies]).await,
        ada: member(&db, "ada", &[Category::Adult]).await,
        db,
    }
}

const NEW: NewAnnouncement<'static> = NewAnnouncement {
    key: "key-1",
    title: "Down on Sunday",
    text: "From 10 to 12.",
    link: None,
    audience: &Audience::Everybody,
    by_email: false,
    ends_at: None,
};

impl Fixture {
    async fn sent(&self, new: &NewAnnouncement<'_>) -> AnnouncementRecord {
        match self.db.send_announcement(new, "root", t0()).await.unwrap() {
            Sending::Sent(record) => record,
            other => panic!("not sent: {other:?}"),
        }
    }

    async fn email_server(&self) -> i64 {
        self.db
            .create_channel(
                &NewChannel {
                    kind: ChannelKind::Email,
                    name: "mail",
                    enabled: true,
                    settings: &json!({}),
                    secret: None,
                    admin_events: &[],
                },
                t0(),
            )
            .await
            .unwrap()
            .id
    }

    async fn got(&self, member: i64) -> usize {
        self.db
            .list_notifications(Stream::Member(member), None, 50)
            .await
            .unwrap()
            .iter()
            .filter(|n| n.kind == NotificationKind::Announcement)
            .count()
    }

    async fn unread(&self, member: i64) -> u64 {
        self.db
            .unread_notifications(Stream::Member(member))
            .await
            .unwrap()
    }

    async fn strip(&self, member: i64, now: DateTime<Utc>) -> Option<String> {
        self.db
            .current_announcement(member, now)
            .await
            .unwrap()
            .map(|a| a.title)
    }

    async fn mailed(&self) -> Vec<String> {
        self.db
            .due_deliveries(t0(), 50)
            .await
            .unwrap()
            .into_iter()
            .map(|d| d.member_email.unwrap())
            .collect()
    }
}

#[tokio::test]
async fn only_active_members_get_it() {
    let f = fixture().await;
    f.db.suspend_member(f.noah).await.unwrap();
    // On the way out, still within the grace period.
    f.db.schedule_member_deletion(f.ada, "root", t0() + TimeDelta::days(7), t0())
        .await
        .unwrap();
    let sent = f.sent(&NEW).await;
    assert_eq!((sent.recipients, sent.emails), (1, 0));
    assert_eq!(
        (f.got(f.mia).await, f.got(f.noah).await, f.got(f.ada).await),
        (1, 0, 0)
    );
    let named =
        f.db.list_notifications(Stream::Member(f.mia), None, 1)
            .await
            .unwrap();
    assert_eq!(named[0].payload.announcement_id, Some(sent.id));
    assert_eq!(
        named[0].payload.title, "",
        "the text is read from the table"
    );
    assert_eq!(f.unread(f.mia).await, 1);

    let picked = Audience::Members {
        members: vec![f.noah, f.ada, 999],
    };
    let nobody = NewAnnouncement {
        key: "key-2",
        audience: &picked,
        ..NEW
    };
    assert_eq!(
        f.db.send_announcement(&nobody, "root", t0()).await.unwrap(),
        Sending::Nobody
    );
    assert_eq!(f.db.announcements().await.unwrap().len(), 1);
}

#[tokio::test]
async fn categories_mean_those_who_may_use_them_while_they_are_on() {
    let f = fixture().await;
    let music = Audience::Categories {
        categories: vec![Category::Music],
    };
    let reach = |a: Audience| {
        let db = f.db.clone();
        async move { db.announcement_reach(&a).await.unwrap().recipients }
    };
    assert_eq!(reach(music.clone()).await, 1);
    assert_eq!(
        reach(Audience::Categories {
            categories: vec![Category::Movies, Category::Music]
        })
        .await,
        2
    );
    f.sent(&NewAnnouncement {
        audience: &music,
        ..NEW
    })
    .await;
    assert_eq!((f.got(f.mia).await, f.got(f.noah).await), (1, 0));
    f.db.set_category_enabled(Category::Music, false, t0())
        .await
        .unwrap();
    assert_eq!(reach(music).await, 0);
    // The rules refuse it before; here it means nobody all the same.
    assert_eq!(
        reach(Audience::Categories {
            categories: vec![Category::Adult]
        })
        .await,
        0
    );
}

#[tokio::test]
async fn a_second_press_sends_nothing() {
    let f = fixture().await;
    let first = f.sent(&NEW).await;
    assert_eq!(
        f.db.send_announcement(&NEW, "ops", t0() + TimeDelta::seconds(1))
            .await
            .unwrap(),
        Sending::Already(first)
    );
    let other = NewAnnouncement {
        text: "Changed",
        ..NEW
    };
    assert_eq!(
        f.db.send_announcement(&other, "root", t0()).await.unwrap(),
        Sending::KeyUsed
    );
    assert_eq!(f.got(f.mia).await, 1);
    // Two presses at once.
    let twin = NewAnnouncement {
        key: "key-2",
        ..NEW
    };
    let (a, b) = tokio::join!(
        f.db.send_announcement(&twin, "root", t0()),
        f.db.send_announcement(&twin, "root", t0())
    );
    let sent = [a.unwrap(), b.unwrap()]
        .iter()
        .filter(|s| matches!(s, Sending::Sent(_)))
        .count();
    assert_eq!(sent, 1);
    assert_eq!(f.got(f.mia).await, 2);
}

#[tokio::test]
async fn emails_go_out_unless_somebody_switched_them_off() {
    let f = fixture().await;
    let mail = NewAnnouncement {
        by_email: true,
        ..NEW
    };
    assert_eq!(
        f.db.send_announcement(&mail, "root", t0()).await.unwrap(),
        Sending::NoEmailServer
    );
    let server = f.email_server().await;
    let on = |f: &Fixture, id| {
        let db = f.db.clone();
        async move {
            db.email_preferences(id)
                .await
                .unwrap()
                .contains(&NotificationKind::Announcement)
        }
    };
    assert!(on(&f, f.mia).await, "on unless switched off");
    // Saving another choice without it is switching it off.
    f.db.set_email_preferences(f.mia, &[NotificationKind::RequestFailed])
        .await
        .unwrap();
    assert!(!on(&f, f.mia).await);
    sqlx::query("UPDATE member SET email = NULL WHERE id = ?")
        .bind(f.ada)
        .execute(f.db.pool())
        .await
        .unwrap();

    let reach = f.db.announcement_reach(&Audience::Everybody).await.unwrap();
    assert_eq!((reach.recipients, reach.emails), (3, 1));
    let sent = f.sent(&mail).await;
    assert_eq!((sent.recipients, sent.emails), (3, 1));
    assert_eq!(f.mailed().await, ["noah@example.org"]);
    // Everybody has it in the bell.
    assert_eq!((f.got(f.mia).await, f.got(f.ada).await), (1, 1));

    f.db.set_email_preferences(f.mia, &[NotificationKind::Announcement])
        .await
        .unwrap();
    assert!(on(&f, f.mia).await);
    // Not ticked: no email.
    f.sent(&NewAnnouncement {
        key: "key-2",
        ..NEW
    })
    .await;
    assert_eq!(f.mailed().await.len(), 1);
    // A server switched off is none.
    let off = ChannelUpdate {
        enabled: Some(false),
        ..ChannelUpdate::default()
    };
    f.db.update_channel(server, &off, t0()).await.unwrap();
    assert_eq!(
        f.db.send_announcement(
            &NewAnnouncement {
                key: "key-3",
                ..mail
            },
            "root",
            t0()
        )
        .await
        .unwrap(),
        Sending::NoEmailServer
    );
}

#[tokio::test]
async fn announcements_wait_behind_other_deliveries() {
    let f = fixture().await;
    f.email_server().await;
    f.db.set_email_preferences(
        f.noah,
        &[
            NotificationKind::Announcement,
            NotificationKind::AccountActivate,
        ],
    )
    .await
    .unwrap();
    f.sent(&NewAnnouncement {
        by_email: true,
        ..NEW
    })
    .await;
    f.db.notify_account_activate(f.noah, 3, "Media", 0, t0() + TimeDelta::minutes(1))
        .await
        .unwrap();
    let due =
        f.db.due_deliveries(t0() + TimeDelta::minutes(1), 1)
            .await
            .unwrap();
    assert_eq!(due[0].notification.kind, NotificationKind::AccountActivate);
}

#[tokio::test]
async fn taken_back_it_is_gone_everywhere() {
    let f = fixture().await;
    f.email_server().await;
    let sent = f
        .sent(&NewAnnouncement {
            by_email: true,
            ..NEW
        })
        .await;
    let other = f
        .sent(&NewAnnouncement {
            key: "key-2",
            title: "Other",
            ..NEW
        })
        .await;
    assert_eq!(f.mailed().await.len(), 3);

    let (record, changed) =
        f.db.take_back_announcement(sent.id, "ops", t0())
            .await
            .unwrap()
            .unwrap();
    assert!(changed);
    assert_eq!(
        record.taken_back,
        Some(TakenBack {
            by: "ops".into(),
            at: t0()
        })
    );
    assert_eq!(f.mailed().await, Vec::<String>::new());
    assert_eq!((f.got(f.mia).await, f.unread(f.mia).await), (1, 1));
    assert!(
        f.db.announcement_texts(&[sent.id])
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        !f.db
            .dismiss_announcement(f.mia, sent.id, t0())
            .await
            .unwrap()
    );

    // Again changes nothing, not even who did it.
    let (again, changed) =
        f.db.take_back_announcement(sent.id, "root", t0())
            .await
            .unwrap()
            .unwrap();
    assert_eq!((again, changed), (record, false));
    assert_eq!(
        f.db.take_back_announcement(99, "root", t0()).await.unwrap(),
        None
    );

    assert_eq!(f.strip(f.mia, t0()).await.as_deref(), Some("Other"));
    f.db.take_back_announcement(other.id, "root", t0())
        .await
        .unwrap();
    assert_eq!(f.strip(f.mia, t0()).await, None);
}

#[tokio::test]
async fn the_strip_shows_the_newest_until_it_is_closed_or_ends() {
    let f = fixture().await;
    let day = TimeDelta::days(1);
    f.sent(&NEW).await;
    let short = NewAnnouncement {
        key: "key-2",
        title: "Newer",
        ends_at: Some(t0() + day),
        ..NEW
    };
    let newer = f.sent(&short).await;
    assert_eq!(f.strip(f.mia, t0()).await.as_deref(), Some("Newer"));

    assert!(
        f.db.dismiss_announcement(f.mia, newer.id, t0())
            .await
            .unwrap()
    );
    assert!(
        f.db.dismiss_announcement(f.mia, newer.id, t0())
            .await
            .unwrap()
    );
    // The older one waits in the bell instead of moving up.
    assert_eq!(f.strip(f.mia, t0()).await, None);
    assert_eq!(f.unread(f.mia).await, 1);
    assert_eq!(f.got(f.mia).await, 2);
    // Closing it is everybody's own.
    assert_eq!(f.strip(f.noah, t0()).await.as_deref(), Some("Newer"));
    assert_eq!(
        f.strip(f.noah, t0() + day).await.as_deref(),
        Some("Down on Sunday")
    );
}

#[tokio::test]
async fn who_comes_later_sees_only_the_strip() {
    let f = fixture().await;
    let music = Audience::Categories {
        categories: vec![Category::Music],
    };
    let sent = f
        .sent(&NewAnnouncement {
            audience: &music,
            ..NEW
        })
        .await;
    let zoe = member(&f.db, "zoe", &[Category::Music]).await;
    let ben = member(&f.db, "ben", &[Category::Movies]).await;
    assert_eq!((f.got(zoe).await, f.unread(zoe).await), (0, 0));
    assert_eq!(f.strip(zoe, t0()).await.as_deref(), Some("Down on Sunday"));
    assert_eq!(f.strip(ben, t0()).await, None);
    assert!(!f.db.dismiss_announcement(ben, sent.id, t0()).await.unwrap());
    assert!(f.db.dismiss_announcement(zoe, sent.id, t0()).await.unwrap());
    assert_eq!(f.strip(zoe, t0()).await, None);
    // Who got it keeps it when the category goes.
    f.db.set_category_enabled(Category::Music, false, t0())
        .await
        .unwrap();
    assert_eq!(
        f.strip(f.mia, t0()).await.as_deref(),
        Some("Down on Sunday")
    );
}

#[tokio::test]
async fn it_is_deleted_with_its_notifications() {
    let f = fixture().await;
    let picked = Audience::Members {
        members: vec![f.mia],
    };
    let sent = f
        .sent(&NewAnnouncement {
            audience: &picked,
            ..NEW
        })
        .await;
    f.db.dismiss_announcement(f.mia, sent.id, t0())
        .await
        .unwrap();
    let names = f.db.picked_members().await.unwrap();
    assert_eq!(names[&(sent.id, f.mia)].username, "mia");
    f.db.delete_notifications_before(t0()).await.unwrap();
    assert_eq!(f.db.announcements().await.unwrap(), [sent]);
    f.db.delete_notifications_before(t0() + TimeDelta::seconds(1))
        .await
        .unwrap();
    assert_eq!(f.db.announcements().await.unwrap(), []);
    assert_eq!(f.got(f.mia).await, 0);
}

/// `SQLite` gives the id of a deleted member to the next one.
#[tokio::test]
async fn a_new_member_with_an_old_id_was_not_picked() {
    let f = fixture().await;
    let tom = member(&f.db, "tom", &[Category::Music]).await;
    let picked = Audience::Members { members: vec![tom] };
    let sent = f
        .sent(&NewAnnouncement {
            audience: &picked,
            ..NEW
        })
        .await;
    assert!(f.db.delete_unused_member(tom).await.unwrap());
    let eva = member(&f.db, "eva", &[Category::Music]).await;
    assert_eq!(eva, tom);
    sqlx::query("UPDATE member SET created_at = '2099-01-01T00:00:00.000Z' WHERE id = ?")
        .bind(eva)
        .execute(f.db.pool())
        .await
        .unwrap();
    assert_eq!(f.strip(eva, t0()).await, None);
    assert!(!f.db.dismiss_announcement(eva, sent.id, t0()).await.unwrap());
    let names = f.db.picked_members().await.unwrap();
    assert!(!names.contains_key(&(sent.id, eva)));
}

/// What an email would say is asked right before it goes.
#[tokio::test]
async fn an_email_that_came_too_late_has_no_text() {
    let f = fixture().await;
    let end = t0() + TimeDelta::days(1);
    let sent = f
        .sent(&NewAnnouncement {
            ends_at: Some(end),
            ..NEW
        })
        .await;
    let text = |member, now| {
        let db = f.db.clone();
        async move {
            db.announcement_to_email(sent.id, member, now)
                .await
                .unwrap()
        }
    };
    assert_eq!(text(f.mia, t0()).await.unwrap().title, "Down on Sunday");
    assert_eq!(text(f.mia, end).await, None, "ended");
    f.db.set_email_preferences(f.mia, &[]).await.unwrap();
    assert_eq!(text(f.mia, t0()).await, None, "switched off");
    assert!(text(f.noah, t0()).await.is_some());
    f.db.take_back_announcement(sent.id, "root", t0())
        .await
        .unwrap();
    assert_eq!(text(f.noah, t0()).await, None, "taken back");
}
