//! The tracks of the household's music servers, and which of them a heard
//! song is (`tracks.sync`).
//!
//! Only that job writes tracks, one run at a time, so what it read stays true
//! until it writes. Building mixes matches songs heard for the first time as
//! well. Both write in short transactions, each of which leaves a
//! usable state behind. Errors and logs never carry a track or a song.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sqlx::SqliteConnection;
use starr_core::matching::{self, Match, Method};
use starr_core::plays::Song;
use starr_core::tracks::Track;

use crate::plays::json_list;
use crate::{Database, DbError, parse_ts, ts};

/// A track with its row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredTrack {
    pub id: i64,
    pub track: Track,
    pub absence: Absence,
}

/// Since when a track is not listed any more.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Absence {
    /// Complete listings in a row without it.
    pub missing_runs: u32,
    /// The first of them.
    pub missing_since: Option<DateTime<Utc>>,
    pub gone_since: Option<DateTime<Utc>>,
}

/// A track to write: a new one, or what a known row is now.
#[derive(Debug, Clone, Copy)]
pub struct TrackWrite<'a> {
    pub id: Option<i64>,
    pub track: &'a Track,
}

/// How far `tracks.sync` is with a service.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrackListing {
    /// When its tracks were last read to the end.
    pub listed_at: Option<DateTime<Utc>>,
    /// When the last listing without a gap began.
    pub completed_at: Option<DateTime<Utc>>,
    /// Every song was matched against the tracks as they are, by the rules
    /// of this build; only songs heard since are left.
    pub matched: bool,
}

/// Which songs [`Database::match_songs`] looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Songs {
    All,
    /// Those never looked at on this service.
    New,
}

/// Songs and their plays that were recognised in one way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MatchCount {
    pub songs: u64,
    pub plays: u64,
}

/// What became of all songs on one service, as sums over all members.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MatchTotals {
    /// In the order of [`Method::ALL`].
    pub matched: [MatchCount; Method::ALL.len()],
    pub unmatched: MatchCount,
}

macro_rules! track_columns {
    () => {
        "id, remote_id, library_id, path, artist, title, album, track_number, duration_ms,
         recording_mbid, release_mbid, release_group_mbid, artist_names, disc_number,
         album_artist, year, genres, compilation, file, missing_runs, missing_since,
         gone_since"
    };
}

#[derive(sqlx::FromRow)]
struct TrackRow {
    id: i64,
    remote_id: String,
    library_id: String,
    path: String,
    artist: String,
    title: String,
    album: Option<String>,
    track_number: Option<u32>,
    duration_ms: Option<u32>,
    recording_mbid: Option<String>,
    release_mbid: Option<String>,
    release_group_mbid: Option<String>,
    artist_names: Option<String>,
    disc_number: Option<u32>,
    album_artist: Option<String>,
    year: Option<u32>,
    genres: Option<String>,
    compilation: bool,
    file: Option<String>,
    missing_runs: u32,
    missing_since: Option<String>,
    gone_since: Option<String>,
}

fn list<T: serde::de::DeserializeOwned>(json: Option<&str>) -> Result<Vec<T>, DbError> {
    Ok(json
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default())
}

impl TryFrom<TrackRow> for StoredTrack {
    type Error = DbError;

    fn try_from(row: TrackRow) -> Result<Self, DbError> {
        let time = |at: Option<String>| at.as_deref().map(parse_ts).transpose();
        Ok(Self {
            id: row.id,
            track: Track {
                remote_id: row.remote_id,
                library_id: row.library_id,
                path: row.path,
                song: Song {
                    artist: row.artist,
                    title: row.title,
                    album: row.album,
                    track_number: row.track_number,
                    duration_ms: row.duration_ms,
                    recording_mbid: row.recording_mbid,
                    release_mbid: row.release_mbid,
                    release_group_mbid: row.release_group_mbid,
                    artist_names: list(row.artist_names.as_deref())?,
                    artist_mbids: Vec::new(),
                },
                disc_number: row.disc_number,
                album_artist: row.album_artist,
                year: row.year,
                genres: list(row.genres.as_deref())?,
                compilation: row.compilation,
                file: row.file,
            },
            absence: Absence {
                missing_runs: row.missing_runs,
                missing_since: time(row.missing_since)?,
                gone_since: time(row.gone_since)?,
            },
        })
    }
}

#[derive(sqlx::FromRow)]
struct SongRow {
    id: i64,
    artist: String,
    title: String,
    album: Option<String>,
    track_number: Option<u32>,
    duration_ms: Option<u32>,
    recording_mbid: Option<String>,
    release_mbid: Option<String>,
    release_group_mbid: Option<String>,
    artist_names: Option<String>,
    track_id: Option<i64>,
    method: Option<i64>,
    looked_at: bool,
}

/// The next songs after an id, with what they are matched to.
const SONGS: &str = "SELECT s.id, s.artist, s.title, s.album, s.track_number, s.duration_ms,
         s.recording_mbid, s.release_mbid, s.release_group_mbid, s.artist_names,
         m.track_id, m.method, m.song_id IS NOT NULL AS looked_at
     FROM song s
     LEFT JOIN song_track m ON m.service_instance_id = ?1 AND m.song_id = s.id
     WHERE s.id > ?2 AND (?3 OR m.song_id IS NULL)
     ORDER BY s.id LIMIT ?4";

const STORE_MATCH: &str = "INSERT INTO song_track (service_instance_id, song_id, track_id, method)
     VALUES (?, ?, ?, ?)
     ON CONFLICT (service_instance_id, song_id) DO UPDATE SET
         track_id = excluded.track_id, method = excluded.method";

const INSERT_TRACK: &str = "INSERT INTO track (service_instance_id, remote_id, library_id, path,
         artist, title, album, track_number, duration_ms, recording_mbid, release_mbid,
         release_group_mbid, artist_names, disc_number, album_artist, year, genres, compilation,
         file)
     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)";

/// The same parameters as [`INSERT_TRACK`], then the row's id.
const UPDATE_TRACK: &str = "UPDATE track SET
         remote_id = ?2, library_id = ?3, path = ?4, artist = ?5, title = ?6, album = ?7,
         track_number = ?8, duration_ms = ?9, recording_mbid = ?10, release_mbid = ?11,
         release_group_mbid = ?12, artist_names = ?13, disc_number = ?14, album_artist = ?15,
         year = ?16, genres = ?17, compilation = ?18, file = ?19,
         missing_runs = 0, missing_since = NULL, gone_since = NULL
     WHERE service_instance_id = ?1 AND id = ?20";

/// Plays per way of recognising, 0 for none.
const MATCH_TOTALS: &str = "SELECT coalesce(method, 0), COUNT(*), coalesce(SUM(plays), 0) FROM (
         SELECT m.method, (SELECT COUNT(*) FROM play WHERE play.song_id = m.song_id) AS plays
         FROM song_track m WHERE m.service_instance_id = ?)
     GROUP BY 1";

async fn service_exists(conn: &mut SqliteConnection, service_id: i64) -> Result<bool, DbError> {
    let (exists,): (bool,) =
        sqlx::query_as("SELECT EXISTS (SELECT 1 FROM service_instance WHERE id = ?)")
            .bind(service_id)
            .fetch_one(conn)
            .await?;
    Ok(exists)
}

/// The tracks are no longer those the songs were matched against.
async fn tracks_changed(conn: &mut SqliteConnection, service_id: i64) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO track_listing (service_instance_id) VALUES (?)
         ON CONFLICT (service_instance_id) DO UPDATE SET matched_rules = 0",
    )
    .bind(service_id)
    .execute(conn)
    .await?;
    Ok(())
}

impl Database {
    /// Whether any member's play is stored: without one nothing needs the
    /// tracks.
    pub async fn has_songs(&self) -> Result<bool, DbError> {
        let (found,): (bool,) = sqlx::query_as("SELECT EXISTS (SELECT 1 FROM song)")
            .fetch_one(&self.pool)
            .await?;
        Ok(found)
    }

    /// How far `tracks.sync` is with a service; nothing yet for an unknown
    /// one.
    pub async fn track_listing(&self, service_id: i64) -> Result<TrackListing, DbError> {
        let row: Option<(Option<String>, Option<String>, i64)> = sqlx::query_as(
            "SELECT listed_at, completed_at, matched_rules FROM track_listing WHERE service_instance_id = ?",
        )
        .bind(service_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((listed_at, completed_at, rules)) = row else {
            return Ok(TrackListing::default());
        };
        Ok(TrackListing {
            listed_at: listed_at.as_deref().map(parse_ts).transpose()?,
            completed_at: completed_at.as_deref().map(parse_ts).transpose()?,
            matched: rules == i64::from(matching::RULES),
        })
    }

    /// The service's tracks were read to the end, from `now` on; `complete`:
    /// without a gap. Playlists that wait for that are looked at again. False
    /// if the service was deleted.
    pub async fn finish_track_listing(
        &self,
        service_id: i64,
        now: DateTime<Utc>,
        complete: bool,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let written = sqlx::query(
            "INSERT INTO track_listing (service_instance_id, listed_at, completed_at)
             SELECT id, ?1, iif(?3, ?1, NULL) FROM service_instance WHERE id = ?2
             ON CONFLICT (service_instance_id) DO UPDATE SET listed_at = excluded.listed_at,
                 completed_at = coalesce(excluded.completed_at, completed_at)",
        )
        .bind(ts(now))
        .bind(service_id)
        .bind(complete)
        .execute(&mut *tx)
        .await?;
        if complete {
            sqlx::query(
                "UPDATE mix_target SET check_after = ?1
                 WHERE service_instance_id = ?2 AND differs_since < ?1 AND check_after > ?1",
            )
            .bind(ts(now))
            .bind(service_id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(written.rows_affected() == 1)
    }

    /// The known tracks of a service with these IDs of the server.
    pub async fn tracks_by_remote_id(
        &self,
        service_id: i64,
        remote_ids: &[String],
    ) -> Result<HashMap<String, StoredTrack>, DbError> {
        let rows: Vec<TrackRow> = sqlx::query_as(concat!(
            "SELECT ",
            track_columns!(),
            " FROM track WHERE service_instance_id = ?
                 AND remote_id IN (SELECT value FROM json_each(?))"
        ))
        .bind(service_id)
        .bind(serde_json::to_string(remote_ids)?)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| Ok((row.remote_id.clone(), row.try_into()?)))
            .collect()
    }

    /// The row and the server's ID of every track of a service, gone ones
    /// included.
    pub async fn track_ids(&self, service_id: i64) -> Result<Vec<(i64, String)>, DbError> {
        let rows = sqlx::query_as("SELECT id, remote_id FROM track WHERE service_instance_id = ?")
            .bind(service_id)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows)
    }

    /// The tracks with these row ids, by id.
    pub async fn tracks_by_id(&self, ids: &[i64]) -> Result<Vec<StoredTrack>, DbError> {
        let rows: Vec<TrackRow> = sqlx::query_as(concat!(
            "SELECT ",
            track_columns!(),
            " FROM track WHERE id IN (SELECT value FROM json_each(?)) ORDER BY id"
        ))
        .bind(serde_json::to_string(ids)?)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    /// The next `limit` tracks of a service after row `after` that are not
    /// gone, by id.
    pub async fn present_tracks(
        &self,
        service_id: i64,
        after: i64,
        limit: u32,
    ) -> Result<Vec<StoredTrack>, DbError> {
        // `+`: by row id, not through the index on the service, which would
        // have to sort.
        let rows: Vec<TrackRow> = sqlx::query_as(concat!(
            "SELECT ",
            track_columns!(),
            " FROM track WHERE id > ? AND +service_instance_id = ? AND gone_since IS NULL
             ORDER BY id LIMIT ?"
        ))
        .bind(after)
        .bind(service_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    /// Write tracks that were listed, in one transaction; songs are to be
    /// matched again. False, and nothing written, if the service was deleted.
    pub async fn store_tracks(
        &self,
        service_id: i64,
        tracks: &[TrackWrite<'_>],
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        if !service_exists(&mut tx, service_id).await? {
            return Ok(false);
        }
        for TrackWrite { id, track } in tracks {
            let sql = if id.is_some() {
                UPDATE_TRACK
            } else {
                INSERT_TRACK
            };
            let genres = (!track.genres.is_empty())
                .then(|| serde_json::to_string(&track.genres))
                .transpose()?;
            let query = sqlx::query(sql)
                .bind(service_id)
                .bind(&track.remote_id)
                .bind(&track.library_id)
                .bind(&track.path)
                .bind(&track.song.artist)
                .bind(&track.song.title)
                .bind(&track.song.album)
                .bind(track.song.track_number)
                .bind(track.song.duration_ms)
                .bind(&track.song.recording_mbid)
                .bind(&track.song.release_mbid)
                .bind(&track.song.release_group_mbid)
                .bind(json_list(&track.song.artist_names)?)
                .bind(track.disc_number)
                .bind(&track.album_artist)
                .bind(track.year)
                .bind(genres)
                .bind(track.compilation)
                .bind(&track.file);
            match id {
                Some(id) => query.bind(id),
                None => query,
            }
            .execute(&mut *tx)
            .await?;
        }
        tracks_changed(&mut tx, service_id).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Write since when these tracks (by row id) are missing, in one
    /// transaction. Once one is gone, songs are to be matched again.
    pub async fn store_track_absences(
        &self,
        service_id: i64,
        absences: &[(i64, Absence)],
    ) -> Result<(), DbError> {
        let mut tx = self.begin_write().await?;
        for (id, absence) in absences {
            sqlx::query(
                "UPDATE track SET missing_runs = ?, missing_since = ?, gone_since = ?
                 WHERE id = ? AND service_instance_id = ?",
            )
            .bind(absence.missing_runs)
            .bind(absence.missing_since.map(ts))
            .bind(absence.gone_since.map(ts))
            .bind(id)
            .bind(service_id)
            .execute(&mut *tx)
            .await?;
        }
        if absences.iter().any(|(_, a)| a.gone_since.is_some())
            && service_exists(&mut tx, service_id).await?
        {
            tracks_changed(&mut tx, service_id).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Match the next `limit` songs after song `after` with `find`, in one
    /// transaction: a song that is deleted meanwhile cannot leave its match
    /// to another one. Returns the last song looked at, `None` when there was
    /// none left or the service was deleted.
    pub async fn match_songs(
        &self,
        service_id: i64,
        which: Songs,
        after: i64,
        limit: u32,
        find: impl Fn(&Song) -> Option<Match> + Send,
    ) -> Result<Option<i64>, DbError> {
        let mut tx = self.begin_write().await?;
        if !service_exists(&mut tx, service_id).await? {
            return Ok(None);
        }
        let rows: Vec<SongRow> = sqlx::query_as(SONGS)
            .bind(service_id)
            .bind(after)
            .bind(which == Songs::All)
            .bind(limit)
            .fetch_all(&mut *tx)
            .await?;
        let last = rows.last().map(|row| row.id);
        for row in rows {
            let found = find(&Song {
                artist: row.artist,
                title: row.title,
                album: row.album,
                track_number: row.track_number,
                duration_ms: row.duration_ms,
                recording_mbid: row.recording_mbid,
                release_mbid: row.release_mbid,
                release_group_mbid: row.release_group_mbid,
                artist_names: list(row.artist_names.as_deref())?,
                artist_mbids: Vec::new(),
            });
            let track = found.map(|m| m.track);
            let method = found.map(|m| i64::from(m.method.number()));
            if row.looked_at && (row.track_id, row.method) == (track, method) {
                continue;
            }
            sqlx::query(STORE_MATCH)
                .bind(service_id)
                .bind(row.id)
                .bind(track)
                .bind(method)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(last)
    }

    /// Every song was matched against the service's tracks as they are.
    pub async fn finish_matching(&self, service_id: i64) -> Result<(), DbError> {
        sqlx::query("UPDATE track_listing SET matched_rules = ? WHERE service_instance_id = ?")
            .bind(matching::RULES)
            .bind(service_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Whether a song was never looked at on this service.
    pub async fn has_unmatched_songs(&self, service_id: i64) -> Result<bool, DbError> {
        let (found,): (bool,) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM song WHERE NOT EXISTS (
                 SELECT 1 FROM song_track m WHERE m.service_instance_id = ? AND m.song_id = song.id))",
        )
        .bind(service_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(found)
    }

    /// How many songs, and plays of them, are on a service.
    pub async fn match_totals(&self, service_id: i64) -> Result<MatchTotals, DbError> {
        let rows: Vec<(i64, i64, i64)> = sqlx::query_as(MATCH_TOTALS)
            .bind(service_id)
            .fetch_all(&self.pool)
            .await?;
        let mut totals = MatchTotals::default();
        for (method, songs, plays) in rows {
            let count = if method == 0 {
                Some(&mut totals.unmatched)
            } else {
                // One a newer release added counts nowhere.
                Method::ALL
                    .iter()
                    .position(|m| i64::from(m.number()) == method)
                    .map(|i| &mut totals.matched[i])
            };
            if let Some(count) = count {
                count.songs = u64::try_from(songs).unwrap_or_default();
                count.plays = u64::try_from(plays).unwrap_or_default();
            }
        }
        Ok(totals)
    }
}

#[cfg(test)]
#[path = "tracks_tests.rs"]
pub(crate) mod tests;
