//! The wishlist: the built-in source of music that talks to nothing.
//! Approved albums stand on it until the music server has them.
//!
//! It is one `service_instance` row, so roles, acquisitions and older
//! releases need no exception, but it is a choice and no service: Starr
//! creates the row when an admin chooses it, removes it with the choice
//! once nothing refers to it, and every list of services leaves it out.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, Utc};
use sqlx::SqliteConnection;
use starr_core::adapters::SecretClass;
use starr_core::catalog::{DatePrecision, ReleaseType, SecondaryType};
use starr_core::categories::WISHLIST;
use starr_core::members::Category;
use starr_core::requests::{AcquisitionState, TracksThere};
use starr_core::service_report::{LibraryLook, ReportStatus, ServiceReport, not_recognised};
use starr_core::station::Whereabouts;
use uuid::Uuid;

use crate::acquisition_interface::ReportRow;
use crate::categories::{ServiceRole, keep_source_settings};
use crate::requests::album_matches::{
    ListedRow, Matched, listed_columns, looked_for, open_match, wanted,
};
use crate::requests::{acquisition_state, mbid};
use crate::{Database, DbError, ts};

/// The row's name: only admins ever read it, in run reports and histories.
const NAME: &str = "Starr wishlist";
/// `base_url` must say something; nothing ever opens this one (`.invalid`
/// resolves nowhere).
const NO_ADDRESS: &str = "http://wishlist.invalid";
/// What an acquisition records where a source needs a folder.
pub(crate) const NO_FOLDER: &str = "wishlist";

/// An album that went the whole way ([`Database::last_arrival`]).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Arrival {
    pub artist: String,
    pub title: String,
    pub at: DateTime<Utc>,
    /// The adapters that had it, " / " between several; `None` when the admin
    /// brought it.
    pub adapters: Option<String>,
}

/// An album on the wishlist.
#[derive(Debug, Clone, PartialEq)]
pub struct WishlistEntry {
    /// Its acquisition.
    pub id: i64,
    pub artist: String,
    pub title: String,
    pub primary_type: Option<ReleaseType>,
    pub secondary_types: Vec<SecondaryType>,
    pub release_date: Option<NaiveDate>,
    pub date_precision: DatePrecision,
    pub release_group: Option<Uuid>,
    /// `available` only for one marked by hand ([`Self::marked`]).
    pub state: AcquisitionState,
    /// Marked as arrived by hand, while no music server is seen to have it.
    pub marked: Option<Marked>,
    /// With [`Self::marked`]: the album without a `MusicBrainz` ID on a
    /// music server it was matched with, if that is why.
    pub matched: Option<Matched>,
    /// An admin has to say whether an album on a music server is this one.
    pub match_asked: Option<MatchAsked>,
    /// When the first request still open for it was approved (for one
    /// nobody has a request for any more: when it was put on the list).
    pub since: DateTime<Utc>,
    /// The open requests for it, oldest first.
    pub requests: Vec<WishlistRequest>,
    /// The last report on it, whether or not it still counts.
    pub report: Option<ServiceReport>,
    /// Partly available: how much of it is there, if known.
    pub tracks: Option<TracksThere>,
    /// The service the admin runs that has it.
    pub service: Option<ServiceName>,
    /// No service has it: when the first one gets it again.
    pub next_try_at: Option<DateTime<Utc>>,
    /// Since when the files are said to be in place. Outlives the report.
    pub delivered_at: Option<DateTime<Utc>>,
    /// By the word of the sorter no track is missing.
    pub complete: bool,
}

/// What is asked about an album on a music server
/// ([`Database::open_matches`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum MatchAsked {
    /// It may be this one.
    Suggested,
    /// It was, and the server lists it no longer.
    Vanished,
}

/// One of the services an admin runs, by its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceName {
    pub id: i64,
    pub name: String,
    pub sorter: bool,
    pub paused: bool,
}

impl WishlistEntry {
    /// Whether it was delivered and no music server shows any of it (or not
    /// all, though all of it is there), by what `look` says of them.
    #[must_use]
    pub fn not_recognised(&self, look: LibraryLook, now: DateTime<Utc>) -> bool {
        (self.state == AcquisitionState::Submitted
            || self.state == AcquisitionState::PartiallyAvailable && self.complete)
            && self
                .delivered_at
                .is_some_and(|at| not_recognised(at, look, now))
    }

    /// The report that says that nothing goes on before an admin did
    /// something.
    #[must_use]
    pub fn stuck(&self, now: DateTime<Utc>) -> Option<&ServiceReport> {
        let report = self.report.as_ref()?;
        (report.status.needs_admin() && report.counts(now)).then_some(report)
    }

    /// Whether it waits for an admin. The Inbox asks about the same albums, and
    /// about those that are there while the sorter has other files for them. It
    /// can name fewer: of a service that is paused or silent it says only that.
    #[must_use]
    pub fn needs_attention(&self, look: LibraryLook, now: DateTime<Utc>) -> bool {
        if self.match_asked.is_some() {
            return true;
        }
        match self.state {
            AcquisitionState::Failed => true,
            // Marked as arrived by hand.
            AcquisitionState::Available => false,
            _ => {
                self.stuck(now).is_some()
                    || self.not_recognised(look, now)
                    // With a code, the sorter only tries once more what it
                    // asks about.
                    || self.report.as_ref().is_some_and(|report| {
                        report.status == ReportStatus::Sorting && report.code.is_some()
                    })
            }
        }
    }

    /// What its station is read from; `adapters`: there is one that takes
    /// albums.
    #[must_use]
    pub fn whereabouts(
        &self,
        look: LibraryLook,
        adapters: bool,
        now: DateTime<Utc>,
    ) -> Whereabouts {
        Whereabouts {
            state: self.state,
            released: self.release_date.is_none_or(|d| d <= now.date_naive()),
            report: self
                .report
                .as_ref()
                .filter(|r| r.counts(now))
                // With a code, it only tries once more what it asks about.
                .map(|r| match r.status {
                    ReportStatus::Sorting if r.code.is_some() => ReportStatus::Unclear,
                    status => status,
                }),
            with_sorter: self.service.as_ref().is_some_and(|s| s.sorter),
            // What it began, it may finish.
            sorter_paused: self.service.as_ref().is_some_and(|s| s.sorter && s.paused)
                && self.report.as_ref().map(|r| r.status) == Some(ReportStatus::Delivered),
            adapters,
            complete: self.complete,
            not_recognised: self.not_recognised(look, now),
            match_asked: self.match_asked.is_some(),
        }
    }
}

/// Which admin marked an album as arrived, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marked {
    pub by: String,
    pub at: DateTime<Utc>,
}

/// Who asked for an album on the wishlist.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WishlistRequest {
    pub id: i64,
    pub member_id: i64,
    pub username: String,
    pub display_name: String,
}

#[derive(sqlx::FromRow)]
struct EntryRow {
    id: i64,
    artist: String,
    title: String,
    primary_type: Option<String>,
    secondary_types: Option<String>,
    release_date: Option<String>,
    date_precision: Option<String>,
    release_group: Option<String>,
    state: String,
    marked_by: Option<String>,
    marked_at: Option<DateTime<Utc>>,
    matched_unasked: Option<bool>,
    matched_on: Option<String>,
    match_asked: Option<MatchAsked>,
    #[sqlx(flatten)]
    listed: ListedRow,
    since: DateTime<Utc>,
    requests: String,
    delivered_at: Option<DateTime<Utc>>,
    complete: bool,
    service_id: Option<i64>,
    service_name: Option<String>,
    service_sorts: Option<bool>,
    service_paused: bool,
    next_try_at: Option<DateTime<Utc>>,
    #[sqlx(flatten)]
    report: ReportRow,
    tracks_have: Option<i64>,
    tracks_total: Option<i64>,
}

/// SQL: album `c` was marked as arrived by hand at its place `a` on the
/// wishlist `s`, and no music server is seen to have it.
macro_rules! only_marked {
    () => {
        concat!(
            "s.adapter_type = 'wishlist' AND a.state = 'available'
             AND EXISTS (SELECT 1 FROM album_match h WHERE h.catalog_item_id = c.id)
             AND NOT ",
            recognised!()
        )
    };
}

impl Database {
    /// Make the wishlist the source of music, replacing the one before
    /// (whose settings are kept, and whose open requests finish there).
    /// Refused without a music server ([`DbError::WishlistNeedsServer`]):
    /// nothing else ever tells Starr that an album has arrived.
    pub async fn choose_wishlist(&self, now: DateTime<Utc>) -> Result<ServiceRole, DbError> {
        let mut tx = self.begin_write().await?;
        if music_servers_besides(&mut tx, None).await? == 0 {
            return Err(DbError::WishlistNeedsServer);
        }
        let existing: Option<(i64,)> =
            sqlx::query_as("SELECT id FROM service_instance WHERE adapter_type = ? ORDER BY id")
                .bind(WISHLIST)
                .fetch_optional(&mut *tx)
                .await?;
        let instance = if let Some((id,)) = existing {
            id
        } else {
            let (id,): (i64,) = sqlx::query_as(
                "INSERT INTO service_instance
                     (adapter_type, name, base_url, credential_sealed, credential_recipient,
                      credential_class, created_at, updated_at)
                 VALUES (?1, ?2, ?3, x'', '', ?4, ?5, ?5) RETURNING id",
            )
            .bind(WISHLIST)
            .bind(NAME)
            .bind(NO_ADDRESS)
            .bind(SecretClass::ServiceCredential.as_str())
            .bind(ts(now))
            .fetch_one(&mut *tx)
            .await
            .map_err(crate::services::name_conflict)?;
            id
        };
        let role: Option<(i64,)> = sqlx::query_as(
            "SELECT id FROM service_role
             WHERE category = 'music' AND kind = 'source' AND service_instance_id = ?",
        )
        .bind(instance)
        .fetch_optional(&mut *tx)
        .await?;
        let role = if let Some((id,)) = role {
            id
        } else {
            keep_source_settings(&mut tx, Category::Music).await?;
            sqlx::query("DELETE FROM service_role WHERE category = 'music' AND kind = 'source'")
                .execute(&mut *tx)
                .await?;
            crate::requests::moves::forget_moves(&mut tx, now).await?;
            let (id,): (i64,) = sqlx::query_as(
                "INSERT INTO service_role
                     (category, kind, service_instance_id, created_at, updated_at)
                 VALUES ('music', 'source', ?1, ?2, ?2) RETURNING id",
            )
            .bind(instance)
            .bind(ts(now))
            .fetch_one(&mut *tx)
            .await?;
            id
        };
        tx.commit().await?;
        self.get_role(role)
            .await?
            .ok_or_else(|| DbError::InvalidData("role vanished after insert".to_owned()))
    }

    /// Whether the wishlist concerns the admins: it is the source of music,
    /// or albums still stand on it, or are there only because an admin said
    /// so, after another source was chosen.
    pub async fn wishlist_in_use(&self) -> Result<bool, DbError> {
        let (used,): (bool,) = sqlx::query_as(concat!(
            "SELECT EXISTS (SELECT 1 FROM service_role r
                            JOIN service_instance s ON s.id = r.service_instance_id
                            WHERE s.adapter_type = 'wishlist' AND r.kind = 'source')
                 OR EXISTS (SELECT 1 FROM service_instance s
                            JOIN acquisition a ON a.service_instance_id = s.id
                            JOIN catalog_item c ON c.id = a.catalog_item_id
                            WHERE (",
            on_the_list!(),
            ") OR (",
            only_marked!(),
            "))"
        ))
        .fetch_one(self.pool())
        .await?;
        Ok(used)
    }

    /// Whether an album on the wishlist waits for the music server to have it.
    pub async fn wishlist_waits(&self) -> Result<bool, DbError> {
        let (any,): (bool,) = sqlx::query_as(concat!(
            "SELECT EXISTS (SELECT 1 FROM acquisition a
                 JOIN service_instance s ON s.id = a.service_instance_id WHERE ",
            on_the_list!(),
            ")"
        ))
        .fetch_one(self.pool())
        .await?;
        Ok(any)
    }

    /// The albums on the wishlist, those waiting longest first, with those
    /// an admin marked as arrived and no music server is seen to have.
    pub async fn wishlist(&self) -> Result<Vec<WishlistEntry>, DbError> {
        self.wishlist_entries(None).await
    }

    /// [`Self::wishlist`], only the acquisitions `ids`.
    pub async fn wishlist_among(&self, ids: &[i64]) -> Result<Vec<WishlistEntry>, DbError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        self.wishlist_entries(Some(ids)).await
    }

    async fn wishlist_entries(&self, among: Option<&[i64]>) -> Result<Vec<WishlistEntry>, DbError> {
        let among = among.map(serde_json::to_string).transpose()?;
        let rows: Vec<EntryRow> = sqlx::query_as(concat!(
            "SELECT a.id, coalesce(p.title, c.title) AS artist, c.title,
                    json_extract(c.metadata, '$.primaryType') AS primary_type,
                    json_extract(c.metadata, '$.secondaryTypes') AS secondary_types,
                    json_extract(c.metadata, '$.releaseDate') AS release_date,
                    json_extract(c.metadata, '$.datePrecision') AS date_precision, ",
            mb_release_group_key!("c.id"),
            " AS release_group, a.state,
                    iif(a.state = 'available', k.marked_by, NULL) AS marked_by,
                    iif(a.state = 'available', k.marked_at, NULL) AS marked_at,
                    m.decided_by IS NULL AS matched_unasked, v.name AS matched_on,
                    (SELECT iif(m.vanished_at IS NULL, 'suggested', 'vanished')
                     FROM server_album_match m WHERE m.catalog_item_id = c.id AND ",
            open_match!(),
            " ORDER BY m.vanished_at IS NULL, m.id LIMIT 1) AS match_asked, ",
            listed_columns!(),
            ",
                    coalesce((SELECT min(coalesce(i.decided_at, r.created_at))
                     FROM request_item i JOIN request r ON r.id = i.request_id
                     WHERE i.acquisition_id = a.id AND i.decision = 'approved'),
                             a.created_at) AS since,
                    (SELECT json_group_array(json_object('id', r.id, 'memberId', m.id,
                                'username', m.username, 'displayName', m.display_name)
                                ORDER BY r.created_at, r.id)
                     FROM request_item i JOIN request r ON r.id = i.request_id
                     JOIN member m ON m.id = r.member_id
                     WHERE i.acquisition_id = a.id AND i.decision = 'approved') AS requests, ",
            delivered_at!(),
            " AS delivered_at, ",
            sorted_whole!("a.id"),
            " AS complete, holder.id AS service_id, holder.name AS service_name,
                    holder.role = 'sorter' AS service_sorts,
                    holder.paused_at IS NOT NULL AS service_paused, offer.rest_until AS next_try_at, ",
            report_columns!(),
            ", ",
            tracks_columns!("c", "c.id"),
            "
             FROM service_instance s
             JOIN acquisition a ON a.service_instance_id = s.id
             LEFT JOIN acquisition_offer offer ON offer.acquisition_id = a.id
             LEFT JOIN acquisition_service holder ON holder.id = offer.service_id
             JOIN catalog_item c ON c.id = a.catalog_item_id
             LEFT JOIN catalog_item p ON p.id = c.parent_id
             LEFT JOIN album_match k ON k.catalog_item_id = c.id
             LEFT JOIN server_album_match m ON m.catalog_item_id = c.id
                  AND m.state = 'confirmed' AND a.state = 'available'
             LEFT JOIN service_instance v ON v.id = m.service_instance_id
             WHERE (?1 IS NULL OR a.id IN (SELECT value FROM json_each(?1))) AND ((",
            on_the_list!(),
            ") OR (",
            only_marked!(),
            ")) ORDER BY since, a.id"
        ))
        .bind(among)
        .fetch_all(self.pool())
        .await?;
        crate::readable(rows.into_iter().map(entry))
    }

    /// The requests that stood for one of the acquisitions `ids`, whatever
    /// became of them.
    pub async fn requests_that_had(&self, ids: &[i64]) -> Result<Vec<i64>, DbError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT request_id FROM request_item
             WHERE acquisition_id IN (SELECT value FROM json_each(?))",
        )
        .bind(serde_json::to_string(ids)?)
        .fetch_all(self.pool())
        .await?)
    }

    /// Which of the acquisitions `ids` are for albums on the wishlist,
    /// there from the start or moved there since, each with the oldest open
    /// request for it.
    pub async fn on_wishlist(&self, ids: &[i64]) -> Result<BTreeMap<i64, Option<i64>>, DbError> {
        if ids.is_empty() {
            return Ok(BTreeMap::new());
        }
        let rows: Vec<(i64, Option<i64>)> = sqlx::query_as(
            "SELECT a.id, min(i.request_id) FROM acquisition a
             JOIN acquisition l ON l.catalog_item_id = a.catalog_item_id
                  AND (l.id = a.id OR (l.state <> 'cancelled' AND a.state = 'cancelled'))
             JOIN service_instance s ON s.id = l.service_instance_id
                  AND s.adapter_type = 'wishlist'
             LEFT JOIN request_item i ON i.acquisition_id = l.id AND i.decision = 'approved'
             WHERE a.id IN (SELECT value FROM json_each(?))
             GROUP BY a.id",
        )
        .bind(serde_json::to_string(ids)?)
        .fetch_all(self.pool())
        .await?;
        Ok(rows.into_iter().collect())
    }

    /// The albums of the artist whose album acquisition `id` is for, by
    /// release group, with the tracks they should have, if anybody told.
    pub async fn artist_track_counts(
        &self,
        id: i64,
    ) -> Result<BTreeMap<Uuid, Option<u32>>, DbError> {
        let rows: Vec<(Option<String>, Option<i64>)> = sqlx::query_as(concat!(
            "SELECT ",
            mb_release_group_key!("c.id"),
            ", ",
            expected_tracks!("c", "c.id"),
            " FROM acquisition a JOIN catalog_item u ON u.id = a.catalog_item_id
             JOIN catalog_item c ON c.id = u.id OR c.parent_id = u.parent_id
             WHERE a.id = ? AND c.kind = 'album'"
        ))
        .bind(id)
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(rg, tracks)| {
                Some((
                    mbid(rg.as_deref())?,
                    tracks.and_then(|n| u32::try_from(n).ok()),
                ))
            })
            .collect())
    }
}

impl Database {
    /// The albums that wait at the same source under the same artist as
    /// album acquisition `id`, without those whose number of tracks is that
    /// of their edition: the usual one does not matter to them.
    pub async fn waiting_albums(&self, id: i64) -> Result<Vec<Uuid>, DbError> {
        let rows: Vec<(Option<String>,)> = sqlx::query_as(concat!(
            "SELECT DISTINCT ",
            mb_release_group_key!("c.id"),
            " FROM acquisition a JOIN catalog_item u ON u.id = a.catalog_item_id
             JOIN catalog_item c ON c.id = u.id OR c.parent_id = u.parent_id
             JOIN acquisition w ON w.catalog_item_id = c.id
                  AND w.service_instance_id = a.service_instance_id
                  AND w.state NOT IN ('available', 'cancelled')
             WHERE a.id = ? AND c.kind = 'album' AND ",
            edition_tracks!("c.id"),
            " IS NULL"
        ))
        .bind(id)
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(rg,)| mbid(rg.as_deref()))
            .collect())
    }

    /// The album that last went the whole way of the wishlist: asked for,
    /// brought, and shown by the music server. Of the services the admin
    /// runs there has to have been one of every role in use, so that it is
    /// their work that was seen; without any, the admin brought it. One that
    /// was marked as arrived by hand (a match is not a mark), or whose order stood at another source
    /// before (it may have had the files), says nothing about the way.
    pub async fn last_arrival(&self) -> Result<Option<Arrival>, DbError> {
        Ok(sqlx::query_as(
            "SELECT coalesce(p.title, c.title) AS artist, c.title, a.available_at AS at,
                    (SELECT group_concat(v.name, ' / ') FROM acquisition_had h
                     JOIN acquisition_service v ON v.id = h.service_id
                     WHERE h.acquisition_id = a.id AND v.role = 'adapter') AS adapters
             FROM acquisition a
             JOIN service_instance s ON s.id = a.service_instance_id
             JOIN catalog_item c ON c.id = a.catalog_item_id
             LEFT JOIN catalog_item p ON p.id = c.parent_id
             WHERE s.adapter_type = 'wishlist' AND a.category = 'music'
               AND a.state = 'available' AND a.available_at > a.submitted_at
               AND a.source_tracks IS NULL
               AND (NOT EXISTS (SELECT 1 FROM album_match k WHERE k.catalog_item_id = c.id)
                    OR EXISTS (SELECT 1 FROM server_album_match k
                               WHERE k.catalog_item_id = c.id AND k.state = 'confirmed'))
               AND NOT EXISTS (
                   SELECT 1 FROM acquisition_service r WHERE NOT EXISTS (
                       SELECT 1 FROM acquisition_had h
                       JOIN acquisition_service v ON v.id = h.service_id AND v.role = r.role
                       WHERE h.acquisition_id = a.id))
               AND (EXISTS (SELECT 1 FROM acquisition_had h WHERE h.acquisition_id = a.id)
                    OR NOT EXISTS (SELECT 1 FROM acquisition o
                                   WHERE o.catalog_item_id = c.id AND o.id <> a.id))
             ORDER BY a.available_at DESC, a.id DESC LIMIT 1",
        )
        .fetch_optional(self.pool())
        .await?)
    }

    /// How many tracks the albums `release_groups` should have, as far as
    /// Starr has recorded them with a count.
    pub async fn track_counts(
        &self,
        release_groups: &[Uuid],
    ) -> Result<BTreeMap<Uuid, u32>, DbError> {
        let ids: Vec<String> = release_groups.iter().map(Uuid::to_string).collect();
        let rows: Vec<(String, u32)> = sqlx::query_as(concat!(
            "SELECT value, max(tracks) FROM (SELECT k.value, ",
            expected_tracks!("c", "c.id"),
            " AS tracks
                 FROM catalog_key k JOIN catalog_item c ON c.id = k.catalog_item_id
                 WHERE k.scheme = 'mb_release_group' AND c.kind = 'album'
                   AND k.value IN (SELECT value FROM json_each(?)))
             WHERE tracks IS NOT NULL GROUP BY value",
        ))
        .bind(serde_json::to_string(&ids)?)
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(rg, tracks)| Some((mbid(Some(&rg))?, tracks)))
            .collect())
    }

    /// Remember how many tracks the catalog says album `release_group` has.
    pub async fn record_track_count(
        &self,
        release_group: Uuid,
        tracks: u32,
    ) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE catalog_item SET metadata = json_set(metadata, '$.trackCount', ?1)
             WHERE kind = 'album' AND metadata IS NOT NULL
               AND id IN (SELECT catalog_item_id FROM catalog_key
                          WHERE scheme = 'mb_release_group' AND value = ?2)",
        )
        .bind(tracks)
        .bind(release_group.to_string())
        .execute(self.pool())
        .await?;
        Ok(())
    }
}

fn entry(row: EntryRow) -> Result<WishlistEntry, DbError> {
    Ok(WishlistEntry {
        id: row.id,
        artist: row.artist,
        title: row.title,
        // A type a newer release stored is left out, not an error.
        primary_type: row
            .primary_type
            .and_then(|t| serde_json::from_value(t.into()).ok()),
        secondary_types: row
            .secondary_types
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default(),
        release_date: row.release_date.and_then(|d| d.parse().ok()),
        date_precision: row
            .date_precision
            .and_then(|p| serde_json::from_value(p.into()).ok())
            .unwrap_or_default(),
        release_group: mbid(row.release_group.as_deref()),
        state: acquisition_state(&row.state)?,
        marked: row
            .marked_by
            .zip(row.marked_at)
            .map(|(by, at)| Marked { by, at }),
        matched: row.listed.read().map(|album| Matched {
            automatic: row.matched_unasked.unwrap_or_default(),
            service: row.matched_on,
            album,
        }),
        match_asked: row.match_asked,
        since: row.since,
        requests: serde_json::from_str(&row.requests)?,
        report: row.report.read(),
        tracks: TracksThere::partly(row.tracks_have, row.tracks_total),
        delivered_at: row.delivered_at,
        complete: row.complete,
        service: row
            .service_id
            .zip(row.service_name)
            .map(|(id, name)| ServiceName {
                id,
                name,
                sorter: row.service_sorts == Some(true),
                paused: row.service_paused,
            }),
        next_try_at: row.next_try_at,
    })
}

/// How many services other than `instance` music listens in.
async fn music_servers_besides(
    tx: &mut SqliteConnection,
    instance: Option<i64>,
) -> Result<i64, DbError> {
    let (servers,): (i64,) = sqlx::query_as(
        "SELECT count(*) FROM service_role
         WHERE category = 'music' AND kind = 'consume' AND service_instance_id IS NOT ?",
    )
    .bind(instance)
    .fetch_one(tx)
    .await?;
    Ok(servers)
}

/// Refuse to take the music role from `instance`, or the instance itself,
/// while it is the last music server and the wishlist is the source.
pub(crate) async fn keep_last_music_server(
    tx: &mut SqliteConnection,
    instance: i64,
) -> Result<(), DbError> {
    let (needed,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM service_role r
                        JOIN service_instance s ON s.id = r.service_instance_id
                        WHERE r.category = 'music' AND r.kind = 'source' AND s.adapter_type = ?1)
            AND EXISTS (SELECT 1 FROM service_role
                        WHERE category = 'music' AND kind = 'consume'
                          AND service_instance_id = ?2)",
    )
    .bind(WISHLIST)
    .bind(instance)
    .fetch_one(&mut *tx)
    .await?;
    if needed && music_servers_besides(tx, Some(instance)).await? == 0 {
        return Err(DbError::WishlistNeedsServer);
    }
    Ok(())
}

/// Remove the wishlist's row once it is chosen for nothing and no
/// acquisition refers to it. Until then it stays, out of sight: what is on
/// it finishes there, and its history keeps saying where it stood.
pub(crate) async fn drop_unused(tx: &mut SqliteConnection) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM service_instance
         WHERE adapter_type = ?
           AND NOT EXISTS (SELECT 1 FROM service_role r
                           WHERE r.service_instance_id = service_instance.id)
           AND NOT EXISTS (SELECT 1 FROM acquisition a
                           WHERE a.service_instance_id = service_instance.id)",
    )
    .bind(WISHLIST)
    .execute(tx)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    /// The SQL here and in the lists of services spells the type out.
    #[test]
    fn the_type_is_spelled_as_in_the_queries() {
        assert_eq!(starr_core::categories::WISHLIST, "wishlist");
    }
}
