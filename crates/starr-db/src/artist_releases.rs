//! Recent releases of followed artists (`artist_release`), for Discover's
//! "New from your artists" lane.
//!
//! The worker writes them whenever it reads a followed artist's
//! discography anyway (`follows.check` daily, `follows.record` right after
//! a new follow and for followed artists never read so far): the release
//! groups first released on or after a recent window start, of the
//! release types the follow asks for. Each write replaces that artist's
//! rows and notes the artist as read (`artist_release_read`), so the lane
//! reads the database only and knows which artists it still waits for.
//! Only `MusicBrainz` data is stored here. A date known only to the month
//! or year is stored as its first day, with its precision in `album`.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use starr_core::catalog::{DatePrecision, ReleaseType, SecondaryType};
use uuid::Uuid;

use crate::{Database, DbError, ts};

/// How a release date is stored.
const DATE_FORMAT: &str = "%Y-%m-%d";

/// One release group of an artist, as the lane shows it.
#[derive(Debug, PartialEq, Eq)]
pub struct ArtistRelease {
    pub release_group: Uuid,
    pub title: String,
    pub release_date: NaiveDate,
    /// The cover reference for the image proxy, where the catalog named
    /// one.
    pub poster: Option<String>,
    pub artist_credit: String,
    pub primary_type: Option<ReleaseType>,
    pub secondary_types: Vec<SecondaryType>,
    /// How much of `release_date` is known.
    pub date_precision: DatePrecision,
}

/// The `album` column.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AlbumColumn {
    artist_credit: String,
    primary_type: Option<ReleaseType>,
    secondary_types: Vec<SecondaryType>,
    /// Absent for a full date (and in rows of releases before it was kept).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    date_precision: Option<DatePrecision>,
}

impl Database {
    /// Replace the stored releases of artist `artist_id` (a catalog item)
    /// with `releases`, read at `now`, noting the artist as read (also
    /// without any), and forget every stored release first released
    /// before `since` (out of every lane) and every release and read of
    /// an artist nobody follows any more.
    pub async fn store_artist_releases(
        &self,
        artist_id: i64,
        releases: &[ArtistRelease],
        since: NaiveDate,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        let mut tx = self.begin_write().await?;
        sqlx::query(
            "DELETE FROM artist_release
             WHERE artist_id = ?1 OR release_date < ?2
                OR artist_id NOT IN (SELECT catalog_item_id FROM follow WHERE ended_at IS NULL)",
        )
        .bind(artist_id)
        .bind(since.format(DATE_FORMAT).to_string())
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM artist_release_read
             WHERE artist_id NOT IN (SELECT catalog_item_id FROM follow WHERE ended_at IS NULL)",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO artist_release_read (artist_id, read_at) VALUES (?1, ?2)
             ON CONFLICT (artist_id) DO UPDATE SET read_at = excluded.read_at",
        )
        .bind(artist_id)
        .bind(ts(now))
        .execute(&mut *tx)
        .await?;
        for release in releases.iter().filter(|r| r.release_date >= since) {
            let album = serde_json::to_string(&AlbumColumn {
                artist_credit: release.artist_credit.clone(),
                primary_type: release.primary_type,
                secondary_types: release.secondary_types.clone(),
                date_precision: Some(release.date_precision).filter(|p| *p != DatePrecision::Day),
            })
            .map_err(|err| DbError::InvalidData(err.to_string()))?;
            sqlx::query(
                "INSERT INTO artist_release (artist_id, release_group, title, release_date,
                     poster_path, album, read_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (artist_id, release_group) DO NOTHING",
            )
            .bind(artist_id)
            .bind(release.release_group.hyphenated().to_string())
            .bind(&release.title)
            .bind(release.release_date.format(DATE_FORMAT).to_string())
            .bind(release.poster.as_deref())
            .bind(album)
            .bind(ts(now))
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// The stored releases of every artist member `member_id` follows,
    /// first released on or after `since`, each release group once (an
    /// album of two followed artists): those out by `today` newest first,
    /// then the announced ones soonest first. A date known only to the
    /// month or year is out once that month or year is over.
    pub async fn followed_releases(
        &self,
        member_id: i64,
        since: NaiveDate,
        today: NaiveDate,
    ) -> Result<Vec<ArtistRelease>, DbError> {
        // A release group of two followed artists is one card: the row
        // read last (MusicBrainz may have changed its title or date).
        let rows: Vec<ReleaseRow> = sqlx::query_as(
            "SELECT release_group, title, release_date, poster_path, album FROM (
                 SELECT r.*,
                        CASE json_extract(r.album, '$.datePrecision')
                            WHEN 'month' THEN date(r.release_date, '+1 month', '-1 day')
                            WHEN 'year' THEN date(r.release_date, '+1 year', '-1 day')
                            ELSE r.release_date END AS last_day,
                        row_number() OVER (PARTITION BY r.release_group
                                                ORDER BY r.read_at DESC, r.artist_id) AS n
                 FROM artist_release r
                 WHERE r.artist_id IN (SELECT f.catalog_item_id FROM follow f
                                       WHERE f.member_id = ?1 AND f.ended_at IS NULL
                                         AND f.category = 'music'))
             WHERE n = 1 AND release_date >= ?2
             ORDER BY last_day > ?3,
                      CASE WHEN last_day > ?3 THEN release_date END,
                      release_date DESC, title, release_group",
        )
        .bind(member_id)
        .bind(since.format(DATE_FORMAT).to_string())
        .bind(today.format(DATE_FORMAT).to_string())
        .fetch_all(self.pool())
        .await?;
        Ok(readable(rows))
    }

    /// The stored releases of artist `artist_id` (a catalog item), newest
    /// first: what an artist page shows while the catalog cannot be read.
    pub async fn artist_releases(&self, artist_id: i64) -> Result<Vec<ArtistRelease>, DbError> {
        let rows: Vec<ReleaseRow> = sqlx::query_as(
            "SELECT release_group, title, release_date, poster_path, album FROM artist_release
             WHERE artist_id = ?1
             ORDER BY release_date DESC, title, release_group",
        )
        .bind(artist_id)
        .fetch_all(self.pool())
        .await?;
        Ok(readable(rows))
    }
}

/// An `artist_release` row: release group, title, date, poster, album.
type ReleaseRow = (String, String, String, Option<String>, String);

/// The releases of `rows`. A row this binary cannot read (a release type
/// a newer release knows, after a rollback) is left out, not the rest.
fn readable(rows: Vec<ReleaseRow>) -> Vec<ArtistRelease> {
    let mut out = Vec::with_capacity(rows.len());
    for (release_group, title, date, poster, album) in rows {
        let parsed = (
            Uuid::parse_str(&release_group),
            NaiveDate::parse_from_str(&date, DATE_FORMAT),
            serde_json::from_str::<AlbumColumn>(&album),
        );
        let (Ok(release_group), Ok(release_date), Ok(album)) = parsed else {
            tracing::warn!(release_group, "an unreadable kept release is left out");
            continue;
        };
        out.push(ArtistRelease {
            release_group,
            title,
            release_date,
            poster,
            artist_credit: album.artist_credit,
            primary_type: album.primary_type,
            secondary_types: album.secondary_types,
            date_precision: album.date_precision.unwrap_or_default(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn release(id: u128, title: &str, date: NaiveDate) -> ArtistRelease {
        ArtistRelease {
            release_group: Uuid::from_u128(id),
            title: title.to_owned(),
            release_date: date,
            poster: Some(format!("caa:{}", Uuid::from_u128(id))),
            artist_credit: "Placeholder Artist".to_owned(),
            primary_type: Some(ReleaseType::Album),
            secondary_types: vec![SecondaryType::Live],
            date_precision: DatePrecision::Day,
        }
    }

    /// An artist item followed by member 1 (or not followed at all).
    async fn artist(db: &Database, name: &str, followed: bool) -> i64 {
        let (id,): (i64,) = sqlx::query_as(
            "INSERT INTO catalog_item (kind, title, created_at, updated_at)
             VALUES ('artist', ?1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')
             RETURNING id",
        )
        .bind(name)
        .fetch_one(db.pool())
        .await
        .unwrap();
        if followed {
            sqlx::query(
                "INSERT INTO follow (member_id, catalog_item_id, category, known_through,
                     created_at)
                 VALUES (1, ?1, 'music', '2026-12-01', '2026-12-01T00:00:00.000Z')",
            )
            .bind(id)
            .execute(db.pool())
            .await
            .unwrap();
        }
        id
    }

    /// The day the lanes are read on.
    fn today() -> NaiveDate {
        day(2026, 12, 14)
    }

    /// Released ones first, newest first; then the announced ones,
    /// soonest first (a release on the day counts as out).
    #[tokio::test]
    async fn released_newest_first_then_announced_soonest_first() {
        let db = setup().await;
        let since = day(2026, 9, 1);
        let a = artist(&db, "A", true).await;
        db.store_artist_releases(
            a,
            &[
                release(1, "September", day(2026, 9, 20)),
                release(2, "Far", day(2027, 6, 1)),
                release(3, "Today", today()),
                release(4, "Soon", day(2026, 12, 20)),
                release(5, "November", day(2026, 11, 2)),
            ],
            since,
            Utc::now(),
        )
        .await
        .unwrap();
        let titles: Vec<String> = db
            .followed_releases(1, since, today())
            .await
            .unwrap()
            .into_iter()
            .map(|r| r.title)
            .collect();
        assert_eq!(titles, ["Today", "November", "September", "Soon", "Far"]);
    }

    /// A release known only to this month or this year is announced until
    /// that month or year is over: it is not out on its first day.
    #[tokio::test]
    async fn a_partial_date_of_the_running_period_is_announced() {
        let db = setup().await;
        let since = day(2026, 9, 1);
        let a = artist(&db, "A", true).await;
        let partial = |id, title, date, precision| ArtistRelease {
            date_precision: precision,
            ..release(id, title, date)
        };
        db.store_artist_releases(
            a,
            &[
                release(1, "Out", day(2026, 12, 2)),
                partial(2, "This month", day(2026, 12, 1), DatePrecision::Month),
                partial(3, "Last month", day(2026, 11, 1), DatePrecision::Month),
                release(4, "Christmas", day(2026, 12, 24)),
            ],
            since,
            Utc::now(),
        )
        .await
        .unwrap();
        let titles: Vec<String> = db
            .followed_releases(1, since, today())
            .await
            .unwrap()
            .into_iter()
            .map(|r| r.title)
            .collect();
        assert_eq!(titles, ["Out", "Last month", "This month", "Christmas"]);
    }

    /// A year or a month alone stays that: nothing reads it as its first
    /// day.
    #[tokio::test]
    async fn a_partial_date_keeps_its_precision() {
        let db = setup().await;
        let since = day(2026, 9, 1);
        let a = artist(&db, "A", true).await;
        let partial = |id, title, date, precision| ArtistRelease {
            date_precision: precision,
            ..release(id, title, date)
        };
        let kept = [
            partial(1, "Month", day(2027, 3, 1), DatePrecision::Month),
            partial(2, "Year", day(2028, 1, 1), DatePrecision::Year),
        ];
        db.store_artist_releases(a, &kept, since, Utc::now())
            .await
            .unwrap();
        assert_eq!(db.followed_releases(1, since, today()).await.unwrap(), kept);
    }

    async fn setup() -> Database {
        let db = Database::open_in_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO member (id, username, email, display_name, created_at)
             VALUES (1, 'mia', 'mia@example.com', 'Mia', '2026-01-01T00:00:00.000Z')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db
    }

    #[tokio::test]
    async fn followed_artists_releases_newest_first_each_once() {
        let db = setup().await;
        let now = Utc::now();
        let since = day(2026, 9, 1);
        let a = artist(&db, "A", true).await;
        let b = artist(&db, "B", true).await;
        let other = artist(&db, "Not followed", false).await;
        db.store_artist_releases(
            a,
            &[
                release(1, "Old", day(2026, 8, 31)),
                release(2, "Shared", day(2026, 11, 1)),
                release(3, "Coming", day(2027, 2, 1)),
            ],
            since,
            now,
        )
        .await
        .unwrap();
        db.store_artist_releases(b, &[release(2, "Shared", day(2026, 11, 1))], since, now)
            .await
            .unwrap();
        db.store_artist_releases(other, &[release(4, "Other", day(2026, 12, 1))], since, now)
            .await
            .unwrap();

        let found = db.followed_releases(1, since, today()).await.unwrap();
        let titles: Vec<&str> = found.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, ["Shared", "Coming"]);
        assert_eq!(found[0], release(2, "Shared", day(2026, 11, 1)));

        // A later read replaces the artist's rows.
        db.store_artist_releases(a, &[], since, now).await.unwrap();
        let titles: Vec<String> = db
            .followed_releases(1, since, today())
            .await
            .unwrap()
            .into_iter()
            .map(|r| r.title)
            .collect();
        assert_eq!(titles, ["Shared"]);
        // Nothing for an ended follow.
        sqlx::query("UPDATE follow SET ended_at = '2026-12-02T00:00:00.000Z'")
            .execute(db.pool())
            .await
            .unwrap();
        assert_eq!(
            db.followed_releases(1, since, today()).await.unwrap(),
            Vec::new()
        );
    }

    /// One artist's kept releases, newest first, whoever follows them.
    #[tokio::test]
    async fn an_artists_kept_releases_newest_first() {
        let db = setup().await;
        let since = day(2026, 9, 1);
        let a = artist(&db, "A", true).await;
        let b = artist(&db, "B", true).await;
        db.store_artist_releases(
            a,
            &[
                release(1, "Older", day(2026, 10, 1)),
                release(2, "Newer", day(2027, 1, 1)),
            ],
            since,
            Utc::now(),
        )
        .await
        .unwrap();
        db.store_artist_releases(b, &[release(3, "B's", day(2026, 11, 1))], since, Utc::now())
            .await
            .unwrap();
        let titles: Vec<String> = db
            .artist_releases(a)
            .await
            .unwrap()
            .into_iter()
            .map(|r| r.title)
            .collect();
        assert_eq!(titles, ["Newer", "Older"]);
        assert_eq!(db.artist_releases(999).await.unwrap(), Vec::new());
    }

    #[tokio::test]
    async fn an_unreadable_row_is_left_out_not_the_lane() {
        let db = setup().await;
        let since = day(2026, 9, 1);
        let a = artist(&db, "A", true).await;
        db.store_artist_releases(
            a,
            &[release(1, "Fine", day(2026, 10, 1))],
            since,
            Utc::now(),
        )
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO artist_release (artist_id, release_group, title, release_date, album,
                 read_at)
             VALUES (?1, '00000000-0000-0000-0000-000000000002', 'Newer type', '2026-10-02',
                     '{\"artistCredit\":\"A\",\"primaryType\":\"hologram\",\"secondaryTypes\":[]}',
                     '2026-10-02T00:00:00.000Z')",
        )
        .bind(a)
        .execute(db.pool())
        .await
        .unwrap();
        let titles: Vec<String> = db
            .followed_releases(1, since, today())
            .await
            .unwrap()
            .into_iter()
            .map(|r| r.title)
            .collect();
        assert_eq!(titles, ["Fine"]);
    }

    #[tokio::test]
    async fn releases_before_the_window_are_forgotten() {
        let db = setup().await;
        let now = Utc::now();
        let a = artist(&db, "A", true).await;
        let b = artist(&db, "B", true).await;
        db.store_artist_releases(
            a,
            &[release(1, "Older", day(2026, 9, 5))],
            day(2026, 9, 1),
            now,
        )
        .await
        .unwrap();
        // A later write for another artist with a later window start.
        db.store_artist_releases(b, &[], day(2026, 10, 1), now)
            .await
            .unwrap();
        let (rows,): (i64,) = sqlx::query_as("SELECT count(*) FROM artist_release")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(rows, 0);
    }
}
