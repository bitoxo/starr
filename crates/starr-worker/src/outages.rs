//! Which outages the admins hear about, and which of the services are
//! private. `notifications.deliver` tells them (every minute, only when
//! there is something), so the message leaves in the same run.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use starr_core::categories::is_private;
use starr_core::members::Category;
use starr_db::outages::OutageNews;
use starr_db::{Database, DbError};

use crate::adapters;

/// What there is to tell, and the private ones among the services.
async fn news(db: &Database, now: DateTime<Utc>) -> Result<(OutageNews, HashSet<i64>), DbError> {
    let outages = db.service_outages().await?;
    if outages.is_empty() {
        return Ok(Default::default());
    }
    // Private: of a type that serves nothing else, or used for nothing else
    // here (as in the Inbox).
    let roles = db.list_roles(None).await?;
    let private: HashSet<i64> = outages
        .iter()
        .filter(|o| {
            let used: Vec<Category> = roles
                .iter()
                .filter(|r| r.service_instance_id == o.service_id)
                .map(|r| r.category)
                .collect();
            [adapters::categories(&o.adapter_type), &used]
                .iter()
                .any(|c| !c.is_empty() && c.iter().all(|c| is_private(*c)))
        })
        .map(|o| o.service_id)
        .collect();
    let category_on = private.is_empty()
        || db
            .category_state(Category::Adult)
            .await?
            .enabled_with_statement();
    let none = HashSet::new();
    let silent = if category_on { &none } else { &private };
    Ok((OutageNews::of(outages, silent, now), private))
}

/// Whether [`tell`] has something to do.
pub(crate) async fn has_news(db: &Database, now: DateTime<Utc>) -> Result<bool, DbError> {
    Ok(!news(db, now).await?.0.is_empty())
}

/// Notify the admins about services that stopped working or work again.
pub(crate) async fn tell(db: &Database, now: DateTime<Utc>) -> Result<(), DbError> {
    let (news, private) = news(db, now).await?;
    if news.is_empty() {
        return Ok(());
    }
    db.tell_outages(&news, &private, now).await
}
