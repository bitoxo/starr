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
//!
//! An album the source has every track of, but which no music server shows
//! under its ID, would stay "arriving" there for good. It moves too, as
//! one whose files are in place: nobody loads it a second time, and
//! it waits for the music server, or for an admin who matches it.

use std::collections::BTreeSet;

use super::{
    Actor, EventTrigger, RESTART, SourceTarget, StopUnit, SubmitRow, category, count,
    ensure_acquisition, mbid, note, podcast_id, refresh_linked, requests_wanting, season,
    take_stop_back, unsigned,
};
use crate::{Database, DbError, ts};
use chrono::{DateTime, Utc};
use sqlx::SqliteConnection;
use starr_core::requests::RequestState;

/// Error code of an album that stays with its source because it is partly
/// there, or on its way.
pub const CODE_IN_PROGRESS: &str = "in_progress";

/// Error code of an album that stays because the wishlist has no music
/// server.
pub const CODE_NO_MUSIC_SERVER: &str = "no_music_server";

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotMoved {
    pub artist: String,
    pub title: String,
    pub stayed: Stayed,
}

/// Why the last attempt left an album where it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stayed {
    pub code: String,
    pub detail: Option<String>,
    pub at: DateTime<Utc>,
}

/// An open album that stands somewhere else than on the wishlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elsewhere {
    pub artist: String,
    pub title: String,
    /// `None` when its service was removed from Starr.
    pub service: Option<String>,
    pub standing: Standing,
    /// The service has every track of it.
    pub complete: bool,
    pub stayed: Option<Stayed>,
}

/// Whether an open album could leave its source for the wishlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    CanMove,
    /// It is on its way to the wishlist.
    Moving,
    /// The source is loading it, or has a part of it.
    Loading,
    /// The music server shows a part of it.
    PartlyThere,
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

/// SQL: album acquisition `a`, wanted at another source, can move to the
/// wishlist: the source has nothing of it yet, or all of it and no music
/// server shows it.
macro_rules! can_move {
    () => {
        "(a.state IN ('pending', 'submitted', 'failed')
          OR a.state = 'downloading' AND a.download_stage IS 'arriving'
             AND a.source_tracks IS NOT NULL)"
    };
}
pub(super) use can_move;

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
) -> Result<(Vec<i64>, i64), DbError> {
    let requests = requests_wanting(conn, from).await?;
    let (album,): (i64,) = sqlx::query_as("SELECT catalog_item_id FROM acquisition WHERE id = ?")
        .bind(from)
        .fetch_one(&mut *conn)
        .await?;
    let (to, _) = ensure_acquisition(conn, album, target, now).await?;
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
             source_tracks = NULL, error_code = NULL, last_error = NULL WHERE id = ?",
    )
    .bind(from)
    .execute(&mut *conn)
    .await?;
    Ok((requests, to))
}

/// Later than any day an order could be taken back for: the files of one
/// that a source had in place are never "only a part" for the turns of the
/// services, however slowly the music server takes them in.
const NEVER_A_PART: &str = "9999-12-31T23:59:59.999Z";

/// Acquisition `to` on the wishlist is one of an album whose former source
/// has all of its `tracks` on disk: they are in place, by nobody's service,
/// so that none is given the album, and it waits for the music server.
/// Files a service brought since it is on the list count as before.
///
/// The number of tracks stays with the order (`source_tracks`): it is there
/// with that many, whatever the usual edition has.
///
/// Nothing of this if an admin did not want the files it had
/// (`are_refused`): these may be the same. Nor if the sorter counted what it
/// put in place: that stays what is there.
pub(super) async fn files_in_place(
    conn: &mut SqliteConnection,
    to: i64,
    tracks: u32,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    if crate::acquisition_interface::are_refused(&mut *conn, to).await? {
        return Ok(());
    }
    let counted: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM acquisition_sorting
                        WHERE acquisition_id = ? AND album IS NOT NULL)",
    )
    .bind(to)
    .fetch_one(&mut *conn)
    .await?;
    if counted {
        return Ok(());
    }
    sqlx::query("UPDATE acquisition SET source_tracks = ? WHERE id = ?")
        .bind(tracks)
        .bind(to)
        .execute(&mut *conn)
        .await?;
    put_in_place(conn, to, now).await
}

/// All files of order `to` are in place, by nobody's service, unless one
/// brought some since it is on the list.
async fn put_in_place(
    conn: &mut SqliteConnection,
    to: i64,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    // Not before it was put on the list, or it would count as from before.
    let placed = sqlx::query(
        "INSERT INTO acquisition_offer
             (acquisition_id, status, reported_at, offered_at, part_since)
         SELECT id, 'sorted', max(?2, coalesce(submitted_at, '')),
                max(?2, coalesce(submitted_at, '')), ?3
         FROM acquisition WHERE id = ?1
         ON CONFLICT (acquisition_id) DO UPDATE SET
             service_id = NULL, status = excluded.status, progress = NULL, message = NULL,
             reported_at = excluded.reported_at, offered_at = excluded.offered_at, code = NULL,
             rest_until = NULL, part_since = excluded.part_since, delivered_by = NULL
         WHERE delivered_by IS NULL AND coalesce(status, '') NOT IN ('delivered', 'sorted')
            OR offered_at < (SELECT submitted_at FROM acquisition WHERE id = ?1)",
    )
    .bind(to)
    .bind(ts(now))
    .bind(NEVER_A_PART)
    .execute(&mut *conn)
    .await?;
    if placed.rows_affected() > 0 {
        sqlx::query(
            "INSERT INTO acquisition_delivery (acquisition_id, delivered_at)
             SELECT acquisition_id, offered_at FROM acquisition_offer WHERE acquisition_id = ?
             ON CONFLICT (acquisition_id) DO UPDATE SET delivered_at = excluded.delivered_at",
        )
        .bind(to)
        .execute(conn)
        .await?;
    }
    Ok(())
}

/// Acquisition `id` is on the wishlist now (or again). If the sorter found
/// its files whole, or a source is known to have every track of the album, by
/// this order or by one that is still open there, they are in place
/// ([`files_in_place`]). A failed one
/// nobody wants any more is no news of any files.
pub(super) async fn known_files_in_place(
    conn: &mut SqliteConnection,
    id: i64,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    let whole: bool = sqlx::query_scalar(concat!("SELECT ", sorted_whole!("?")))
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    if whole {
        return put_in_place(conn, id, now).await;
    }
    let tracks: Option<Option<u32>> = sqlx::query_scalar(
        "SELECT coalesce(a.source_tracks,
                    (SELECT max(o.source_tracks) FROM acquisition o
                     WHERE o.catalog_item_id = a.catalog_item_id AND o.id <> a.id
                       AND o.state NOT IN ('available', 'cancelled')
                       AND (o.state <> 'failed' OR EXISTS (
                           SELECT 1 FROM request_item w
                           WHERE w.acquisition_id = o.id AND w.decision = 'approved'))))
         FROM acquisition a JOIN service_instance s ON s.id = a.service_instance_id
         WHERE a.id = ? AND s.adapter_type = 'wishlist'",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    match tracks.flatten() {
        Some(tracks) => files_in_place(conn, id, tracks, now).await,
        None => Ok(()),
    }
}

/// Nothing is sent for the wishlist: acquisition `id` is on it at once.
pub(super) async fn on_the_list(
    conn: &mut SqliteConnection,
    id: i64,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE acquisition SET state = 'submitted', submitted_at = ?1, updated_at = ?1
         WHERE id = ?2 AND state = 'pending'",
    )
    .bind(ts(now))
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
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
pub(super) async fn wishlist_is_source(conn: &mut SqliteConnection) -> Result<bool, DbError> {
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
    /// The open albums that stand at another source than the wishlist, by
    /// artist and title.
    pub async fn open_elsewhere(&self) -> Result<Vec<Elsewhere>, DbError> {
        #[derive(sqlx::FromRow)]
        struct Row {
            artist: String,
            title: String,
            service: Option<String>,
            can_move: bool,
            moving: bool,
            state: String,
            complete: bool,
            code: Option<String>,
            detail: Option<String>,
            at: Option<DateTime<Utc>>,
        }
        let rows: Vec<Row> = sqlx::query_as(concat!(
            "SELECT coalesce(p.title, c.title) AS artist, c.title, s.name AS service, ",
            can_move!(),
            " AS can_move, ",
            moving!("a.id"),
            " AS moving, a.state,
                    a.source_tracks IS NOT NULL AS complete,
                    m.error_code AS code, m.last_error AS detail, m.failed_at AS at
             FROM acquisition a
             LEFT JOIN service_instance s ON s.id = a.service_instance_id
             LEFT JOIN acquisition_move m ON m.acquisition_id = a.id
             JOIN catalog_item c ON c.id = a.catalog_item_id
             LEFT JOIN catalog_item p ON p.id = c.parent_id
             WHERE a.state NOT IN ('available', 'cancelled') AND ",
            elsewhere!(),
            " ORDER BY artist, c.title, a.id"
        ))
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                // Once its service is removed, nothing there is in the way.
                let holds = |code: &String| r.service.is_some() || code == CODE_NO_MUSIC_SERVER;
                let stayed = r.code.filter(holds).zip(r.at).map(|(code, at)| Stayed {
                    code,
                    detail: r.detail,
                    at,
                });
                Elsewhere {
                    artist: r.artist,
                    title: r.title,
                    service: r.service,
                    standing: match (r.can_move, r.moving) {
                        (true, true) => Standing::Moving,
                        (true, false) => Standing::CanMove,
                        (false, _) if r.state == "partially_available" => Standing::PartlyThere,
                        (false, _) => Standing::Loading,
                    },
                    complete: r.complete,
                    stayed,
                }
            })
            .collect())
    }

    /// The open albums that stand at another source than the wishlist, as
    /// numbers.
    pub async fn movable_to_wishlist(&self) -> Result<Movable, DbError> {
        let mut found = Movable::default();
        let mut services = BTreeSet::new();
        for album in self.open_elsewhere().await? {
            match album.standing {
                Standing::CanMove => found.albums += 1,
                Standing::Moving => found.moving += 1,
                Standing::Loading | Standing::PartlyThere => found.staying += 1,
            }
            services.extend(album.service);
            found.not_moved.extend(album.stayed.map(|stayed| NotMoved {
                artist: album.artist,
                title: album.title,
                stayed,
            }));
        }
        if !services.is_empty() {
            let names: Vec<String> = services.into_iter().collect();
            found.services = Some(names.join(" / "));
        }
        Ok(found)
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
             WHERE ",
            can_move!(),
            " AND EXISTS (SELECT 1 FROM service_role r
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
        sqlx::query(concat!(
            "UPDATE acquisition_move SET failed_at = ?1, error_code = ?2, last_error = NULL
             WHERE failed_at IS NULL AND acquisition_id IN
                 (SELECT a.id FROM acquisition a
                  WHERE a.state IN ('downloading', 'partially_available') AND NOT ",
            can_move!(),
            ")"
        ))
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

    /// The source of open album acquisition `id` has files for all `tracks`
    /// it wants of the album, or not (`None`). Unless `monitored`, a source
    /// wants no more than it has: then only the number it had before counts.
    /// Returns what is known now. The wishlist's own orders keep theirs.
    pub async fn record_source_tracks(
        &self,
        id: i64,
        tracks: Option<u32>,
        monitored: bool,
    ) -> Result<Option<u32>, DbError> {
        let known: Option<Option<u32>> = sqlx::query_scalar(
            "UPDATE acquisition SET source_tracks = iif(?2 OR source_tracks = ?1, ?1, NULL)
             WHERE id = ?3 AND state NOT IN ('available', 'cancelled')
               AND service_instance_id NOT IN
                   (SELECT id FROM service_instance WHERE adapter_type = 'wishlist')
             RETURNING source_tracks",
        )
        .bind(tracks)
        .bind(monitored)
        .bind(id)
        .fetch_optional(self.pool())
        .await?;
        Ok(known.flatten())
    }

    /// How many tracks the source had of acquisition `id`, if all of them.
    pub async fn source_tracks(&self, id: i64) -> Result<Option<u32>, DbError> {
        let known: Option<Option<u32>> =
            sqlx::query_scalar("SELECT source_tracks FROM acquisition WHERE id = ?")
                .bind(id)
                .fetch_optional(self.pool())
                .await?;
        Ok(known.flatten())
    }

    /// The source has nothing of acquisition `id` any more, which was
    /// "arriving": it is searched again, as the next sync would find.
    /// So is an order on the wishlist that was put there by those files.
    pub async fn record_files_gone(&self, id: i64, now: DateTime<Utc>) -> Result<(), DbError> {
        let mut tx = self.begin_write().await?;
        let elsewhere: Vec<(i64,)> = sqlx::query_as(
            "UPDATE acquisition AS w SET source_tracks = NULL
             WHERE w.source_tracks IS NOT NULL AND w.state NOT IN ('available', 'cancelled')
               AND w.catalog_item_id = (SELECT catalog_item_id FROM acquisition WHERE id = ?)
               AND w.service_instance_id IN
                   (SELECT id FROM service_instance WHERE adapter_type = 'wishlist')
             RETURNING id",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        for (order,) in elsewhere {
            sqlx::query(
                "DELETE FROM acquisition_offer WHERE acquisition_id = ? AND part_since = ?",
            )
            .bind(order)
            .bind(NEVER_A_PART)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "DELETE FROM acquisition_delivery WHERE acquisition_id = ?1 AND NOT EXISTS
                     (SELECT 1 FROM acquisition_offer WHERE acquisition_id = ?1)",
            )
            .bind(order)
            .execute(&mut *tx)
            .await?;
        }
        let searching = sqlx::query(
            "UPDATE acquisition SET state = 'submitted', progress = NULL, source_message = NULL,
                 download_stage = NULL, download_stage_since = NULL, source_tracks = NULL,
                 updated_at = ?1
             WHERE id = ?2 AND state = 'downloading' AND download_stage = 'arriving'",
        )
        .bind(ts(now))
        .bind(id)
        .execute(&mut *tx)
        .await?;
        if searching.rows_affected() > 0 {
            refresh_linked(&mut tx, id, RESTART, None, now).await?;
        }
        tx.commit().await?;
        Ok(())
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
            let row: Option<(String, bool, Option<u32>)> = sqlx::query_as(concat!(
                "SELECT m.requested_by, ",
                can_move!(),
                ", a.source_tracks FROM acquisition_move m
                 JOIN acquisition a ON a.id = m.acquisition_id
                 WHERE m.acquisition_id = ? AND m.failed_at IS NULL",
            ))
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
            // Called off meanwhile: whoever did that saw to it that the
            // source goes on.
            let Some((requested_by, can_move, tracks)) = row.filter(|_| to_wishlist) else {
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
            if !can_move {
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
            let (requests, to) = hand_over(&mut tx, id, target, now).await?;
            on_the_list(&mut tx, to, now).await?;
            if let Some(tracks) = tracks {
                files_in_place(&mut tx, to, tracks, now).await?;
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
            let (requests, to) = hand_over(&mut tx, id, target, now).await?;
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
