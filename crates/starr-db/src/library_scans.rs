//! The scans Starr asks music servers for once the files of an album of the
//! wishlist are in place (`library.scan`), and what they prove: files in place
//! before a scan began are in the list read after it, or not recognised.
//!
//! The switch and the wishes of admins are written by the web side, everything
//! else by the one active worker.

use chrono::{DateTime, Utc};
use sqlx::SqliteConnection;
use starr_core::libraries::ConsumeSettings;
use starr_core::scan::{ScanRound, TRIED_FOR};
use starr_core::service_report::LibraryLook;

use crate::{Database, DbError, ts};

/// A music server and its scans.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerScan {
    pub service_id: i64,
    pub name: String,
    pub adapter_type: String,
    /// Those the music category watches; empty: every one with music.
    pub libraries: Vec<String>,
    /// An admin wants no scans from Starr.
    pub off: bool,
    pub writes_paused: bool,
    pub round: ScanRound,
    pub progress: ScanProgress,
    /// Since when the first files are in place that had no scan yet, and the
    /// last ones.
    pub files: Option<(DateTime<Utc>, DateTime<Utc>)>,
}

impl ServerScan {
    /// Whether Starr may ask for scans there.
    #[must_use]
    pub const fn allowed(&self) -> bool {
        !self.off && !self.writes_paused
    }

    /// When there is something to do for it.
    #[must_use]
    pub fn due_at(&self) -> Option<DateTime<Utc>> {
        // One already asked for is followed to its end.
        (self.allowed() || self.round.under_way)
            .then(|| self.round.due_at(self.files.map(|(first, _)| first)))
            .flatten()
    }
}

/// What the worker knows of a server's scans; as the columns of
/// `library_scan`.
#[derive(Debug, Clone, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct ScanProgress {
    pub asked_at: Option<DateTime<Utc>>,
    #[sqlx(default)]
    pub under_way: bool,
    /// It was seen to run since.
    #[sqlx(default)]
    pub seen: bool,
    pub look_at: Option<DateTime<Utc>>,
    pub settled_at: Option<DateTime<Utc>>,
    pub covered_at: Option<DateTime<Utc>>,
    /// Which connection and libraries this is about.
    #[sqlx(default)]
    pub epoch: i64,
    /// Error taxonomy code.
    pub error: Option<String>,
}

#[derive(sqlx::FromRow)]
struct Row {
    service_id: i64,
    name: String,
    adapter_type: String,
    settings: Option<String>,
    off: bool,
    writes_paused: bool,
    wanted_at: Option<DateTime<Utc>>,
    #[sqlx(flatten)]
    progress: ScanProgress,
    first_at: Option<DateTime<Utc>>,
    last_at: Option<DateTime<Utc>>,
}

impl TryFrom<Row> for ServerScan {
    type Error = DbError;

    fn try_from(row: Row) -> Result<Self, DbError> {
        let settings: ConsumeSettings = match row.settings {
            Some(json) => serde_json::from_str(&json)?,
            None => ConsumeSettings::default(),
        };
        Ok(Self {
            service_id: row.service_id,
            name: row.name,
            adapter_type: row.adapter_type,
            libraries: settings.libraries.into_iter().map(|l| l.id).collect(),
            off: row.off,
            writes_paused: row.writes_paused,
            round: ScanRound {
                asked_at: row.progress.asked_at,
                under_way: row.progress.under_way,
                look_at: row.progress.look_at,
                wanted_at: row.wanted_at,
            },
            progress: row.progress,
            files: row.first_at.zip(row.last_at),
        })
    }
}

/// SQL: `$which` (`min`, `max`) of when files were put in place that server
/// `v` had no scan for (`l`), not before `?1`. An album that is there since,
/// or that nobody wants any more, is still a reason: the server may show the
/// files from before.
macro_rules! new_files {
    ($which:literal) => {
        concat!(
            "(SELECT ",
            $which,
            "(p.at) FROM (SELECT ",
            delivered_at!(),
            " AS at FROM acquisition a JOIN service_instance s ON s.id = a.service_instance_id
               WHERE ",
            on_the_list!(),
            " UNION ALL SELECT m.at FROM sorter_delivery m
               WHERE m.place = 'music' AND m.at >= ?1
              UNION ALL SELECT h.brought_at FROM acquisition_had h
               JOIN acquisition a ON a.id = h.acquisition_id
                    AND a.state IN ('available', 'cancelled')
               WHERE NOT EXISTS (SELECT 1 FROM acquisition_service WHERE role = 'sorter')
              UNION ALL SELECT k.moved_at FROM sorter_correction k WHERE k.moved_at IS NOT NULL
             ) p WHERE p.at >= ?1 AND p.at > coalesce(l.settled_at, ''))"
        )
    };
}

/// The schedule asks every few seconds.
const SERVER_SCANS: &str = concat!(
    "SELECT v.id AS service_id, v.name, v.adapter_type, r.settings,
                    coalesce(l.off, 0) AS off, v.writes_paused_at IS NOT NULL AS writes_paused,
                    l.wanted_at, l.asked_at, coalesce(l.under_way, 0) AS under_way,
                    coalesce(l.seen, 0) AS seen, l.look_at, l.settled_at, l.covered_at,
                    coalesce(l.epoch, 0) AS epoch, l.error, ",
    new_files!("min"),
    " AS first_at, ",
    new_files!("max"),
    " AS last_at
             FROM service_role r
             JOIN service_instance v ON v.id = r.service_instance_id
             LEFT JOIN library_scan l ON l.service_instance_id = v.id
             WHERE r.kind = 'consume' AND r.category = 'music'
               AND EXISTS (SELECT 1 FROM service_role sr
                           JOIN service_instance si ON si.id = sr.service_instance_id
                           WHERE sr.kind = 'source' AND sr.category = 'music'
                             AND si.adapter_type = 'wishlist')
             ORDER BY v.id"
);

impl Database {
    /// The servers the music category watches in, with their scans; none while
    /// music comes from another source than the wishlist, which has its own way
    /// to tell the servers.
    pub async fn server_scans(&self, now: DateTime<Utc>) -> Result<Vec<ServerScan>, DbError> {
        let rows: Vec<Row> = sqlx::query_as(SERVER_SCANS)
            .bind(ts(now - TRIED_FOR))
            .fetch_all(self.pool())
            .await?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    /// Whether Starr asks server `id` for scans. `true` if that changed.
    pub async fn set_library_scans(&self, id: i64, on: bool) -> Result<bool, DbError> {
        let changed = sqlx::query(
            "INSERT INTO library_scan (service_instance_id, off)
             SELECT ?1, ?2
             WHERE ?2 OR EXISTS (SELECT 1 FROM library_scan WHERE service_instance_id = ?1)
             ON CONFLICT (service_instance_id) DO UPDATE SET off = excluded.off
                 WHERE off <> excluded.off",
        )
        .bind(id)
        .bind(!on)
        .execute(self.pool())
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    /// An admin waits for a scan of server `id`: as soon as there may be one,
    /// also if the server took none until now.
    pub async fn want_library_scan(&self, id: i64, now: DateTime<Utc>) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO library_scan (service_instance_id, wanted_at) VALUES (?1, ?2)
             ON CONFLICT (service_instance_id) DO UPDATE
                 SET wanted_at = iif(wanted_at > coalesce(asked_at, ''), wanted_at,
                                     excluded.wanted_at),
                     look_at = iif(under_way, look_at, NULL)",
        )
        .bind(id)
        .bind(ts(now))
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Remember how far the scans of server `id` are. Admins who wanted one
    /// by `answered` wait no longer. Nothing is stored if the connection or
    /// the libraries have changed since `progress` was read.
    pub async fn store_scan_progress(
        &self,
        id: i64,
        progress: &ScanProgress,
        answered: Option<DateTime<Utc>>,
    ) -> Result<(), DbError> {
        // The service may be gone by now.
        sqlx::query(
            "INSERT INTO library_scan
                 (service_instance_id, asked_at, under_way, seen, look_at, settled_at, covered_at,
                  error, epoch)
             SELECT id, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?10 FROM service_instance WHERE id = ?1
             ON CONFLICT (service_instance_id) DO UPDATE SET
                 asked_at = excluded.asked_at, under_way = excluded.under_way,
                 seen = excluded.seen, look_at = excluded.look_at,
                 settled_at = excluded.settled_at, covered_at = excluded.covered_at,
                 error = excluded.error,
                 wanted_at = iif(wanted_at <= ?9, NULL, wanted_at)
             WHERE epoch = excluded.epoch",
        )
        .bind(id)
        .bind(progress.asked_at.map(ts))
        .bind(progress.under_way)
        .bind(progress.seen)
        .bind(progress.look_at.map(ts))
        .bind(progress.settled_at.map(ts))
        .bind(progress.covered_at.map(ts))
        .bind(&progress.error)
        .bind(answered.map(ts))
        .bind(progress.epoch)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// The albums were compared with everything read so far: what the scans
    /// proved counts from now on ([`Self::music_look`]).
    pub async fn judge_by_scans(&self) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE library_scan SET judged_at = covered_at WHERE judged_at IS NOT covered_at",
        )
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// How far what Starr knows of the music servers goes back.
    pub async fn music_look(&self) -> Result<LibraryLook, DbError> {
        let (read_at, scanned_at): (Option<DateTime<Utc>>, Option<DateTime<Utc>>) = sqlx::query_as(
            "SELECT max(s.library_read_at),
                    -- One that was not looked at may have the album.
                    iif(count(*) = count(l.judged_at), min(l.judged_at), NULL)
             FROM service_role r
             JOIN service_instance s ON s.id = r.service_instance_id
             LEFT JOIN library_scan l ON l.service_instance_id = s.id
             WHERE r.kind = 'consume' AND r.category = 'music'",
        )
        .fetch_one(self.pool())
        .await?;
        Ok(LibraryLook {
            read_at,
            scanned_at,
        })
    }
}

/// Files were moved for an order that nobody has any more, so that no other
/// record says so: the music servers are to look at once.
pub(crate) async fn want_scans(
    conn: &mut SqliteConnection,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO library_scan (service_instance_id, wanted_at)
         SELECT DISTINCT r.service_instance_id, ?1 FROM service_role r
         WHERE r.kind = 'consume' AND r.category = 'music'
           AND NOT EXISTS (SELECT 1 FROM library_scan l
                           WHERE l.service_instance_id = r.service_instance_id AND l.off)
         ON CONFLICT (service_instance_id) DO UPDATE
             SET wanted_at = max(coalesce(wanted_at, ''), excluded.wanted_at)",
    )
    .bind(ts(now))
    .execute(conn)
    .await?;
    Ok(())
}

/// What scans of server `id` proved says nothing any more: other libraries
/// count now, or it is another server.
pub(crate) async fn forget_scans(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE library_scan SET under_way = 0, seen = 0, look_at = NULL, settled_at = NULL,
                covered_at = NULL, judged_at = NULL, error = NULL, epoch = epoch + 1
         WHERE service_instance_id = ?",
    )
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Server `id` has another login: what it refused is asked again.
pub(crate) async fn retry_scans(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE library_scan SET look_at = NULL WHERE service_instance_id = ? AND NOT under_way",
    )
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plays::tests::plan;

    /// `sorter_delivery` keeps every delivery there ever was.
    #[tokio::test]
    async fn looking_for_new_files_reads_no_old_deliveries() {
        let db = Database::open_in_memory().await.unwrap();
        let plan = plan(&db, SERVER_SCANS).await;
        let looks: Vec<_> = plan.lines().filter(|line| line.contains(" m ")).collect();
        assert_eq!(looks.len(), 2, "{plan}");
        for look in looks {
            assert_eq!(
                look, "SEARCH m USING COVERING INDEX sorter_delivery_in_music (at>?)",
                "{plan}"
            );
        }
    }
}
