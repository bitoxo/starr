//! The reminder for members who wait for a file from Spotify
//! (`spotify_request`; storing and clearing the request is in
//! [`crate::plays`]).
//!
//! At most one reminder per request: the notification and the note that it
//! was sent are written in one transaction, and the note names the request,
//! so neither a restart nor the notification's own retention brings it back.

use chrono::{DateTime, Utc};
use starr_core::plays::SPOTIFY_REMINDER_AFTER;

use crate::{Database, DbError, notifications, ts};

/// Requests made at or before `?` whose member was not reminded: only active
/// members with music switched on. An upload that only waits for the member's
/// confirmation is the file itself: nothing to ask while it is there.
const DUE: &str = "SELECT r.member_id, r.requested_at FROM spotify_request r
     JOIN member m ON m.id = r.member_id AND m.status = 'active'
     WHERE r.requested_at <= ? AND r.reminded_for IS NOT r.requested_at
       AND EXISTS (SELECT 1 FROM category WHERE name = 'music' AND enabled = 1)
       AND EXISTS (SELECT 1 FROM entitlement e WHERE e.member_id = r.member_id
                   AND e.category = 'music' AND e.service_instance_id IS NULL AND e.enabled = 1)
       AND NOT EXISTS (SELECT 1 FROM play_import i WHERE i.member_id = r.member_id
                       AND i.state = 'checked')";

impl Database {
    /// Whether [`Database::remind_of_spotify_requests`] would remind anyone.
    pub async fn has_due_spotify_reminders(&self, now: DateTime<Utc>) -> Result<bool, DbError> {
        let due: Option<(i64, String)> = sqlx::query_as(DUE)
            .bind(ts(now - SPOTIFY_REMINDER_AFTER))
            .fetch_optional(self.pool())
            .await?;
        Ok(due.is_some())
    }

    /// Notify every member who asked Spotify for their history
    /// [`SPOTIFY_REMINDER_AFTER`] ago or longer and still waits, once per
    /// request. Returns how many were notified now.
    pub async fn remind_of_spotify_requests(&self, now: DateTime<Utc>) -> Result<u64, DbError> {
        let mut tx = self.begin_write().await?;
        let due: Vec<(i64, String)> = sqlx::query_as(DUE)
            .bind(ts(now - SPOTIFY_REMINDER_AFTER))
            .fetch_all(&mut *tx)
            .await?;
        let mut reminded = 0;
        for (member_id, requested_at) in due {
            reminded += u64::from(
                notifications::spotify_reminder(&mut tx, member_id, &requested_at, now).await?,
            );
            sqlx::query(
                "UPDATE spotify_request SET reminded_for = requested_at WHERE member_id = ?",
            )
            .bind(member_id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(reminded)
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use starr_core::members::{Category, Entitlement, RequestMode};
    use starr_core::notifications::{ChannelKind, NotificationKind};

    use super::*;
    use crate::members::NewMember;
    use crate::notifications::{NewChannel, NotificationRecord, Stream};
    use crate::test_support::{TempDir, t0};

    fn music() -> Entitlement {
        Entitlement {
            category: Category::Music,
            enabled: true,
            request_mode: RequestMode::Approval,
        }
    }

    async fn member(db: &Database, username: &str) -> i64 {
        let new = NewMember {
            username,
            email: &format!("{username}@example.org"),
            display_name: username,
            password_hash: None,
        };
        db.create_member(&new, &[music()], t0()).await.unwrap()
    }

    async fn music_on(db: &Database) {
        db.set_category_enabled(Category::Music, true, t0())
            .await
            .unwrap();
    }

    async fn world() -> (Database, i64, i64) {
        let db = Database::open_in_memory().await.unwrap();
        music_on(&db).await;
        let (mia, noah) = (member(&db, "mia").await, member(&db, "noah").await);
        (db, mia, noah)
    }

    async fn switch_music(db: &Database, member: i64, enabled: bool) {
        sqlx::query(
            "UPDATE entitlement SET enabled = ? WHERE member_id = ? AND category = 'music'",
        )
        .bind(enabled)
        .bind(member)
        .execute(db.pool())
        .await
        .unwrap();
    }

    fn day(days: i64) -> DateTime<Utc> {
        t0() + TimeDelta::days(days)
    }

    /// What the scheduler and the job do at `now`; they always agree.
    async fn remind(db: &Database, now: DateTime<Utc>) -> u64 {
        let due = db.has_due_spotify_reminders(now).await.unwrap();
        let reminded = db.remind_of_spotify_requests(now).await.unwrap();
        assert_eq!(due, reminded > 0);
        reminded
    }

    async fn reminders(db: &Database, member: i64) -> Vec<NotificationRecord> {
        let mut all = db
            .list_notifications(Stream::Member(member), None, 50)
            .await
            .unwrap();
        all.retain(|n| n.kind == NotificationKind::SpotifyReminder);
        all
    }

    #[tokio::test]
    async fn a_member_is_asked_once_seven_days_after_the_request() {
        let (db, mia, noah) = world().await;
        db.set_spotify_request(mia, t0()).await.unwrap();
        assert_eq!(remind(&db, day(7) - TimeDelta::milliseconds(1)).await, 0);
        assert_eq!(remind(&db, day(7)).await, 1);
        for later in [7, 8, 14, 400] {
            assert_eq!(remind(&db, day(later)).await, 0, "day {later}");
        }
        let sent = reminders(&db, mia).await;
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].created_at, day(7));
        assert_eq!(sent[0].payload.title, "Spotify");
        assert_eq!(reminders(&db, noah).await, []);
        // The card stays.
        assert_eq!(db.spotify_request(mia).await.unwrap(), Some(t0()));
    }

    #[tokio::test]
    async fn after_weeks_asleep_there_is_one_reminder() {
        let (db, mia, noah) = world().await;
        db.set_spotify_request(mia, t0()).await.unwrap();
        db.set_spotify_request(noah, day(50)).await.unwrap();
        assert_eq!(remind(&db, day(52)).await, 1);
        assert_eq!(remind(&db, day(53)).await, 0);
        assert_eq!(reminders(&db, mia).await.len(), 1);
        assert_eq!(remind(&db, day(57)).await, 1);
        assert_eq!(reminders(&db, noah).await.len(), 1);
    }

    #[tokio::test]
    async fn a_new_request_starts_a_new_week() {
        let (db, mia, _) = world().await;
        db.set_spotify_request(mia, t0()).await.unwrap();
        // Asked again before the week was over: the old one counts no more.
        db.set_spotify_request(mia, day(5)).await.unwrap();
        assert_eq!(remind(&db, day(7)).await, 0);
        assert_eq!(remind(&db, day(12)).await, 1);
        db.set_spotify_request(mia, day(20)).await.unwrap();
        assert_eq!(remind(&db, day(26)).await, 0);
        assert_eq!(remind(&db, day(27)).await, 1);
        assert_eq!(remind(&db, day(40)).await, 0);
        assert_eq!(reminders(&db, mia).await.len(), 2);
        // Withdrawn and asked again.
        db.clear_spotify_request(mia).await.unwrap();
        db.set_spotify_request(mia, day(50)).await.unwrap();
        assert_eq!(remind(&db, day(57)).await, 1);
    }

    #[tokio::test]
    async fn the_note_outlives_the_notification() {
        let (db, mia, _) = world().await;
        db.set_spotify_request(mia, t0()).await.unwrap();
        assert_eq!(remind(&db, day(7)).await, 1);
        // Housekeeping deletes notifications after half a year.
        db.delete_notifications_before(day(200)).await.unwrap();
        assert_eq!(remind(&db, day(200)).await, 0);
    }

    #[tokio::test]
    async fn a_withdrawn_request_is_not_asked_about() {
        let (db, mia, _) = world().await;
        db.set_spotify_request(mia, t0()).await.unwrap();
        db.clear_spotify_request(mia).await.unwrap();
        assert_eq!(remind(&db, day(30)).await, 0);
    }

    #[tokio::test]
    async fn a_file_that_is_there_is_not_asked_for() {
        let (db, mia, _) = world().await;
        db.set_spotify_request(mia, t0()).await.unwrap();
        sqlx::query(
            "INSERT INTO play_import (member_id, source, state, created_at, plays, short_plays,
                 private_session, not_music, incomplete, not_heard)
             VALUES (?, 2, 'checked', ?, 1, 0, 0, 0, 0, 0)",
        )
        .bind(mia)
        .bind(ts(day(6)))
        .execute(db.pool())
        .await
        .unwrap();
        let (import,): (i64,) = sqlx::query_as("SELECT id FROM play_import")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(remind(&db, day(7)).await, 0);
        // Confirming it ends the wait.
        db.confirm_play_import(mia, import).await.unwrap();
        assert_eq!(remind(&db, day(30)).await, 0);
        // Never confirmed and deleted, the member still waits.
        db.set_spotify_request(mia, day(30)).await.unwrap();
        db.end_play_import(mia).await.unwrap();
        assert_eq!(remind(&db, day(37)).await, 1);
    }

    #[tokio::test]
    async fn suspended_and_deleted_members_are_not_asked() {
        let (db, mia, noah) = world().await;
        for id in [mia, noah] {
            db.set_spotify_request(id, t0()).await.unwrap();
        }
        db.suspend_member(mia).await.unwrap();
        db.schedule_member_deletion(noah, "root", day(8), t0())
            .await
            .unwrap();
        assert_eq!(remind(&db, day(7)).await, 0);
        db.tombstone_due_members(day(8)).await.unwrap();
        assert_eq!(remind(&db, day(9)).await, 0);
        // Back again, the member still waits: one reminder, late.
        db.reactivate_member(mia).await.unwrap();
        assert_eq!(remind(&db, day(90)).await, 1);
        assert_eq!(reminders(&db, mia).await.len(), 1);
        assert_eq!(remind(&db, day(91)).await, 0);
    }

    #[tokio::test]
    async fn without_music_nobody_is_asked() {
        let (db, mia, _) = world().await;
        db.set_spotify_request(mia, t0()).await.unwrap();
        switch_music(&db, mia, false).await;
        assert_eq!(remind(&db, day(7)).await, 0);
        switch_music(&db, mia, true).await;
        db.set_category_enabled(Category::Music, false, t0())
            .await
            .unwrap();
        assert_eq!(remind(&db, day(7)).await, 0);
        db.set_category_enabled(Category::Music, true, t0())
            .await
            .unwrap();
        assert_eq!(remind(&db, day(7)).await, 1);
    }

    #[tokio::test]
    async fn the_email_is_sent_only_to_who_chose_it() {
        let (db, mia, noah) = world().await;
        let channel = NewChannel {
            kind: ChannelKind::Email,
            name: "mail",
            enabled: true,
            settings: &serde_json::json!({ "host": "smtp" }),
            secret: None,
            admin_events: &[],
        };
        db.create_channel(&channel, t0()).await.unwrap();
        db.set_email_preferences(mia, &[NotificationKind::SpotifyReminder])
            .await
            .unwrap();
        for id in [mia, noah] {
            db.set_spotify_request(id, t0()).await.unwrap();
        }
        assert_eq!(remind(&db, day(7)).await, 2);
        let due = db.due_deliveries(day(7), 50).await.unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].notification.member_id, Some(mia));
        // Not sent yet, and no longer wanted: the bell keeps its entry.
        db.clear_spotify_request(noah).await.unwrap();
        assert_eq!(db.due_deliveries(day(7), 50).await.unwrap().len(), 1);
        db.clear_spotify_request(mia).await.unwrap();
        assert_eq!(db.due_deliveries(day(7), 50).await.unwrap().len(), 0);
        assert_eq!(reminders(&db, mia).await.len(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn two_workers_and_a_restart_remind_once() {
        let dir = TempDir::new();
        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        music_on(&db).await;
        let mia = member(&db, "mia").await;
        db.set_spotify_request(mia, t0()).await.unwrap();
        let tasks: Vec<_> = (0..8)
            .map(|_| {
                let db = db.clone();
                tokio::spawn(async move { db.remind_of_spotify_requests(day(7)).await.unwrap() })
            })
            .collect();
        let mut reminded = 0;
        for task in tasks {
            reminded += task.await.unwrap();
        }
        assert_eq!(reminded, 1);
        db.pool().close().await;
        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        assert_eq!(remind(&db, day(8)).await, 0);
        assert_eq!(reminders(&db, mia).await.len(), 1);
    }

    #[tokio::test]
    async fn a_request_stored_by_an_older_release_is_reminded_of_too() {
        let (db, mia, _) = world().await;
        db.set_spotify_request(mia, t0()).await.unwrap();
        assert_eq!(remind(&db, day(7)).await, 1);
        // It knows neither the column nor the reminder.
        sqlx::query("UPDATE spotify_request SET requested_at = ?")
            .bind(ts(day(10)))
            .execute(db.pool())
            .await
            .unwrap();
        assert_eq!(remind(&db, day(17)).await, 1);
    }
}
