//! Telling the admins about outages: one notification when services stop
//! working, one when they work again.
//!
//! `service_instance.outage_notice` remembers what was done about the
//! outage a service is in, until a check passes: a changed error, a changed
//! connection that fails too, or a restart of Starr tell nothing twice. It
//! goes with the service, so a deleted one is never said to work again.
//!
//! An outage is told once a check has confirmed it [`OUTAGE_LASTS`] after
//! the first failure: a restart or an update of the service passes
//! unnoticed. Outages that begin together are told together: as long as
//! another service began to fail and is not confirmed yet, the notification
//! waits for it, but not longer than new failures are looked at every
//! minute ([`NEWLY_FAILING`]). The end is told by the same rule.

use std::collections::HashSet;

use chrono::{DateTime, TimeDelta, Utc};
use starr_core::members::Category;
use starr_core::notifications::{NotificationKind, NotifiedService, Payload};

use crate::notifications::insert;
use crate::services::NEWLY_FAILING;
use crate::{Database, DbError, ts};

/// How long an outage lasts before the admins are told: longer than a
/// service takes to restart or update.
pub(crate) const OUTAGE_LASTS: TimeDelta = TimeDelta::minutes(5);

/// `category` of the payload, as `account` for account notifications.
const CATEGORY: &str = "service";

/// A service that fails, or whose outage was handled before.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Outage {
    pub service_id: i64,
    pub adapter_type: String,
    name: String,
    last_check_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
    failing_since: Option<DateTime<Utc>>,
    notice: Option<String>,
}

impl Outage {
    /// Its failure counts and is more than being busy.
    fn broken(&self) -> bool {
        self.last_error.as_deref().is_some_and(|e| e != "throttled")
    }

    fn told(&self) -> bool {
        self.notice.as_deref() == Some("sent")
    }

    /// The last check passed.
    fn works(&self) -> bool {
        self.last_error.is_none() && self.failing_since.is_none() && self.last_check_at.is_some()
    }

    /// A check found it broken [`OUTAGE_LASTS`] after the first failure.
    fn confirmed(&self) -> bool {
        self.broken()
            && self
                .failing_since
                .zip(self.last_check_at)
                .is_some_and(|(since, checked)| checked - since >= OUTAGE_LASTS)
    }

    /// Began to fail a moment ago: it is looked at again soon.
    fn just_began(&self, now: DateTime<Utc>) -> bool {
        self.last_error.as_deref() != Some("throttled")
            && self
                .failing_since
                .is_some_and(|since| now - since < NEWLY_FAILING)
    }
}

/// What to do about the outages now.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct OutageNews {
    /// Tell that these do not work.
    failing: Vec<Outage>,
    /// Tell that these work again.
    recovered: Vec<Outage>,
    /// These work again, and nobody hears of it.
    settled: Vec<i64>,
}

impl OutageNews {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.failing.is_empty() && self.recovered.is_empty() && self.settled.is_empty()
    }

    /// Decide over all `outages` at `now`. Nothing is told about those in
    /// `silent` (private services while their category is off); an outage
    /// that lasts until they are not silent any more is told then.
    #[must_use]
    pub fn of(outages: Vec<Outage>, silent: &HashSet<i64>, now: DateTime<Utc>) -> Self {
        let mut news = Self::default();
        let (mut next_to_fail, mut next_to_recover) = (false, false);
        for outage in outages {
            let silent = silent.contains(&outage.service_id);
            match (outage.notice.is_some(), outage.works()) {
                (true, true) if outage.told() && !silent => news.recovered.push(outage),
                (true, true) => news.settled.push(outage.service_id),
                (true, false) => {
                    next_to_recover |= !silent && outage.told() && outage.just_began(now);
                }
                (false, _) if silent => {}
                (false, _) if outage.confirmed() => news.failing.push(outage),
                (false, _) => next_to_fail |= outage.just_began(now),
            }
        }
        let oldest = news.failing.iter().filter_map(|o| o.failing_since).min();
        if next_to_fail && oldest.is_some_and(|since| now - since < NEWLY_FAILING) {
            news.failing.clear();
        }
        if next_to_recover {
            news.recovered.clear();
        }
        news
    }
}

impl Database {
    /// The services that fail or whose outage was handled before.
    pub async fn service_outages(&self) -> Result<Vec<Outage>, DbError> {
        Ok(sqlx::query_as(
            "SELECT id AS service_id, adapter_type, name, last_check_at, last_error,
                 failing_since, outage_notice AS notice
             FROM service_instance
             WHERE (failing_since IS NOT NULL OR outage_notice IS NOT NULL)
               AND adapter_type <> 'wishlist'
             ORDER BY name COLLATE NOCASE",
        )
        .fetch_all(self.pool())
        .await?)
    }

    /// Write `news` to the admin stream: at most one notification each for
    /// failing and for recovered services, and the same again for the
    /// `private` ones, which are not named outside Starr. A service that
    /// was removed or changed since `news` was read is left out.
    pub async fn tell_outages(
        &self,
        news: &OutageNews,
        private: &HashSet<i64>,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        let mut tx = self.begin_write().await?;
        let (mut failing, mut recovered) = (Vec::new(), Vec::new());
        for outage in &news.failing {
            let told = sqlx::query(
                "UPDATE service_instance SET outage_notice = 'sent'
                 WHERE id = ? AND outage_notice IS NULL AND last_error IS ? AND failing_since IS ?",
            )
            .bind(outage.service_id)
            .bind(&outage.last_error)
            .bind(outage.failing_since.map(ts))
            .execute(&mut *tx)
            .await?;
            if told.rows_affected() == 1 {
                failing.push(outage);
            }
        }
        for outage in &news.recovered {
            if settle(&mut tx, outage.service_id).await? {
                recovered.push(outage);
            }
        }
        for id in &news.settled {
            settle(&mut tx, *id).await?;
        }
        for (kind, outages) in [
            (NotificationKind::ServiceFailing, failing),
            (NotificationKind::ServiceRecovered, recovered),
        ] {
            let (hidden, open): (Vec<&Outage>, Vec<&Outage>) = outages
                .into_iter()
                .partition(|o| private.contains(&o.service_id));
            for (category, outages) in [(CATEGORY, open), (Category::Adult.as_str(), hidden)] {
                if outages.is_empty() {
                    continue;
                }
                let key = format!("{}:{category}:{}", kind.as_str(), ts(now));
                insert(&mut tx, None, kind, &payload(category, &outages), &key, now).await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Whether service `id` was only busy at its last check and its failure not
/// told yet. That is no outage: one begins with the next other failure.
pub(crate) async fn only_busy(conn: &mut sqlx::SqliteConnection, id: i64) -> Result<bool, DbError> {
    let (busy,): (bool,) = sqlx::query_as(
        "SELECT last_error IS 'throttled' AND outage_notice IS NULL
         FROM service_instance WHERE id = ?",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await?;
    Ok(busy)
}

/// Close the outage of service `id` if it (still) works.
async fn settle(conn: &mut sqlx::SqliteConnection, id: i64) -> Result<bool, DbError> {
    let res = sqlx::query(
        "UPDATE service_instance SET outage_notice = NULL
         WHERE id = ? AND outage_notice IS NOT NULL AND last_error IS NULL
           AND failing_since IS NULL AND last_check_at IS NOT NULL",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected() == 1)
}

fn payload(category: &str, outages: &[&Outage]) -> Payload {
    let names: Vec<&str> = outages.iter().map(|o| o.name.as_str()).collect();
    Payload {
        title: names.join(", "),
        category: category.to_owned(),
        services: outages
            .iter()
            .map(|o| NotifiedService {
                name: o.name.clone(),
                error: o.last_error.clone(),
                since: o.failing_since.map(ts),
            })
            .collect(),
        ..Payload::default()
    }
}
