//! What a member's plays add up to: hours by year and by hour of the week,
//! and the songs, albums and artists behind them. Computed from the plays on
//! every call, nothing is stored, so a figure is never older than the plays.
//!
//! `SQLite` knows no time zones. So the time a member listened is cut into
//! spans with a fixed offset first ([`TimeZone::spans`], two or three a
//! year), and every query goes through the plays span by span.

use chrono::{DateTime, Utc};
use sqlx::SqliteConnection;
use starr_core::listening::{DescribedSong, Favourite, Heard, LocalSpan, Tally, TimeZone};
use starr_core::plays::MIN_HEARD_MS;

use crate::plays::SOURCE_SPOTIFY;
use crate::{Database, DbError};

// What counts, in every query: an entry from Spotify (?2) heard for at least
// ?3 milliseconds; a music server reports only what it counts itself. A song
// is looked up for its length only where the time heard is not known.
//
// Grouping is what takes time here, not reading the plays: grouped columns
// are kept few and narrow.

/// One range of the primary key, without grouping.
const SPAN_TOTAL: &str = "SELECT COUNT(*),
         coalesce(SUM(coalesce(ms_heard, (SELECT duration_ms FROM song WHERE id = song_id))), 0)
     FROM play WHERE member_id = ?1 AND (source <> ?2 OR ms_heard >= ?3)
         AND played_at >= ?4 AND played_at < ?5";

/// Plays and milliseconds by hour of the week, 0 being the first one on
/// Monday: 1970-01-01 was a Thursday, 72 hours later.
///
/// `CROSS JOIN` keeps the order: each span is one range of the primary key.
const HOURS_OF_WEEK: &str = "WITH span AS MATERIALIZED (
         SELECT value ->> 1 AS utc_offset, value ->> 2 AS first, value ->> 3 AS until
         FROM json_each(?4)
     )
     SELECT ((played_at + utc_offset) / 3600 + 72) % 168 AS hour, COUNT(*),
         coalesce(SUM(coalesce(ms_heard, (SELECT duration_ms FROM song WHERE id = song_id))), 0)
     FROM span CROSS JOIN play
     WHERE member_id = ?1 AND (source <> ?2 OR ms_heard >= ?3)
         AND played_at >= first AND played_at < until
     GROUP BY hour";

/// One row per stored song. The first of the single artists stands for all:
/// Spotify names only the main artist, a music server adds the guests.
const SONGS: &str = "WITH span AS MATERIALIZED (
         SELECT value ->> 2 AS first, value ->> 3 AS until FROM json_each(?4)
     ), heard AS MATERIALIZED (
         SELECT song_id, COUNT(*) AS plays, coalesce(SUM(ms_heard), 0) AS ms,
             COUNT(*) - COUNT(ms_heard) AS untimed
         FROM span CROSS JOIN play
         WHERE member_id = ?1 AND (source <> ?2 OR ms_heard >= ?3)
             AND played_at >= first AND played_at < until
         GROUP BY song_id
     )
     SELECT coalesce(artist_names ->> 0, artist), title, album, plays,
         ms + untimed * coalesce(duration_ms, 0)
     FROM heard CROSS JOIN song ON song.id = song_id";

const FIRST_PLAY: &str = "SELECT played_at, artist, title FROM play JOIN song ON song.id = song_id
     WHERE member_id = ?1 AND (source <> ?2 OR ms_heard >= ?3)
     ORDER BY played_at, song_id LIMIT 1";

const PERIOD: &str = "SELECT
     (SELECT MIN(played_at) FROM play WHERE member_id = ?1),
     (SELECT MAX(played_at) FROM play WHERE member_id = ?1)";

/// A member's whole history in figures.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListeningSummary {
    pub heard: Heard,
    pub songs: u64,
    pub artists: u64,
    /// `None` without a play that counts.
    pub first_play: Option<FirstPlay>,
    /// Every year from the first with a play to the last, in order.
    pub years: Vec<(i32, Heard)>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct FirstPlay {
    pub played_at: DateTime<Utc>,
    pub artist: String,
    pub title: String,
}

/// Names no song: what a member listens to stays out of logs.
impl std::fmt::Debug for FirstPlay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FirstPlay(..)")
    }
}

/// What was played most in a period, and when.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListeningPeriod {
    pub songs: Vec<Favourite>,
    pub albums: Vec<Favourite>,
    pub artists: Vec<Favourite>,
    /// By weekday (Monday first) and hour of the day.
    pub week: [[Heard; 24]; 7],
}

impl Database {
    /// All of a member's listening, counted by the years of `zone`.
    pub async fn listening_summary(
        &self,
        member_id: i64,
        zone: TimeZone,
    ) -> Result<ListeningSummary, DbError> {
        // One snapshot for all queries, whatever is imported meanwhile.
        let mut tx = self.pool.begin().await?;
        let spans = spans(&mut tx, member_id, zone).await?;
        let mut years: Vec<(i32, Heard)> = Vec::new();
        for span in &spans {
            let (plays, milliseconds): (i64, i64) = sqlx::query_as(SPAN_TOTAL)
                .bind(member_id)
                .bind(SOURCE_SPOTIFY)
                .bind(MIN_HEARD_MS)
                .bind(span.from)
                .bind(span.until)
                .fetch_one(&mut *tx)
                .await?;
            let heard = heard(plays, milliseconds);
            match years.iter_mut().find(|(year, _)| *year == span.year) {
                Some((_, total)) => total.add(heard),
                None => years.push((span.year, heard)),
            }
        }
        let first: Option<(i64, String, String)> = sqlx::query_as(FIRST_PLAY)
            .bind(member_id)
            .bind(SOURCE_SPOTIFY)
            .bind(MIN_HEARD_MS)
            .fetch_optional(&mut *tx)
            .await?;
        let tally = tally(&mut tx, member_id, &spans).await?;
        tx.commit().await?;

        // Entries that do not count may be older or newer than those that do.
        let counted = |(_, heard): &(i32, Heard)| heard.plays > 0;
        years.truncate(years.iter().rposition(counted).map_or(0, |last| last + 1));
        years.drain(..years.iter().position(counted).unwrap_or(0));
        let mut summary = ListeningSummary {
            songs: count(tally.song_count()),
            artists: count(tally.artist_count()),
            years,
            ..ListeningSummary::default()
        };
        for (_, heard) in &summary.years {
            summary.heard.add(*heard);
        }
        summary.first_play = first
            .map(|(at, artist, title)| {
                let played_at = DateTime::from_timestamp(at, 0).ok_or_else(|| {
                    DbError::InvalidData("a play has an impossible time".to_owned())
                })?;
                Ok::<_, DbError>(FirstPlay {
                    played_at,
                    artist,
                    title,
                })
            })
            .transpose()?;
        Ok(summary)
    }

    /// What a member played most and when, in one `year` of `zone` or in all
    /// of them: at most `limit` songs, albums and artists each.
    pub async fn listening_period(
        &self,
        member_id: i64,
        zone: TimeZone,
        year: Option<i32>,
        limit: usize,
    ) -> Result<ListeningPeriod, DbError> {
        let mut tx = self.pool.begin().await?;
        let mut spans = spans(&mut tx, member_id, zone).await?;
        spans.retain(|span| year.is_none_or(|year| span.year == year));
        let rows: Vec<(i64, i64, i64)> =
            in_spans(&mut tx, HOURS_OF_WEEK, member_id, &spans).await?;
        let tally = tally(&mut tx, member_id, &spans).await?;
        tx.commit().await?;

        let mut period = ListeningPeriod {
            songs: tally.top_songs(limit),
            albums: tally.top_albums(limit),
            artists: tally.top_artists(limit),
            ..ListeningPeriod::default()
        };
        for (hour, plays, milliseconds) in rows {
            if let Some(cell) = usize::try_from(hour)
                .ok()
                .and_then(|hour| period.week.as_flattened_mut().get_mut(hour))
            {
                *cell = heard(plays, milliseconds);
            }
        }
        Ok(period)
    }
}

fn heard(plays: i64, milliseconds: i64) -> Heard {
    Heard {
        plays: u64::try_from(plays).unwrap_or_default(),
        milliseconds: u64::try_from(milliseconds).unwrap_or_default(),
    }
}

fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// The spans from the member's first play to the last; none without plays.
async fn spans(
    conn: &mut SqliteConnection,
    member_id: i64,
    zone: TimeZone,
) -> Result<Vec<LocalSpan>, DbError> {
    let (first, last): (Option<i64>, Option<i64>) = sqlx::query_as(PERIOD)
        .bind(member_id)
        .fetch_one(conn)
        .await?;
    Ok(first
        .zip(last)
        .map(|(first, last)| zone.spans(first, last))
        .unwrap_or_default())
}

/// Runs [`HOURS_OF_WEEK`] or [`SONGS`].
async fn in_spans<R>(
    conn: &mut SqliteConnection,
    sql: &'static str,
    member_id: i64,
    spans: &[LocalSpan],
) -> Result<Vec<R>, DbError>
where
    R: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow> + Send + Unpin,
{
    let spans: Vec<_> = spans
        .iter()
        .map(|span| (span.year, span.offset_seconds, span.from, span.until))
        .collect();
    Ok(sqlx::query_as(sql)
        .bind(member_id)
        .bind(SOURCE_SPOTIFY)
        .bind(MIN_HEARD_MS)
        .bind(serde_json::to_string(&spans)?)
        .fetch_all(conn)
        .await?)
}

async fn tally(
    conn: &mut SqliteConnection,
    member_id: i64,
    spans: &[LocalSpan],
) -> Result<Tally, DbError> {
    type Row = (String, String, Option<String>, i64, i64);
    let rows: Vec<Row> = in_spans(conn, SONGS, member_id, spans).await?;
    // Tens of thousands of songs take a while to add up.
    tokio::task::spawn_blocking(move || {
        let mut tally = Tally::default();
        for (artist, title, album, plays, milliseconds) in &rows {
            tally.add(DescribedSong {
                artist,
                title,
                album: album.as_deref(),
                heard: heard(*plays, *milliseconds),
            });
        }
        tally
    })
    .await
    .map_err(|_| DbError::InvalidData("adding up plays failed".to_owned()))
}

#[cfg(test)]
#[path = "play_insights_tests.rs"]
mod tests;
