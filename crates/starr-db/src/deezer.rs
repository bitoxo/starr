//! Deezer mappings: which `MusicBrainz` release group a Deezer album is,
//! and which `MusicBrainz` artist a Deezer artist is, or that
//! `MusicBrainz` does not know it (yet) with the time to try again. Only
//! Deezer IDs and MBIDs are kept here, never Deezer metadata.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::{Database, DbError, parse_ts, ts, unknown};

/// What a Deezer ID names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeezerKind {
    /// A Deezer album, mapped to a release group.
    Album,
    /// A Deezer artist, mapped to an artist.
    Artist,
}

impl DeezerKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Album => "album",
            Self::Artist => "artist",
        }
    }

    fn parse(raw: &str) -> Result<Self, DbError> {
        match raw {
            "album" => Ok(Self::Album),
            "artist" => Ok(Self::Artist),
            other => Err(unknown("deezer mapping kind", other)),
        }
    }
}

/// How a mapping was found; for "not found", the last way tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MappingMethod {
    /// A `MusicBrainz` URL relation to the Deezer page.
    Url,
    /// The album's barcode on a `MusicBrainz` release.
    Barcode,
    /// The single artist credited on a mapped album, on both sides.
    Credit,
}

impl MappingMethod {
    fn as_str(self) -> &'static str {
        match self {
            Self::Url => "url",
            Self::Barcode => "barcode",
            Self::Credit => "credit",
        }
    }

    fn parse(raw: &str) -> Result<Self, DbError> {
        match raw {
            "url" => Ok(Self::Url),
            "barcode" => Ok(Self::Barcode),
            "credit" => Ok(Self::Credit),
            other => Err(unknown("deezer mapping method", other)),
        }
    }
}

/// A stored mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeezerMapping {
    /// The release group or artist; `None`: `MusicBrainz` did not know it.
    pub mbid: Option<Uuid>,
    pub method: MappingMethod,
    pub checked_at: DateTime<Utc>,
    /// When to try a "not found" again (set exactly when `mbid` is none).
    pub retry_after: Option<DateTime<Utc>>,
}

impl DeezerMapping {
    /// A mapping to `mbid`, found by `method` at `now`.
    #[must_use]
    pub fn found(mbid: Uuid, method: MappingMethod, now: DateTime<Utc>) -> Self {
        Self {
            mbid: Some(mbid),
            method,
            checked_at: now,
            retry_after: None,
        }
    }

    /// "Not found" at `now` (last tried by `method`), tried again after
    /// `retry_after`.
    #[must_use]
    pub fn not_found(
        method: MappingMethod,
        now: DateTime<Utc>,
        retry_after: DateTime<Utc>,
    ) -> Self {
        Self {
            mbid: None,
            method,
            checked_at: now,
            retry_after: Some(retry_after),
        }
    }

    /// Whether the mapping still holds at `now`: a found one always, a
    /// "not found" until its retry time.
    #[must_use]
    pub fn holds_at(&self, now: DateTime<Utc>) -> bool {
        self.retry_after.is_none_or(|retry| now < retry)
    }
}

type MappingRow = (i64, Option<String>, String, String, Option<String>);

fn mapping(row: MappingRow) -> Result<(u64, DeezerMapping), DbError> {
    let (id, mbid, method, checked_at, retry_after) = row;
    let id =
        u64::try_from(id).map_err(|_| DbError::InvalidData(format!("invalid deezer id `{id}`")))?;
    let mbid = mbid
        .map(|m| {
            Uuid::parse_str(&m).map_err(|_| DbError::InvalidData(format!("invalid mbid `{m}`")))
        })
        .transpose()?;
    Ok((
        id,
        DeezerMapping {
            mbid,
            method: MappingMethod::parse(&method)?,
            checked_at: parse_ts(&checked_at)?,
            retry_after: retry_after.as_deref().map(parse_ts).transpose()?,
        },
    ))
}

fn ids_json(ids: &[u64]) -> String {
    serde_json::Value::from(ids.to_vec()).to_string()
}

impl Database {
    /// The stored mappings of Deezer `ids` of `kind` (found or not), in one
    /// read by primary key.
    pub async fn deezer_mappings(
        &self,
        kind: DeezerKind,
        ids: &[u64],
    ) -> Result<HashMap<u64, DeezerMapping>, DbError> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows: Vec<MappingRow> = sqlx::query_as(
            "SELECT deezer_id, mbid, method, checked_at, retry_after FROM deezer_mapping
             WHERE kind = ?1 AND deezer_id IN (SELECT value FROM json_each(?2))",
        )
        .bind(kind.as_str())
        .bind(ids_json(ids))
        .fetch_all(self.pool())
        .await?;
        rows.into_iter().map(mapping).collect()
    }

    /// The MBIDs of the Deezer albums and artists that are mapped, in one
    /// read by primary key (search results swap them in).
    pub async fn deezer_mbids(
        &self,
        albums: &[u64],
        artists: &[u64],
    ) -> Result<HashMap<(DeezerKind, u64), Uuid>, DbError> {
        if albums.is_empty() && artists.is_empty() {
            return Ok(HashMap::new());
        }
        let rows: Vec<(String, i64, String)> = sqlx::query_as(
            "SELECT kind, deezer_id, mbid FROM deezer_mapping
             WHERE mbid IS NOT NULL
               AND ((kind = 'album' AND deezer_id IN (SELECT value FROM json_each(?1)))
                 OR (kind = 'artist' AND deezer_id IN (SELECT value FROM json_each(?2))))",
        )
        .bind(ids_json(albums))
        .bind(ids_json(artists))
        .fetch_all(self.pool())
        .await?;
        rows.into_iter()
            .map(|(kind, id, mbid)| {
                let id = u64::try_from(id)
                    .map_err(|_| DbError::InvalidData(format!("invalid deezer id `{id}`")))?;
                let mbid = Uuid::parse_str(&mbid)
                    .map_err(|_| DbError::InvalidData(format!("invalid mbid `{mbid}`")))?;
                Ok(((DeezerKind::parse(&kind)?, id), mbid))
            })
            .collect()
    }

    /// The reverse read: the Deezer ID mapped to `mbid` (release group or
    /// artist, by `kind`), the most recently confirmed one when several
    /// Deezer editions share it.
    pub async fn deezer_id_of(&self, kind: DeezerKind, mbid: Uuid) -> Result<Option<u64>, DbError> {
        Ok(self.deezer_ids_of(kind, &[mbid]).await?.remove(&mbid))
    }

    /// [`Self::deezer_id_of`] for many MBIDs in one read: each mapped
    /// MBID with the Deezer ID confirmed last; unmapped ones are absent.
    pub async fn deezer_ids_of(
        &self,
        kind: DeezerKind,
        mbids: &[Uuid],
    ) -> Result<HashMap<Uuid, u64>, DbError> {
        if mbids.is_empty() {
            return Ok(HashMap::new());
        }
        let wanted: Vec<String> = mbids.iter().map(|m| m.hyphenated().to_string()).collect();
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT mbid, deezer_id FROM deezer_mapping
             WHERE kind = ?1 AND mbid IN (SELECT value FROM json_each(?2))
             ORDER BY checked_at DESC, deezer_id DESC",
        )
        .bind(kind.as_str())
        .bind(serde_json::Value::from(wanted).to_string())
        .fetch_all(self.pool())
        .await?;
        let mut ids = HashMap::with_capacity(rows.len());
        for (mbid, id) in rows {
            let mbid = Uuid::parse_str(&mbid)
                .map_err(|_| DbError::InvalidData(format!("invalid mbid `{mbid}`")))?;
            let id = u64::try_from(id)
                .map_err(|_| DbError::InvalidData(format!("invalid deezer id `{id}`")))?;
            // Newest first: the first row of an MBID wins.
            ids.entry(mbid).or_insert(id);
        }
        Ok(ids)
    }

    /// `MusicBrainz` merged `from` into `to`: every mapping to `from`
    /// points at `to`, confirmed at `now`. Returns how many moved.
    pub async fn remap_deezer_mbid(
        &self,
        kind: DeezerKind,
        from: Uuid,
        to: Uuid,
        now: DateTime<Utc>,
    ) -> Result<u64, DbError> {
        let done = sqlx::query(
            "UPDATE deezer_mapping SET mbid = ?3, checked_at = ?4
             WHERE kind = ?1 AND mbid = ?2",
        )
        .bind(kind.as_str())
        .bind(from.hyphenated().to_string())
        .bind(to.hyphenated().to_string())
        .bind(ts(now))
        .execute(self.pool())
        .await?;
        Ok(done.rows_affected())
    }

    /// `MusicBrainz` no longer knows `mbid`: its mappings go, so the next
    /// open maps those Deezer titles afresh. Returns how many went.
    pub async fn forget_deezer_mbid(&self, kind: DeezerKind, mbid: Uuid) -> Result<u64, DbError> {
        let done = sqlx::query("DELETE FROM deezer_mapping WHERE kind = ?1 AND mbid = ?2")
            .bind(kind.as_str())
            .bind(mbid.hyphenated().to_string())
            .execute(self.pool())
            .await?;
        Ok(done.rows_affected())
    }

    /// Store `mapping` for Deezer `id` of `kind`, replacing what was there.
    pub async fn record_deezer_mapping(
        &self,
        kind: DeezerKind,
        id: u64,
        mapping: &DeezerMapping,
    ) -> Result<(), DbError> {
        let id = i64::try_from(id)
            .map_err(|_| DbError::InvalidData(format!("invalid deezer id `{id}`")))?;
        sqlx::query(
            "INSERT INTO deezer_mapping (kind, deezer_id, mbid, method, checked_at, retry_after)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (kind, deezer_id) DO UPDATE SET
                 mbid = excluded.mbid, method = excluded.method,
                 checked_at = excluded.checked_at, retry_after = excluded.retry_after",
        )
        .bind(kind.as_str())
        .bind(id)
        .bind(mapping.mbid.map(|m| m.hyphenated().to_string()))
        .bind(mapping.method.as_str())
        .bind(ts(mapping.checked_at))
        .bind(mapping.retry_after.map(ts))
        .execute(self.pool())
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;

    use super::*;
    use crate::test_support::t0;

    const OK_COMPUTER: &str = "b1392450-e666-3926-a536-22c65f834433";
    const RADIOHEAD: &str = "a74b1b7f-71a5-4011-9441-d0b5e4122711";

    fn uuid(raw: &str) -> Uuid {
        Uuid::parse_str(raw).unwrap()
    }

    #[tokio::test]
    async fn mappings_are_stored_replaced_and_read_by_kind() {
        let db = Database::open_in_memory().await.unwrap();
        let now = t0();
        let found = DeezerMapping::found(uuid(OK_COMPUTER), MappingMethod::Url, now);
        db.record_deezer_mapping(DeezerKind::Album, 9000, &found)
            .await
            .unwrap();
        let missing =
            DeezerMapping::not_found(MappingMethod::Barcode, now, now + TimeDelta::days(14));
        db.record_deezer_mapping(DeezerKind::Album, 9001, &missing)
            .await
            .unwrap();
        db.record_deezer_mapping(
            DeezerKind::Artist,
            9000,
            &DeezerMapping::found(uuid(RADIOHEAD), MappingMethod::Credit, now),
        )
        .await
        .unwrap();

        let read = db
            .deezer_mappings(DeezerKind::Album, &[9000, 9001, 9002])
            .await
            .unwrap();
        assert_eq!(read.len(), 2);
        assert_eq!(read[&9000], found);
        assert_eq!(read[&9001], missing);
        assert!(read[&9000].holds_at(now + TimeDelta::days(400)));
        assert!(read[&9001].holds_at(now + TimeDelta::days(13)));
        assert!(!read[&9001].holds_at(now + TimeDelta::days(14)));

        // Found later: the row is replaced, its retry time gone.
        let later = now + TimeDelta::days(15);
        let now_found = DeezerMapping::found(uuid(OK_COMPUTER), MappingMethod::Barcode, later);
        db.record_deezer_mapping(DeezerKind::Album, 9001, &now_found)
            .await
            .unwrap();
        let read = db
            .deezer_mappings(DeezerKind::Album, &[9001])
            .await
            .unwrap();
        assert_eq!(read[&9001], now_found);

        // The search swap: found ones only, by kind.
        db.record_deezer_mapping(
            DeezerKind::Album,
            9003,
            &DeezerMapping::not_found(MappingMethod::Url, now, now + TimeDelta::days(1)),
        )
        .await
        .unwrap();
        let mbids = db.deezer_mbids(&[9000, 9003], &[9000, 7]).await.unwrap();
        assert_eq!(mbids.len(), 2);
        assert_eq!(mbids[&(DeezerKind::Album, 9000)], uuid(OK_COMPUTER));
        assert_eq!(mbids[&(DeezerKind::Artist, 9000)], uuid(RADIOHEAD));
        assert_eq!(db.deezer_mbids(&[], &[]).await.unwrap().len(), 0);
        let none = db.deezer_mappings(DeezerKind::Artist, &[]).await.unwrap();
        assert_eq!(none.len(), 0);
    }

    /// The reverse read for many MBIDs at once (artist pictures): the
    /// Deezer ID confirmed last for each, found mappings of the kind only.
    #[tokio::test]
    async fn many_mbids_read_back_their_latest_deezer_ids_at_once() {
        const OTHER: &str = "2d6b4ba0-0000-4000-8000-0000000000a1";
        let db = Database::open_in_memory().await.unwrap();
        let now = t0();
        let artist = uuid(RADIOHEAD);
        for (id, at) in [(399, now), (400, now + TimeDelta::days(2))] {
            db.record_deezer_mapping(
                DeezerKind::Artist,
                id,
                &DeezerMapping::found(artist, MappingMethod::Url, at),
            )
            .await
            .unwrap();
        }
        db.record_deezer_mapping(
            DeezerKind::Album,
            9000,
            &DeezerMapping::found(uuid(OTHER), MappingMethod::Url, now),
        )
        .await
        .unwrap();
        db.record_deezer_mapping(
            DeezerKind::Artist,
            401,
            &DeezerMapping::not_found(MappingMethod::Credit, now, now + TimeDelta::days(14)),
        )
        .await
        .unwrap();
        let ids = db
            .deezer_ids_of(DeezerKind::Artist, &[artist, uuid(OTHER)])
            .await
            .unwrap();
        assert_eq!(ids.len(), 1, "{ids:?}");
        assert_eq!(ids[&artist], 400);
        assert!(
            db.deezer_ids_of(DeezerKind::Artist, &[])
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn an_mbid_reads_back_its_latest_deezer_id_and_follows_merges() {
        let db = Database::open_in_memory().await.unwrap();
        let now = t0();
        let group = uuid(OK_COMPUTER);
        assert_eq!(
            db.deezer_id_of(DeezerKind::Album, group).await.unwrap(),
            None
        );
        // Two Deezer editions of one release group: the one confirmed last.
        for (id, at) in [(9000, now), (9001, now + TimeDelta::days(2)), (9002, now)] {
            db.record_deezer_mapping(
                DeezerKind::Album,
                id,
                &DeezerMapping::found(group, MappingMethod::Url, at),
            )
            .await
            .unwrap();
        }
        // Not found, and another kind, never answer.
        db.record_deezer_mapping(
            DeezerKind::Album,
            9003,
            &DeezerMapping::not_found(MappingMethod::Url, now, now + TimeDelta::days(1)),
        )
        .await
        .unwrap();
        assert_eq!(
            db.deezer_id_of(DeezerKind::Album, group).await.unwrap(),
            Some(9001)
        );
        assert_eq!(
            db.deezer_id_of(DeezerKind::Artist, group).await.unwrap(),
            None
        );

        // MusicBrainz merged the release group into another: every mapping
        // of it follows, confirmed now.
        let merged = uuid(RADIOHEAD);
        let later = now + TimeDelta::days(5);
        assert_eq!(
            db.remap_deezer_mbid(DeezerKind::Album, group, merged, later)
                .await
                .unwrap(),
            3
        );
        let read = db
            .deezer_mappings(DeezerKind::Album, &[9000, 9001, 9002])
            .await
            .unwrap();
        assert!(
            read.values()
                .all(|m| m.mbid == Some(merged) && m.checked_at == later)
        );
        // Deleted in MusicBrainz: the mappings go, so the next open maps
        // the Deezer album afresh.
        assert_eq!(
            db.forget_deezer_mbid(DeezerKind::Album, merged)
                .await
                .unwrap(),
            3
        );
        assert_eq!(
            db.deezer_id_of(DeezerKind::Album, merged).await.unwrap(),
            None
        );
        assert_eq!(
            db.deezer_mappings(DeezerKind::Album, &[9003])
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn the_table_refuses_half_mappings_and_bad_mbids() {
        let db = Database::open_in_memory().await.unwrap();
        let insert = |mbid: Option<&'static str>, retry: Option<&'static str>, id: i64| {
            sqlx::query(
                "INSERT INTO deezer_mapping (kind, deezer_id, mbid, method, checked_at, retry_after)
                 VALUES ('album', ?, ?, 'url', '2026-12-13T00:00:00.000Z', ?)",
            )
            .bind(id)
            .bind(mbid)
            .bind(retry)
        };
        // Found with a retry time, not found without one, an upper-case MBID,
        // a Deezer id of 0.
        for (mbid, retry, id) in [
            (Some(OK_COMPUTER), Some("2026-12-14T00:00:00.000Z"), 1),
            (None, None, 2),
            (Some("B1392450-E666-3926-A536-22C65F834433"), None, 3),
            (Some(OK_COMPUTER), None, 0),
        ] {
            assert!(
                insert(mbid, retry, id).execute(db.pool()).await.is_err(),
                "{mbid:?} {retry:?} {id}"
            );
        }
        insert(Some(OK_COMPUTER), None, 4)
            .execute(db.pool())
            .await
            .unwrap();
    }
}
