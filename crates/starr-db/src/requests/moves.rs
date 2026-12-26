//! Open albums an admin moves between a music source and the wishlist after
//! the source of music changed.
//!
//! From the wishlist to a source nothing has to be undone anywhere: one
//! transaction puts the requests on a fresh, pending acquisition there, and
//! `requests.submit` takes it from there as any other.
//!
//! To the wishlist the source has to let go first. The admin's wish is a row
//! of `acquisition_move`; the album stays where it is, is neither submitted
//! nor searched again, and `requests.submit` works the rows off: stop,
//! then move and delete the row in one transaction. A run that dies in
//! between leaves the row, and the next one finds nothing left to stop.

use std::collections::BTreeSet;

use super::{
    AcquisitionState, Actor, EventTrigger, RESTART, SourceTarget, StopUnit, SubmitRow,
    acquisition_state, category, count, ensure_acquisition, mbid, note, podcast_id, refresh_linked,
    requests_wanting, season, take_stop_back, unsigned,
};
use crate::{Database, DbError, ts};
use chrono::{DateTime, Utc};
use sqlx::SqliteConnection;
use starr_core::requests::RequestState;

/// Error code of an album that stays with its source because it is there
/// (partly), or on its way.
pub const CODE_IN_PROGRESS: &str = "in_progress";

/// How the histories and the web side call the wishlist.
const THE_WISHLIST: &str = "the wishlist";

/// What an admin could move to the current source of music.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Movable {
    /// Albums that would move.
    pub albums: u32,
    /// Albums that stay where they are: downloading, or partly there.
    pub staying: u32,
    /// Albums on their way to the wishlist right now.
    pub moving: u32,
    /// The names of the services the albums stand at, " / " between several;
    /// `None` when they are on the wishlist or their service is gone.
    pub services: Option<String>,
    /// Albums the last attempt left where they were, and why.
    pub not_moved: Vec<NotMoved>,
}

/// An album that could not move to the wishlist.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct NotMoved {
    pub artist: String,
    pub title: String,
    pub code: String,
    pub detail: Option<String>,
    pub at: DateTime<Utc>,
}

/// An album about to move to the wishlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveUnit {
    pub unit: StopUnit,
    /// Starr switched its monitoring on: that has to go first.
    pub starr_monitored: bool,
}

/// Result of [`Database::record_moved`] for one album.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    /// On the wishlist.
    Moved,
    /// Nobody wants it any more: it ends where it is, as any other.
    Unwanted,
    /// It stays: the move was called off, or it began to arrive.
    Stays,
}

/// SQL: album acquisition `a` at service `s` (left joined) is wanted and
/// stands somewhere else than on the wishlist.
macro_rules! elsewhere {
    () => {
        "a.category = 'music' AND (s.id IS NULL OR s.adapter_type <> 'wishlist')
         AND EXISTS (SELECT 1 FROM request_item w
                     WHERE w.acquisition_id = a.id AND w.decision = 'approved')"
    };
}

/// SQL: album acquisition `a` at service `s` is wanted and on the wishlist.
macro_rules! listed {
    () => {
        "a.category = 'music' AND s.adapter_type = 'wishlist'
         AND EXISTS (SELECT 1 FROM request_item w
                     WHERE w.acquisition_id = a.id AND w.decision = 'approved')"
    };
}

/// Music has another source from now on: moves still waiting are called off
/// and the reasons of failed ones are of no use any more. An album whose
/// monitoring Starr may have stopped already is submitted again, so that
/// its source goes on with it.
pub(crate) async fn forget_moves(
    conn: &mut SqliteConnection,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    let stopped: Vec<(i64,)> =
        sqlx::query_as("SELECT acquisition_id FROM acquisition_move WHERE stopping_at IS NOT NULL")
            .fetch_all(&mut *conn)
            .await?;
    for (id,) in stopped {
        submit_again(conn, id, now).await?;
    }
    sqlx::query("DELETE FROM acquisition_move")
        .execute(conn)
        .await?;
    Ok(())
}

/// Acquisition `id` was to move and stays, but Starr may have stopped its
/// monitoring: submitted again. Only one that is searching; one that failed
/// or is on its way needs nothing. It is not known whether the stop arrived, so
/// that Starr switched the monitoring on stays noted, for a later stop.
async fn submit_again(
    conn: &mut SqliteConnection,
    id: i64,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    let requests = requests_wanting(conn, id).await?;
    if requests.is_empty() {
        return Ok(());
    }
    let restarted = sqlx::query(
        "UPDATE acquisition SET state = 'pending', submit_attempts = 0, next_attempt_at = NULL,
             metadata_wait_since = NULL, error_code = NULL, last_error = NULL,
             updated_at = ?1
         WHERE id = ?2 AND state = 'submitted' AND stop_requested_at IS NULL",
    )
    .bind(ts(now))
    .bind(id)
    .execute(&mut *conn)
    .await?;
    if restarted.rows_affected() > 0 {
        refresh_linked(
            conn,
            id,
            RESTART,
            Some("the move to the wishlist was called off"),
            now,
        )
        .await?;
    }
    Ok(())
}

/// Put the requests that want acquisition `from` on the acquisition of the
/// same album at `target`, and end `from`. Returns the requests moved and
/// the acquisition they are on now.
async fn hand_over(
    conn: &mut SqliteConnection,
    from: i64,
    target: &SourceTarget,
    now: DateTime<Utc>,
) -> Result<(Vec<i64>, i64, AcquisitionState), DbError> {
    let requests = requests_wanting(conn, from).await?;
    let (album,): (i64,) = sqlx::query_as("SELECT catalog_item_id FROM acquisition WHERE id = ?")
        .bind(from)
        .fetch_one(&mut *conn)
        .await?;
    let (to, state) = ensure_acquisition(conn, album, target, now).await?;
    take_stop_back(conn, to).await?;
    sqlx::query(
        "UPDATE request_item SET acquisition_id = ? WHERE acquisition_id = ? AND decision = 'approved'",
    )
    .bind(to)
    .bind(from)
    .execute(&mut *conn)
    .await?;
    super::cancel_acquisition(conn, from, now).await?;
    // What it was there no longer counts: back at this source, it starts
    // afresh.
    sqlx::query(
        "UPDATE acquisition SET starr_added = 0, starr_monitored = 0, stopped_at = NULL,
             error_code = NULL, last_error = NULL WHERE id = ?",
    )
    .bind(from)
    .execute(&mut *conn)
    .await?;
    Ok((requests, to, state))
}

/// Where the acquisitions `ids` stand, as their histories call it.
async fn place(conn: &mut SqliteConnection, ids: &[i64]) -> Result<String, DbError> {
    let (name,): (Option<String>,) = sqlx::query_as(
        "SELECT max(iif(s.adapter_type = 'wishlist', NULL, s.name)) FROM acquisition a
         JOIN service_instance s ON s.id = a.service_instance_id
         WHERE a.id IN (SELECT value FROM json_each(?))",
    )
    .bind(serde_json::to_string(ids)?)
    .fetch_one(conn)
    .await?;
    Ok(name.unwrap_or_else(|| "a removed source".to_owned()))
}

/// Write one line into the history of every request in `moved` (request and
/// the title of its album), however many of its albums moved.
async fn note_moves(
    conn: &mut SqliteConnection,
    moved: &[(i64, String)],
    from: &str,
    to: &str,
    actor: Actor<'_>,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    let requests: BTreeSet<i64> = moved.iter().map(|(id, _)| *id).collect();
    for request in requests {
        let titles: Vec<&str> = moved
            .iter()
            .filter(|(id, _)| *id == request)
            .map(|(_, title)| title.as_str())
            .collect();
        let line = match titles.as_slice() {
            [title] => format!("“{title}” moved from {from} to {to}"),
            more => format!("{} albums moved from {from} to {to}", more.len()),
        };
        // A move is no news, an album that turns out to be there is.
        let news = |state| {
            matches!(
                state,
                RequestState::Available | RequestState::PartiallyAvailable
            )
        };
        note(conn, request, actor, &line, news, now).await?;
    }
    Ok(())
}

async fn album_title(conn: &mut SqliteConnection, id: i64) -> Result<String, DbError> {
    let (title,): (String,) = sqlx::query_as(
        "SELECT c.title FROM acquisition a JOIN catalog_item c ON c.id = a.catalog_item_id
         WHERE a.id = ?",
    )
    .bind(id)
    .fetch_one(conn)
    .await?;
    Ok(title)
}

/// Whether the wishlist is the source of music.
async fn wishlist_is_source(conn: &mut SqliteConnection) -> Result<bool, DbError> {
    let (wishlist,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM service_role r
             JOIN service_instance s ON s.id = r.service_instance_id
             WHERE r.category = 'music' AND r.kind = 'source' AND s.adapter_type = 'wishlist')",
    )
    .fetch_one(conn)
    .await?;
    Ok(wishlist)
}

/// Whether instance `id` is the source of music.
async fn is_source(conn: &mut SqliteConnection, id: i64) -> Result<bool, DbError> {
    let (source,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM service_role
             WHERE category = 'music' AND kind = 'source' AND service_instance_id = ?)",
    )
    .bind(id)
    .fetch_one(conn)
    .await?;
    Ok(source)
}

impl Database {
    /// The open albums that stand at another source than the wishlist.
    pub async fn movable_to_wishlist(&self) -> Result<Movable, DbError> {
        let (albums, staying, moving, services): (i64, i64, i64, Option<String>) =
            sqlx::query_as(concat!(
                "SELECT coalesce(sum(a.state IN ('pending', 'submitted', 'failed')
                                     AND NOT ",
                moving!("a.id"),
                "), 0),
                        coalesce(sum(a.state IN ('downloading', 'partially_available')), 0),
                        coalesce(sum(a.state IN ('pending', 'submitted', 'failed') AND ",
                moving!("a.id"),
                "), 0),
                        group_concat(DISTINCT s.name)
                 FROM acquisition a LEFT JOIN service_instance s ON s.id = a.service_instance_id
                 WHERE a.state NOT IN ('available', 'cancelled') AND ",
                elsewhere!()
            ))
            .fetch_one(self.pool())
            .await?;
        let not_moved = sqlx::query_as(concat!(
            "SELECT coalesce(p.title, c.title) AS artist, c.title, m.error_code AS code,
                    m.last_error AS detail, m.failed_at AS at
             FROM acquisition_move m JOIN acquisition a ON a.id = m.acquisition_id
             LEFT JOIN service_instance s ON s.id = a.service_instance_id
             JOIN catalog_item c ON c.id = a.catalog_item_id
             LEFT JOIN catalog_item p ON p.id = c.parent_id
             WHERE m.failed_at IS NOT NULL AND m.error_code IS NOT NULL
               AND a.state NOT IN ('available', 'cancelled') AND ",
            elsewhere!(),
            " ORDER BY artist, c.title, a.id"
        ))
        .fetch_all(self.pool())
        .await?;
        Ok(Movable {
            albums: count(albums),
            staying: count(staying),
            moving: count(moving),
            services: services.map(|names| names.replace(',', " / ")),
            not_moved,
        })
    }

    /// The open albums that stand on the wishlist.
    pub async fn movable_from_wishlist(&self) -> Result<Movable, DbError> {
        let (albums, staying): (i64, i64) = sqlx::query_as(concat!(
            "SELECT coalesce(sum(a.state IN ('pending', 'submitted', 'failed')), 0),
                    coalesce(sum(a.state = 'partially_available'), 0)
             FROM acquisition a JOIN service_instance s ON s.id = a.service_instance_id
             WHERE ",
            listed!()
        ))
        .fetch_one(self.pool())
        .await?;
        Ok(Movable {
            albums: count(albums),
            staying: count(staying),
            ..Movable::default()
        })
    }

    /// The admin `by` wants the open albums of other sources on the
    /// wishlist, which has to be the source of music. `requests.submit`
    /// moves them. Asking again clears what was in the way last time.
    /// Returns how many albums are waiting to move now.
    pub async fn request_moves(&self, by: &str, now: DateTime<Utc>) -> Result<u32, DbError> {
        let mut tx = self.begin_write().await?;
        sqlx::query(concat!(
            "INSERT INTO acquisition_move (acquisition_id, requested_at, requested_by)
             SELECT a.id, ?1, ?2 FROM acquisition a
             LEFT JOIN service_instance s ON s.id = a.service_instance_id
             WHERE a.state IN ('pending', 'submitted', 'failed')
               AND EXISTS (SELECT 1 FROM service_role r
                           JOIN service_instance l ON l.id = r.service_instance_id
                           WHERE r.category = 'music' AND r.kind = 'source'
                             AND l.adapter_type = 'wishlist')
               AND ",
            elsewhere!(),
            " ON CONFLICT (acquisition_id) DO UPDATE SET
                 requested_at = excluded.requested_at, requested_by = excluded.requested_by,
                 failed_at = NULL, error_code = NULL, last_error = NULL"
        ))
        .bind(ts(now))
        .bind(by)
        .execute(&mut *tx)
        .await?;
        let (waiting,): (i64,) =
            sqlx::query_as("SELECT count(*) FROM acquisition_move WHERE failed_at IS NULL")
                .fetch_one(&mut *tx)
                .await?;
        tx.commit().await?;
        Ok(count(waiting))
    }

    /// The albums to move to the wishlist, by source and artist. Rows that
    /// lost their meaning meanwhile are dropped, and albums that began to
    /// arrive are recorded as staying.
    pub async fn due_moves(&self, now: DateTime<Utc>) -> Result<Vec<MoveUnit>, DbError> {
        let mut tx = self.begin_write().await?;
        if !wishlist_is_source(&mut tx).await? {
            // Another release, which does not know moves, changed the source.
            forget_moves(&mut tx, now).await?;
        }
        sqlx::query(
            "UPDATE acquisition_move SET failed_at = ?1, error_code = ?2, last_error = NULL
             WHERE failed_at IS NULL AND acquisition_id IN
                 (SELECT id FROM acquisition WHERE state IN ('downloading', 'partially_available'))",
        )
        .bind(ts(now))
        .bind(CODE_IN_PROGRESS)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM acquisition_move WHERE acquisition_id NOT IN
                 (SELECT a.id FROM acquisition a JOIN request_item i ON i.acquisition_id = a.id
                  WHERE a.state NOT IN ('available', 'cancelled') AND i.decision = 'approved')",
        )
        .execute(&mut *tx)
        .await?;
        let rows: Vec<SubmitRow> = sqlx::query_as(concat!(
            unit_select!(
                // 0: its service was removed from Starr.
                "coalesce(a.service_instance_id, 0) AS service_instance_id,
                 a.quality_profile_id, a.root_folder_path, a.minimum_availability,
                 a.metadata_profile_id, a.submit_attempts, a.metadata_wait_since,
                 a.updated_at, a.category"
            ),
            " JOIN acquisition_move m ON m.acquisition_id = a.id AND m.failed_at IS NULL
              ORDER BY service_instance_id, title_item_id, a.id"
        ))
        .fetch_all(&mut *tx)
        .await?;
        let monitored: Vec<(i64,)> = sqlx::query_as(
            "SELECT a.id FROM acquisition a JOIN acquisition_move m ON m.acquisition_id = a.id
             WHERE a.starr_monitored = 1",
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        crate::readable(rows.into_iter().map(|r| {
            Ok(MoveUnit {
                starr_monitored: monitored.contains(&(r.acquisition_id,)),
                unit: StopUnit {
                    acquisition_id: r.acquisition_id,
                    title_item_id: r.title_item_id,
                    title: r.title,
                    unit_title: r.unit_title,
                    season_number: season(r.season_number),
                    tmdb_id: unsigned(r.tmdb_id),
                    tvdb_id: unsigned(r.tvdb_id),
                    mb_artist: mbid(r.mb_artist.as_deref()),
                    release_group: mbid(r.release_group.as_deref()),
                    stash_scene: mbid(r.stash_scene.as_deref()),
                    itunes_podcast: podcast_id(r.itunes_podcast.as_deref()),
                    podcast_feed: r.podcast_feed,
                    service_instance_id: r.service_instance_id,
                    category: category(&r.category)?,
                },
            })
        }))
    }

    /// Right before the source is told to stop acquisition `id`: whether it
    /// is still to move. From then on calling the move off submits it again.
    pub async fn begin_move(&self, id: i64, now: DateTime<Utc>) -> Result<bool, DbError> {
        let res = sqlx::query(
            "UPDATE acquisition_move SET stopping_at = ?1
             WHERE acquisition_id = ?2 AND failed_at IS NULL
               AND EXISTS (SELECT 1 FROM request_item i
                           WHERE i.acquisition_id = ?2 AND i.decision = 'approved')",
        )
        .bind(ts(now))
        .bind(id)
        .execute(self.pool())
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Acquisition `id` stays with its source, for the reason `code` and
    /// `detail` give. The admin asks again; nothing repeats it by itself.
    pub async fn record_not_moved(
        &self,
        id: i64,
        code: &str,
        detail: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE acquisition_move SET failed_at = ?1, error_code = ?2, last_error = ?3
             WHERE acquisition_id = ?4 AND failed_at IS NULL",
        )
        .bind(ts(now))
        .bind(code)
        .bind(detail)
        .bind(id)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// The source let go of the acquisitions `ids` (of one artist, at one
    /// source): their requests stand on the wishlist `target` from now on,
    /// in one transaction. What each one came to, in the order of `ids`.
    pub async fn record_moved(
        &self,
        ids: &[i64],
        target: &SourceTarget,
        now: DateTime<Utc>,
    ) -> Result<Vec<Moved>, DbError> {
        let mut tx = self.begin_write().await?;
        let mut outcomes = Vec::with_capacity(ids.len());
        let mut moved: Vec<(i64, String)> = Vec::new();
        let mut shared = Vec::new();
        let mut by = None;
        let from = place(&mut tx, ids).await?;
        let to_wishlist = wishlist_is_source(&mut tx).await?
            && is_source(&mut tx, target.service_instance_id).await?;
        for &id in ids {
            let row: Option<(String, String)> = sqlx::query_as(
                "SELECT m.requested_by, a.state FROM acquisition_move m
                 JOIN acquisition a ON a.id = m.acquisition_id
                 WHERE m.acquisition_id = ? AND m.failed_at IS NULL",
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
            // Called off meanwhile: whoever did that saw to it that the
            // source goes on.
            let Some((requested_by, state)) = row.filter(|_| to_wishlist) else {
                outcomes.push(Moved::Stays);
                continue;
            };
            if !super::wanted(&mut tx, id).await? {
                // Its stop is queued, or it is cancelled already.
                sqlx::query("DELETE FROM acquisition_move WHERE acquisition_id = ?")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                outcomes.push(Moved::Unwanted);
                continue;
            }
            if !matches!(
                acquisition_state(&state)?,
                AcquisitionState::Pending | AcquisitionState::Submitted | AcquisitionState::Failed
            ) {
                sqlx::query(
                    "UPDATE acquisition_move SET failed_at = ?, error_code = ?
                     WHERE acquisition_id = ?",
                )
                .bind(ts(now))
                .bind(CODE_IN_PROGRESS)
                .bind(id)
                .execute(&mut *tx)
                .await?;
                outcomes.push(Moved::Stays);
                continue;
            }
            let title = album_title(&mut tx, id).await?;
            let (requests, to, state) = hand_over(&mut tx, id, target, now).await?;
            if state == AcquisitionState::Pending {
                // Nothing is sent for the wishlist: on it at once.
                sqlx::query(
                    "UPDATE acquisition SET state = 'submitted', submitted_at = ?1,
                         updated_at = ?1 WHERE id = ?2",
                )
                .bind(ts(now))
                .bind(to)
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query("DELETE FROM acquisition_move WHERE acquisition_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            moved.extend(requests.into_iter().map(|r| (r, title.clone())));
            shared.push(to);
            by = Some(requested_by);
            outcomes.push(Moved::Moved);
        }
        if let Some(by) = &by {
            let actor = Actor {
                trigger: EventTrigger::Admin,
                name: by,
            };
            note_moves(&mut tx, &moved, &from, THE_WISHLIST, actor, now).await?;
        }
        for to in shared {
            refresh_linked(&mut tx, to, RESTART, None, now).await?;
        }
        tx.commit().await?;
        Ok(outcomes)
    }

    /// Move the open albums of the wishlist to `target`, the current source
    /// of music with its settings, as if they were approved now. Those the
    /// music server has a part of stay. Returns how many moved.
    pub async fn move_from_wishlist(
        &self,
        target: &SourceTarget,
        actor: Actor<'_>,
        now: DateTime<Utc>,
    ) -> Result<u32, DbError> {
        let mut tx = self.begin_write().await?;
        if !is_source(&mut tx, target.service_instance_id).await? {
            return Ok(0);
        }
        let ids: Vec<(i64,)> = sqlx::query_as(concat!(
            "SELECT a.id FROM acquisition a JOIN service_instance s ON s.id = a.service_instance_id
             WHERE a.state IN ('pending', 'submitted', 'failed') AND ",
            listed!(),
            " AND s.id <> ? ORDER BY a.id"
        ))
        .bind(target.service_instance_id)
        .fetch_all(&mut *tx)
        .await?;
        let (name,): (String,) = sqlx::query_as("SELECT name FROM service_instance WHERE id = ?")
            .bind(target.service_instance_id)
            .fetch_one(&mut *tx)
            .await?;
        let mut moved = Vec::new();
        let mut shared = Vec::new();
        for &(id,) in &ids {
            let title = album_title(&mut tx, id).await?;
            let (requests, to, _) = hand_over(&mut tx, id, target, now).await?;
            moved.extend(requests.into_iter().map(|r| (r, title.clone())));
            shared.push(to);
        }
        note_moves(&mut tx, &moved, THE_WISHLIST, &name, actor, now).await?;
        // Requests that stood there already, with an order that starts over.
        for to in shared {
            refresh_linked(&mut tx, to, RESTART, None, now).await?;
        }
        tx.commit().await?;
        Ok(count(i64::try_from(ids.len()).unwrap_or(i64::MAX)))
    }
}
