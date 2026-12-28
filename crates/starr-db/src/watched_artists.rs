//! The artists a source looks for new albums of by itself (Lidarr), as last
//! read by the `sources.lists` job, and how many members follow each.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use starr_core::source::WatchedArtist;
use uuid::Uuid;

use crate::{Database, DbError, ts};

/// The watched artists of one source instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedArtists {
    /// In the source's order.
    pub artists: Vec<WatchedArtist>,
    /// Last successful read; `None` if none succeeded yet.
    pub fetched_at: Option<DateTime<Utc>>,
    /// Error code of the last read, if it failed (the list of the last
    /// successful read stays).
    pub error: Option<String>,
    pub attempted_at: DateTime<Utc>,
    /// An admin is done with them: those that matter are followed, the
    /// others are left on purpose.
    pub settled: Option<Settled>,
}

/// Since when an admin is done with the watched artists, and who said so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settled {
    pub at: DateTime<Utc>,
    pub by: String,
}

#[derive(Serialize, Deserialize)]
struct ArtistJson {
    name: String,
    mbid: Option<String>,
}

/// Artists JSON, fetched at, error, attempted at, settled at and by.
type Row = (
    String,
    Option<DateTime<Utc>>,
    Option<String>,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    Option<String>,
);

impl Database {
    /// The artists source `instance_id` watches, as last read; `None` if
    /// nobody asked yet.
    pub async fn watched_artists(
        &self,
        instance_id: i64,
    ) -> Result<Option<WatchedArtists>, DbError> {
        let row: Option<Row> = sqlx::query_as(
            "SELECT artists, fetched_at, error, attempted_at, settled_at, settled_by
             FROM source_watched_artists WHERE service_instance_id = ?",
        )
        .bind(instance_id)
        .fetch_optional(self.pool())
        .await?;
        let Some((artists, fetched_at, error, attempted_at, settled_at, settled_by)) = row else {
            return Ok(None);
        };
        let artists: Vec<ArtistJson> = serde_json::from_str(&artists)?;
        Ok(Some(WatchedArtists {
            artists: artists
                .into_iter()
                .map(|a| WatchedArtist {
                    name: a.name,
                    mbid: a.mbid.and_then(|id| Uuid::parse_str(&id).ok()),
                })
                .collect(),
            fetched_at,
            error,
            attempted_at,
            settled: settled_at
                .zip(settled_by)
                .map(|(at, by)| Settled { at, by }),
        }))
    }

    /// Store a successful read. Nothing is stored for an instance that no
    /// longer exists.
    pub async fn store_watched_artists(
        &self,
        instance_id: i64,
        artists: Vec<WatchedArtist>,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        let artists: Vec<ArtistJson> = artists
            .into_iter()
            .map(|a| ArtistJson {
                name: a.name,
                mbid: a.mbid.map(|id| id.to_string()),
            })
            .collect();
        sqlx::query(
            "INSERT INTO source_watched_artists (service_instance_id, artists, fetched_at, attempted_at)
             SELECT ?1, ?2, ?3, ?3 WHERE EXISTS (SELECT 1 FROM service_instance WHERE id = ?1)
             ON CONFLICT (service_instance_id) DO UPDATE SET
                 artists = excluded.artists,
                 fetched_at = excluded.fetched_at,
                 error = NULL,
                 attempted_at = excluded.attempted_at",
        )
        .bind(instance_id)
        .bind(serde_json::to_string(&artists)?)
        .bind(ts(now))
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Record a failed read with error `code`, keeping an earlier list.
    pub async fn store_watched_artists_error(
        &self,
        instance_id: i64,
        code: &str,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO source_watched_artists (service_instance_id, error, attempted_at)
             SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM service_instance WHERE id = ?1)
             ON CONFLICT (service_instance_id) DO UPDATE SET
                 error = excluded.error,
                 attempted_at = excluded.attempted_at",
        )
        .bind(instance_id)
        .bind(code)
        .bind(ts(now))
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Note that `by` is done with the artists source `instance_id` watches,
    /// or no longer (`None`). `false` when nobody ever had them read.
    pub async fn settle_watched_artists(
        &self,
        instance_id: i64,
        by: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let res = sqlx::query(
            "UPDATE source_watched_artists
             SET settled_at = iif(?1 IS NULL, NULL, ?2), settled_by = ?1
             WHERE service_instance_id = ?3",
        )
        .bind(by)
        .bind(ts(now))
        .bind(instance_id)
        .execute(self.pool())
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// How many active members follow each artist, by MBID; artists nobody
    /// follows are left out.
    pub async fn artist_followers(&self) -> Result<HashMap<Uuid, u32>, DbError> {
        let rows: Vec<(Option<String>, u32)> = sqlx::query_as(concat!(
            "SELECT ",
            mb_artist_key!("f.catalog_item_id"),
            ", count(*)
             FROM follow f
             JOIN member m ON m.id = f.member_id AND m.status = 'active'
             JOIN catalog_item c ON c.id = f.catalog_item_id AND c.kind = 'artist'
             WHERE f.ended_at IS NULL
             GROUP BY f.catalog_item_id"
        ))
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(mbid, followers)| Some((Uuid::parse_str(&mbid?).ok()?, followers)))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use starr_core::adapters::SecretClass;

    use super::*;
    use crate::services::{NewServiceInstance, ServiceUpdate, StoredCredential};
    use crate::test_support::t0;

    #[tokio::test]
    async fn the_list_is_kept_through_errors_and_goes_with_the_address() {
        let db = Database::open_in_memory().await.unwrap();
        let id = db
            .create_service(
                &NewServiceInstance {
                    adapter_type: "lidarr",
                    name: "Lidarr",
                    base_url: "http://l",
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
            .id;
        assert_eq!(db.watched_artists(id).await.unwrap(), None);
        let artists = vec![
            WatchedArtist {
                name: "Artist A".into(),
                mbid: Some(Uuid::from_u128(1)),
            },
            WatchedArtist {
                name: "Artist B".into(),
                mbid: None,
            },
        ];
        db.store_watched_artists(id, artists.clone(), t0())
            .await
            .unwrap();
        let later = t0() + TimeDelta::minutes(1);
        db.store_watched_artists_error(id, "transient", later)
            .await
            .unwrap();
        assert_eq!(
            db.watched_artists(id).await.unwrap(),
            Some(WatchedArtists {
                artists: artists.clone(),
                fetched_at: Some(t0()),
                error: Some("transient".into()),
                attempted_at: later,
                settled: None,
            })
        );
        // Done with them, whatever a later read says, until taken back.
        assert!(
            db.settle_watched_artists(id, Some("root"), t0())
                .await
                .unwrap()
        );
        db.store_watched_artists(id, artists.clone(), later)
            .await
            .unwrap();
        let read = db.watched_artists(id).await.unwrap().unwrap();
        assert_eq!(read.error, None);
        let settled = Settled {
            at: t0(),
            by: "root".into(),
        };
        assert_eq!(read.settled, Some(settled));
        assert!(db.settle_watched_artists(id, None, later).await.unwrap());
        assert_eq!(db.watched_artists(id).await.unwrap().unwrap().settled, None);
        db.settle_watched_artists(id, Some("root"), later)
            .await
            .unwrap();

        // A new address may be another Lidarr.
        let update = ServiceUpdate {
            base_url: Some("http://other"),
            ..Default::default()
        };
        db.update_service(id, &update, later).await.unwrap();
        assert_eq!(db.watched_artists(id).await.unwrap(), None);

        // Nothing is stored for a service that is gone.
        assert!(
            !db.settle_watched_artists(999, Some("root"), later)
                .await
                .unwrap()
        );
        db.store_watched_artists(999, artists, later).await.unwrap();
        db.store_watched_artists_error(999, "transient", later)
            .await
            .unwrap();
        assert_eq!(db.watched_artists(999).await.unwrap(), None);
    }
}
