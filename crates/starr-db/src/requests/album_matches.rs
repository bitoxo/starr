//! Ordered albums and the albums without a `MusicBrainz` ID on the music
//! servers that may be them (`starr_core::album_match`).
//!
//! A confirmed match marks the album as arrived ([`super::by_hand`]), so
//! everything that is true of such a mark is true here: it lasts through
//! every check, also in an older release, until somebody takes it back or a
//! music server shows the album under its own ID.

use chrono::{DateTime, Utc};
use sqlx::SqliteConnection;
use starr_core::album_match::{ListedAlbum, OrderedAlbum};
use uuid::Uuid;

use super::by_hand::{self, Unmarked};
use super::{Actor, mbid, note, requests_wanting};
use crate::{Database, DbError, ts};

/// Who marked an album Starr matched without asking.
const STARR: &str = "Starr";

/// An order Starr looks for on the music servers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchOrder {
    pub acquisition_id: i64,
    pub release_group: Uuid,
    pub album: OrderedAlbum,
    /// Its number of tracks is that of the edition there is, not the usual
    /// one.
    pub counted: bool,
    /// Set for one that was matched with an album the server no longer
    /// lists: that match.
    pub lost: Option<LostMatch>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LostMatch {
    pub id: i64,
    /// What it looked like.
    pub album: ListedAlbum,
}

/// A match that counts, at one server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountingMatch {
    pub id: i64,
    pub remote_id: String,
    pub release_group: Option<Uuid>,
    pub missing_runs: u32,
    pub last_seen: DateTime<Utc>,
    /// As many as the album had.
    pub tracks: Option<u32>,
}

/// An album of a server for an order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub acquisition_id: i64,
    pub remote_id: String,
    pub album: ListedAlbum,
}

/// A match an admin has to decide on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenMatch {
    pub id: i64,
    /// `None`: suggested. Else it counted, and the server lists the album
    /// no longer since then.
    pub vanished_at: Option<DateTime<Utc>>,
    pub found_at: DateTime<Utc>,
    pub acquisition_id: i64,
    pub release_group: Option<Uuid>,
    pub poster_path: Option<String>,
    pub ordered: OrderedAlbum,
    /// `None`: Starr knows the server no more.
    pub service: Option<String>,
    pub listed: ListedAlbum,
}

/// An album on a music server as it was matched with an order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matched {
    /// Starr did it without asking.
    pub automatic: bool,
    /// `None`: Starr knows the server no more.
    pub service: Option<String>,
    pub album: ListedAlbum,
}

#[derive(sqlx::FromRow)]
pub(crate) struct ListedRow {
    #[sqlx(rename = "listed_artist")]
    artist: Option<String>,
    #[sqlx(rename = "listed_title")]
    title: Option<String>,
    #[sqlx(rename = "listed_year")]
    year: Option<i64>,
    #[sqlx(rename = "listed_tracks")]
    tracks: Option<i64>,
}

impl ListedRow {
    /// `None` where no match was joined.
    pub(crate) fn read(self) -> Option<ListedAlbum> {
        Some(ListedAlbum {
            artist: self.artist,
            artist_id: None,
            title: self.title?,
            year: count(self.year),
            tracks: count(self.tracks),
        })
    }
}

/// SQL: the columns of a [`ListedRow`] from `server_album_match m`.
macro_rules! listed_columns {
    () => {
        "m.artist AS listed_artist, m.title AS listed_title, m.year AS listed_year,
         m.tracks AS listed_tracks"
    };
}
pub(crate) use listed_columns;

#[derive(sqlx::FromRow)]
struct CountingRow {
    id: i64,
    remote_id: String,
    release_group: Option<String>,
    missing_runs: u32,
    last_seen: DateTime<Utc>,
    tracks: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct OrderedRow {
    acquisition_id: i64,
    release_group: Option<String>,
    artist: String,
    artist_id: Option<String>,
    title: String,
    secondary_types: Option<String>,
    year: Option<i64>,
    track_count: Option<i64>,
    counted: bool,
    unasked: bool,
    settled: bool,
}

impl OrderedRow {
    fn read(self) -> OrderedAlbum {
        OrderedAlbum {
            artist: self.artist,
            artist_id: mbid(self.artist_id.as_deref()),
            title: self.title,
            // Types a newer release stored are left out, not an error.
            secondary_types: self
                .secondary_types
                .and_then(|json| serde_json::from_str::<Vec<serde_json::Value>>(&json).ok())
                .unwrap_or_default()
                .into_iter()
                .filter_map(|t| serde_json::from_value(t).ok())
                .collect(),
            year: count(self.year),
            tracks: count(self.track_count),
            unasked: self.unasked,
            settled: self.settled,
        }
    }
}

/// SQL: the columns of an [`OrderedRow`] for acquisition `a` of album `c` by
/// artist `p`. A part of the album under its own ID, wherever, means that
/// the files without one are asked about; so do tracks the sorter misses, a
/// wrong album, and old files that were replaced within the last hour, unless
/// a server has scanned since: they may be it.
macro_rules! ordered_columns {
    () => {
        concat!(
            "a.id AS acquisition_id, ",
            mb_release_group_key!("c.id"),
            " AS release_group, p.title AS artist, ",
            mb_artist_key!("p.id"),
            " AS artist_id, c.title,
              json_extract(c.metadata, '$.secondaryTypes') AS secondary_types,
              CAST(substr(json_extract(c.metadata, '$.releaseDate'), 1, 4) AS INTEGER) AS year,
              ",
            expected_of_order!("c", "c.id"),
            " AS track_count,
              coalesce(",
            edition_tracks!("c.id"),
            ", a.source_tracks) IS NOT NULL AS counted,
              NOT EXISTS (SELECT 1 FROM acquisition_sorting q
                          WHERE q.acquisition_id = a.id
                            AND json_extract(q.album, '$.missing.count') > 0)
              AND NOT EXISTS (SELECT 1 FROM server_album_match r
                          WHERE r.catalog_item_id = c.id AND r.state = 'refused')
              AND NOT EXISTS (SELECT 1 FROM inventory ti
                              WHERE ti.kind = 'album' AND ti.present_since IS NOT NULL
                                AND ti.natural_key = 'album:mbrg:' || ",
            mb_release_group_key!("c.id"),
            ") AND NOT EXISTS (SELECT 1 FROM acquisition_sorting q
                              WHERE q.acquisition_id = a.id
                                AND (q.wrong_since IS NOT NULL
                                     OR q.bin ->> '$.replacedAt' BETWEEN
                                            strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 hour')
                                            AND strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+10 minutes')
                                        AND NOT EXISTS (
                                            SELECT 1 FROM library_scan l
                                            WHERE l.covered_at > q.bin ->> '$.replacedAt')))
                  AS unasked,
              a.state = 'available' AND NOT EXISTS (
                  SELECT 1 FROM server_album_match g
                  WHERE g.catalog_item_id = c.id AND g.state = 'confirmed'
                    AND g.missing_runs > 0) AS settled"
        )
    };
}

/// SQL: the wishlist's acquisition `a`, its service `s`, album `c`, artist `p`.
macro_rules! from_orders {
    () => {
        " FROM acquisition a
         JOIN service_instance s ON s.id = a.service_instance_id AND s.adapter_type = 'wishlist'
         JOIN catalog_item c ON c.id = a.catalog_item_id AND c.kind = 'album'
         JOIN catalog_item p ON p.id = c.parent_id "
    };
}

/// SQL: somebody still wants order `a`.
macro_rules! wanted {
    () => {
        "EXISTS (SELECT 1 FROM request_item w
                 WHERE w.acquisition_id = a.id AND w.decision = 'approved')"
    };
}
pub(crate) use wanted;

/// SQL: Starr looks for order `a` (its place on the list is settled).
macro_rules! looked_for {
    () => {
        concat!(
            on_the_list!(),
            " AND a.state IN ('submitted', 'partially_available')"
        )
    };
}
pub(crate) use looked_for;

/// SQL: match `m` of order `a` waits for an admin: a suggestion for one
/// Starr looks for (or whose match is gone), of a server music listens in
/// and not of an album matched with another order; or a match that counts
/// and whose album is gone.
macro_rules! open_match {
    () => {
        concat!(
            "((m.state = 'suggested'
               AND EXISTS (SELECT 1 FROM service_role r
                           WHERE r.service_instance_id = m.service_instance_id
                             AND r.kind = 'consume' AND r.category = 'music')
               AND NOT EXISTS (SELECT 1 FROM server_album_match o
                               WHERE o.service_instance_id = m.service_instance_id
                                 AND o.remote_id = m.remote_id AND o.state = 'confirmed')
               AND ((",
            looked_for!(),
            ") OR (a.state = 'available' AND ",
            wanted!(),
            " AND EXISTS (SELECT 1 FROM server_album_match g
                               WHERE g.catalog_item_id = c.id AND g.state = 'confirmed'
                                 AND g.vanished_at IS NOT NULL))))
              OR (m.state = 'confirmed' AND m.vanished_at IS NOT NULL
                  AND a.state = 'available' AND ",
            wanted!(),
            "))"
        )
    };
}
pub(crate) use open_match;

fn count(n: Option<i64>) -> Option<u32> {
    n.and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0)
}

/// The album `remote_id` of server `service` is album `item` from now on,
/// instead of what was matched with it before.
async fn write_confirmed(
    conn: &mut SqliteConnection,
    item: i64,
    service: i64,
    remote_id: &str,
    album: &ListedAlbum,
    by: Option<&str>,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query("DELETE FROM server_album_match WHERE catalog_item_id = ? AND state = 'confirmed'")
        .bind(item)
        .execute(&mut *conn)
        .await?;
    write_match(conn, item, service, remote_id, album, now).await?;
    sqlx::query(
        "UPDATE server_album_match SET state = 'confirmed', decided_at = ?1, decided_by = ?2
         WHERE catalog_item_id = ?3 AND service_instance_id = ?4 AND remote_id = ?5",
    )
    .bind(ts(now))
    .bind(by)
    .bind(item)
    .bind(service)
    .bind(remote_id)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Store an album of a server for album `item`: suggested if it is new, else
/// only with what the server says now.
async fn write_match(
    conn: &mut SqliteConnection,
    item: i64,
    service: i64,
    remote_id: &str,
    album: &ListedAlbum,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO server_album_match (catalog_item_id, service_instance_id, remote_id, state,
             artist, title, year, tracks, found_at, last_seen)
         VALUES (?1, ?2, ?3, 'suggested', ?4, ?5, ?6, ?7, ?8, ?8)
         ON CONFLICT (catalog_item_id, service_instance_id, remote_id) DO UPDATE SET
             artist = excluded.artist, title = excluded.title, year = excluded.year,
             tracks = excluded.tracks, last_seen = excluded.last_seen",
    )
    .bind(item)
    .bind(service)
    .bind(remote_id)
    .bind(album.artist.as_deref())
    .bind(&album.title)
    .bind(album.year)
    .bind(album.tracks)
    .bind(ts(now))
    .execute(conn)
    .await?;
    Ok(())
}

/// The mark of album `item` is taken back by admin `by`: the matched album
/// is not matched with it again.
pub(super) async fn take_back(
    conn: &mut SqliteConnection,
    item: i64,
    by: &str,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE server_album_match SET state = 'refused', decided_at = ?1, decided_by = ?2,
             missing_runs = 0, vanished_at = NULL
         WHERE catalog_item_id = ?3 AND state = 'confirmed'",
    )
    .bind(ts(now))
    .bind(by)
    .bind(item)
    .execute(conn)
    .await?;
    Ok(())
}

/// Album `item` starts over, or an admin says without a match that it is
/// there: only refusals stay.
pub(super) async fn forget(conn: &mut SqliteConnection, item: i64) -> Result<(), DbError> {
    sqlx::query("DELETE FROM server_album_match WHERE catalog_item_id = ? AND state <> 'refused'")
        .bind(item)
        .execute(conn)
        .await?;
    Ok(())
}

impl Database {
    /// End matches that say nothing any more: an album its music server has
    /// under its own ID is there without them (one that only another server
    /// has so keeps both), and one whose mark an older release took away is
    /// only a suggestion. A match at a server music no longer listens in,
    /// or that was removed, is gone with it.
    pub async fn settle_matches(&self, now: DateTime<Utc>) -> Result<(), DbError> {
        let mut tx = self.begin_write().await?;
        let known: Vec<(i64,)> = sqlx::query_as(concat!(
            "SELECT c.id FROM server_album_match m JOIN catalog_item c ON c.id = m.catalog_item_id
             WHERE m.state = 'confirmed'
               AND (m.missing_runs > 0 OR m.service_instance_id IS NULL
                    OR EXISTS (SELECT 1 FROM inventory i
                               WHERE i.service_instance_id = m.service_instance_id
                                 AND i.present_since IS NOT NULL
                                 AND i.natural_key = 'album:mbrg:' || ",
            mb_release_group_key!("c.id"),
            ")) AND ",
            recognised!()
        ))
        .fetch_all(&mut *tx)
        .await?;
        for (item,) in known {
            forget(&mut tx, item).await?;
            sqlx::query("DELETE FROM album_match WHERE catalog_item_id = ?")
                .bind(item)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query(
            "UPDATE server_album_match SET state = 'suggested', decided_at = NULL,
                 decided_by = NULL, missing_runs = 0, vanished_at = NULL
             WHERE state = 'confirmed' AND NOT EXISTS (
                 SELECT 1 FROM album_match h
                 JOIN acquisition a ON a.catalog_item_id = h.catalog_item_id
                      AND a.state = 'available'
                 JOIN service_instance s ON s.id = a.service_instance_id
                      AND s.adapter_type = 'wishlist'
                 WHERE h.catalog_item_id = server_album_match.catalog_item_id)",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE server_album_match SET missing_runs = max(missing_runs, 1),
                 vanished_at = coalesce(vanished_at, ?)
             WHERE state = 'confirmed' AND NOT EXISTS (
                 SELECT 1 FROM service_role r
                 WHERE r.service_instance_id = server_album_match.service_instance_id
                   AND r.kind = 'consume' AND r.category = 'music')",
        )
        .bind(ts(now))
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM server_album_match
             WHERE state = 'suggested' AND service_instance_id IS NULL",
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Whether there is anything to look for ([`Self::orders_to_match`]).
    pub async fn matches_wait(&self) -> Result<bool, DbError> {
        let (waits,): (bool,) = sqlx::query_as(concat!(
            "SELECT EXISTS (SELECT 1",
            from_orders!(),
            "WHERE (",
            looked_for!(),
            ") OR (a.state = 'available' AND EXISTS (
                 SELECT 1 FROM server_album_match m
                 WHERE m.catalog_item_id = c.id AND m.state = 'confirmed'
                   AND m.missing_runs > 0)))"
        ))
        .fetch_one(self.pool())
        .await?;
        Ok(waits)
    }

    /// The orders to look for: those open on the list, and those matched
    /// with an album that a server lists no longer. With them, `settled`,
    /// what else has arrived, from any source.
    pub async fn orders_to_match(&self) -> Result<Vec<MatchOrder>, DbError> {
        #[derive(sqlx::FromRow)]
        struct Row {
            #[sqlx(flatten)]
            ordered: OrderedRow,
            lost_id: Option<i64>,
            #[sqlx(flatten)]
            listed: ListedRow,
        }
        let rows: Vec<Row> = sqlx::query_as(concat!(
            "SELECT ",
            ordered_columns!(),
            ", m.id AS lost_id, ",
            listed_columns!(),
            " FROM acquisition a
             LEFT JOIN service_instance s ON s.id = a.service_instance_id
             JOIN catalog_item c ON c.id = a.catalog_item_id AND c.kind = 'album'
             JOIN catalog_item p ON p.id = c.parent_id
             LEFT JOIN server_album_match m ON m.catalog_item_id = c.id
                  AND m.state = 'confirmed' AND m.missing_runs > 0 AND a.state = 'available'
                  AND s.adapter_type = 'wishlist'
             WHERE (",
            looked_for!(),
            ") OR m.id IS NOT NULL OR a.state = 'available' ORDER BY a.id"
        ))
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                Some(MatchOrder {
                    acquisition_id: row.ordered.acquisition_id,
                    counted: row.ordered.counted,
                    release_group: mbid(row.ordered.release_group.as_deref())?,
                    lost: row
                        .lost_id
                        .zip(row.listed.read())
                        .map(|(id, album)| LostMatch { id, album }),
                    album: row.ordered.read(),
                })
            })
            .collect())
    }

    /// The matches that count at server `service`.
    pub async fn counting_matches(&self, service: i64) -> Result<Vec<CountingMatch>, DbError> {
        let rows: Vec<CountingRow> = sqlx::query_as(concat!(
            "SELECT m.id, m.remote_id, ",
            mb_release_group_key!("m.catalog_item_id"),
            " AS release_group, m.missing_runs, m.last_seen, m.tracks FROM server_album_match m
                 WHERE m.service_instance_id = ? AND m.state = 'confirmed' ORDER BY m.id"
        ))
        .bind(service)
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| CountingMatch {
                id: row.id,
                remote_id: row.remote_id,
                release_group: mbid(row.release_group.as_deref()),
                missing_runs: row.missing_runs,
                last_seen: row.last_seen,
                tracks: count(row.tracks),
            })
            .collect())
    }

    /// The albums of server `service` refused for an order, as
    /// (acquisition, ID at the server).
    pub async fn refused_matches(&self, service: i64) -> Result<Vec<(i64, String)>, DbError> {
        Ok(sqlx::query_as(
            "SELECT a.id, m.remote_id FROM server_album_match m
             JOIN acquisition a ON a.catalog_item_id = m.catalog_item_id
             JOIN service_instance s ON s.id = a.service_instance_id
                  AND s.adapter_type = 'wishlist'
             WHERE m.service_instance_id = ? AND m.state = 'refused'",
        )
        .bind(service)
        .fetch_all(self.pool())
        .await?)
    }

    /// Which of `libraries` of server `service` count for music.
    pub async fn music_libraries(
        &self,
        service: i64,
        libraries: &[&str],
    ) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as(concat!(
            "SELECT x.id FROM (SELECT l.value AS id, json_array(l.value) AS library_ids,
                                      ?1 AS service_instance_id FROM json_each(?2) l) x
             JOIN service_role r ON r.service_instance_id = x.service_instance_id
                  AND r.kind = 'consume' AND r.category = 'music'
             WHERE ",
            in_role_libraries!("r", "x")
        ))
        .bind(service)
        .bind(serde_json::to_string(libraries)?)
        .fetch_all(self.pool())
        .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    /// The server still lists the album of match `id`, as `remote_id`, and
    /// says `album`.
    pub async fn match_seen(
        &self,
        id: i64,
        remote_id: &str,
        album: &ListedAlbum,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        let mut tx = self.begin_write().await?;
        // Under a new ID it may have been offered or refused before.
        sqlx::query(
            "DELETE FROM server_album_match
             WHERE id <> ?1 AND remote_id = ?2 AND state <> 'confirmed'
               AND (catalog_item_id, service_instance_id) IN (
                   SELECT catalog_item_id, service_instance_id FROM server_album_match
                   WHERE id = ?1 AND state = 'confirmed')",
        )
        .bind(id)
        .bind(remote_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE server_album_match SET artist = ?1, title = ?2, year = ?3, tracks = ?4,
                 last_seen = ?5, missing_runs = 0, vanished_at = NULL,
                 remote_id = iif(EXISTS (
                     SELECT 1 FROM server_album_match o
                     WHERE o.service_instance_id = server_album_match.service_instance_id
                       AND o.remote_id = ?7 AND o.state = 'confirmed'), remote_id, ?7)
             WHERE id = ?6 AND state = 'confirmed'",
        )
        .bind(album.artist.as_deref())
        .bind(&album.title)
        .bind(album.year)
        .bind(album.tracks)
        .bind(ts(now))
        .bind(id)
        .bind(remote_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// A complete reading of the server lacks the album of match `id`;
    /// `gone`: often and long enough to ask an admin.
    pub async fn match_missed(
        &self,
        id: i64,
        gone: bool,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE server_album_match SET missing_runs = missing_runs + 1,
                 vanished_at = iif(?1, coalesce(vanished_at, ?2), vanished_at)
             WHERE id = ?3 AND state = 'confirmed'",
        )
        .bind(gone)
        .bind(ts(now))
        .bind(id)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// The album of match `id`, which a server lists no longer, is `album`
    /// at server `service` now. Who decided it stays. `false` if somebody
    /// was faster.
    pub async fn match_moved(
        &self,
        id: i64,
        service: i64,
        remote_id: &str,
        album: &ListedAlbum,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let lost: Option<(i64, Option<String>)> = sqlx::query_as(
            "SELECT catalog_item_id, decided_by FROM server_album_match
             WHERE id = ?1 AND state = 'confirmed' AND missing_runs > 0
               AND NOT EXISTS (SELECT 1 FROM server_album_match o
                               WHERE o.service_instance_id = ?2 AND o.remote_id = ?3
                                 AND o.state = 'confirmed' AND o.id <> ?1)
               AND NOT EXISTS (SELECT 1 FROM server_album_match r
                               WHERE r.catalog_item_id = server_album_match.catalog_item_id
                                 AND r.service_instance_id = ?2 AND r.remote_id = ?3
                                 AND r.state = 'refused')",
        )
        .bind(id)
        .bind(service)
        .bind(remote_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((item, by)) = lost else {
            return Ok(false);
        };
        write_confirmed(&mut tx, item, service, remote_id, album, by.as_deref(), now).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Replace the suggestions of server `service`. What was refused stays
    /// refused. After an incomplete reading none is dropped.
    pub async fn store_suggestions(
        &self,
        service: i64,
        suggestions: &[Suggestion],
        complete: bool,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        let mut tx = self.begin_write().await?;
        let mut kept: Vec<(i64, &str)> = Vec::with_capacity(suggestions.len());
        for s in suggestions {
            let item: Option<(i64,)> =
                sqlx::query_as("SELECT catalog_item_id FROM acquisition WHERE id = ?")
                    .bind(s.acquisition_id)
                    .fetch_optional(&mut *tx)
                    .await?;
            let Some((item,)) = item else { continue };
            write_match(&mut tx, item, service, &s.remote_id, &s.album, now).await?;
            kept.push((item, &s.remote_id));
        }
        if complete {
            sqlx::query(
                "DELETE FROM server_album_match
                 WHERE service_instance_id = ?1 AND state = 'suggested'
                   AND NOT EXISTS (SELECT 1 FROM json_each(?2) k
                                   WHERE json_extract(k.value, '$[0]') = catalog_item_id
                                     AND json_extract(k.value, '$[1]') = remote_id)",
            )
            .bind(service)
            .bind(serde_json::to_string(&kept)?)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Starr is certain that album `found` of server `service` is the order:
    /// it has arrived. `false` if the order no longer waits, the album is
    /// another order's, or an admin refused something for it meanwhile.
    pub async fn match_unasked(
        &self,
        service: i64,
        found: &Suggestion,
        actor: Actor<'_>,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let open: Option<(i64, String)> = sqlx::query_as(concat!(
            "SELECT c.id, (SELECT v.name FROM service_instance v WHERE v.id = ?2)",
            from_orders!(),
            "WHERE a.id = ?1 AND ",
            looked_for!(),
            " AND EXISTS (SELECT 1 FROM service_instance v WHERE v.id = ?2)
              AND NOT EXISTS (SELECT 1 FROM server_album_match r
                              WHERE r.catalog_item_id = c.id AND r.state = 'refused')
              AND NOT EXISTS (SELECT 1 FROM server_album_match o
                              WHERE o.service_instance_id = ?2 AND o.remote_id = ?3
                                AND o.state = 'confirmed')"
        ))
        .bind(found.acquisition_id)
        .bind(service)
        .bind(&found.remote_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((item, server)) = open else {
            return Ok(false);
        };
        write_confirmed(
            &mut tx,
            item,
            service,
            &found.remote_id,
            &found.album,
            None,
            now,
        )
        .await?;
        let how = matched_line(&found.album, &server);
        let arrived =
            by_hand::arrive(&mut tx, found.acquisition_id, STARR, &how, actor, now).await?;
        if arrived.is_none() {
            return Ok(false);
        }
        tx.commit().await?;
        Ok(true)
    }

    /// What admins have to decide, the oldest orders first: albums that may
    /// be ordered ones, and matched ones their server lists no longer.
    pub async fn open_matches(&self) -> Result<Vec<OpenMatch>, DbError> {
        #[derive(sqlx::FromRow)]
        struct Row {
            id: i64,
            vanished_at: Option<DateTime<Utc>>,
            found_at: DateTime<Utc>,
            poster_path: Option<String>,
            service: Option<String>,
            #[sqlx(flatten)]
            ordered: OrderedRow,
            #[sqlx(flatten)]
            listed: ListedRow,
        }
        let rows: Vec<Row> = sqlx::query_as(concat!(
            "SELECT m.id, m.vanished_at, m.found_at, c.poster_path, v.name AS service, ",
            ordered_columns!(),
            ", ",
            listed_columns!(),
            from_orders!(),
            "JOIN server_album_match m ON m.catalog_item_id = c.id
             LEFT JOIN service_instance v ON v.id = m.service_instance_id
             WHERE ",
            open_match!(),
            " ORDER BY a.id, m.vanished_at IS NULL, m.id"
        ))
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                Some(OpenMatch {
                    id: row.id,
                    vanished_at: row.vanished_at,
                    found_at: row.found_at,
                    acquisition_id: row.ordered.acquisition_id,
                    release_group: mbid(row.ordered.release_group.as_deref()),
                    poster_path: row.poster_path,
                    ordered: row.ordered.read(),
                    service: row.service,
                    listed: row.listed.read()?,
                })
            })
            .collect())
    }

    /// The admin `actor` says that match `id` is right: the order has
    /// arrived, as if marked by hand. Of a match whose album the server
    /// lists no longer: it is there all the same, from now on by the admin's
    /// word alone. Returns the order's title, or `None` if there is nothing
    /// to decide.
    pub async fn confirm_match(
        &self,
        id: i64,
        actor: Actor<'_>,
        now: DateTime<Utc>,
    ) -> Result<Option<String>, DbError> {
        let mut tx = self.begin_write().await?;
        let Some(open) = decidable(&mut tx, id).await? else {
            return Ok(None);
        };
        if open.vanished {
            forget(&mut tx, open.item).await?;
            let line = format!("“{}” is still there, says an admin", open.title);
            note_all(&mut tx, open.acquisition_id, actor, &line, now).await?;
        } else {
            let (Some(album), Some((service_id, service))) =
                (open.listed.read(), open.service_id.zip(open.service))
            else {
                return Ok(None);
            };
            write_confirmed(
                &mut tx,
                open.item,
                service_id,
                &open.remote_id,
                &album,
                Some(actor.name),
                now,
            )
            .await?;
            let how = matched_line(&album, &service);
            let arrived =
                by_hand::arrive(&mut tx, open.acquisition_id, actor.name, &how, actor, now).await?;
            if arrived.is_some() {
                tx.commit().await?;
                return Ok(Some(open.title));
            }
        }
        // Arrived long ago: only whose word it is changes.
        sqlx::query(
            "UPDATE album_match SET marked_by = ?, marked_at = ? WHERE catalog_item_id = ?",
        )
        .bind(actor.name)
        .bind(ts(now))
        .bind(open.item)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(open.title))
    }

    /// The admin `actor` says that match `id` is wrong: it is not offered
    /// again. Of a match whose album the server lists no longer: the order
    /// waits again. Returns the order's title, or `None` if there is nothing
    /// to decide.
    pub async fn refuse_match(
        &self,
        id: i64,
        actor: Actor<'_>,
        now: DateTime<Utc>,
    ) -> Result<Option<String>, DbError> {
        let mut tx = self.begin_write().await?;
        let Some(open) = decidable(&mut tx, id).await? else {
            return Ok(None);
        };
        if open.vanished {
            // It may come back, and is welcome then.
            sqlx::query("DELETE FROM server_album_match WHERE id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            let Unmarked::Done { title } =
                by_hand::put_back(&mut tx, open.acquisition_id, actor, now).await?
            else {
                return Ok(None);
            };
            tx.commit().await?;
            return Ok(Some(title));
        }
        sqlx::query(
            "UPDATE server_album_match SET state = 'refused', decided_at = ?1, decided_by = ?2
             WHERE id = ?3",
        )
        .bind(ts(now))
        .bind(actor.name)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        // A suggestion is always of a server that is there.
        if let Some((album, server)) = open.listed.read().zip(open.service) {
            let (title, facts) = (&open.title, listed_facts(&album));
            let line = format!("“{title}” is not the album on {server} ({facts})");
            note_all(&mut tx, open.acquisition_id, actor, &line, now).await?;
        }
        tx.commit().await?;
        Ok(Some(open.title))
    }

    /// The admin `actor` takes the refusal of match `id` back: it is a
    /// suggestion again. Returns the order's title, or `None` if it is not
    /// refused.
    pub async fn unrefuse_match(
        &self,
        id: i64,
        actor: Actor<'_>,
        now: DateTime<Utc>,
    ) -> Result<Option<String>, DbError> {
        let mut tx = self.begin_write().await?;
        let title: Option<String> = sqlx::query_scalar(
            "UPDATE server_album_match SET state = 'suggested', decided_at = NULL,
                 decided_by = NULL
             WHERE id = ? AND state = 'refused'
             RETURNING (SELECT title FROM catalog_item WHERE id = catalog_item_id)",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(title) = title else {
            return Ok(None);
        };
        // Not if the album has come another way since.
        if let Some(open) = decidable(&mut tx, id).await? {
            let line = format!("“{title}” is asked about again");
            note_all(&mut tx, open.acquisition_id, actor, &line, now).await?;
        }
        tx.commit().await?;
        Ok(Some(title))
    }
}

#[derive(sqlx::FromRow)]
struct Decidable {
    acquisition_id: i64,
    item: i64,
    title: String,
    service_id: Option<i64>,
    service: Option<String>,
    remote_id: String,
    vanished: bool,
    #[sqlx(flatten)]
    listed: ListedRow,
}

/// Match `id`, if an admin has to decide on it.
async fn decidable(conn: &mut SqliteConnection, id: i64) -> Result<Option<Decidable>, DbError> {
    Ok(sqlx::query_as(concat!(
        "SELECT a.id AS acquisition_id, c.id AS item, c.title, v.id AS service_id,
                v.name AS service, m.remote_id, m.state = 'confirmed' AS vanished, ",
        listed_columns!(),
        from_orders!(),
        "JOIN server_album_match m ON m.catalog_item_id = c.id
         LEFT JOIN service_instance v ON v.id = m.service_instance_id
         WHERE m.id = ? AND ",
        open_match!()
    ))
    .bind(id)
    .fetch_optional(conn)
    .await?)
}

/// Every request that wants order `id` has `line` in its history. Nothing
/// changes for the members.
async fn note_all(
    conn: &mut SqliteConnection,
    id: i64,
    actor: Actor<'_>,
    line: &str,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    for request in requests_wanting(conn, id).await? {
        note(conn, request, actor, line, |_| false, now).await?;
    }
    Ok(())
}

/// How a history says what an order was matched with. Admins only.
fn matched_line(album: &ListedAlbum, server: &str) -> String {
    let facts = listed_facts(album);
    format!("recognised on {server} without a MusicBrainz ID ({facts})")
}

/// “Title” by artist, year, tracks.
fn listed_facts(album: &ListedAlbum) -> String {
    let mut facts = vec![format!("“{}”", album.title)];
    if let Some(artist) = &album.artist {
        facts.push(format!("by {artist}"));
    }
    let mut line = facts.join(" ");
    if let Some(year) = album.year {
        line = format!("{line}, {year}");
    }
    if let Some(tracks) = album.tracks {
        line = format!("{line}, {tracks} tracks");
    }
    line
}
