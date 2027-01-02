//! Starr persistence layer: a single embedded SQLite database accessed via sqlx.
//!
//! - WAL mode, foreign keys on, busy timeout set. Write transactions start
//!   with `BEGIN IMMEDIATE` via [`Database::begin_write`].
//! - Migrations live in `migrations/` and are embedded into the binary.
//! - Applied migrations unknown to this binary are
//!   ignored (rollback by image tag), and an existing database is backed up
//!   with `VACUUM INTO` before pending migrations run.
//! - Several processes may open the same file at once (split mode). sqlx's
//!   SQLite migrator takes no lock, so [`Database::open`] serialises the
//!   backup-and-migrate step with an exclusive lock on
//!   `<database>.migrate.lock`: the first process migrates, the others wait
//!   and then find nothing pending (no second backup).
//! - Repository modules add methods to [`Database`]: [`jobs`] (queue),
//!   [`runs`] (run history), [`auth`] (accounts, sessions, login attempts),
//!   [`audit`] (audit log), [`members`] (members, entitlements, deletion,
//!   password tokens), [`invitations`], [`admins`] (admin accounts, second
//!   factor, linked member), [`worker_lease`] (the one active worker),
//!   [`categories`] (categories, service roles), [`source_lists`] (quality
//!   profiles and root folders read from sources), [`catalog`] (catalog
//!   items, external references), [`inventory`] (what consume services
//!   have), [`requests`] (requests, acquisitions, request events),
//!   [`notifications`] (streams, channels, preferences, deliveries),
//!   [`follows`] (follows of series), [`libraries`] (libraries of consume
//!   instances), [`quotas`] (request quotas and their usage), [`plays`]
//!   (music plays a member lets Starr receive), [`play_imports`] (a
//!   member's import of past plays), [`tracks`] (what music servers hold and
//!   which of it was heard).

/// SQL: the value of item `$item`'s natural key in schemes `$schemes` (an
/// SQL list), read from `catalog_key` (keys are read only from there, the
/// old key columns of `catalog_item` only written).
macro_rules! key_value {
    ($item:literal, $schemes:literal) => {
        concat!(
            "(SELECT k.value FROM catalog_key k WHERE k.catalog_item_id = ",
            $item,
            " AND k.scheme IN (",
            $schemes,
            "))"
        )
    };
}

/// SQL: item `$item`'s TMDB id (movie or TV, by its kind) as an integer.
macro_rules! tmdb_key {
    ($item:literal) => {
        concat!(
            "CAST(",
            key_value!($item, "'tmdb_movie', 'tmdb_tv'"),
            " AS INTEGER)"
        )
    };
}

/// SQL: item `$item`'s TVDB series id as an integer.
macro_rules! tvdb_key {
    ($item:literal) => {
        concat!("CAST(", key_value!($item, "'tvdb'"), " AS INTEGER)")
    };
}

/// SQL: item `$item`'s `IMDb` id.
macro_rules! imdb_key {
    ($item:literal) => {
        key_value!($item, "'imdb'")
    };
}

/// SQL: item `$item`'s `MusicBrainz` artist MBID (artists).
macro_rules! mb_artist_key {
    ($item:literal) => {
        key_value!($item, "'mb_artist'")
    };
}

/// SQL: item `$item`'s `MusicBrainz` release-group MBID (albums).
macro_rules! mb_release_group_key {
    ($item:literal) => {
        key_value!($item, "'mb_release_group'")
    };
}

/// SQL: item `$item`'s `StashDB` scene UUID (scenes).
macro_rules! stash_scene_key {
    ($item:literal) => {
        key_value!($item, "'stashdb_scene'")
    };
}

/// SQL: item `$item`'s iTunes podcast ID (digits, as text).
macro_rules! itunes_podcast_key {
    ($item:literal) => {
        key_value!($item, "'itunes_podcast'")
    };
}

/// SQL: item `$item`'s feed hash (podcasts; the feed URL is never stored).
macro_rules! podcast_feed_key {
    ($item:literal) => {
        key_value!($item, "'podcast_feed'")
    };
}

/// SQL condition: inventory row `$item` counts for consume role `$role`. A role
/// that maps libraries counts only items listed in one of them. A role without
/// a mapping keeps the behaviour from before libraries were mapped (every item
/// of the instance), except items listed only in libraries another category
/// maps there: an adult library mapped to adult never counts as movies.
macro_rules! in_role_libraries {
    ($role:literal, $item:literal) => {
        concat!(
            "(EXISTS (SELECT 1 FROM json_each(", $role, ".settings, '$.libraries') rl, json_each(",
            $item,
            ".library_ids) il WHERE il.value = json_extract(rl.value, '$.id'))
              OR (coalesce(json_array_length(", $role, ".settings, '$.libraries'), 0) = 0
                  AND NOT (coalesce(json_array_length(", $item, ".library_ids), 0) > 0
                       AND NOT EXISTS (SELECT 1 FROM json_each(", $item, ".library_ids) ol
                            WHERE NOT EXISTS (
                                SELECT 1 FROM service_role mr, json_each(mr.settings, '$.libraries') ml
                                WHERE mr.service_instance_id = ", $item, ".service_instance_id
                                  AND mr.kind = 'consume'
                                  AND json_extract(ml.value, '$.id') = ol.value)))))"
        )
    };
}

/// SQL: an admin said that the album in row `$row` of the inventory is
/// another one, and still waits for the right one. That ends with the word of
/// an admin that it is there, or once other files are in place and the server
/// shows others than before (`files_since`): until it has scanned, it lists
/// the wrong ones, however often Starr reads it. This holds also when nobody
/// wants the album any more. A server can show the new files before the word
/// that they are in place has come, so those seen up to ten minutes earlier
/// count, but none from before the admin's word. Another source ordered from
/// since brings its own files, which nobody can tell apart.
///
/// Where Starr knows that the server has scanned since the files are in place
/// (`library_scan`), it needs no such signs: what was listed after that is them.
macro_rules! is_wrong_there {
    ($row:literal) => {
        concat!(
            // CROSS: from the few wrong ones, not from all acquisitions.
            "EXISTS (SELECT 1 FROM acquisition_sorting wq
                     CROSS JOIN acquisition wa ON wa.id = wq.acquisition_id
                     WHERE wq.wrong_since IS NOT NULL
                       AND (wq.replaced_at IS NULL OR coalesce(",
            $row,
            ".files_since, '') < max(wq.wrong_since,
                                strftime('%Y-%m-%dT%H:%M:%fZ', wq.replaced_at, '-10 minutes'))
                              AND NOT EXISTS (
                                  SELECT 1 FROM library_scan ws
                                  WHERE ws.service_instance_id = ",
            $row,
            ".service_instance_id AND ws.covered_at > wq.replaced_at
                                    AND ",
            $row,
            ".last_seen >= ws.covered_at))
                       AND wa.state <> 'available'
                       AND NOT EXISTS (
                           SELECT 1 FROM acquisition wo
                           WHERE wo.catalog_item_id = wa.catalog_item_id AND wo.id <> wa.id
                             AND wo.state <> 'cancelled' AND wo.submitted_at >= wq.wrong_since)
                       AND ",
            $row,
            ".natural_key = 'album:mbrg:' || ",
            mb_release_group_key!("wa.catalog_item_id"),
            ")"
        )
    };
}

/// SQL: the sorter put files in place of old ones for the album in row `$row`
/// of the inventory, and the server may still list the old ones. That ends
/// with the first of these:
///
/// - Starr knows that the server has scanned since (`library_scan`);
/// - what the server lists for the album has changed since then
///   (`files_since`; the first look at an album is no change);
/// - an hour has passed and the list was read since: the server takes no
///   scans from Starr, or its clock says nothing. A scan of Starr's that is
///   still under way is waited for, but none a day later.
///
/// A time more than ten minutes ahead says nothing: Starr's clock was wrong.
/// Less than that, web and worker can differ. When the clock gets there, an
/// album that is not available by then waits the usual hour after all.
///
/// An album that is available stays so, and of an order that was cancelled
/// nobody waits for anything.
macro_rules! is_replaced_there {
    ($row:literal) => {
        concat!(
            "EXISTS (SELECT 1 FROM catalog_key rk
                     JOIN acquisition ra ON ra.catalog_item_id = rk.catalog_item_id
                          AND ra.state NOT IN ('available', 'cancelled')
                     JOIN acquisition_sorting rq ON rq.acquisition_id = ra.id
                     LEFT JOIN library_scan rs ON rs.service_instance_id = ",
            $row,
            ".service_instance_id
                     WHERE rk.scheme = 'mb_release_group'
                       AND rk.value = substr(",
            $row,
            ".natural_key, 12)
                       AND rq.bin ->> '$.replacedAt'
                           <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+10 minutes')
                       AND NOT (rs.covered_at > rq.bin ->> '$.replacedAt'
                                AND ",
            $row,
            ".last_seen >= rs.covered_at) IS TRUE
                       AND NOT (",
            $row,
            ".files_since > ",
            $row,
            ".present_since AND ",
            $row,
            ".files_since >= strftime('%Y-%m-%dT%H:%M:%fZ', rq.bin ->> '$.replacedAt',
                                                         '-10 minutes')) IS TRUE
                       AND (rq.bin ->> '$.replacedAt'
                                > strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 hour')
                            OR ",
            $row,
            ".last_seen <= rq.bin ->> '$.replacedAt'
                            OR coalesce(rs.under_way
                                AND min(rs.asked_at, rq.bin ->> '$.replacedAt')
                                    > strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 day'), 0)))"
        )
    };
}

/// SQL: `$value` of the order for album `$album` (its id) on the wishlist
/// (`w`, with `q`, what the sorter settled about it).
macro_rules! of_the_order {
    ($value:expr, $album:literal) => {
        concat!(
            "(SELECT ",
            $value,
            " FROM acquisition w
              JOIN service_instance ws ON ws.id = w.service_instance_id
                   AND ws.adapter_type = 'wishlist'
              LEFT JOIN acquisition_sorting q ON q.acquisition_id = w.id
              WHERE w.catalog_item_id = ",
            $album,
            ")"
        )
    };
}

/// SQL: how many tracks the edition has whose files album `$album` (its id)
/// has, by the word of the sorter or of the source that had all of them
/// before; NULL when neither said so.
macro_rules! edition_tracks {
    ($album:literal) => {
        of_the_order!(
            "coalesce(json_extract(q.album, '$.tracks'), w.source_tracks)",
            $album
        )
    };
}

/// SQL: how many tracks album `$item` (`$id`: its id) should have: those of
/// its edition ([`edition_tracks`]), else those of the usual one; NULL when
/// nobody told. Whatever compares or shows a number of tracks takes this one.
macro_rules! expected_tracks {
    ($item:literal, $id:literal) => {
        concat!(
            "coalesce(",
            edition_tracks!($id),
            ", json_extract(",
            $item,
            ".metadata, '$.trackCount'))"
        )
    };
}

/// SQL: by the word of the sorter no track of order `$id` is missing.
macro_rules! sorted_whole {
    ($id:literal) => {
        concat!(
            "EXISTS (SELECT 1 FROM acquisition_sorting q WHERE q.acquisition_id = ",
            $id,
            " AND json_extract(q.album, '$.missing.count') = 0)"
        )
    };
}

/// SQL: the most tracks of its edition that album `$album` (its id) can have:
/// without those the sorter misses. What a server shows beyond that are other
/// files. The largest number there is when none are known to be missing.
macro_rules! tracks_at_most {
    ($album:expr) => {
        concat!(
            "coalesce((SELECT json_extract(q.album, '$.tracks')
                             - json_extract(q.album, '$.missing.count')
                 FROM acquisition w JOIN acquisition_sorting q ON q.acquisition_id = w.id
                 WHERE w.catalog_item_id = ",
            $album,
            " AND json_extract(q.album, '$.missing.count') > 0), 9223372036854775807)"
        )
    };
}

/// SQL: the most tracks a music server has of album `$album` (its id), as far
/// as they can be of its edition ([`tracks_at_most`]); 0 when none lists it
/// by its release group, or only a wrong one ([`is_wrong_there`]) or old files
/// ([`is_replaced_there`]). Gone rows do not count.
macro_rules! tracks_there {
    ($album:literal) => {
        concat!(
            "min(coalesce((SELECT max(coalesce(ti.tracks, 0)) FROM inventory ti
                 JOIN service_role tr ON tr.service_instance_id = ti.service_instance_id
                      AND tr.kind = 'consume' AND tr.category = 'music'
                 WHERE ti.kind = 'album' AND ti.present_since IS NOT NULL
                   AND ti.natural_key = 'album:mbrg:' || ",
            mb_release_group_key!($album),
            " AND ",
            in_role_libraries!("tr", "ti"),
            " AND NOT ",
            is_wrong_there!("ti"),
            " AND NOT ",
            is_replaced_there!("ti"),
            "), 0), ",
            tracks_at_most!($album),
            ")"
        )
    };
}

/// SQL: [`expected_tracks`], for acquisition `a` of the album: without a word
/// on the wishlist, what its own source had counts.
macro_rules! expected_of_order {
    ($item:literal, $id:literal) => {
        concat!(
            "coalesce(",
            edition_tracks!($id),
            ", a.source_tracks, json_extract(",
            $item,
            ".metadata, '$.trackCount'))"
        )
    };
}

/// SQL: the columns `tracks_have` and `tracks_total` of
/// [`starr_core::requests::TracksThere`] for acquisition `a` of catalog item
/// `$item`, while it is partly available.
macro_rules! tracks_columns {
    ($item:literal, $id:literal) => {
        concat!(
            "iif(a.state = 'partially_available' AND ",
            $item,
            ".kind = 'album', ",
            tracks_there!($id),
            ", NULL) AS tracks_have, ",
            expected_of_order!($item, $id),
            " AS tracks_total"
        )
    };
}

/// SQL: a music server has all of album `c` (any of it, when nobody told how
/// many tracks it has): Starr recognises it there by itself.
macro_rules! recognised {
    () => {
        concat!(
            "(",
            tracks_there!("c.id"),
            " >= max(1, coalesce(",
            expected_tracks!("c", "c.id"),
            ", 1)))"
        )
    };
}

/// SQL: acquisition `a` at service `s` stands on the wishlist for someone.
macro_rules! on_the_list {
    () => {
        "s.adapter_type = 'wishlist'
         AND a.state NOT IN ('available', 'cancelled')
         AND EXISTS (SELECT 1 FROM request_item o
                     WHERE o.acquisition_id = a.id AND o.decision = 'approved')"
    };
}

/// SQL: the sorter has files for acquisition `a`, which is there, that it is
/// not done with: a service was asked for them before the music server showed
/// the album, so not because an admin wanted better ones. What the sorter asked
/// about before that is no question any more.
macro_rules! still_to_sort {
    () => {
        "EXISTS (SELECT 1 FROM acquisition_offer t
                 JOIN acquisition_service ts ON ts.id = t.service_id AND ts.role = 'sorter'
                 LEFT JOIN acquisition_sorting tq ON tq.acquisition_id = t.acquisition_id
                 WHERE t.acquisition_id = a.id AND tq.revived IS NULL
                   AND t.offered_at <= a.available_at
                   AND (coalesce(t.status, 'delivered') IN ('delivered', 'sorting')
                        OR t.status IN ('unclear', 'rejected')
                           AND t.reported_at > a.available_at))"
    };
}

/// SQL: acquisition `a` at service `s` is there, but an admin wants better
/// files for it, or others that came: the services look for it once more. Or
/// files that came are [`still_to_sort`].
macro_rules! looked_for_again {
    () => {
        concat!(
            "s.adapter_type = 'wishlist' AND a.state = 'available'
             AND (EXISTS (SELECT 1 FROM sorter_correction k
                          WHERE k.acquisition_id = a.id AND k.state = 'open'
                            AND k.kind IN ('poor', 'take'))
                  OR ",
            still_to_sort!(),
            ")
             AND EXISTS (SELECT 1 FROM request_item o
                         WHERE o.acquisition_id = a.id AND o.decision = 'approved')"
        )
    };
}

/// SQL: since when a service the admin runs says that the files of
/// acquisition `a` are in place, unless that was before `a` was last put on
/// the wishlist.
macro_rules! delivered_at {
    () => {
        "(SELECT d.delivered_at FROM acquisition_delivery d
          WHERE d.acquisition_id = a.id AND d.delivered_at >= coalesce(a.submitted_at, ''))"
    };
}

/// SQL: the columns of an [`acquisition_interface::ReportRow`] from
/// `acquisition_offer offer`. While the answer of an admin waits, nobody is
/// asked: it reads as if the sorter had it.
macro_rules! report_columns {
    () => {
        concat!(
            "iif(",
            answer_waits!("offer.acquisition_id"),
            ", 'sorting', offer.status) AS report_status, offer.progress AS report_progress, iif(",
            answer_waits!("offer.acquisition_id"),
            ", NULL, offer.code) AS report_code, iif(",
            answer_waits!("offer.acquisition_id"),
            ", NULL, offer.message) AS report_text, offer.reported_at"
        )
    };
}

/// SQL: an admin has answered what the sorter asks about acquisition `$id`,
/// but that can still be undone (`sorter_answer`).
macro_rules! answer_waits {
    ($id:literal) => {
        concat!(
            "EXISTS (SELECT 1 FROM sorter_answer w
                     JOIN acquisition_sorting wq ON wq.acquisition_id = w.acquisition_id
                          AND wq.question IS w.question AND wq.delivery = w.delivery
                     JOIN acquisition_offer wo ON wo.acquisition_id = w.acquisition_id
                          AND wo.status IN ('unclear', 'rejected', 'sorting')
                     WHERE w.acquisition_id = ",
            $id,
            ")"
        )
    };
}

/// The categories this binary knows, as an SQL list (`category IN …`):
/// rows of a category a newer release added are neither counted nor
/// changed by an older binary.
macro_rules! known_categories {
    () => {
        "('movies', 'series', 'music', 'adult', 'podcasts', 'audiobooks')"
    };
}

pub mod account_lifecycle;
pub mod account_writes;
pub mod acquisition_interface;
#[cfg(test)]
mod acquisition_interface_tests;
pub mod acquisition_services;
pub mod acquisition_sorting;
pub mod admins;
pub mod album_notes;
pub mod announcements;
pub mod artist_releases;
pub mod audit;
pub mod auth;
pub mod catalog;
pub mod catalog_cache;
pub mod categories;
pub mod deezer;
pub mod follows;
pub mod heard_artists;
pub mod inventory;
pub mod invitations;
pub mod jobs;
pub mod kept_mixes;
pub mod libraries;
pub mod library_scans;
pub mod members;
mod missing_albums;
pub mod mix_statements;
pub mod mixes;
pub mod notifications;
pub mod outages;
pub mod password_handoffs;
pub mod play_export;
pub mod play_imports;
pub mod play_insights;
pub mod plays;
pub mod quotas;
pub mod remote_accounts;
pub mod requests;
pub mod runs;
pub mod service_accounts;
pub mod services;
pub mod settings;
pub mod sorter_answers;
pub mod sorter_corrections;
pub mod sorter_questions;
#[cfg(test)]
mod sorter_questions_tests;
pub mod source_lists;
pub mod spotify_requests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tolerant_tests;
pub mod track_sound;
pub mod tracks;
pub mod watched_artists;
pub mod wishlist;
pub mod worker_lease;

use std::fs::{File, TryLockError};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use chrono::{DateTime, Utc};
use sqlx::SqlitePool;
use sqlx::migrate::Migrator;
use sqlx::sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqliteOwnedBuf, SqlitePoolOptions, SqliteSynchronous,
};
use tokio::sync::OnceCell;

/// How many pre-migration backups are kept in the backup directory.
const BACKUPS_TO_KEEP: usize = 5;

/// Name of a backup while it is written; not one [`list_backups`] finds.
const UNFINISHED_BACKUP: &str = "starr-backup.tmp";

/// How much of two backups is compared at once.
const COMPARE_BUFFER: usize = 64 * 1024;

/// Errors from the persistence layer.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("database backup in {path} failed: {source}")]
    Backup {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("creating database file {path} failed: {source}")]
    CreateFile {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("migration lock {path} failed: {source}")]
    MigrationLock {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("backup path is not valid UTF-8: {0}")]
    NonUtf8Path(PathBuf),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid data in database: {0}")]
    InvalidData(String),
    /// A stored enum value this binary does not know, e.g. a state written
    /// by a newer release before a rollback. Lists skip such rows
    /// ([`readable`]); reading one row with it fails.
    #[error("unknown {what} `{value}` in database")]
    UnknownValue { what: &'static str, value: String },
    #[error("a service with this name already exists")]
    ServiceNameTaken,
    #[error("username is already taken")]
    UsernameTaken,
    #[error("email is already used by another member")]
    EmailTaken,
    #[error("at least one active admin must remain")]
    LastActiveAdmin,
    #[error("the member is already linked to another admin")]
    MemberAlreadyLinked,
    #[error("the service instance lacks the capability this role needs")]
    RoleCapabilityMissing,
    #[error("the service instance already has this role in the category")]
    RoleTaken,
    #[error("the category already has a source")]
    SourceTaken,
    #[error("another category maps this library on the same instance")]
    LibraryTaken,
    #[error("the service instance does not exist")]
    ServiceMissing,
    #[error("the member already has an open request for this")]
    RequestOpen,
    #[error("this is available already")]
    AlreadyAvailable,
    #[error("the request belongs to another member")]
    OwnerMismatch,
    #[error("the category has no source")]
    CategorySourceMissing,
    #[error("the approval cannot be undone any more")]
    UndoTooLate,
    #[error("a notification channel with this name (or an email channel) exists already")]
    ChannelTaken,
    #[error("there is a service that sorts already")]
    SorterTaken,
    #[error("the wishlist needs a music server that music listens in")]
    WishlistNeedsServer,
    #[error("the follow ended")]
    FollowEnded,
    #[error("the member no longer misses the album")]
    NoteEnded,
    #[error("the member's quota is used up")]
    QuotaUsed,
}

/// Timestamps are stored as UTC ISO-8601 TEXT with millisecond precision and a
/// `Z` suffix, so that lexical comparison in SQL equals time comparison.
pub(crate) fn ts(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// The error for a stored enum value this binary does not know.
pub(crate) fn unknown(what: &'static str, value: &str) -> DbError {
    DbError::UnknownValue {
        what,
        value: value.to_owned(),
    }
}

/// Collect the rows of a list, skipping rows with a value this binary does
/// not know ([`DbError::UnknownValue`]) with a warning, so an older binary
/// on a newer schema shows everything else instead of failing the whole
/// list. Every other error still fails the list.
pub(crate) fn readable<T>(
    rows: impl IntoIterator<Item = Result<T, DbError>>,
) -> Result<Vec<T>, DbError> {
    let mut out = Vec::new();
    for row in rows {
        match row {
            Ok(row) => out.push(row),
            Err(DbError::UnknownValue { what, value }) => {
                tracing::warn!(what, value, "row with an unknown value skipped");
            }
            Err(err) => return Err(err),
        }
    }
    Ok(out)
}

/// [`readable`] for one row: a row with a value this binary does not know
/// is not found.
pub(crate) fn readable_one<T>(row: Option<Result<T, DbError>>) -> Result<Option<T>, DbError> {
    Ok(readable(row)?.pop())
}

/// Inverse of [`ts`].
pub(crate) fn parse_ts(value: &str) -> Result<DateTime<Utc>, DbError> {
    DateTime::parse_from_rfc3339(value)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|_| DbError::InvalidData(format!("invalid timestamp `{value}`")))
}

/// Handle to the application database. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Database {
    pool: SqlitePool,
}

/// Migrations embedded at compile time. Use [`migrator`] to run them.
static EMBEDDED: Migrator = sqlx::migrate!("./migrations");

/// The migrator used at runtime: the embedded migrations, configured to ignore
/// applied migrations this binary does not know (written by a newer release).
fn migrator() -> Migrator {
    let mut migrator = Migrator::with_migrations(EMBEDDED.iter().cloned().collect());
    migrator.set_ignore_missing(true);
    migrator
}

impl Database {
    /// Open (or create) the database file at `path` and apply pending
    /// migrations. If the database already has applied migrations and new ones
    /// are pending, a backup is written to `backup_dir` first.
    pub async fn open(path: &Path, backup_dir: &Path) -> Result<Self, DbError> {
        let db = Self::open_with(path, backup_dir, &migrator()).await?;
        db.copy_column_keys().await?;
        Ok(db)
    }

    /// In-memory database for tests. Uses a single connection so all queries
    /// see the same database. The migrations run once per process; every
    /// database starts as a copy of the migrated one.
    pub async fn open_in_memory() -> Result<Self, DbError> {
        static MIGRATED: OnceCell<SqliteOwnedBuf> = OnceCell::const_new();
        let migrated = MIGRATED
            .get_or_try_init(|| async {
                let pool = memory_pool().await?;
                migrator().run(&pool).await?;
                Ok::<_, DbError>(pool.acquire().await?.serialize(None).await?)
            })
            .await?;
        let copy = SqliteOwnedBuf::try_from(migrated.as_ref())?;
        let pool = memory_pool().await?;
        pool.acquire().await?.deserialize(None, copy, false).await?;
        Ok(Self { pool })
    }

    async fn open_with(
        path: &Path,
        backup_dir: &Path,
        migrator: &Migrator,
    ) -> Result<Self, DbError> {
        // Held until the migrations ran; dropping the file releases it. Taken
        // before connecting, so creating the file and switching it to WAL
        // are serialised too (concurrent first opens otherwise hit
        // "database is locked").
        let _lock = migration_lock(path).await?;
        // Created 0600 before SQLite opens it; SQLite gives the WAL and
        // shared-memory files the database file's permissions.
        create_private(path).map_err(|source| DbError::CreateFile {
            path: path.to_path_buf(),
            source,
        })?;
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(8)
            .connect_with(options)
            .await?;

        let applied = applied_versions(&pool).await?;
        let first_pending = migrator
            .iter()
            .filter(|m| !m.migration_type.is_down_migration())
            .map(|m| m.version)
            .find(|version| !applied.contains(version));
        // A brand-new database (nothing applied yet) has nothing worth saving.
        if let Some(version) = first_pending
            && !applied.is_empty()
        {
            backup(&pool, backup_dir, version).await?;
        }

        migrator.run(&pool).await?;
        tracing::debug!("database migrations applied");
        Ok(Self { pool })
    }

    /// Cheap liveness check.
    pub async fn ping(&self) -> Result<(), DbError> {
        sqlx::query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }

    /// Underlying pool, for repository modules inside this crate.
    #[must_use]
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Start a write transaction with `BEGIN IMMEDIATE`: it takes the write
    /// lock up front (waiting up to the busy timeout). A deferred transaction
    /// that reads first and writes later fails at once with
    /// `SQLITE_BUSY_SNAPSHOT` in WAL mode when another connection committed
    /// in between, and the busy timeout does not help there. Every
    /// transaction that writes uses this; pure reads stay deferred.
    pub(crate) async fn begin_write(
        &self,
    ) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>, DbError> {
        Ok(self.pool.begin_with("BEGIN IMMEDIATE").await?)
    }
}

/// One connection to an empty in-memory database.
async fn memory_pool() -> Result<SqlitePool, DbError> {
    let options = SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true);
    Ok(SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await?)
}

/// Take the exclusive lock that serialises migrations between processes
/// sharing the database file, waiting while another process holds it.
async fn migration_lock(db_path: &Path) -> Result<File, DbError> {
    let mut path = db_path.as_os_str().to_owned();
    path.push(".migrate.lock");
    let path = PathBuf::from(path);
    let lock_err = |source| DbError::MigrationLock {
        path: path.clone(),
        source,
    };
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(lock_err)?;
    // Repeated every 30 s, so a hung migration elsewhere stays visible.
    let mut next_log = std::time::Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => {
                if std::time::Instant::now() >= next_log {
                    tracing::info!(path = %path.display(), "another Starr process is migrating the database; waiting");
                    next_log += Duration::from_secs(30);
                }
                // Async wait: the lock holder may be a task on this runtime.
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(TryLockError::Error(err)) => return Err(lock_err(err)),
        }
    }
}

/// Versions recorded in sqlx's migration table; empty if it does not exist yet.
async fn applied_versions(pool: &SqlitePool) -> Result<Vec<i64>, DbError> {
    let table: Option<(String,)> = sqlx::query_as(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations'",
    )
    .fetch_optional(pool)
    .await?;
    if table.is_none() {
        return Ok(Vec::new());
    }
    let versions: Vec<(i64,)> = sqlx::query_as("SELECT version FROM _sqlx_migrations")
        .fetch_all(pool)
        .await?;
    Ok(versions.into_iter().map(|(v,)| v).collect())
}

/// Save the present state as `starr-<UTC timestamp>-pre-<version>.db` in
/// `dir`, unless a backup for this migration holds it already, and prune old
/// backups.
///
/// A failing migration restarted in a loop (Docker restart policy) must not
/// add a backup per restart, but an update repeated weeks later must save
/// what happened since. File times and names cannot tell the two apart
/// (restored files, clock changes), so the content decides: the copy is
/// written first and dropped if it equals an existing backup. `VACUUM INTO`
/// writes the same bytes for the same content. SQLite does not promise that,
/// but equal files are always the same state; were they ever to differ
/// without a change, the cost is a superfluous backup, never a missing one.
async fn backup(pool: &SqlitePool, dir: &Path, first_pending: i64) -> Result<(), DbError> {
    let io_err = |source| DbError::Backup {
        path: dir.to_path_buf(),
        source,
    };
    std::fs::create_dir_all(dir).map_err(io_err)?;

    // Under its final name only once it is complete. The migration lock is
    // held: what is there under this name was left by a killed process.
    let unfinished = dir.join(UNFINISHED_BACKUP);
    remove_if_exists(&unfinished).map_err(io_err)?;
    let saved = save_state(pool, dir, &unfinished, first_pending).await;
    if saved.is_err() {
        let _ = std::fs::remove_file(&unfinished);
    }
    // Only now, with the present state safe, may an older backup go.
    prune_backups(dir, BACKUPS_TO_KEEP, &saved?).map_err(io_err)
}

/// Copy the database to `unfinished` and return the backup in `dir` that
/// holds its state: an existing one for the same migration, or the new one.
async fn save_state(
    pool: &SqlitePool,
    dir: &Path,
    unfinished: &Path,
    first_pending: i64,
) -> Result<PathBuf, DbError> {
    let io_err = |source| DbError::Backup {
        path: dir.to_path_buf(),
        source,
    };
    let Some(unfinished_str) = unfinished.to_str() else {
        return Err(DbError::NonUtf8Path(unfinished.to_path_buf()));
    };
    // `VACUUM INTO` accepts an empty file: created 0600 first, so the copy
    // is private from the start.
    create_private(unfinished).map_err(io_err)?;
    sqlx::query("VACUUM INTO ?")
        .bind(unfinished_str)
        .execute(pool)
        .await?;

    let version = first_pending.to_string();
    for existing in list_backups(dir).map_err(io_err)? {
        // One that cannot be read is no backup to rely on.
        if backup_version(&existing) == Some(&version)
            && same_content(unfinished, &existing).unwrap_or(false)
        {
            std::fs::remove_file(unfinished).map_err(io_err)?;
            tracing::info!(path = %existing.display(), "database unchanged since its last backup");
            return Ok(existing);
        }
    }

    File::options()
        .write(true)
        .open(unfinished)
        .and_then(|file| file.sync_all())
        .map_err(io_err)?;
    let target = loop {
        let timestamp = Utc::now().format("%Y%m%dT%H%M%SZ");
        let target = dir.join(format!("starr-{timestamp}-pre-{version}.db"));
        // Never replace a backup made in the same second.
        if !target.try_exists().map_err(io_err)? {
            break target;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    std::fs::rename(unfinished, &target).map_err(io_err)?;
    tracing::info!(path = %target.display(), "database backed up before migration");
    Ok(target)
}

fn remove_if_exists(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// Whether two files hold the same bytes.
fn same_content(a: &Path, b: &Path) -> std::io::Result<bool> {
    let (a, b) = (File::open(a)?, File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let mut a = BufReader::with_capacity(COMPARE_BUFFER, a);
    let mut b = BufReader::with_capacity(COMPARE_BUFFER, b);
    loop {
        let (left, right) = (a.fill_buf()?, b.fill_buf()?);
        let len = left.len().min(right.len());
        if left[..len] != right[..len] {
            return Ok(false);
        }
        if len == 0 {
            return Ok(left.len() == right.len());
        }
        a.consume(len);
        b.consume(len);
    }
}

/// Create `path` as an empty file only its owner can read and write (0600),
/// unless it exists already; an existing file keeps its permissions.
fn create_private(path: &Path) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    match options.open(path) {
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(err) => Err(err),
    }
}

/// Delete backups until `keep` are left, but never `saved`, which holds the
/// present state. The oldest goes first (names start with a sortable UTC
/// timestamp), and before any other the oldest of a migration with several:
/// repeated updates must not cost the only backup from before another one.
fn prune_backups(dir: &Path, keep: usize, saved: &Path) -> std::io::Result<()> {
    let mut backups = list_backups(dir)?;
    while backups.len() > keep {
        let repeated = |path: &PathBuf| {
            let version = backup_version(path);
            backups
                .iter()
                .filter(|p| backup_version(p) == version)
                .count()
                > 1
        };
        let Some(index) = backups
            .iter()
            .position(|p| p != saved && repeated(p))
            .or_else(|| backups.iter().position(|p| p != saved))
        else {
            break;
        };
        let old = backups.remove(index);
        std::fs::remove_file(&old)?;
        tracing::debug!(path = %old.display(), "removed old database backup");
    }
    Ok(())
}

/// Backup files in `dir`, oldest first.
fn list_backups(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut backups = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if is_backup_file(&path) {
            backups.push(path);
        }
    }
    backups.sort();
    Ok(backups)
}

fn is_backup_file(path: &Path) -> bool {
    backup_version(path).is_some()
}

/// The migration a backup was made before, from its file name
/// (`starr-<UTC timestamp>-pre-<version>.db`); `None` for other files.
fn backup_version(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    let stem = name.strip_prefix("starr-")?.strip_suffix(".db")?;
    Some(stem.rsplit_once("-pre-")?.1)
}

#[cfg(test)]
mod tests {
    use std::io::{Seek, SeekFrom, Write};

    use sqlx::SqlSafeStr;
    use sqlx::migrate::{Migration, MigrationType};

    use super::*;
    use crate::test_support::TempDir;

    const NEXT_VERSION: i64 = 99_990_101_000_000;

    #[test]
    fn known_categories_are_every_category() {
        let listed = starr_core::members::Category::ALL
            .map(|c| format!("'{}'", c.as_str()))
            .join(", ");
        assert_eq!(known_categories!(), format!("({listed})"));
    }

    #[test]
    fn readable_skips_unknown_values_and_keeps_other_errors() {
        let rows = vec![Ok(1), Err(unknown("state", "teleported")), Ok(3)];
        assert_eq!(readable(rows).unwrap(), vec![1, 3]);
        let broken = vec![Ok(1), Err(DbError::InvalidData("bad".into()))];
        assert!(matches!(readable(broken), Err(DbError::InvalidData(_))));
    }

    /// The embedded migrations plus one more, simulating a newer release.
    fn newer_migrator() -> Migrator {
        let mut migrations: Vec<Migration> = EMBEDDED.iter().cloned().collect();
        migrations.push(Migration::new(
            NEXT_VERSION,
            "next".into(),
            MigrationType::Simple,
            "CREATE TABLE next_thing (id INTEGER PRIMARY KEY) STRICT".into_sql_str(),
            false,
        ));
        let mut migrator = Migrator::with_migrations(migrations);
        migrator.set_ignore_missing(true);
        migrator
    }

    async fn open_and_close(dir: &TempDir, migrator: &Migrator) {
        let db = Database::open_with(&dir.db(), &dir.backups(), migrator)
            .await
            .unwrap();
        db.pool().close().await;
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    /// The database, its WAL and shared-memory files and the pre-migration
    /// backups hold password hashes and personal data; only Starr's user may
    /// read them, whatever the umask.
    #[cfg(unix)]
    #[tokio::test]
    async fn database_wal_and_backups_are_private_to_the_owner() {
        let dir = TempDir::new();
        let db = Database::open_with(&dir.db(), &dir.backups(), &migrator())
            .await
            .unwrap();
        sqlx::query("CREATE TABLE touch (id INTEGER) STRICT")
            .execute(db.pool())
            .await
            .unwrap();
        let db_path = dir.db();
        let mut wal = db_path.as_os_str().to_owned();
        wal.push("-wal");
        let mut shm = db_path.as_os_str().to_owned();
        shm.push("-shm");
        for path in [db_path.clone(), wal.into(), shm.into()] {
            assert_eq!(mode(&path), 0o600, "{}", path.display());
        }
        db.pool().close().await;

        open_and_close(&dir, &newer_migrator()).await;
        let backups = list_backups(&dir.backups()).unwrap();
        assert_eq!(backups.len(), 1);
        assert_eq!(mode(&backups[0]), 0o600);
    }

    /// An empty backup file (left by a `VACUUM INTO` that failed) does not
    /// count as the backup for that migration.
    #[tokio::test]
    async fn an_empty_leftover_backup_is_not_taken_for_a_backup() {
        let dir = TempDir::new();
        open_and_close(&dir, &migrator()).await;
        std::fs::create_dir_all(dir.backups()).unwrap();
        let leftover = dir
            .backups()
            .join(format!("starr-20000101T000000Z-pre-{NEXT_VERSION}.db"));
        std::fs::write(&leftover, b"").unwrap();
        open_and_close(&dir, &newer_migrator()).await;
        let real = list_backups(&dir.backups())
            .unwrap()
            .into_iter()
            .filter(|p| std::fs::metadata(p).unwrap().len() > 0)
            .count();
        assert_eq!(real, 1);
    }

    /// Adding `import_blocked` rebuilds the notification table: existing
    /// notifications and their deliveries survive it.
    #[tokio::test]
    async fn notification_rebuild_keeps_notifications_and_deliveries() {
        const REBUILD: i64 = 20_261_112_100_000;
        let dir = TempDir::new();
        let before = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version < REBUILD)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &before)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO notification_channel (id, kind, name, secret_ciphertext,
                 secret_recipient, admin_events, created_at, updated_at)
             VALUES (1, 'webhook', 'hook', x'00', 'age1x', '[\"acquisition_failed\"]', 't', 't');
             INSERT INTO notification (id, member_id, kind, payload, dedup_key, created_at)
             VALUES (7, NULL, 'acquisition_failed', '{}', 'k', 't');
             INSERT INTO notification_delivery (id, notification_id, channel_id, state,
                 created_at, updated_at)
             VALUES (3, 7, 1, 'pending', 't', 't');",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().close().await;

        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        let delivery: (i64, i64, String) =
            sqlx::query_as("SELECT id, notification_id, state FROM notification_delivery")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(delivery, (3, 7, "pending".to_owned()));
        // The reference moved to the rebuilt table: deleting the
        // notification still takes its deliveries along.
        sqlx::query("DELETE FROM notification WHERE id = 7")
            .execute(db.pool())
            .await
            .unwrap();
        let (left,): (i64,) = sqlx::query_as("SELECT count(*) FROM notification_delivery")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(left, 0);
        sqlx::query(
            "INSERT INTO notification (member_id, kind, payload, dedup_key, created_at)
             VALUES (NULL, 'import_blocked', '{}', 'b', 't')",
        )
        .execute(db.pool())
        .await
        .unwrap();
    }

    /// The one key a service had goes on working: the service keeps what it
    /// was at, and what it did not find counts as passed on.
    #[tokio::test]
    async fn the_one_key_becomes_the_first_service() {
        type Offer = (i64, Option<i64>, Option<String>, Option<i64>, bool);
        const SERVICES: i64 = 20_261_227_210_415;
        let dir = TempDir::new();
        let before = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version < SERVICES)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &before)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO service_instance (id, adapter_type, name, base_url, credential_sealed,
                 credential_recipient, created_at, updated_at)
             VALUES (1, 'wishlist', 'List', 'http://a', x'', '', 't', 't');
             INSERT INTO catalog_item (id, kind, parent_id, title, created_at, updated_at)
             VALUES (9, 'artist', NULL, 'X', 't', 't'), (1, 'album', 9, 'A', 't', 't'),
                    (2, 'album', 9, 'B', 't', 't'), (3, 'album', 9, 'C', 't', 't'),
                    (4, 'album', 9, 'D', 't', 't');
             INSERT INTO acquisition (id, catalog_item_id, category, service_instance_id, state,
                 created_at, updated_at, quality_profile_id, root_folder_path)
             SELECT id, id, 'music', 1, 'submitted', 't', 't', 0, 'wishlist' FROM catalog_item
             WHERE kind = 'album';
             INSERT INTO acquisition_key (id, key_hash, created_at, last_used_at)
             VALUES (1, x'0A', 'c', 'u');
             INSERT INTO acquisition_offer (acquisition_id, status, message, reported_at)
             VALUES (1, 'downloading', 'm', 'r'), (2, 'not_found', 'n', 'r'),
                    (3, 'delivered', NULL, 'r'), (4, NULL, NULL, NULL);",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().close().await;

        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        let service: (i64, String, String, Vec<u8>, String) = sqlx::query_as(
            "SELECT id, name, role, key_hash, last_used_at FROM acquisition_service",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        let expected = (
            1,
            "Service 1".into(),
            "adapter".into(),
            vec![10],
            "u".into(),
        );
        assert_eq!(service, expected);
        let has: Vec<Offer> = sqlx::query_as(
            "SELECT acquisition_id, service_id, status, delivered_by, offered_at IS NOT NULL
             FROM acquisition_offer ORDER BY seq",
        )
        .fetch_all(db.pool())
        .await
        .unwrap();
        assert_eq!(
            has,
            [
                (1, Some(1), Some("downloading".into()), None, true),
                (3, Some(1), Some("delivered".into()), Some(1), true),
                (4, Some(1), None, None, true),
            ]
        );
        let passed: Vec<(i64, i64, String)> =
            sqlx::query_as("SELECT acquisition_id, service_id, how FROM acquisition_pass")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert_eq!(passed, [(2, 1, "not_found".into())]);
    }

    /// The outage kinds rebuild the notification tables, join the choice of
    /// every channel that sends admin notifications, and leave alone what
    /// failed before.
    #[tokio::test]
    async fn the_outage_migration_keeps_rows_and_knows_old_failures() {
        const OUTAGES: i64 = 20_261_225_145_511;
        let dir = TempDir::new();
        let before = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version < OUTAGES)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &before)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO service_instance (id, adapter_type, name, base_url, credential_sealed,
                 credential_recipient, last_error, created_at, updated_at)
             VALUES (1, 'radarr', 'Old', 'http://a', x'00', 'r', 'version_unsupported', 't', 't'),
                    (2, 'radarr', 'Fine', 'http://b', x'00', 'r', NULL, 't', 't'),
                    (3, 'radarr', 'Busy', 'http://c', x'00', 'r', 'throttled', 't', 't');
             INSERT INTO notification_channel (id, kind, name, admin_events, secret_ciphertext,
                 secret_recipient, created_at, updated_at)
             VALUES (1, 'webhook', 'a', '[\"approval_pending\"]', x'00', 'r', 't', 't'),
                    (2, 'webhook', 'b', '[]', x'00', 'r', 't', 't');
             INSERT INTO notification (id, member_id, kind, payload, dedup_key, created_at, read_at)
             VALUES (7, NULL, 'account_locked', '{}', 'k', 't', 'r');
             INSERT INTO notification_delivery (id, notification_id, channel_id, state,
                 attempts, last_error, created_at, updated_at)
             VALUES (3, 7, 1, 'failed', 4, 'no', 't', 't');",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().close().await;

        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        let kept: (String, i64, String) = sqlx::query_as(
            "SELECT n.read_at, d.attempts, d.last_error FROM notification n
             JOIN notification_delivery d ON d.notification_id = n.id
             WHERE n.id = 7 AND d.id = 3 AND n.kind = 'account_locked'",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(kept, ("r".to_owned(), 4, "no".to_owned()));
        let events: Vec<(String,)> =
            sqlx::query_as("SELECT admin_events FROM notification_channel ORDER BY id")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert_eq!(
            events,
            vec![
                (r#"["approval_pending","service_failing","service_recovered"]"#.to_owned(),),
                ("[]".to_owned(),),
            ]
        );
        let notices: Vec<(Option<String>,)> =
            sqlx::query_as("SELECT outage_notice FROM service_instance ORDER BY id")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert_eq!(notices, vec![(Some("known".to_owned()),), (None,), (None,)]);
    }

    /// Adding `spotify_reminder` rebuilds the notification tables and the
    /// email choices, and leaves requests to Spotify not reminded of.
    #[tokio::test]
    async fn the_spotify_reminder_migration_keeps_every_row() {
        const REMINDER: i64 = 20_261_219_160_000;
        let dir = TempDir::new();
        let before = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version < REMINDER)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &before)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO member (id, username, email, display_name, created_at)
             VALUES (5, 'mia', 'mia@example.org', 'Mia', 't');
             INSERT INTO spotify_request (member_id, requested_at)
             VALUES (5, '2026-11-01T12:00:00.000Z');
             INSERT INTO member_notification_pref (member_id, kind, email)
             VALUES (5, 'follow_capped', 1);
             INSERT INTO notification_channel (id, kind, name, admin_events, created_at, updated_at)
             VALUES (1, 'email', 'mail', '[]', 't', 't');
             INSERT INTO notification (id, member_id, kind, payload, dedup_key, created_at, read_at)
             VALUES (7, 5, 'account_activate', '{}', 'k', 't', 'r');
             INSERT INTO notification_delivery (id, notification_id, channel_id, state,
                 attempts, last_error, created_at, updated_at)
             VALUES (3, 7, 1, 'failed', 4, 'no', 't', 't');",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().close().await;

        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        let kept: (String, i64, String, String, Option<String>) = sqlx::query_as(
            "SELECT n.read_at, d.attempts, d.last_error, p.kind, r.reminded_for
             FROM notification n JOIN notification_delivery d ON d.notification_id = n.id
             JOIN member_notification_pref p ON p.member_id = n.member_id
             JOIN spotify_request r ON r.member_id = n.member_id
             WHERE n.id = 7 AND d.id = 3 AND n.kind = 'account_activate'",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        let text = str::to_owned;
        assert_eq!(
            kept,
            (text("r"), 4, text("no"), text("follow_capped"), None)
        );
        // The references moved to the rebuilt tables.
        sqlx::query("DELETE FROM member WHERE id = 5")
            .execute(db.pool())
            .await
            .unwrap();
        let (left,): (i64,) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM notification_delivery)
                  + (SELECT count(*) FROM member_notification_pref)",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(left, 0);
    }

    /// Adding `announcement` rebuilds the notification tables; nobody has
    /// switched announcements by email off yet.
    #[tokio::test]
    async fn the_announcements_migration_keeps_every_row() {
        type Row = (i64, Option<i64>, String, Option<String>, Option<i64>);
        const ANNOUNCEMENTS: i64 = 20_261_226_201_500;
        let dir = TempDir::new();
        let before = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version < ANNOUNCEMENTS)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &before)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO member (id, username, email, display_name, created_at)
             VALUES (5, 'mia', 'mia@example.org', 'Mia', 't');
             INSERT INTO member_notification_pref (member_id, kind, email)
             VALUES (5, 'request_failed', 1);
             INSERT INTO notification_channel (id, kind, name, admin_events, created_at, updated_at)
             VALUES (1, 'email', 'mail', '[]', 't', 't');
             INSERT INTO notification (id, member_id, kind, payload, dedup_key, created_at, read_at)
             VALUES (7, 5, 'request_failed', '{}', 'k', 't', 'r'),
                    (8, NULL, 'service_failing', '{}', 'k', 't', NULL);
             INSERT INTO notification_delivery (id, notification_id, channel_id, state,
                 attempts, last_error, created_at, updated_at)
             VALUES (3, 7, 1, 'failed', 4, 'no', 't', 't');",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().close().await;

        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        let kept: Vec<Row> = sqlx::query_as(
            "SELECT n.id, n.member_id, n.kind, n.read_at, d.attempts FROM notification n
             LEFT JOIN notification_delivery d ON d.notification_id = n.id ORDER BY n.id",
        )
        .fetch_all(db.pool())
        .await
        .unwrap();
        assert_eq!(
            kept,
            [
                (
                    7,
                    Some(5),
                    "request_failed".to_owned(),
                    Some("r".to_owned()),
                    Some(4)
                ),
                (8, None, "service_failing".to_owned(), None, None),
            ]
        );
        assert_eq!(
            db.email_preferences(5).await.unwrap(),
            [
                starr_core::notifications::NotificationKind::Announcement,
                starr_core::notifications::NotificationKind::RequestFailed
            ]
        );
        // The references moved to the rebuilt tables.
        sqlx::query("DELETE FROM member WHERE id = 5")
            .execute(db.pool())
            .await
            .unwrap();
        let (left,): (i64,) = sqlx::query_as("SELECT count(*) FROM notification_delivery")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(left, 0);
    }

    /// Members with mixes on get "Your mixes" as well, built at once;
    /// members with mixes off get them when they turn mixes on again.
    #[tokio::test]
    async fn members_with_mixes_on_get_your_mixes() {
        const YOUR_MIXES: i64 = 20_261_222_175_922;
        let dir = TempDir::new();
        let before = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version < YOUR_MIXES)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &before)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO member (id, username, email, display_name, created_at)
             VALUES (5, 'mia', 'mia@example.org', 'Mia', 't'),
                    (6, 'noa', 'noa@example.org', 'Noa', 't');
             INSERT INTO mix_setting (member_id, time_zone, since, build_after)
             VALUES (5, 'UTC', '2026-12-20T10:00:00.000Z', '2099-01-01T00:00:00.000Z');
             INSERT INTO mix (member_id, family, enabled)
             VALUES (5, 'on_repeat', 1), (5, 'your_day', 0), (6, 'on_repeat', 1);",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().close().await;

        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        let mut families = db.mix_families(5).await.unwrap();
        families.sort();
        assert_eq!(
            families,
            [
                "around_artist",
                "never_heard",
                "on_repeat",
                "party",
                "sport",
                "wind_down",
                "your_mix_1",
                "your_mix_2",
                "your_mix_3",
                "your_mix_4",
                "your_mix_5"
            ]
        );
        assert_eq!(db.mix_families(6).await.unwrap(), ["on_repeat"]);
        assert_eq!(db.members_with_due_mixes(Utc::now()).await.unwrap(), [5]);
    }

    /// Members with mixes on get "Already here, never heard" as well, built
    /// at once; members with mixes off get it when they turn mixes on again.
    #[tokio::test]
    async fn members_with_mixes_on_get_never_heard() {
        const NEVER_HEARD: i64 = 20_261_222_220_635;
        let dir = TempDir::new();
        let before = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version < NEVER_HEARD)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &before)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO member (id, username, email, display_name, created_at)
             VALUES (5, 'mia', 'mia@example.org', 'Mia', 't'),
                    (6, 'noa', 'noa@example.org', 'Noa', 't');
             INSERT INTO mix_setting (member_id, time_zone, since, build_after)
             VALUES (5, 'UTC', '2026-12-20T10:00:00.000Z', '2099-01-01T00:00:00.000Z');
             INSERT INTO mix (member_id, family, enabled)
             VALUES (5, 'on_repeat', 1), (6, 'on_repeat', 1);",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().close().await;

        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        let mut families = db.mix_families(5).await.unwrap();
        families.sort();
        assert_eq!(
            families,
            [
                "around_artist",
                "never_heard",
                "on_repeat",
                "party",
                "sport",
                "wind_down"
            ]
        );
        assert_eq!(db.mix_families(6).await.unwrap(), ["on_repeat"]);
        assert_eq!(db.members_with_due_mixes(Utc::now()).await.unwrap(), [5]);
    }

    /// Members with mixes on get "Around an artist" as well, built
    /// at once; members with mixes off get it when they turn mixes on again.
    #[tokio::test]
    async fn members_with_mixes_on_get_around_artist() {
        const AROUND_ARTIST: i64 = 20_261_222_232_311;
        let dir = TempDir::new();
        let before = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version < AROUND_ARTIST)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &before)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO member (id, username, email, display_name, created_at)
             VALUES (5, 'mia', 'mia@example.org', 'Mia', 't'),
                    (6, 'noa', 'noa@example.org', 'Noa', 't');
             INSERT INTO mix_setting (member_id, time_zone, since, build_after)
             VALUES (5, 'UTC', '2026-12-20T10:00:00.000Z', '2099-01-01T00:00:00.000Z');
             INSERT INTO mix (member_id, family, enabled)
             VALUES (5, 'on_repeat', 1), (5, 'never_heard', 1), (6, 'on_repeat', 1);",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().close().await;

        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        let mut families = db.mix_families(5).await.unwrap();
        families.sort();
        assert_eq!(
            families,
            [
                "around_artist",
                "never_heard",
                "on_repeat",
                "party",
                "sport",
                "wind_down"
            ]
        );
        assert_eq!(db.mix_families(6).await.unwrap(), ["on_repeat"]);
        assert_eq!(db.members_with_due_mixes(Utc::now()).await.unwrap(), [5]);
    }

    /// Members with mixes on get those for an occasion as well, built at once,
    /// and what they turned off stays off; members with mixes off get them
    /// when they turn mixes on again.
    #[tokio::test]
    async fn members_with_mixes_on_get_the_occasion_mixes() {
        const OCCASION_MIXES: i64 = 20_261_226_125_042;
        const FAMILIES: [&str; 5] = ["on_repeat", "your_day", "wind_down", "party", "sport"];
        let dir = TempDir::new();
        let before = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version < OCCASION_MIXES)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &before)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO member (id, username, email, display_name, created_at)
             VALUES (5, 'mia', 'mia@example.org', 'Mia', 't'),
                    (6, 'noa', 'noa@example.org', 'Noa', 't'),
                    (7, 'lea', 'lea@example.org', 'Lea', 't');
             INSERT INTO mix_setting (member_id, time_zone, since, build_after)
             VALUES (5, 'UTC', '2026-12-20T10:00:00.000Z', '2099-01-01T00:00:00.000Z');
             INSERT INTO mix (member_id, family, enabled)
             VALUES (5, 'on_repeat', 1), (5, 'your_day', 0),
                    (6, 'on_repeat', 1), (6, 'your_day', 0);",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().close().await;

        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        let families = async |member| {
            let mut families = db.mix_families(member).await.unwrap();
            families.sort();
            families
        };
        let with_them = ["on_repeat", "party", "sport", "wind_down"];
        assert_eq!(families(5).await, with_them);
        assert_eq!(families(6).await, ["on_repeat"]);
        assert_eq!(families(7).await, [""; 0]);
        let now = Utc::now();
        assert_eq!(db.members_with_due_mixes(now).await.unwrap(), [5]);

        // Those with mixes off get them with the others, but nothing they
        // turned off.
        db.turn_mixes_on(6, "UTC", &FAMILIES, now).await.unwrap();
        assert_eq!(families(6).await, with_them);
        // One of them turned off stays off, whatever is turned on again.
        let off = db.set_mix_family(5, &["party"], false, now).await;
        assert!(off.unwrap());
        db.turn_mixes_off(5, now).await.unwrap();
        db.turn_mixes_on(5, "UTC", &FAMILIES, now).await.unwrap();
        assert_eq!(families(5).await, ["on_repeat", "sport", "wind_down"]);
    }

    /// Only members this release creates are welcomed: neither those from
    /// before the update nor one an older release adds after a rollback.
    #[tokio::test]
    async fn members_from_before_or_from_an_older_release_have_no_welcome() {
        const WELCOME: i64 = 20_261_218_202_448;
        const OLD_INSERT: &str = "INSERT INTO member (username, email, display_name, created_at)
             VALUES (?1, ?1, ?1, 't') RETURNING id";
        let dir = TempDir::new();
        let before = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version < WELCOME)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &before)
            .await
            .unwrap();
        let (mia,): (i64,) = sqlx::query_as(OLD_INSERT)
            .bind("mia")
            .fetch_one(db.pool())
            .await
            .unwrap();
        db.pool().close().await;

        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        let (noah,): (i64,) = sqlx::query_as(OLD_INSERT)
            .bind("noah")
            .fetch_one(db.pool())
            .await
            .unwrap();
        let ava = db
            .create_member(
                &crate::members::NewMember {
                    username: "ava",
                    email: "ava@example.com",
                    display_name: "Ava",
                    password_hash: None,
                },
                &[],
                chrono::Utc::now(),
            )
            .await
            .unwrap();
        assert!(!db.welcome_pending(mia).await.unwrap());
        assert!(!db.welcome_pending(noah).await.unwrap());
        assert!(db.welcome_pending(ava).await.unwrap());
    }

    /// Removing requests rebuilds the request tables and the notification
    /// table: every row survives, the references point at the rebuilt
    /// tables, and existing acquisitions count as "not changed by Starr"
    /// (never unmonitored).
    #[tokio::test]
    #[allow(clippy::too_many_lines)] // one migration story
    async fn request_rebuild_keeps_requests_items_events_and_acquisitions() {
        const REBUILD: i64 = 20_261_113_100_000;
        let dir = TempDir::new();
        let before = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version < REBUILD)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &before)
            .await
            .unwrap();
        // Raw SQL: the repository writes entitlements of categories added
        // after this schema.
        let (mia,): (i64,) = sqlx::query_as(
            "INSERT INTO member (username, email, display_name, created_at)
             VALUES ('mia', 'mia@example.com', 'Mia', 't') RETURNING id",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(mia, 1);
        // Raw SQL: the repository reads columns added after this schema.
        let (radarr,): (i64,) = sqlx::query_as(
            "INSERT INTO service_instance (adapter_type, name, base_url, credential_sealed,
                 credential_recipient, created_at, updated_at)
             VALUES ('radarr', 'Radarr', 'http://r', x'63', 'age1x', 't', 't')
             RETURNING id",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(radarr, 1);
        sqlx::raw_sql(
            "INSERT INTO catalog_item (id, kind, tmdb_id, title, created_at, updated_at)
             VALUES (3, 'movie', 603, 'The Matrix', 't', 't');
             INSERT INTO acquisition (id, catalog_item_id, service_instance_id, category, state,
                 quality_profile_id, root_folder_path, created_at, updated_at, download_stage)
             VALUES (4, 3, 1, 'movies', 'downloading', 1, '/movies', 't', 't', 'importing');
             INSERT INTO request (id, member_id, catalog_item_id, category, state, created_at,
                 updated_at)
             VALUES (5, 1, 3, 'movies', 'in_progress', 't', 't');
             INSERT INTO request_item (id, request_id, member_id, catalog_item_id, decision,
                 acquisition_id, decided_at)
             VALUES (6, 5, 1, 3, 'approved', 4, 't');
             INSERT INTO request_event (id, request_id, at, to_state, trigger, actor)
             VALUES (7, 5, 't', 'in_progress', 'system', 'acquisitions.sync');
             INSERT INTO notification (id, member_id, kind, payload, dedup_key, created_at)
             VALUES (8, 1, 'request_approved', '{}', 'k', 't');",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().close().await;

        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        let acquisition: (String, Option<String>, bool, bool, Option<String>) = sqlx::query_as(
            "SELECT state, download_stage, starr_added, starr_monitored, stop_requested_at
             FROM acquisition WHERE id = 4",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(
            acquisition,
            (
                "downloading".into(),
                Some("importing".into()),
                false,
                false,
                None
            )
        );
        let item: (i64, String, Option<i64>) =
            sqlx::query_as("SELECT request_id, decision, acquisition_id FROM request_item")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(item, (5, "approved".into(), Some(4)));
        let (events,): (i64,) = sqlx::query_as("SELECT count(*) FROM request_event")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(events, 1);
        // The new endings are accepted.
        sqlx::query("UPDATE request_item SET decision = 'revoked', ended_at = 't' WHERE id = 6")
            .execute(db.pool())
            .await
            .unwrap();
        sqlx::query("UPDATE request SET state = 'revoked', hidden_at = 't' WHERE id = 5")
            .execute(db.pool())
            .await
            .unwrap();
        sqlx::query("UPDATE acquisition SET state = 'cancelled' WHERE id = 4")
            .execute(db.pool())
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO notification (member_id, kind, payload, dedup_key, created_at)
             VALUES (1, 'request_revoked', '{}', 'r', 't')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        // The references moved to the rebuilt tables: deleting the member
        // takes the request, its items and events and notifications along.
        sqlx::query("DELETE FROM member WHERE id = 1")
            .execute(db.pool())
            .await
            .unwrap();
        for table in ["request", "request_item", "request_event", "notification"] {
            let (left,): (i64,) =
                sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
                    .fetch_one(db.pool())
                    .await
                    .unwrap();
            assert_eq!(left, 0, "{table}");
        }
        let (fk,): (i64,) = sqlx::query_as("SELECT count(*) FROM pragma_foreign_key_check")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(fk, 0);
    }

    /// Catalog identity rebuilds `catalog_item` and every table referencing
    /// it: all rows survive with their ids, the natural keys are copied into
    /// `catalog_key` (a key two items claimed stays with the older one), the
    /// references point at the rebuilt tables, and the new kinds and the
    /// follow date cutoff are accepted.
    #[tokio::test]
    #[allow(clippy::too_many_lines)] // one migration story
    async fn catalog_identity_keeps_items_references_and_copies_keys() {
        const REBUILD: i64 = 20_261_114_100_000;
        let dir = TempDir::new();
        let before = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version < REBUILD)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &before)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO member (id, username, email, display_name, created_at)
             VALUES (1, 'mia', 'mia@example.com', 'Mia', 't');
             INSERT INTO service_instance (id, adapter_type, name, base_url, credential_sealed,
                 credential_recipient, credential_class, created_at, updated_at)
             VALUES (1, 'sonarr', 'Sonarr', 'http://s', x'00', 'age1x', 'service', 't', 't');
             INSERT INTO catalog_item (id, kind, tmdb_id, imdb_id, title, created_at, updated_at)
             VALUES (2, 'movie', 603, 'tt0133093', 'The Matrix', 't', 't');
             INSERT INTO catalog_item (id, kind, tmdb_id, tvdb_id, imdb_id, title, created_at,
                 updated_at)
             VALUES (3, 'series', 1399, 121361, 'tt0944947', 'Game of Thrones', 't', 't');
             INSERT INTO catalog_item (id, kind, parent_id, season_number, title, metadata,
                 metadata_source, metadata_fetched_at, metadata_expires_at, created_at, updated_at)
             VALUES (4, 'season', 3, 1, 'Season 1', '{\"episodeCount\": 10}', 'tmdb',
                 '2026-11-01T00:00:00.000Z', '2026-12-01T00:00:00.000Z', 't', 't');
             -- A movie edit sharing the series' IMDb id (allowed per kind before).
             INSERT INTO catalog_item (id, kind, tmdb_id, imdb_id, title, created_at, updated_at)
             VALUES (5, 'movie', 999, 'tt0944947', 'Game of Thrones (cut)', 't', 't');
             INSERT INTO external_ref (catalog_item_id, service_instance_id, remote_id,
                 confirmed_at)
             VALUES (3, 1, '17', 't');
             INSERT INTO acquisition (id, catalog_item_id, service_instance_id, category, state,
                 quality_profile_id, root_folder_path, created_at, updated_at, starr_added,
                 starr_monitored)
             VALUES (6, 4, 1, 'series', 'submitted', 1, '/tv', 't', 't', 1, 1);
             INSERT INTO request (id, member_id, catalog_item_id, category, state, follow,
                 created_at, updated_at)
             VALUES (7, 1, 3, 'series', 'submitted', 1, 't', 't');
             INSERT INTO request_item (id, request_id, member_id, catalog_item_id, season_number,
                 decision, acquisition_id, decided_at)
             VALUES (8, 7, 1, 4, 1, 'approved', 6, 't');
             INSERT INTO request_event (id, request_id, at, to_state, trigger, actor)
             VALUES (9, 7, 't', 'submitted', 'system', 'requests.submit');
             INSERT INTO follow (id, member_id, catalog_item_id, category, seasons_through,
                 created_at)
             VALUES (10, 1, 3, 'series', 1, 't');",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().close().await;

        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        let items: Vec<(i64, String, Option<i64>, Option<i64>)> = sqlx::query_as(
            "SELECT id, kind, parent_id, season_number FROM catalog_item ORDER BY id",
        )
        .fetch_all(db.pool())
        .await
        .unwrap();
        assert_eq!(
            items,
            vec![
                (2, "movie".into(), None, None),
                (3, "series".into(), None, None),
                (4, "season".into(), Some(3), Some(1)),
                (5, "movie".into(), None, None),
            ]
        );
        let keys: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT catalog_item_id, scheme, value FROM catalog_key
             ORDER BY catalog_item_id, scheme",
        )
        .fetch_all(db.pool())
        .await
        .unwrap();
        let key = |id: i64, scheme: &str, value: &str| (id, scheme.to_owned(), value.to_owned());
        assert_eq!(
            keys,
            vec![
                key(2, "imdb", "tt0133093"),
                key(2, "tmdb_movie", "603"),
                key(3, "imdb", "tt0944947"),
                key(3, "tmdb_tv", "1399"),
                key(3, "tvdb", "121361"),
                key(5, "tmdb_movie", "999"),
            ]
        );
        // Every other row is still there, linked as before.
        let (remote,): (String,) =
            sqlx::query_as("SELECT remote_id FROM external_ref WHERE catalog_item_id = 3")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(remote, "17");
        let linked: (i64, i64, String, i64, bool) = sqlx::query_as(
            "SELECT i.request_id, i.acquisition_id, a.state, a.catalog_item_id, a.starr_added
             FROM request_item i JOIN acquisition a ON a.id = i.acquisition_id WHERE i.id = 8",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(linked, (7, 6, "submitted".into(), 4, true));
        let follow: (i64, Option<i64>, Option<String>) =
            sqlx::query_as("SELECT catalog_item_id, seasons_through, known_through FROM follow")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(follow, (3, Some(1), None));
        let (events,): (i64,) = sqlx::query_as("SELECT count(*) FROM request_event")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(events, 1);

        // New kinds follow the generic parent rule.
        sqlx::raw_sql(
            "INSERT INTO catalog_item (id, kind, title, created_at, updated_at)
             VALUES (20, 'artist', 'Radiohead', 't', 't');
             INSERT INTO catalog_item (id, kind, parent_id, title, created_at, updated_at)
             VALUES (21, 'album', 20, 'OK Computer', 't', 't');
             INSERT INTO catalog_key (catalog_item_id, scheme, value)
             VALUES (20, 'mb_artist', 'a74b1b7f-71a5-4011-9441-d0b5e4122711');
             INSERT INTO follow (member_id, catalog_item_id, category, known_through, created_at)
             VALUES (1, 20, 'music', '2026-11-02', 't');",
        )
        .execute(db.pool())
        .await
        .unwrap();
        for bad in [
            "INSERT INTO catalog_item (kind, title, created_at, updated_at)
             VALUES ('album', 'No artist', 't', 't')",
            "INSERT INTO catalog_item (kind, parent_id, season_number, title, created_at, updated_at)
             VALUES ('album', 20, 1, 'Numbered', 't', 't')",
            "INSERT INTO catalog_item (kind, parent_id, title, created_at, updated_at)
             VALUES ('scene', 20, 'Child scene', 't', 't')",
            "INSERT INTO catalog_item (kind, title, created_at, updated_at)
             VALUES ('track', 'Airbag', 't', 't')",
            "INSERT INTO catalog_key (catalog_item_id, scheme, value)
             VALUES (21, 'mb_release_group', 'NOT-A-UUID')",
            "INSERT INTO catalog_key (catalog_item_id, scheme, value)
             VALUES (21, 'tmdb_movie', '0603')",
            "INSERT INTO catalog_key (catalog_item_id, scheme, value)
             VALUES (21, 'imdb', 'tt12x')",
            // A key names one item only.
            "INSERT INTO catalog_key (catalog_item_id, scheme, value)
             VALUES (21, 'mb_artist', 'a74b1b7f-71a5-4011-9441-d0b5e4122711')",
            "INSERT INTO follow (member_id, catalog_item_id, category, created_at)
             VALUES (1, 21, 'music', 't')",
        ] {
            assert!(
                sqlx::query(sqlx::AssertSqlSafe(bad.to_owned()))
                    .execute(db.pool())
                    .await
                    .is_err(),
                "{bad}"
            );
        }
        // A scheme this release does not know yet needs no rebuild.
        sqlx::query(
            "INSERT INTO catalog_key (catalog_item_id, scheme, value) VALUES (21, 'isrc', 'X1')",
        )
        .execute(db.pool())
        .await
        .unwrap();

        // The references moved to the rebuilt tables: deleting the member
        // takes requests, items, events and follows along; deleting an
        // item takes its keys and external references.
        sqlx::query("DELETE FROM member WHERE id = 1")
            .execute(db.pool())
            .await
            .unwrap();
        for table in ["request", "request_item", "request_event", "follow"] {
            let (left,): (i64,) =
                sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
                    .fetch_one(db.pool())
                    .await
                    .unwrap();
            assert_eq!(left, 0, "{table}");
        }
        sqlx::query("DELETE FROM acquisition")
            .execute(db.pool())
            .await
            .unwrap();
        sqlx::query("DELETE FROM catalog_item WHERE id = 3")
            .execute(db.pool())
            .await
            .unwrap();
        let (left,): (i64,) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM catalog_key WHERE catalog_item_id IN (3, 4))
                  + (SELECT count(*) FROM external_ref)
                  + (SELECT count(*) FROM catalog_item WHERE id = 4)",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(left, 0);
        let (fk,): (i64,) = sqlx::query_as("SELECT count(*) FROM pragma_foreign_key_check")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(fk, 0);
    }

    /// Every row of `table`, each value `quote()`d, in rowid order.
    async fn dump(db: &Database, table: &str) -> Vec<String> {
        let columns: Vec<(String,)> = sqlx::query_as("SELECT name FROM pragma_table_info(?)")
            .bind(table)
            .fetch_all(db.pool())
            .await
            .unwrap();
        let row = columns
            .iter()
            .map(|(c,)| format!("quote(\"{c}\")"))
            .collect::<Vec<_>>()
            .join(" || ',' || ");
        let rows: Vec<(String,)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {row} FROM \"{table}\" ORDER BY rowid"
        )))
        .fetch_all(db.pool())
        .await
        .unwrap();
        rows.into_iter().map(|(r,)| r).collect()
    }

    #[allow(clippy::too_many_lines)] // one migration story
    #[tokio::test]
    async fn podcast_catalog_keeps_every_row_and_index() {
        const REBUILD: i64 = 20_261_208_163_949;
        const TABLES: [&str; 8] = [
            "catalog_item",
            "catalog_key",
            "external_ref",
            "acquisition",
            "follow",
            "request",
            "request_item",
            "request_event",
        ];
        let dir = TempDir::new();
        let before = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version < REBUILD)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &before)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO member (id, username, email, display_name, created_at)
             VALUES (1, 'mia', 'mia@example.com', 'Mia', 't');
             INSERT INTO service_instance (id, adapter_type, name, base_url, credential_sealed,
                 credential_recipient, credential_class, created_at, updated_at)
             VALUES (3, 'sonarr', 'Sonarr', 'http://s', x'00', 'age1x', 'service', 't', 't');
             INSERT INTO catalog_item (id, kind, tmdb_id, tvdb_id, imdb_id, title, year,
                 poster_path, metadata, metadata_source, metadata_instance_id,
                 metadata_fetched_at, metadata_expires_at, created_at, updated_at)
             VALUES (10, 'series', 1399, 121361, 'tt0944947', 'Series', 2011, '/p.jpg',
                 '{\"a\":1}', 'tmdb', 3, '2026-01-01T00:00:00Z', '2026-02-01T00:00:00Z', 'c', 'u');
             INSERT INTO catalog_item (id, kind, parent_id, season_number, title, created_at,
                 updated_at)
             VALUES (11, 'season', 10, 1, 'Season 1', 'c', 'u');
             INSERT INTO catalog_item (id, kind, title, created_at, updated_at)
             VALUES (12, 'artist', 'Artist', 'c', 'u');
             INSERT INTO catalog_item (id, kind, parent_id, title, created_at, updated_at)
             VALUES (13, 'album', 12, 'Album', 'c', 'u');
             INSERT INTO catalog_key (catalog_item_id, scheme, value)
             VALUES (10, 'tmdb_tv', '1399'), (10, 'tvdb', '121361'), (10, 'imdb', 'tt0944947'),
                 (12, 'mb_artist', 'a74b1b7f-71a5-4011-9441-d0b5e4122711');
             INSERT INTO external_ref (catalog_item_id, service_instance_id, remote_id,
                 confirmed_at)
             VALUES (10, 3, '42', 'c');
             INSERT INTO acquisition (id, catalog_item_id, service_instance_id, category, state,
                 quality_profile_id, root_folder_path, progress, remote_id, submitted_at,
                 created_at, updated_at, download_stage, download_stage_since, starr_added,
                 starr_monitored, metadata_profile_id, file_missing_since)
             VALUES (20, 10, 3, 'series', 'downloading', 4, '/tv', 0.5, '42', 's', 'c', 'u',
                 'importing', 'd', 1, 1, 9, 'f');
             INSERT INTO follow (id, member_id, catalog_item_id, category, seasons_through,
                 known_through, created_at, checked_at, capped_scenes)
             VALUES (30, 1, 10, 'series', 1, '2026-01-01', 'c', 'k', 3);
             INSERT INTO request (id, member_id, catalog_item_id, category, state, follow,
                 created_at, updated_at, hidden_at, follow_id)
             VALUES (40, 1, 10, 'series', 'in_progress', 1, 'c', 'u', 'h', 30);
             INSERT INTO request_item (id, request_id, member_id, catalog_item_id,
                 season_number, decision, acquisition_id, decided_at)
             VALUES (50, 40, 1, 11, 1, 'approved', 20, 'd');
             INSERT INTO request_event (id, request_id, at, from_state, to_state, trigger,
                 actor, detail)
             VALUES (60, 40, 'a', 'approved', 'in_progress', 'system', NULL, 'x');",
        )
        .execute(db.pool())
        .await
        .unwrap();
        let mut rows = Vec::new();
        for table in TABLES {
            rows.push(dump(&db, table).await);
        }
        let indexes = "SELECT name, tbl_name, sql FROM sqlite_master
                       WHERE type = 'index' AND sql IS NOT NULL ORDER BY name";
        let indexes_before: Vec<(String, String, String)> =
            sqlx::query_as(indexes).fetch_all(db.pool()).await.unwrap();
        db.pool().close().await;

        // Up to the rebuild only: later migrations add columns of their own.
        let through = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version <= REBUILD)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &through)
            .await
            .unwrap();
        db.copy_column_keys().await.unwrap();
        for (table, before) in TABLES.into_iter().zip(rows) {
            assert!(!before.is_empty(), "{table}");
            assert_eq!(dump(&db, table).await, before, "{table}");
        }
        let indexes_after: Vec<(String, String, String)> =
            sqlx::query_as(indexes).fetch_all(db.pool()).await.unwrap();
        assert_eq!(indexes_after, indexes_before);
        let (fk,): (i64,) = sqlx::query_as("SELECT count(*) FROM pragma_foreign_key_check")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(fk, 0);
        let (leftover,): (i64,) =
            sqlx::query_as("SELECT count(*) FROM sqlite_master WHERE name GLOB '*_new'")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(leftover, 0);

        // Podcasts and their keys are allowed; malformed keys still refused.
        let feed = "ab".repeat(32);
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "INSERT INTO catalog_item (id, kind, title, created_at, updated_at)
             VALUES (14, 'podcast', 'Podcast', 'c', 'u');
             INSERT INTO catalog_key (catalog_item_id, scheme, value)
             VALUES (14, 'itunes_podcast', '1451109634'), (14, 'podcast_feed', '{feed}');
             INSERT INTO follow (member_id, catalog_item_id, category, known_through, created_at)
             VALUES (1, 14, 'podcasts', '2026-01-01', 'c');
             INSERT INTO request (member_id, catalog_item_id, category, state, created_at,
                 updated_at)
             VALUES (1, 14, 'podcasts', 'pending_approval', 'c', 'u');
             INSERT INTO acquisition (catalog_item_id, category, state, quality_profile_id,
                 root_folder_path, created_at, updated_at)
             VALUES (14, 'audiobooks', 'pending', 1, '/b', 'c', 'u');"
        )))
        .execute(db.pool())
        .await
        .unwrap();
        for bad in [
            "INSERT INTO catalog_item (kind, title, created_at, updated_at)
             VALUES ('episode', 'E', 'c', 'u')"
                .to_owned(),
            "INSERT INTO catalog_key VALUES (13, 'itunes_podcast', '0145')".to_owned(),
            "INSERT INTO catalog_key VALUES (13, 'itunes_podcast', '14a')".to_owned(),
            format!(
                "INSERT INTO catalog_key VALUES (13, 'podcast_feed', '{}')",
                "AB".repeat(32)
            ),
            format!(
                "INSERT INTO catalog_key VALUES (13, 'podcast_feed', '{}')",
                "ab".repeat(31)
            ),
            "INSERT INTO request (member_id, catalog_item_id, category, state, created_at,
                 updated_at)
             VALUES (1, 14, 'comics', 'pending_approval', 'c', 'u')"
                .to_owned(),
        ] {
            assert!(
                sqlx::query(sqlx::AssertSqlSafe(bad.clone()))
                    .execute(db.pool())
                    .await
                    .is_err(),
                "{bad}"
            );
        }
        // Deleting the artist cascades into its album and keys as before.
        sqlx::raw_sql("DELETE FROM catalog_item WHERE id = 12")
            .execute(db.pool())
            .await
            .unwrap();
        let (left,): (i64,) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM catalog_item WHERE id IN (12, 13))
                  + (SELECT count(*) FROM catalog_key WHERE catalog_item_id = 12)",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(left, 0);
    }

    #[allow(clippy::too_many_lines)] // one migration story
    #[tokio::test]
    async fn label_catalog_keeps_every_row_and_index() {
        const REBUILD: i64 = 20_261_212_090_209;
        const TABLES: [&str; 8] = [
            "catalog_item",
            "catalog_key",
            "external_ref",
            "acquisition",
            "follow",
            "request",
            "request_item",
            "request_event",
        ];
        let dir = TempDir::new();
        let before = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version < REBUILD)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &before)
            .await
            .unwrap();
        // Every column the rebuilt tables have, the late ones included
        // (`metadata_wait_since`, `attached`, the quota marker).
        sqlx::raw_sql(
            "INSERT INTO member (id, username, email, display_name, created_at)
             VALUES (1, 'mia', 'mia@example.com', 'Mia', 't');
             INSERT INTO service_instance (id, adapter_type, name, base_url, credential_sealed,
                 credential_recipient, credential_class, created_at, updated_at)
             VALUES (3, 'lidarr', 'Lidarr', 'http://l', x'00', 'age1x', 'service', 't', 't');
             INSERT INTO catalog_item (id, kind, title, metadata, metadata_source,
                 metadata_instance_id, metadata_fetched_at, metadata_expires_at, created_at,
                 updated_at)
             VALUES (12, 'artist', 'Artist', '{\"a\":1}', 'musicbrainz', 3, 'f', 'e', 'c', 'u');
             INSERT INTO catalog_item (id, kind, parent_id, title, created_at, updated_at)
             VALUES (13, 'album', 12, 'Album', 'c', 'u');
             INSERT INTO catalog_item (id, kind, title, created_at, updated_at)
             VALUES (14, 'podcast', 'Podcast', 'c', 'u');
             INSERT INTO catalog_key (catalog_item_id, scheme, value)
             VALUES (12, 'mb_artist', 'a74b1b7f-71a5-4011-9441-d0b5e4122711'),
                 (13, 'mb_rg', 'b1392450-e666-3926-a536-22c65f834433'),
                 (14, 'itunes_podcast', '1451109634');
             INSERT INTO external_ref (catalog_item_id, service_instance_id, remote_id,
                 confirmed_at)
             VALUES (12, 3, '7', 'c');
             INSERT INTO acquisition (id, catalog_item_id, service_instance_id, category, state,
                 quality_profile_id, root_folder_path, remote_id, submitted_at, created_at,
                 updated_at, starr_added, starr_monitored, metadata_profile_id,
                 metadata_wait_since)
             VALUES (20, 12, 3, 'music', 'submitted', 2, '/music', '7', 's', 'c', 'u', 1, 1, 1,
                 'w');
             INSERT INTO follow (id, member_id, catalog_item_id, category, known_through,
                 created_at, checked_at)
             VALUES (30, 1, 12, 'music', '2026-01-01', 'c', 'k');
             INSERT INTO request (id, member_id, catalog_item_id, category, state, follow,
                 created_at, updated_at, follow_id)
             VALUES (40, 1, 12, 'music', 'in_progress', 1, 'c', 'u', 30);
             INSERT INTO request_item (id, request_id, member_id, catalog_item_id, decision,
                 acquisition_id, decided_at, attached, quota_used, quota_limit, quota_days)
             VALUES (50, 40, 1, 13, 'approved', 20, 'd', 1, 5, 5, 7);
             INSERT INTO request_event (id, request_id, at, from_state, to_state, trigger,
                 actor, detail)
             VALUES (60, 40, 'a', 'approved', 'in_progress', 'system', NULL, 'x');",
        )
        .execute(db.pool())
        .await
        .unwrap();
        let mut rows = Vec::new();
        for table in TABLES {
            rows.push(dump(&db, table).await);
        }
        let indexes = "SELECT name, tbl_name, sql FROM sqlite_master
                       WHERE type IN ('index', 'trigger') AND sql IS NOT NULL ORDER BY name";
        let indexes_before: Vec<(String, String, String)> =
            sqlx::query_as(indexes).fetch_all(db.pool()).await.unwrap();
        db.pool().close().await;

        let through = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version <= REBUILD)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &through)
            .await
            .unwrap();
        for (table, before) in TABLES.into_iter().zip(rows) {
            assert!(!before.is_empty(), "{table}");
            assert_eq!(dump(&db, table).await, before, "{table}");
        }
        let indexes_after: Vec<(String, String, String)> =
            sqlx::query_as(indexes).fetch_all(db.pool()).await.unwrap();
        assert_eq!(indexes_after, indexes_before);
        let (fk,): (i64,) = sqlx::query_as("SELECT count(*) FROM pragma_foreign_key_check")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(fk, 0);
        let (leftover,): (i64,) =
            sqlx::query_as("SELECT count(*) FROM sqlite_master WHERE name GLOB '*_new'")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(leftover, 0);

        // Labels and their MBIDs are allowed; malformed ones still refused,
        // and the quota marker keeps its CHECKs.
        sqlx::raw_sql(
            "INSERT INTO catalog_item (id, kind, title, created_at, updated_at)
             VALUES (15, 'label', 'Label', 'c', 'u');
             INSERT INTO catalog_key (catalog_item_id, scheme, value)
             VALUES (15, 'mb_label', 'dc940013-b8a8-4362-a465-291026c04b42');",
        )
        .execute(db.pool())
        .await
        .unwrap();
        for bad in [
            "INSERT INTO catalog_key VALUES (14, 'mb_label', 'DC940013-B8A8-4362-A465-291026C04B42')",
            "INSERT INTO catalog_key VALUES (14, 'mb_label', 'dc940013b8a84362a465291026c04b42')",
            "INSERT INTO catalog_item (kind, title, created_at, updated_at)
             VALUES ('publisher', 'P', 'c', 'u')",
            "UPDATE request_item SET quota_limit = NULL WHERE id = 50",
            "UPDATE request_item SET quota_days = 400 WHERE id = 50",
        ] {
            assert!(sqlx::query(bad).execute(db.pool()).await.is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn podcast_categories_keep_categories_roles_and_entitlements() {
        const REBUILD: i64 = 20_261_207_075_300;
        let dir = TempDir::new();
        let before = Migrator::with_migrations(
            EMBEDDED
                .iter()
                .filter(|m| m.version < REBUILD)
                .cloned()
                .collect(),
        );
        let db = Database::open_with(&dir.db(), &dir.backups(), &before)
            .await
            .unwrap();
        sqlx::raw_sql(
            "UPDATE category SET enabled = 1, statement_at = 's', statement_by = 'root'
                 WHERE name = 'adult';
             INSERT INTO member (id, username, email, display_name, created_at)
             VALUES (1, 'mia', 'mia@example.com', 'Mia', 't');
             INSERT INTO entitlement (id, member_id, category, enabled, request_mode, updated_at)
             VALUES (2, 1, 'music', 1, 'auto', 'e');
             INSERT INTO service_instance (id, adapter_type, name, base_url, credential_sealed,
                 credential_recipient, credential_class, created_at, updated_at)
             VALUES (3, 'lidarr', 'Lidarr', 'http://l', x'00', 'age1x', 'service', 't', 't');
             INSERT INTO service_role (id, category, kind, service_instance_id, settings,
                 created_at, updated_at, metadata_profile_id)
             VALUES (4, 'music', 'source', 3, '{}', 't', 't', 7);
             INSERT INTO kept_source_settings (category, service_instance_id, settings,
                 metadata_profile_id)
             VALUES ('music', 3, '{}', 7);",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().close().await;

        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        let categories: Vec<(String, bool, Option<String>)> =
            sqlx::query_as("SELECT name, enabled, statement_by FROM category ORDER BY rowid")
                .fetch_all(db.pool())
                .await
                .unwrap();
        let row =
            |name: &str, on: bool, by: Option<&str>| (name.to_owned(), on, by.map(Into::into));
        assert_eq!(
            categories,
            vec![
                row("movies", false, None),
                row("series", false, None),
                row("music", false, None),
                row("adult", true, Some("root")),
                row("podcasts", false, None),
                row("audiobooks", false, None),
            ]
        );
        // Every row is still there, as it was.
        let kept: (i64, String, bool, String, i64, String, Option<i64>, i64) = sqlx::query_as(
            "SELECT e.id, e.category, e.enabled, e.updated_at, r.id, r.category,
                 r.metadata_profile_id, (SELECT count(*) FROM kept_source_settings)
             FROM entitlement e, service_role r WHERE e.member_id = 1",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        let (music, e) = ("music".to_owned(), "e".to_owned());
        assert_eq!(kept, (2, music.clone(), true, e, 4, music, Some(7), 1));

        // The new names are allowed, unknown ones still refused, and the
        // references point at the rebuilt category table.
        sqlx::raw_sql(
            "INSERT INTO service_role (category, kind, service_instance_id, created_at, updated_at)
             VALUES ('podcasts', 'consume', 3, 't', 't');
             INSERT INTO entitlement (member_id, category, enabled, updated_at)
             VALUES (1, 'audiobooks', 1, 't');",
        )
        .execute(db.pool())
        .await
        .unwrap();
        for bad in [
            "INSERT INTO category (name, updated_at) VALUES ('comics', 't')",
            "INSERT INTO entitlement (member_id, category, updated_at) VALUES (1, 'comics', 't')",
            "INSERT INTO service_role (category, kind, service_instance_id, created_at, updated_at)
             VALUES ('comics', 'consume', 3, 't', 't')",
            // One source per category, as before.
            "INSERT INTO service_role (category, kind, service_instance_id, created_at, updated_at)
             VALUES ('music', 'source', 3, 't', 't')",
        ] {
            assert!(
                sqlx::query(sqlx::AssertSqlSafe(bad.to_owned()))
                    .execute(db.pool())
                    .await
                    .is_err(),
                "{bad}"
            );
        }
        // Deleting the member and the instance cascades as before.
        sqlx::raw_sql("DELETE FROM member; DELETE FROM service_instance;")
            .execute(db.pool())
            .await
            .unwrap();
        let (left,): (i64,) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM entitlement) + (SELECT count(*) FROM service_role)
                  + (SELECT count(*) FROM kept_source_settings)
                  + (SELECT count(*) FROM pragma_foreign_key_check)",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(left, 0);
    }

    #[tokio::test]
    async fn migrations_apply_and_ping_works() {
        let db = Database::open_in_memory().await.unwrap();
        db.ping().await.unwrap();
        let created: (String,) =
            sqlx::query_as("SELECT value FROM app_meta WHERE key = 'created_at'")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert!(
            created.0.starts_with("20"),
            "unexpected created_at: {}",
            created.0
        );
    }

    /// Reading first and writing later in one transaction must not fail
    /// with `SQLITE_BUSY_SNAPSHOT` (WAL) when another connection writes in
    /// between: the write transaction holds the write lock from the start,
    /// so the other writer cannot commit until it is done.
    #[tokio::test]
    async fn write_transaction_survives_concurrent_writer() {
        let dir = TempDir::new();
        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();

        let mut tx = db.begin_write().await.unwrap();
        let _: Option<(String,)> =
            sqlx::query_as("SELECT value FROM app_meta WHERE key = 'created_at'")
                .fetch_optional(&mut *tx)
                .await
                .unwrap();

        // Another writer that does not wait: it must find the write lock
        // taken. With a deferred transaction it would commit here, and the
        // write below would then fail with SQLITE_BUSY_SNAPSHOT.
        let mut other = db.pool().acquire().await.unwrap();
        sqlx::query("PRAGMA busy_timeout = 0")
            .execute(&mut *other)
            .await
            .unwrap();
        let err = sqlx::query("INSERT INTO app_meta (key, value) VALUES ('race_other', 'x')")
            .execute(&mut *other)
            .await
            .unwrap_err();
        let code = err
            .as_database_error()
            .and_then(sqlx::error::DatabaseError::code);
        assert_eq!(code.as_deref(), Some("5"), "expected SQLITE_BUSY: {err}");
        // Back to the pool's setting before the connection is returned.
        sqlx::query("PRAGMA busy_timeout = 5000")
            .execute(&mut *other)
            .await
            .unwrap();
        drop(other);

        sqlx::query("INSERT INTO app_meta (key, value) VALUES ('race_tx', 'y')")
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    async fn fresh_database_is_not_backed_up() {
        let dir = TempDir::new();
        open_and_close(&dir, &migrator()).await;
        assert!(dir.backup_names().is_empty(), "{:?}", dir.backup_names());
    }

    #[tokio::test]
    async fn reopening_without_pending_migrations_does_not_back_up() {
        let dir = TempDir::new();
        open_and_close(&dir, &migrator()).await;
        open_and_close(&dir, &migrator()).await;
        assert!(dir.backup_names().is_empty(), "{:?}", dir.backup_names());
    }

    #[tokio::test]
    async fn pending_migrations_on_existing_database_are_backed_up_first() {
        let dir = TempDir::new();
        open_and_close(&dir, &migrator()).await;
        open_and_close(&dir, &newer_migrator()).await;

        let names = dir.backup_names();
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(
            names[0].starts_with("starr-")
                && names[0].ends_with(&format!("-pre-{NEXT_VERSION}.db")),
            "{names:?}"
        );

        // The backup holds the pre-migration schema.
        let backup = Database::open_with(
            &dir.backups().join(&names[0]),
            &dir.0.join("unused"),
            &migrator(),
        )
        .await
        .unwrap();
        let next: Option<(String,)> = sqlx::query_as(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'next_thing'",
        )
        .fetch_optional(backup.pool())
        .await
        .unwrap();
        assert!(next.is_none(), "backup must predate the new migration");
    }

    /// The embedded migrations plus one that writes and then fails.
    fn failing_migrator() -> Migrator {
        let mut migrations: Vec<Migration> = EMBEDDED.iter().cloned().collect();
        migrations.push(Migration::new(
            NEXT_VERSION,
            "next".into(),
            MigrationType::Simple,
            "CREATE TABLE next_thing (id INTEGER PRIMARY KEY) STRICT;
             INSERT INTO missing_table VALUES (1);"
                .into_sql_str(),
            false,
        ));
        let mut migrator = Migrator::with_migrations(migrations);
        migrator.set_ignore_missing(true);
        migrator
    }

    /// An update whose migration fails, as one start of a restart loop.
    async fn failed_update(dir: &TempDir) {
        let result = Database::open_with(&dir.db(), &dir.backups(), &failing_migrator()).await;
        assert!(matches!(result, Err(DbError::Migrate(_))));
    }

    /// Run the current version for a while: it leaves `note` in the database.
    async fn use_starr(dir: &TempDir, note: &str) {
        let db = Database::open_with(&dir.db(), &dir.backups(), &migrator())
            .await
            .unwrap();
        sqlx::query("INSERT OR REPLACE INTO app_meta (key, value) VALUES ('note', ?)")
            .bind(note)
            .execute(db.pool())
            .await
            .unwrap();
        db.pool().close().await;
    }

    /// The note in the backup `name`, read without changing the file.
    async fn note_in(dir: &TempDir, name: &str) -> String {
        let options = SqliteConnectOptions::new()
            .filename(dir.backups().join(name))
            .read_only(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        let (note,): (String,) = sqlx::query_as("SELECT value FROM app_meta WHERE key = 'note'")
            .fetch_one(&pool)
            .await
            .unwrap();
        pool.close().await;
        note
    }

    /// Put files with these names into the backup directory.
    fn write_backups(dir: &TempDir, names: &[&str]) {
        std::fs::create_dir_all(dir.backups()).unwrap();
        for name in names {
            std::fs::write(dir.backups().join(name), b"old").unwrap();
        }
    }

    const OTHER_MIGRATIONS: [&str; 4] = [
        "starr-20200101T000000Z-pre-1.db",
        "starr-20200102T000000Z-pre-2.db",
        "starr-20200103T000000Z-pre-3.db",
        "starr-20200104T000000Z-pre-4.db",
    ];

    /// Update, go back by restoring the backup, keep using the old version,
    /// update again: the second update saves what happened in between.
    #[tokio::test]
    async fn updating_again_after_going_back_saves_the_present_state() {
        let dir = TempDir::new();
        use_starr(&dir, "first").await;
        open_and_close(&dir, &newer_migrator()).await;
        let first = dir.backup_names();
        assert_eq!(first.len(), 1, "{first:?}");

        std::fs::remove_file(dir.db()).unwrap();
        std::fs::copy(dir.backups().join(&first[0]), dir.db()).unwrap();
        use_starr(&dir, "weeks later").await;
        open_and_close(&dir, &newer_migrator()).await;

        let names = dir.backup_names();
        assert_eq!(names.len(), 2, "{names:?}");
        assert_eq!(names[0], first[0]);
        assert_eq!(note_in(&dir, &names[0]).await, "first");
        assert_eq!(note_in(&dir, &names[1]).await, "weeks later");
    }

    /// Docker restarts a container whose migration fails again and again:
    /// one backup, also of a database larger than SQLite's page cache with
    /// free pages and content that is only in the WAL.
    #[tokio::test]
    async fn a_restart_loop_backs_up_an_unchanged_database_once() {
        let dir = TempDir::new();
        write_backups(&dir, &OTHER_MIGRATIONS);
        let db = Database::open_with(&dir.db(), &dir.backups(), &migrator())
            .await
            .unwrap();
        sqlx::raw_sql(
            "CREATE TABLE filler (id INTEGER PRIMARY KEY, data BLOB, word TEXT);
             CREATE INDEX filler_word ON filler (word);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 6000)
             INSERT INTO filler SELECT i, randomblob(1 + abs(random()) % 2000), hex(randomblob(20)) FROM n;
             DELETE FROM filler WHERE id % 3 = 0;",
        )
        .execute(db.pool())
        .await
        .unwrap();

        // Small enough to stay in the WAL, as `db` stays open: closing the last
        // connection would move it to the database file.
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(db.pool())
            .await
            .unwrap();
        sqlx::query("INSERT INTO app_meta (key, value) VALUES ('note', 'only in the WAL')")
            .execute(db.pool())
            .await
            .unwrap();
        for _ in 0..10 {
            failed_update(&dir).await;
        }

        let names = dir.backup_names();
        assert_eq!(names.len(), 5, "{names:?}");
        assert_eq!(names[..4], OTHER_MIGRATIONS);
        assert_eq!(note_in(&dir, &names[4]).await, "only in the WAL");
        db.pool().close().await;
    }

    /// The first of two pending migrations is applied, the second fails: one
    /// backup from before each, however often Starr restarts.
    #[tokio::test]
    async fn a_restart_loop_after_a_partial_update_backs_up_once_per_migration() {
        let dir = TempDir::new();
        use_starr(&dir, "present").await;
        let mut migrations: Vec<Migration> = newer_migrator().iter().cloned().collect();
        migrations.push(Migration::new(
            NEXT_VERSION + 1,
            "fails".into(),
            MigrationType::Simple,
            "INSERT INTO missing_table VALUES (1)".into_sql_str(),
            false,
        ));
        let migrator = Migrator::with_migrations(migrations);

        for _ in 0..4 {
            let result = Database::open_with(&dir.db(), &dir.backups(), &migrator).await;
            assert!(matches!(result, Err(DbError::Migrate(_))));
        }

        let names = dir.backup_names();
        assert_eq!(names.len(), 2, "{names:?}");
        for version in [NEXT_VERSION, NEXT_VERSION + 1] {
            let suffix = format!("-pre-{version}.db");
            assert!(names.iter().any(|n| n.ends_with(&suffix)), "{names:?}");
        }
    }

    /// The state differs at every attempt: each one is saved, and only
    /// backups of this migration make room for it.
    #[tokio::test]
    async fn repeated_backups_of_one_migration_leave_the_others_alone() {
        let dir = TempDir::new();
        write_backups(&dir, &OTHER_MIGRATIONS);
        for attempt in ["one", "two", "three"] {
            use_starr(&dir, attempt).await;
            failed_update(&dir).await;

            let names = dir.backup_names();
            assert_eq!(names.len(), 5, "{names:?}");
            assert_eq!(names[..4], OTHER_MIGRATIONS);
            assert_eq!(note_in(&dir, &names[4]).await, attempt);
        }
    }

    /// Many backups of one migration, then the backup of the next one: a
    /// repeated one goes, not the only one of an older migration.
    #[test]
    fn pruning_takes_repeated_backups_first() {
        let dir = TempDir::new();
        write_backups(
            &dir,
            &[
                "starr-20200101T000000Z-pre-1.db",
                "starr-20200102T000000Z-pre-2.db",
                "starr-20200103T000000Z-pre-2.db",
                "starr-20200104T000000Z-pre-2.db",
                "starr-20200105T000000Z-pre-2.db",
                "starr-20200106T000000Z-pre-3.db",
            ],
        );
        let newest = dir.backups().join("starr-20200106T000000Z-pre-3.db");
        prune_backups(&dir.backups(), 5, &newest).unwrap();
        let names = dir.backup_names();
        assert_eq!(names.len(), 5, "{names:?}");
        assert!(!names.contains(&"starr-20200102T000000Z-pre-2.db".to_owned()));
    }

    /// The clock was years ahead when the kept backups were made: the new
    /// backup sorts before them, survives, and is recognised at a restart.
    #[tokio::test]
    async fn a_backup_older_by_name_than_the_others_is_kept() {
        let dir = TempDir::new();
        use_starr(&dir, "present").await;
        let ahead: Vec<String> = (0..5)
            .map(|i| format!("starr-2999010{}T000000Z-pre-{NEXT_VERSION}.db", i + 1))
            .collect();
        write_backups(&dir, &ahead.iter().map(String::as_str).collect::<Vec<_>>());

        failed_update(&dir).await;
        let names = dir.backup_names();
        assert_eq!(names.len(), 5, "{names:?}");
        assert_eq!(note_in(&dir, &names[0]).await, "present");

        failed_update(&dir).await;
        assert_eq!(dir.backup_names(), names);
    }

    /// Starr was killed while it wrote a backup: the next start neither
    /// trips over the partial file nor takes it for a backup.
    #[tokio::test]
    async fn an_interrupted_backup_is_replaced() {
        let dir = TempDir::new();
        use_starr(&dir, "present").await;
        write_backups(&dir, &[UNFINISHED_BACKUP, "starr-backup.tmp-journal"]);

        open_and_close(&dir, &newer_migrator()).await;

        let names = dir.backup_names();
        assert_eq!(names.len(), 1, "{names:?}");
        assert_eq!(note_in(&dir, &names[0]).await, "present");
    }

    /// No backup, no migration, and the older backups stay.
    #[tokio::test]
    async fn a_failed_backup_stops_the_migration_and_deletes_nothing() {
        let dir = TempDir::new();
        let same_migration = format!("starr-20200106T000000Z-pre-{NEXT_VERSION}.db");
        // One more than is kept: pruning would delete one.
        let mut kept = OTHER_MIGRATIONS.to_vec();
        kept.extend(["starr-20200105T000000Z-pre-5.db", &same_migration]);
        write_backups(&dir, &kept);
        let db = Database::open_with(&dir.db(), &dir.backups(), &migrator())
            .await
            .unwrap();
        // A damaged page that only the backup reads makes it fail half-way.
        sqlx::raw_sql(
            "CREATE TABLE damaged (data BLOB); INSERT INTO damaged VALUES (randomblob(9));",
        )
        .execute(db.pool())
        .await
        .unwrap();
        let (offset,): (i64,) = sqlx::query_as(
            "SELECT (rootpage - 1) * (SELECT page_size FROM pragma_page_size)
             FROM sqlite_master WHERE name = 'damaged'",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        db.pool().close().await;
        let mut file = File::options().write(true).open(dir.db()).unwrap();
        file.seek(SeekFrom::Start(offset.try_into().unwrap()))
            .unwrap();
        file.write_all(&[0xFF; 512]).unwrap();
        drop(file);

        let result = Database::open_with(&dir.db(), &dir.backups(), &newer_migrator()).await;

        assert!(matches!(result, Err(DbError::Sqlx(_))));
        assert_eq!(dir.backup_names(), kept);
        let db = Database::open_with(&dir.db(), &dir.backups(), &migrator())
            .await
            .unwrap();
        assert!(
            !applied_versions(db.pool())
                .await
                .unwrap()
                .contains(&NEXT_VERSION)
        );
    }

    #[tokio::test]
    async fn only_the_newest_five_backups_are_kept() {
        let dir = TempDir::new();
        open_and_close(&dir, &migrator()).await;
        std::fs::create_dir_all(dir.backups()).unwrap();
        for i in 0..6 {
            let name = format!("starr-20200101T00000{i}Z-pre-1.db");
            std::fs::write(dir.backups().join(name), b"old").unwrap();
        }
        std::fs::write(dir.backups().join("unrelated.txt"), b"keep me").unwrap();

        open_and_close(&dir, &newer_migrator()).await;

        let names = dir.backup_names();
        let backups: Vec<&String> = names.iter().filter(|n| n.starts_with("starr-")).collect();
        assert_eq!(backups.len(), 5, "{names:?}");
        assert!(!names.contains(&"starr-20200101T000000Z-pre-1.db".to_owned()));
        assert!(!names.contains(&"starr-20200101T000001Z-pre-1.db".to_owned()));
        assert!(
            backups
                .iter()
                .any(|n| n.ends_with(&format!("-pre-{NEXT_VERSION}.db")))
        );
        assert!(names.contains(&"unrelated.txt".to_owned()));
    }

    /// Web and worker containers starting at the same time (split mode).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_opens_of_a_new_database_both_succeed() {
        let dir = TempDir::new();
        let (path, backups) = (dir.db(), dir.backups());
        let (a, b) = tokio::join!(
            Database::open(&path, &backups),
            Database::open(&path, &backups),
        );
        let (a, b) = (a.unwrap(), b.unwrap());
        a.ping().await.unwrap();
        b.ping().await.unwrap();
        let (applied,): (i64,) = sqlx::query_as("SELECT count(*) FROM _sqlx_migrations")
            .fetch_one(b.pool())
            .await
            .unwrap();
        assert_eq!(applied, i64::try_from(EMBEDDED.iter().count()).unwrap());
        assert!(dir.backup_names().is_empty(), "{:?}", dir.backup_names());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_upgrades_migrate_and_back_up_once() {
        let dir = TempDir::new();
        open_and_close(&dir, &migrator()).await;
        let newer = newer_migrator();
        let (path, backups) = (dir.db(), dir.backups());
        let (a, b) = tokio::join!(
            Database::open_with(&path, &backups, &newer),
            Database::open_with(&path, &backups, &newer),
        );
        a.unwrap();
        b.unwrap();
        let names = dir.backup_names();
        assert_eq!(names.len(), 1, "{names:?}");
    }

    #[tokio::test]
    async fn unknown_applied_migration_from_newer_release_is_tolerated() {
        let dir = TempDir::new();
        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
             VALUES (?, 'from the future', TRUE, X'00', 0)",
        )
        .bind(NEXT_VERSION)
        .execute(db.pool())
        .await
        .unwrap();
        db.pool().close().await;

        let db = Database::open(&dir.db(), &dir.backups()).await.unwrap();
        db.ping().await.unwrap();
        assert!(dir.backup_names().is_empty(), "{:?}", dir.backup_names());
    }
}
