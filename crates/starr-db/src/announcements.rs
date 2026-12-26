//! Announcements: what admins tell members, once and to many.
//!
//! Sending writes one notification per recipient, with its email if the
//! admin wants one, in one transaction. The notifications name the
//! announcement and hold no text. Taking it back deletes them, and with
//! them emails not sent yet; the announcement stays for admins to see.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sqlx::SqliteConnection;
use starr_core::announcements::Audience;
use starr_core::notifications::{NotificationKind, Payload};

use crate::{Database, DbError, parse_ts, ts};

/// SQL: member `m` is active and `$audience` (SQL for its JSON) means them.
macro_rules! means {
    ($audience:literal) => {
        concat!(
            "m.status = 'active' AND CASE json_extract(",
            $audience,
            ", '$.kind')
               WHEN 'everybody' THEN 1
               WHEN 'categories' THEN EXISTS (
                   SELECT 1 FROM entitlement e JOIN category c ON c.name = e.category
                   WHERE e.member_id = m.id AND e.service_instance_id IS NULL
                     AND e.enabled = 1 AND c.enabled = 1 AND c.name <> 'adult'
                     AND c.name IN (SELECT value FROM json_each(",
            $audience,
            ", '$.categories')))
               WHEN 'members' THEN m.id IN (SELECT value FROM json_each(",
            $audience,
            ", '$.members'))
               ELSE 0 END"
        )
    };
}

/// SQL: announcement `a` is member `m`'s to read: they got it, or came
/// later and are meant as well. Nobody is picked who comes later: a new
/// member may have the id of a deleted one.
macro_rules! reads {
    () => {
        concat!(
            "a.taken_back_at IS NULL AND (
                 EXISTS (SELECT 1 FROM notification n
                         WHERE n.member_id = m.id AND n.dedup_key = 'announcement:' || a.id)
                 OR (json_extract(a.audience, '$.kind') <> 'members' AND ",
            means!("a.audience"),
            "))"
        )
    };
}

macro_rules! columns {
    () => {
        "SELECT a.id, a.title, a.text, a.link, a.audience, a.by_email, a.ends_at,
             a.recipients, a.emails, a.sent_by, a.sent_at, a.taken_back_by, a.taken_back_at
         FROM announcement a"
    };
}

/// What an admin sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewAnnouncement<'a> {
    /// Of one press of the send button; the same again sends nothing.
    pub key: &'a str,
    pub title: &'a str,
    pub text: &'a str,
    pub link: Option<&'a str>,
    pub audience: &'a Audience,
    pub by_email: bool,
    pub ends_at: Option<DateTime<Utc>>,
}

/// An announcement as sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnouncementRecord {
    pub id: i64,
    pub title: String,
    pub text: String,
    pub link: Option<String>,
    pub audience: Audience,
    pub by_email: bool,
    pub ends_at: Option<DateTime<Utc>>,
    /// How many members got it, and how many of them by email as well.
    pub recipients: i64,
    pub emails: i64,
    pub sent_by: String,
    pub sent_at: DateTime<Utc>,
    pub taken_back: Option<TakenBack>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakenBack {
    pub by: String,
    pub at: DateTime<Utc>,
}

/// What members read.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AnnouncementText {
    pub id: i64,
    pub title: String,
    pub text: String,
    pub link: Option<String>,
}

/// A member an admin picked for `announcement_id`.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct PickedMember {
    pub announcement_id: i64,
    pub id: i64,
    pub username: String,
    pub display_name: String,
}

/// Whom an audience means now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct Reach {
    pub recipients: i64,
    /// Those with an address who did not switch announcements by email off.
    pub emails: i64,
    /// How many languages they read Starr in.
    pub languages: i64,
}

/// What came of sending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sending {
    Sent(AnnouncementRecord),
    /// This key was used for the same announcement: nothing was sent again.
    Already(AnnouncementRecord),
    /// This key was used for another announcement.
    KeyUsed,
    /// The audience means nobody.
    Nobody,
    /// It should go by email, but no email server is set up.
    NoEmailServer,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    title: String,
    text: String,
    link: Option<String>,
    audience: String,
    by_email: bool,
    ends_at: Option<String>,
    recipients: i64,
    emails: i64,
    sent_by: String,
    sent_at: String,
    taken_back_by: Option<String>,
    taken_back_at: Option<String>,
}

impl Row {
    fn is(&self, new: &NewAnnouncement<'_>, audience: &str) -> bool {
        self.title == new.title
            && self.text == new.text
            && self.link.as_deref() == new.link
            && self.audience == audience
            && self.by_email == new.by_email
            && self.ends_at == new.ends_at.map(ts)
    }
}

impl TryFrom<Row> for AnnouncementRecord {
    type Error = DbError;

    fn try_from(row: Row) -> Result<Self, DbError> {
        Ok(Self {
            id: row.id,
            title: row.title,
            text: row.text,
            link: row.link,
            audience: serde_json::from_str(&row.audience)
                .map_err(|_| crate::unknown("announcement audience", &row.audience))?,
            by_email: row.by_email,
            ends_at: row.ends_at.as_deref().map(parse_ts).transpose()?,
            recipients: row.recipients,
            emails: row.emails,
            sent_by: row.sent_by,
            sent_at: parse_ts(&row.sent_at)?,
            taken_back: match (row.taken_back_by, row.taken_back_at) {
                (Some(by), Some(at)) => Some(TakenBack {
                    by,
                    at: parse_ts(&at)?,
                }),
                _ => None,
            },
        })
    }
}

/// The key of the notifications about announcement `id`.
fn dedup_key(id: i64) -> String {
    format!("announcement:{id}")
}

async fn reach(conn: &mut SqliteConnection, audience: &str) -> Result<Reach, DbError> {
    Ok(sqlx::query_as(concat!(
        "SELECT count(*) AS recipients,
             count(iif(m.email IS NOT NULL AND o.member_id IS NULL, 1, NULL)) AS emails,
             count(DISTINCT m.language) AS languages
         FROM member m LEFT JOIN announcement_email_off o ON o.member_id = m.id
         WHERE ",
        means!("?1")
    ))
    .bind(audience)
    .fetch_one(conn)
    .await?)
}

async fn by_id(
    conn: &mut SqliteConnection,
    id: i64,
) -> Result<Option<AnnouncementRecord>, DbError> {
    let row: Option<Row> = sqlx::query_as(concat!(columns!(), " WHERE a.id = ?"))
        .bind(id)
        .fetch_optional(conn)
        .await?;
    crate::readable_one(row.map(TryInto::try_into))
}

impl Database {
    /// Whom `audience` means now.
    pub async fn announcement_reach(&self, audience: &Audience) -> Result<Reach, DbError> {
        let audience = serde_json::to_string(audience)?;
        reach(&mut *self.pool().acquire().await?, &audience).await
    }

    /// Send `new` to whom it means now, as the admin called `by`.
    pub async fn send_announcement(
        &self,
        new: &NewAnnouncement<'_>,
        by: &str,
        now: DateTime<Utc>,
    ) -> Result<Sending, DbError> {
        let audience = serde_json::to_string(new.audience)?;
        let mut tx = self.begin_write().await?;
        let before: Option<Row> = sqlx::query_as(concat!(columns!(), " WHERE a.send_key = ?"))
            .bind(new.key)
            .fetch_optional(&mut *tx)
            .await?;
        if let Some(before) = before {
            return Ok(if before.is(new, &audience) {
                Sending::Already(before.try_into()?)
            } else {
                Sending::KeyUsed
            });
        }
        let reach = reach(&mut tx, &audience).await?;
        if reach.recipients == 0 {
            return Ok(Sending::Nobody);
        }
        let server: Option<(i64,)> = sqlx::query_as(
            "SELECT id FROM notification_channel WHERE kind = 'email' AND enabled = 1",
        )
        .fetch_optional(&mut *tx)
        .await?;
        if new.by_email && server.is_none() {
            return Ok(Sending::NoEmailServer);
        }
        let (id,): (i64,) = sqlx::query_as(
            "INSERT INTO announcement (send_key, title, text, link, audience, by_email, ends_at,
                 recipients, emails, sent_by, sent_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(new.key)
        .bind(new.title)
        .bind(new.text)
        .bind(new.link)
        .bind(&audience)
        .bind(new.by_email)
        .bind(new.ends_at.map(ts))
        .bind(reach.recipients)
        .bind(if new.by_email { reach.emails } else { 0 })
        .bind(by)
        .bind(ts(now))
        .fetch_one(&mut *tx)
        .await?;
        let payload = Payload {
            category: "announcement".to_owned(),
            announcement_id: Some(id),
            ..Payload::default()
        };
        sqlx::query(concat!(
            "INSERT INTO notification (member_id, kind, payload, dedup_key, created_at)
             SELECT m.id, ?2, ?3, ?4, ?5 FROM member m WHERE ",
            means!("?1")
        ))
        .bind(&audience)
        .bind(NotificationKind::Announcement.as_str())
        .bind(serde_json::to_string(&payload)?)
        .bind(dedup_key(id))
        .bind(ts(now))
        .execute(&mut *tx)
        .await?;
        if let (true, Some((server,))) = (new.by_email, server) {
            sqlx::query(
                "INSERT INTO notification_delivery (notification_id, channel_id, state,
                     next_attempt_at, created_at, updated_at)
                 SELECT n.id, ?1, 'pending', ?2, ?2, ?2
                 FROM notification n JOIN member m ON m.id = n.member_id
                 WHERE n.dedup_key = ?3 AND m.email IS NOT NULL
                   AND NOT EXISTS (SELECT 1 FROM announcement_email_off o
                                   WHERE o.member_id = m.id)",
            )
            .bind(server)
            .bind(ts(now))
            .bind(dedup_key(id))
            .execute(&mut *tx)
            .await?;
        }
        let sent = by_id(&mut tx, id)
            .await?
            .ok_or_else(|| DbError::InvalidData("announcement vanished".to_owned()))?;
        tx.commit().await?;
        Ok(Sending::Sent(sent))
    }

    /// Every announcement, the newest first.
    pub async fn announcements(&self) -> Result<Vec<AnnouncementRecord>, DbError> {
        let rows: Vec<Row> = sqlx::query_as(concat!(columns!(), " ORDER BY a.id DESC"))
            .fetch_all(self.pool())
            .await?;
        crate::readable(rows.into_iter().map(TryInto::try_into))
    }

    /// The members admins picked, by announcement and member id. Without
    /// deleted ones, also when a later member has their id.
    pub async fn picked_members(&self) -> Result<HashMap<(i64, i64), PickedMember>, DbError> {
        let picked: Vec<PickedMember> = sqlx::query_as(
            "SELECT a.id AS announcement_id, m.id, m.username, m.display_name
             FROM announcement a, json_each(a.audience, '$.members') j
             JOIN member m ON m.id = j.value AND m.created_at <= a.sent_at",
        )
        .fetch_all(self.pool())
        .await?;
        Ok(picked
            .into_iter()
            .map(|m| ((m.announcement_id, m.id), m))
            .collect())
    }

    /// Take announcement `id` back, as the admin called `by`: it goes from
    /// every member's list, read or not, and emails not sent yet are not
    /// sent. None if there is none; `false` if it was taken back before.
    pub async fn take_back_announcement(
        &self,
        id: i64,
        by: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<(AnnouncementRecord, bool)>, DbError> {
        let mut tx = self.begin_write().await?;
        let changed = sqlx::query(
            "UPDATE announcement SET taken_back_by = ?1, taken_back_at = ?2
             WHERE id = ?3 AND taken_back_at IS NULL",
        )
        .bind(by)
        .bind(ts(now))
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if changed {
            sqlx::query("DELETE FROM notification WHERE kind = ? AND dedup_key = ?")
                .bind(NotificationKind::Announcement.as_str())
                .bind(dedup_key(id))
                .execute(&mut *tx)
                .await?;
        }
        let record = by_id(&mut tx, id).await?;
        tx.commit().await?;
        Ok(record.map(|r| (r, changed)))
    }

    /// The words of the announcements `ids`, without those taken back.
    pub async fn announcement_texts(
        &self,
        ids: &[i64],
    ) -> Result<HashMap<i64, AnnouncementText>, DbError> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let texts: Vec<AnnouncementText> = sqlx::query_as(
            "SELECT id, title, text, link FROM announcement
             WHERE taken_back_at IS NULL AND id IN (SELECT value FROM json_each(?))",
        )
        .bind(serde_json::to_string(ids)?)
        .fetch_all(self.pool())
        .await?;
        Ok(texts.into_iter().map(|t| (t.id, t)).collect())
    }

    /// The words of announcement `id` for an email to member `member_id`
    /// now. None if it was taken back or has ended, or if they switched
    /// these emails off since it was sent.
    pub async fn announcement_to_email(
        &self,
        id: i64,
        member_id: i64,
        now: DateTime<Utc>,
    ) -> Result<Option<AnnouncementText>, DbError> {
        Ok(sqlx::query_as(
            "SELECT id, title, text, link FROM announcement
             WHERE id = ?1 AND taken_back_at IS NULL AND (ends_at IS NULL OR ends_at > ?3)
               AND NOT EXISTS (SELECT 1 FROM announcement_email_off WHERE member_id = ?2)",
        )
        .bind(id)
        .bind(member_id)
        .bind(ts(now))
        .fetch_optional(self.pool())
        .await?)
    }

    /// The announcement the strip shows member `member_id`: the newest that
    /// has not ended, unless they closed it. Older ones never move up.
    pub async fn current_announcement(
        &self,
        member_id: i64,
        now: DateTime<Utc>,
    ) -> Result<Option<AnnouncementText>, DbError> {
        Ok(sqlx::query_as(concat!(
            "SELECT id, title, text, link FROM (
                 SELECT a.id, a.title, a.text, a.link,
                     EXISTS (SELECT 1 FROM announcement_dismissal d
                             WHERE d.announcement_id = a.id AND d.member_id = m.id) AS closed
                 FROM announcement a JOIN member m ON m.id = ?1
                 WHERE (a.ends_at IS NULL OR a.ends_at > ?2) AND ",
            reads!(),
            " ORDER BY a.id DESC LIMIT 1) WHERE NOT closed"
        ))
        .bind(member_id)
        .bind(ts(now))
        .fetch_optional(self.pool())
        .await?)
    }

    /// Member `member_id` closed the strip about announcement `id` for good;
    /// the notification about it counts as read. `false` if there is no such
    /// announcement for them.
    pub async fn dismiss_announcement(
        &self,
        member_id: i64,
        id: i64,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let theirs: Option<(i64,)> = sqlx::query_as(concat!(
            "SELECT a.id FROM announcement a JOIN member m ON m.id = ?1 WHERE a.id = ?2 AND ",
            reads!()
        ))
        .bind(member_id)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        if theirs.is_none() {
            return Ok(false);
        }
        sqlx::query(
            "INSERT OR IGNORE INTO announcement_dismissal (announcement_id, member_id)
             VALUES (?, ?)",
        )
        .bind(id)
        .bind(member_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE notification SET read_at = ?
             WHERE member_id = ? AND dedup_key = ? AND read_at IS NULL",
        )
        .bind(ts(now))
        .bind(member_id)
        .bind(dedup_key(id))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }
}

#[cfg(test)]
#[path = "announcements_tests.rs"]
mod tests;
