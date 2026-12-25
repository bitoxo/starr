//! What admins hear about outages: once per outage, together, and nothing
//! about blips, busy services and what was broken before.
#![allow(clippy::unwrap_used)]

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Value, json};
use starr_core::adapters::SecretClass;
use starr_core::categories::RoleKind;
use starr_core::members::Category;
use starr_core::notifications::{ChannelKind, NotificationKind, Payload};
use starr_db::Database;
use starr_db::categories::NewRole;
use starr_db::notifications::{NewChannel, Stream};
use starr_db::services::{CheckOutcome, NewServiceInstance, ServiceUpdate, StoredCredential};

use crate::outages::{has_news, tell};

struct World {
    db: Database,
    start: DateTime<Utc>,
}

fn sealed(bytes: &[u8]) -> StoredCredential {
    StoredCredential {
        ciphertext: bytes.to_vec(),
        recipient: "age1x".to_owned(),
        class: SecretClass::ServiceCredential,
    }
}

impl World {
    async fn new() -> Self {
        Self {
            db: Database::open_in_memory().await.unwrap(),
            start: "2026-12-25T12:00:00Z".parse().unwrap(),
        }
    }

    fn at(&self, minute: i64) -> DateTime<Utc> {
        self.start + TimeDelta::minutes(minute)
    }

    async fn add_type(&self, adapter_type: &str, name: &str) -> i64 {
        let new = NewServiceInstance {
            adapter_type,
            name,
            base_url: "http://service.test",
            public_url: None,
            credential: &sealed(b"c"),
        };
        let id = self.db.create_service(&new, self.at(-60)).await.unwrap().id;
        self.fine(id, -15).await;
        id
    }

    async fn add(&self, name: &str) -> i64 {
        self.add_type("radarr", name).await
    }

    async fn store(&self, id: i64, outcome: CheckOutcome<'_>, minute: i64) {
        let conn = self.db.service_connection(id).await.unwrap().unwrap();
        self.db
            .record_service_check(&conn, &outcome, self.at(minute))
            .await
            .unwrap()
            .unwrap();
    }

    async fn fine(&self, id: i64, minute: i64) {
        let outcome = CheckOutcome::Ok {
            version: "6.0.0.0",
            capabilities: &["requests"],
        };
        self.store(id, outcome, minute).await;
    }

    async fn fails(&self, id: i64, code: &str, minute: i64) {
        let outcome = CheckOutcome::NoAnswer {
            code,
            at_once: false,
        };
        self.store(id, outcome, minute).await;
    }

    async fn refuses(&self, id: i64, minute: i64) {
        let outcome = CheckOutcome::Refused {
            code: "credentials_invalid",
            version: None,
        };
        self.store(id, outcome, minute).await;
    }

    /// Not reached every minute from `from` to `to`.
    async fn away(&self, ids: &[i64], from: i64, to: i64) {
        for minute in from..=to {
            for id in ids {
                self.fails(*id, "transient", minute).await;
            }
            self.tick(minute).await;
        }
    }

    /// What the worker does every minute, right after the checks.
    async fn tick(&self, minute: i64) {
        if has_news(&self.db, self.at(minute)).await.unwrap() {
            tell(&self.db, self.at(minute)).await.unwrap();
        }
        assert!(!has_news(&self.db, self.at(minute)).await.unwrap());
    }

    /// The admin stream, oldest first.
    async fn stream(&self) -> Vec<(NotificationKind, Payload)> {
        let mut all = self
            .db
            .list_notifications(Stream::Admin, None, 50)
            .await
            .unwrap();
        all.reverse();
        all.into_iter().map(|n| (n.kind, n.payload)).collect()
    }

    async fn told(&self) -> Vec<(&'static str, String)> {
        let stream = self.stream().await;
        stream
            .into_iter()
            .map(|(kind, p)| (kind.as_str(), p.title))
            .collect()
    }

    async fn adult(&self, on: bool) {
        let changed = if on {
            self.db
                .enable_with_statement(Category::Adult, "root", self.start)
                .await
        } else {
            self.db
                .set_category_enabled(Category::Adult, false, self.start)
                .await
        };
        changed.unwrap();
    }
}

fn failing(names: &str) -> (&'static str, String) {
    ("service_failing", names.to_owned())
}

fn recovered(names: &str) -> (&'static str, String) {
    ("service_recovered", names.to_owned())
}

#[tokio::test]
async fn one_outage_is_told_once_after_five_minutes_and_its_end_once() {
    let w = World::new().await;
    let id = w.add("Movies").await;
    w.away(&[id], 0, 4).await;
    assert_eq!(w.told().await, vec![]);
    w.away(&[id], 5, 5).await;
    assert_eq!(w.told().await, vec![failing("Movies")]);
    let (_, payload) = w.stream().await.remove(0);
    assert_eq!(payload.category, "service");
    assert_eq!(payload.services[0].error.as_deref(), Some("transient"));
    assert_eq!(
        payload.services[0].since.as_deref(),
        Some("2026-12-25T12:00:00.000Z")
    );

    // Whatever it says in between, and however long it lasts.
    w.refuses(id, 20).await;
    w.tick(20).await;
    w.fails(id, "throttled", 35).await;
    w.tick(35).await;
    w.fails(id, "unknown", 5000).await;
    w.tick(5000).await;
    assert_eq!(w.told().await.len(), 1);
    // The Inbox keeps saying since when, too.
    let service = w.db.get_service(id).await.unwrap().unwrap();
    assert_eq!(service.failing_since, Some(w.at(0)));

    w.fine(id, 5015).await;
    w.tick(5015).await;
    w.fine(id, 5030).await;
    w.tick(5030).await;
    assert_eq!(w.told().await, vec![failing("Movies"), recovered("Movies")]);

    // The next outage is a new one.
    w.away(&[id], 6000, 6006).await;
    assert_eq!(w.told().await.len(), 3);
}

#[tokio::test]
async fn a_restart_is_not_told_neither_is_its_end() {
    let w = World::new().await;
    let id = w.add("Movies").await;
    w.away(&[id], 0, 4).await;
    // Nobody looked again yet: still nothing.
    w.tick(5).await;
    w.fine(id, 5).await;
    w.tick(5).await;
    w.tick(30).await;
    assert_eq!(w.told().await, vec![]);
}

#[tokio::test]
async fn a_refusal_is_told_when_the_look_after_five_minutes_confirms_it() {
    let w = World::new().await;
    let id = w.add("Movies").await;
    w.refuses(id, 0).await;
    w.refuses(id, 1).await;
    w.tick(5).await;
    assert_eq!(w.told().await, vec![]);
    w.refuses(id, 5).await;
    w.tick(5).await;
    assert_eq!(w.told().await, vec![failing("Movies")]);
}

#[tokio::test]
async fn a_busy_service_is_not_told() {
    let w = World::new().await;
    let id = w.add("Movies").await;
    for minute in [0, 1, 15, 30, 90] {
        w.fails(id, "throttled", minute).await;
        w.tick(minute).await;
    }
    w.fine(id, 105).await;
    w.tick(105).await;
    assert_eq!(w.told().await, vec![]);
}

/// The time it was busy is no outage: five minutes count from the first
/// failure of another kind.
#[tokio::test]
async fn an_outage_after_being_busy_begins_with_the_first_real_failure() {
    let w = World::new().await;
    let id = w.add("Movies").await;
    for minute in [0, 1, 15, 30] {
        w.fails(id, "throttled", minute).await;
        w.tick(minute).await;
    }
    w.fails(id, "transient", 45).await;
    w.tick(45).await;
    w.fine(id, 46).await;
    w.tick(46).await;
    assert_eq!(w.told().await, vec![]);

    for minute in [60, 61, 75] {
        w.fails(id, "throttled", minute).await;
    }
    w.away(&[id], 90, 94).await;
    assert_eq!(w.told().await, vec![]);
    w.away(&[id], 95, 95).await;
    let (_, payload) = w.stream().await.remove(0);
    assert_eq!(
        payload.services[0].since.as_deref(),
        Some("2026-12-25T13:30:00.000Z")
    );
}

#[tokio::test]
async fn services_that_fail_together_share_one_notification() {
    let w = World::new().await;
    let (a, b, c) = (w.add("A").await, w.add("B").await, w.add("C").await);
    w.away(&[a, b], 0, 4).await;
    // B and C are looked at later than A.
    w.fails(c, "transient", 1).await;
    w.fails(c, "transient", 2).await;
    w.fails(a, "transient", 5).await;
    w.tick(5).await;
    assert_eq!(w.told().await, vec![]);
    w.fails(b, "transient", 6).await;
    w.fails(c, "transient", 6).await;
    w.tick(6).await;
    assert_eq!(w.told().await, vec![failing("A, B, C")]);

    // They come back one after the other.
    w.fine(a, 7).await;
    w.tick(7).await;
    assert_eq!(w.told().await.len(), 1);
    w.fine(b, 8).await;
    w.fine(c, 8).await;
    w.tick(8).await;
    assert_eq!(
        w.told().await,
        vec![failing("A, B, C"), recovered("A, B, C")]
    );
}

/// Waiting for company ends ten minutes after the first failure.
#[tokio::test]
async fn others_hold_an_outage_back_only_for_a_while() {
    let w = World::new().await;
    let (a, b) = (w.add("A").await, w.add("B").await);
    w.away(&[a], 0, 7).await;
    assert_eq!(w.told().await, vec![failing("A")]);
    w.fine(a, 20).await;
    w.tick(20).await;

    w.away(&[a], 30, 33).await;
    w.away(&[a, b], 34, 37).await;
    assert_eq!(w.told().await.len(), 2);
    w.away(&[a], 38, 40).await;
    assert_eq!(w.told().await.last(), Some(&failing("A")));
}

#[tokio::test]
async fn private_services_are_told_apart_and_only_while_the_category_is_on() {
    let w = World::new().await;
    let open = w.add("Movies").await;
    let by_type = w.add_type("whisparr", "Secret").await;
    let by_use = w.add_type("jellyfin", "Hidden").await;
    let role = NewRole {
        category: Category::Adult,
        kind: RoleKind::Consume,
        service_instance_id: by_use,
        offered: crate::adapters::descriptor("jellyfin")
            .unwrap()
            .capabilities,
    };
    w.db.add_role(&role, w.start).await.unwrap();
    let all = [open, by_type, by_use];
    w.away(&all, 0, 5).await;
    assert_eq!(w.told().await, vec![failing("Movies")]);

    // Switched on while they are still broken.
    w.adult(true).await;
    w.tick(11).await;
    let stream = w.stream().await;
    assert_eq!(stream.len(), 2);
    let hidden = &stream[1].1;
    assert_eq!(hidden.category, "adult");
    assert_eq!(hidden.title, "Hidden, Secret");
    assert_eq!(hidden.neutral().services, vec![]);

    // Switched off again: nothing about their end, now or later.
    w.adult(false).await;
    for id in all {
        w.fine(id, 20).await;
    }
    w.tick(20).await;
    assert_eq!(w.told().await.last(), Some(&recovered("Movies")));
    w.adult(true).await;
    w.tick(21).await;
    assert_eq!(w.told().await.len(), 3);
}

/// What the migration marks as `known`.
#[tokio::test]
async fn what_failed_before_the_update_is_not_told_neither_is_its_end() {
    let w = World::new().await;
    let id = w.add("Movies").await;
    w.refuses(id, 0).await;
    sqlx::query("UPDATE service_instance SET outage_notice = 'known'")
        .execute(w.db.pool())
        .await
        .unwrap();
    w.refuses(id, 60).await;
    w.tick(60).await;
    w.fine(id, 75).await;
    w.tick(75).await;
    assert_eq!(w.told().await, vec![]);
    // From then on it is a service like any other.
    w.away(&[id], 90, 95).await;
    assert_eq!(w.told().await, vec![failing("Movies")]);
}

#[tokio::test]
async fn a_deleted_service_leaves_nothing_behind() {
    let w = World::new().await;
    let (gone, stays) = (w.add("Gone").await, w.add("Stays").await);
    w.away(&[gone, stays], 0, 6).await;
    assert_eq!(w.told().await, vec![failing("Gone, Stays")]);
    w.db.delete_service(gone, w.at(20)).await.unwrap();
    w.tick(20).await;
    w.fine(stays, 30).await;
    w.tick(30).await;
    assert_eq!(
        w.told().await,
        vec![failing("Gone, Stays"), recovered("Stays")]
    );
}

#[tokio::test]
async fn a_changed_connection_continues_the_outage_until_it_works() {
    let w = World::new().await;
    let id = w.add("Movies").await;
    w.away(&[id], 0, 5).await;
    let update = ServiceUpdate {
        base_url: Some("http://elsewhere.test"),
        ..ServiceUpdate::default()
    };
    w.db.update_service(id, &update, w.at(30)).await.unwrap();
    // Not checked is not working.
    w.tick(30).await;
    w.away(&[id], 31, 40).await;
    assert_eq!(w.told().await, vec![failing("Movies")]);
    w.fine(id, 45).await;
    w.tick(45).await;
    assert_eq!(w.told().await, vec![failing("Movies"), recovered("Movies")]);
}

/// A channel gets the kinds it takes; the bell always has them.
#[tokio::test]
async fn channels_choose_the_kinds() {
    let w = World::new().await;
    let settings: Value = json!({});
    let secret = sealed(b"s");
    for (name, events) in [
        ("both", &NotificationKind::ADMIN[..]),
        ("end only", &[NotificationKind::ServiceRecovered]),
        ("neither", &[NotificationKind::ApprovalPending]),
    ] {
        let channel = NewChannel {
            kind: ChannelKind::Webhook,
            name,
            enabled: true,
            settings: &settings,
            secret: Some(&secret),
            admin_events: events,
        };
        w.db.create_channel(&channel, w.start).await.unwrap();
    }
    let id = w.add("Movies").await;
    w.away(&[id], 0, 5).await;
    let due = async || {
        let due = w.db.due_deliveries(w.at(60), 50).await.unwrap();
        due.into_iter()
            .map(|d| (d.channel.name, d.notification.kind.as_str()))
            .collect::<Vec<_>>()
    };
    assert_eq!(due().await, vec![("both".into(), "service_failing")]);
    w.fine(id, 20).await;
    w.tick(20).await;
    assert_eq!(
        due().await,
        vec![
            ("both".into(), "service_failing"),
            ("both".into(), "service_recovered"),
            ("end only".into(), "service_recovered"),
        ]
    );
}
