//! Albums an admin marks as arrived on the wishlist: the music server has
//! them, but not so that Starr recognises them (no `MusicBrainz` tags, an
//! edition with fewer tracks).
//!
//! The mark is one row of `album_match` per album, next to an acquisition
//! that is `available`. Nothing Starr reads from the music server moves such
//! an acquisition back, and the check for removed titles leaves it out, so
//! it lasts until an admin takes it back.

use super::{
    AcquisitionState, Actor, EventTrigger, album_matches, moves, note, requests_wanting, wanted,
};
use crate::acquisition_interface::{forget_turns, give_out, is_still_to_sort};
use crate::sorter_corrections::{end_search, is_to_move};
use crate::{Database, DbError, ts};
use chrono::{DateTime, Utc};
use sqlx::SqliteConnection;

/// Result of [`Database::mark_arrived`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Marked {
    Done {
        title: String,
    },
    /// It does not stand on the list.
    NotListed,
    /// The sorter is about to move its files: what would have arrived?
    FilesMove,
}

/// Result of [`Database::unmark_arrived`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unmarked {
    /// Album `title` is back on the list, or gone from it when nobody has
    /// a request for it any more.
    Done { title: String },
    /// Not marked, or no album of the wishlist.
    NotMarked,
    /// A music server has it: there is nothing to put back.
    Recognised,
}

/// Where `unit` stands as arrived because an admin marked it.
pub(super) async fn marked(conn: &mut SqliteConnection, unit: i64) -> Result<Option<i64>, DbError> {
    let row: Option<(i64,)> = sqlx::query_as(
        "SELECT a.id FROM album_match h
         JOIN acquisition a ON a.catalog_item_id = h.catalog_item_id AND a.state = 'available'
         JOIN service_instance s ON s.id = a.service_instance_id AND s.adapter_type = 'wishlist'
         WHERE h.catalog_item_id = ?",
    )
    .bind(unit)
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|(id,)| id))
}

/// Acquisition `id` starts over. If it is on the wishlist, a mark left from
/// before no longer says anything: an older release, which does not know
/// marks, took the album for removed.
pub(super) async fn forget_mark(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    let album: Option<(i64,)> = sqlx::query_as(
        "SELECT a.catalog_item_id FROM acquisition a
         JOIN service_instance s ON s.id = a.service_instance_id
         WHERE a.id = ? AND s.adapter_type = 'wishlist'",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some((album,)) = album {
        sqlx::query("DELETE FROM album_match WHERE catalog_item_id = ?")
            .bind(album)
            .execute(&mut *conn)
            .await?;
        album_matches::forget(conn, album).await?;
    }
    Ok(())
}

/// Album `id` of the wishlist has arrived by the word of `by`: available,
/// and everyone who asked for it is told once. `how` goes to the history
/// after its title. Returns album and title, or `None` if it does not stand
/// on the list.
pub(super) async fn arrive(
    tx: &mut SqliteConnection,
    id: i64,
    by: &str,
    how: &str,
    actor: Actor<'_>,
    now: DateTime<Utc>,
) -> Result<Option<(i64, String)>, DbError> {
    let listed: Option<(i64, String)> = sqlx::query_as(
        "SELECT c.id, c.title FROM acquisition a
         JOIN service_instance s ON s.id = a.service_instance_id
         JOIN catalog_item c ON c.id = a.catalog_item_id
         WHERE a.id = ? AND s.adapter_type = 'wishlist' AND c.kind = 'album'
           AND a.state NOT IN ('available', 'cancelled')",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((album, title)) = listed else {
        return Ok(None);
    };
    if !wanted(tx, id).await? {
        return Ok(None);
    }
    sqlx::query(
        "INSERT INTO album_match (catalog_item_id, marked_at, marked_by) VALUES (?1, ?2, ?3)
         ON CONFLICT (catalog_item_id) DO UPDATE SET
             marked_at = excluded.marked_at, marked_by = excluded.marked_by",
    )
    .bind(album)
    .bind(ts(now))
    .bind(by)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE acquisition SET state = 'available', available_at = ?1, updated_at = ?1,
             next_attempt_at = NULL, error_code = NULL, last_error = NULL,
             progress = NULL, source_message = NULL, download_stage = NULL,
             download_stage_since = NULL
         WHERE id = ?2",
    )
    .bind(ts(now))
    .bind(id)
    .execute(&mut *tx)
    .await?;
    if !is_still_to_sort(tx, id).await? {
        forget_turns(tx, id).await?;
    }
    let line = format!("“{title}” {how}");
    for request in requests_wanting(tx, id).await? {
        note(tx, request, actor, &line, |_| true, now).await?;
    }
    Ok(Some((album, title)))
}

/// The mark of album `id` is taken back: it stands on the list again, or
/// leaves it when nobody wants it.
pub(super) async fn put_back(
    conn: &mut SqliteConnection,
    id: i64,
    actor: Actor<'_>,
    now: DateTime<Utc>,
) -> Result<Unmarked, DbError> {
    let row: Option<(i64, String, bool, i64)> = sqlx::query_as(concat!(
        "SELECT c.id, c.title, ",
        recognised!(),
        ", ",
        tracks_there!("c.id"),
        " FROM acquisition a
         JOIN service_instance s ON s.id = a.service_instance_id
         JOIN catalog_item c ON c.id = a.catalog_item_id
         JOIN album_match h ON h.catalog_item_id = c.id
         WHERE a.id = ? AND s.adapter_type = 'wishlist' AND a.state = 'available'"
    ))
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((album, title, recognised, tracks)) = row else {
        return Ok(Unmarked::NotMarked);
    };
    if recognised {
        return Ok(Unmarked::Recognised);
    }
    let state = if !wanted(&mut *conn, id).await? {
        AcquisitionState::Cancelled
    } else if tracks > 0 {
        AcquisitionState::PartiallyAvailable
    } else {
        AcquisitionState::Submitted
    };
    sqlx::query("DELETE FROM album_match WHERE catalog_item_id = ?")
        .bind(album)
        .execute(&mut *conn)
        .await?;
    album_matches::take_back(&mut *conn, album, actor.name, now).await?;
    back_on_the_list(&mut *conn, id, state, now).await?;
    if state != AcquisitionState::Cancelled {
        moves::known_files_in_place(&mut *conn, id, now).await?;
    }
    let line = format!("“{title}” is wanted again");
    for request in requests_wanting(&mut *conn, id).await? {
        note(&mut *conn, request, actor, &line, |_| false, now).await?;
    }
    Ok(Unmarked::Done { title })
}

/// Album `id` of the wishlist has arrived, but is another one: it stands on
/// the list again, without its mark or match. Nobody is told. False if it has
/// not arrived, or nobody wants it.
pub(crate) async fn reopen(
    conn: &mut SqliteConnection,
    id: i64,
    actor: Actor<'_>,
    now: DateTime<Utc>,
) -> Result<bool, DbError> {
    let arrived: Option<(i64, String)> = sqlx::query_as(
        "SELECT c.id, c.title FROM acquisition a
         JOIN service_instance s ON s.id = a.service_instance_id
         JOIN catalog_item c ON c.id = a.catalog_item_id
         WHERE a.id = ? AND s.adapter_type = 'wishlist' AND c.kind = 'album'
           AND a.state = 'available'",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((album, title)) = arrived else {
        return Ok(false);
    };
    if !wanted(&mut *conn, id).await? {
        return Ok(false);
    }
    sqlx::query("DELETE FROM album_match WHERE catalog_item_id = ?")
        .bind(album)
        .execute(&mut *conn)
        .await?;
    album_matches::take_back(&mut *conn, album, actor.name, now).await?;
    back_on_the_list(&mut *conn, id, AcquisitionState::Submitted, now).await?;
    let line = format!("“{title}” is the wrong album, wanted again");
    for request in requests_wanting(&mut *conn, id).await? {
        note(&mut *conn, request, actor, &line, |_| false, now).await?;
    }
    Ok(true)
}

/// Whether album `id` of the wishlist has arrived, and somebody wants it.
pub(crate) async fn is_there(conn: &mut SqliteConnection, id: i64) -> Result<bool, DbError> {
    let arrived: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM acquisition a
                        JOIN service_instance s ON s.id = a.service_instance_id
                        WHERE a.id = ? AND s.adapter_type = 'wishlist' AND a.category = 'music'
                          AND a.state = 'available')",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await?;
    Ok(arrived && wanted(conn, id).await?)
}

/// The admin `by` put back the files album `id` had: with them it has
/// arrived, if it stands on the list.
pub(crate) async fn arrive_put_back(
    conn: &mut SqliteConnection,
    id: i64,
    by: &str,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    let actor = Actor {
        trigger: EventTrigger::Admin,
        name: by,
    };
    let how = "is there with the files an admin put back";
    if let Some((album, _)) = arrive(conn, id, by, how, actor, now).await? {
        album_matches::forget(conn, album).await?;
    }
    Ok(())
}

async fn back_on_the_list(
    conn: &mut SqliteConnection,
    id: i64,
    state: AcquisitionState,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE acquisition SET state = ?1, available_at = NULL, updated_at = ?2,
             submitted_at = coalesce(submitted_at, ?2) WHERE id = ?3",
    )
    .bind(state.as_str())
    .bind(ts(now))
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

impl Database {
    /// The admin `actor` says that album `id` of the wishlist has arrived:
    /// available from now on, as if a music server had it, and everyone who
    /// asked for it is told once. If it has, but others were looked for,
    /// that ends.
    pub async fn mark_arrived(
        &self,
        id: i64,
        actor: Actor<'_>,
        now: DateTime<Utc>,
    ) -> Result<Marked, DbError> {
        let mut tx = self.begin_write().await?;
        if is_to_move(&mut tx, id).await? {
            return Ok(Marked::FilesMove);
        }
        let how = "marked as arrived by hand";
        let ended = end_search(&mut tx, id).await?;
        if ended {
            // What came for the search is not wanted either.
            forget_turns(&mut tx, id).await?;
        }
        let Some((album, title)) = arrive(&mut tx, id, actor.name, how, actor, now).await? else {
            if !ended {
                return Ok(Marked::NotListed);
            }
            let title: String = sqlx::query_scalar(
                "SELECT c.title FROM acquisition a JOIN catalog_item c ON c.id = a.catalog_item_id
                 WHERE a.id = ?",
            )
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
            give_out(&mut tx, now).await?;
            tx.commit().await?;
            return Ok(Marked::Done { title });
        };
        // The word of the admin stands without any match.
        album_matches::forget(&mut tx, album).await?;
        tx.commit().await?;
        Ok(Marked::Done { title })
    }

    /// Take the mark of album `id` back: it stands on the list again. Nobody
    /// is told.
    pub async fn unmark_arrived(
        &self,
        id: i64,
        actor: Actor<'_>,
        now: DateTime<Utc>,
    ) -> Result<Unmarked, DbError> {
        let mut tx = self.begin_write().await?;
        let unmarked = put_back(&mut tx, id, actor, now).await?;
        tx.commit().await?;
        Ok(unmarked)
    }
}
