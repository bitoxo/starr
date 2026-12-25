//! What a member's plays add up to: hours by year and by hour of the week,
//! and the songs, albums and artists behind them. Computed from the plays on
//! every call, nothing is stored, so a figure is never older than the plays.
//!
//! `SQLite` knows no time zones. So the time a member listened is cut into
//! spans with a fixed offset first ([`TimeZone::spans`], two or three a
//! year), and every query goes through the plays span by span.

use std::collections::HashMap;

use chrono::{DateTime, Months, Utc};
use sqlx::SqliteConnection;
use starr_core::listening::{
    DescribedSong, Favourite, Heard, LocalDay, LocalSpan, Tally, TimeZone, reading,
};
use starr_core::missing::{MissingAlbum, choose};
use starr_core::plays::MIN_HEARD_MS;

use crate::plays::SOURCE_SPOTIFY;
use crate::{Database, DbError, missing_albums};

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

/// The `MusicBrainz` ID of a song's first single artist, where it surely is
/// that artist's: the first of IDs that pair with the names one by one, or
/// the only one where no single names were sent.
macro_rules! artist_mbid {
    () => {
        "CASE WHEN artist_names IS NULL THEN
             CASE WHEN json_array_length(artist_mbids) = 1 THEN artist_mbids ->> 0 END
         WHEN json_array_length(artist_names) = json_array_length(artist_mbids)
             THEN artist_mbids ->> 0
         END"
    };
}

/// One row per stored song, whose last play it names. The first of the single artists stands for all:
/// Spotify names only the main artist, a music server adds the guests.
const SONGS: &str = concat!(
    "WITH span AS MATERIALIZED (
         SELECT value ->> 2 AS first, value ->> 3 AS until FROM json_each(?4)
     ), heard AS MATERIALIZED (
         SELECT song_id, COUNT(*) AS plays, coalesce(SUM(ms_heard), 0) AS ms,
             COUNT(*) - COUNT(ms_heard) AS untimed, MAX(played_at) AS last
         FROM span CROSS JOIN play
         WHERE member_id = ?1 AND (source <> ?2 OR ms_heard >= ?3)
             AND played_at >= first AND played_at < until
         GROUP BY song_id
     )
     SELECT song_id, coalesce(artist_names ->> 0, artist), title, album, plays,
         ms + untimed * coalesce(duration_ms, 0), last, ",
    artist_mbid!(),
    " FROM heard CROSS JOIN song ON song.id = song_id"
);

/// Milliseconds by year for the songs in ?5, each with the number of its
/// artist. Goes through all plays once more, but groups only those of a few
/// artists: grouping every song by year would take longer. Without the type
/// from `CAST`, `SQLite` would look through all picked songs for every play.
const ARTIST_YEARS: &str = "WITH span AS MATERIALIZED (
         SELECT value ->> 0 AS year, value ->> 2 AS first, value ->> 3 AS until
         FROM json_each(?4)
     ), picked AS MATERIALIZED (
         SELECT CAST(value ->> 0 AS INTEGER) AS song, value ->> 1 AS artist
         FROM json_each(?5)
     )
     SELECT artist, year,
         coalesce(SUM(coalesce(ms_heard, (SELECT duration_ms FROM song WHERE id = song_id))), 0)
     FROM span CROSS JOIN play CROSS JOIN picked ON picked.song = song_id
     WHERE member_id = ?1 AND (source <> ?2 OR ms_heard >= ?3)
         AND played_at >= first AND played_at < until
     GROUP BY artist, year";

/// On how many days of the member's calendar each of the albums in ?5 was
/// played, which names their songs.
const ALBUM_DAYS: &str = "WITH span AS MATERIALIZED (
         SELECT value ->> 1 AS utc_offset, value ->> 2 AS first, value ->> 3 AS until
         FROM json_each(?4)
     ), picked AS MATERIALIZED (
         SELECT CAST(value ->> 0 AS INTEGER) AS song, value ->> 1 AS album
         FROM json_each(?5)
     )
     SELECT album, COUNT(DISTINCT (played_at + utc_offset) / 86400)
     FROM picked CROSS JOIN play ON play.song_id = picked.song
         CROSS JOIN span ON played_at >= first AND played_at < until
     WHERE member_id = ?1 AND (source <> ?2 OR ms_heard >= ?3)
     GROUP BY album";

/// Every play of one day, in order.
const DAY: &str = concat!(
    "SELECT played_at, coalesce(artist_names ->> 0, artist), title,
         coalesce(ms_heard, duration_ms, 0), ",
    artist_mbid!(),
    " FROM play JOIN song ON song.id = song_id
     WHERE member_id = ?1 AND (source <> ?2 OR ms_heard >= ?3)
         AND played_at >= ?4 AND played_at < ?5
     ORDER BY played_at, song_id"
);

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
    /// The artists heard longest, the first one most.
    pub artist_years: Vec<ArtistYears>,
    /// Songs played often, but not in the last two years; the most played
    /// first (see [`Tally::forgotten_songs`]).
    pub forgotten: Vec<Favourite>,
    /// Today's date in earlier years with plays on it, the latest first.
    pub on_this_day: Vec<DayHeard>,
    /// Albums the library does not have, each with the number of days it was
    /// played on; the most played first (see [`choose`]).
    pub missing: Vec<(MissingAlbum, u64)>,
}

/// What a summary is to name besides the totals.
#[derive(Debug, Clone, Copy)]
pub struct SummaryScope<'a> {
    /// At most so many of each.
    pub artists: usize,
    pub forgotten: usize,
    pub missing: usize,
    /// The music servers whose tracks say what the library has. Without any,
    /// nothing is missing.
    pub track_services: &'a [i64],
}

/// An artist's time by year.
#[derive(Clone, PartialEq, Eq)]
pub struct ArtistYears {
    pub name: String,
    /// Its `MusicBrainz` ID where known (see [`Favourite::artist_mbid`]).
    pub mbid: Option<String>,
    /// As many as [`ListeningSummary::years`], in the same order.
    pub milliseconds: Vec<u64>,
}

/// What was heard on one day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayHeard {
    pub year: i32,
    pub heard: Heard,
    pub first_played_at: DateTime<Utc>,
    pub last_played_at: DateTime<Utc>,
    /// The song played most.
    pub top: Favourite,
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

/// Names no artist, like [`FirstPlay`].
impl std::fmt::Debug for ArtistYears {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ArtistYears({:?})", self.milliseconds)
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
    /// All of a member's listening, counted by the years of `zone`, with
    /// what stands out in it as of `now`.
    pub async fn listening_summary(
        &self,
        member_id: i64,
        zone: &TimeZone,
        now: DateTime<Utc>,
        scope: SummaryScope<'_>,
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
        // Entries that do not count may be older or newer than those that do.
        let counted = |(_, heard): &(i32, Heard)| heard.plays > 0;
        years.truncate(years.iter().rposition(counted).map_or(0, |last| last + 1));
        years.drain(..years.iter().position(counted).unwrap_or(0));

        let first: Option<(i64, String, String)> = sqlx::query_as(FIRST_PLAY)
            .bind(member_id)
            .bind(SOURCE_SPOTIFY)
            .bind(MIN_HEARD_MS)
            .fetch_optional(&mut *tx)
            .await?;
        let songs: Vec<SongRow> = in_spans(&mut tx, SONGS, member_id, &spans, None).await?;
        let two_years_ago = now
            .checked_sub_months(Months::new(24))
            .map_or(i64::MIN, |then| then.timestamp());
        let stock = missing_albums::stock(&mut tx, member_id, scope.track_services).await?;
        let (artists, forgotten) = (scope.artists, scope.forgotten);
        let (mut summary, picked, missing) = off_thread(move || {
            let tally = tally(&songs);
            let missing = stock.map_or_else(Vec::new, |stock| stock.missing(&songs));
            let longest = tally.longest_artists(artists);
            let summary = ListeningSummary {
                songs: count(tally.song_count()),
                artists: count(tally.artist_count()),
                forgotten: tally.forgotten_songs(two_years_ago, forgotten),
                artist_years: longest
                    .iter()
                    .map(|artist| ArtistYears {
                        name: artist.name.clone(),
                        mbid: artist.artist_mbid.clone(),
                        milliseconds: vec![0; years.len()],
                    })
                    .collect(),
                years,
                ..ListeningSummary::default()
            };
            (summary, songs_of(&longest, &songs), missing)
        })
        .await?;

        let rows: Vec<(i64, i32, i64)> =
            in_spans(&mut tx, ARTIST_YEARS, member_id, &spans, Some(&picked)).await?;
        for (artist, year, milliseconds) in rows {
            let column = summary.years.iter().position(|(y, _)| *y == year);
            if let Some(cell) = usize::try_from(artist)
                .ok()
                .and_then(|artist| summary.artist_years.get_mut(artist))
                .zip(column)
                .and_then(|(artist, column)| artist.milliseconds.get_mut(column))
            {
                *cell = u64::try_from(milliseconds).unwrap_or_default();
            }
        }
        if let Some((first_year, _)) = summary.years.first() {
            for day in zone.this_day_before(now.timestamp(), *first_year) {
                summary
                    .on_this_day
                    .extend(day_heard(&mut tx, member_id, day).await?);
            }
        }
        let days = days_played(&mut tx, member_id, &spans, &missing).await?;
        summary.missing = choose(missing, &days, scope.missing);
        tx.commit().await?;

        for (_, heard) in &summary.years {
            summary.heard.add(*heard);
        }
        summary.first_play = first
            .map(|(at, artist, title)| {
                Ok::<_, DbError>(FirstPlay {
                    played_at: time(at)?,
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
        zone: &TimeZone,
        year: Option<i32>,
        limit: usize,
    ) -> Result<ListeningPeriod, DbError> {
        let mut tx = self.pool.begin().await?;
        let mut spans = spans(&mut tx, member_id, zone).await?;
        spans.retain(|span| year.is_none_or(|year| span.year == year));
        let rows: Vec<(i64, i64, i64)> =
            in_spans(&mut tx, HOURS_OF_WEEK, member_id, &spans, None).await?;
        let songs: Vec<SongRow> = in_spans(&mut tx, SONGS, member_id, &spans, None).await?;
        tx.commit().await?;

        let mut period = off_thread(move || {
            let tally = tally(&songs);
            ListeningPeriod {
                songs: tally.top_songs(limit),
                albums: tally.top_albums(limit),
                artists: tally.top_artists(limit),
                ..ListeningPeriod::default()
            }
        })
        .await?;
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

fn time(unix: i64) -> Result<DateTime<Utc>, DbError> {
    DateTime::from_timestamp(unix, 0)
        .ok_or_else(|| DbError::InvalidData("a play has an impossible time".to_owned()))
}

/// The spans from the member's first play to the last; none without plays.
async fn spans(
    conn: &mut SqliteConnection,
    member_id: i64,
    zone: &TimeZone,
) -> Result<Vec<LocalSpan>, DbError> {
    let (first, last): (Option<i64>, Option<i64>) = sqlx::query_as(PERIOD)
        .bind(member_id)
        .fetch_one(conn)
        .await?;
    Ok(first
        .zip(last)
        .map_or_else(Vec::new, |(first, last)| zone.spans(first, last)))
}

/// On how many days each of `albums` was played, in their order.
async fn days_played(
    conn: &mut SqliteConnection,
    member_id: i64,
    spans: &[LocalSpan],
    albums: &[MissingAlbum],
) -> Result<Vec<u64>, DbError> {
    let mut days = vec![0; albums.len()];
    if albums.is_empty() {
        return Ok(days);
    }
    let picked: Vec<(i64, usize)> = albums
        .iter()
        .enumerate()
        .flat_map(|(place, album)| album.song_ids.iter().map(move |song| (*song, place)))
        .collect();
    let rows: Vec<(i64, i64)> = in_spans(conn, ALBUM_DAYS, member_id, spans, Some(&picked)).await?;
    for (album, played_on) in rows {
        if let Some(cell) = usize::try_from(album).ok().and_then(|i| days.get_mut(i)) {
            *cell = u64::try_from(played_on).unwrap_or_default();
        }
    }
    Ok(days)
}

/// Runs [`HOURS_OF_WEEK`], [`SONGS`] or, with what they pick,
/// [`ARTIST_YEARS`] and [`ALBUM_DAYS`].
async fn in_spans<R>(
    conn: &mut SqliteConnection,
    sql: &'static str,
    member_id: i64,
    spans: &[LocalSpan],
    picked: Option<&[(i64, usize)]>,
) -> Result<Vec<R>, DbError>
where
    R: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow> + Send + Unpin,
{
    let spans: Vec<_> = spans
        .iter()
        .map(|span| (span.year, span.offset_seconds, span.from, span.until))
        .collect();
    let mut query = sqlx::query_as(sql)
        .bind(member_id)
        .bind(SOURCE_SPOTIFY)
        .bind(MIN_HEARD_MS)
        .bind(serde_json::to_string(&spans)?);
    if let Some(picked) = picked {
        query = query.bind(serde_json::to_string(picked)?);
    }
    Ok(query.fetch_all(conn).await?)
}

/// A row of [`SONGS`].
pub(crate) type SongRow = (
    i64,
    String,
    String,
    Option<String>,
    i64,
    i64,
    i64,
    Option<String>,
);

pub(crate) fn described(song: &SongRow) -> DescribedSong<'_> {
    let (_, artist, title, album, plays, milliseconds, last, artist_mbid) = song;
    DescribedSong {
        artist,
        artist_mbid: artist_mbid.as_deref(),
        title,
        album: album.as_deref(),
        heard: heard(*plays, *milliseconds),
        last_played_at: *last,
    }
}

fn tally(songs: &[SongRow]) -> Tally {
    let mut tally = Tally::default();
    for song in songs {
        tally.add(described(song));
    }
    tally
}

/// What a member heard from `from` until before `until` (Unix seconds), by
/// song.
pub(crate) async fn songs_between(
    conn: &mut SqliteConnection,
    member_id: i64,
    from: i64,
    until: i64,
) -> Result<Vec<SongRow>, DbError> {
    // The songs are not told apart by year or time of day.
    let span = LocalSpan {
        year: 0,
        offset_seconds: 0,
        from,
        until,
    };
    in_spans(conn, SONGS, member_id, &[span], None).await
}

/// The stored songs of these artists, each with the place of its artist in
/// the list.
fn songs_of(artists: &[Favourite], songs: &[SongRow]) -> Vec<(i64, usize)> {
    let places: HashMap<String, usize> = artists
        .iter()
        .enumerate()
        .map(|(place, artist)| (reading(&artist.name), place))
        .collect();
    songs
        .iter()
        .filter_map(|song| Some((song.0, *places.get(&reading(&song.1))?)))
        .collect()
}

/// Tens of thousands of songs take a while to add up.
pub(crate) async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, DbError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| DbError::InvalidData("adding up plays failed".to_owned()))
}

/// `None` for a day without plays.
async fn day_heard(
    conn: &mut SqliteConnection,
    member_id: i64,
    day: LocalDay,
) -> Result<Option<DayHeard>, DbError> {
    let plays: Vec<(i64, String, String, i64, Option<String>)> = sqlx::query_as(DAY)
        .bind(member_id)
        .bind(SOURCE_SPOTIFY)
        .bind(MIN_HEARD_MS)
        .bind(day.from)
        .bind(day.until)
        .fetch_all(conn)
        .await?;
    let mut tally = Tally::default();
    let mut total = Heard::default();
    for (at, artist, title, milliseconds, artist_mbid) in &plays {
        let heard = heard(1, *milliseconds);
        total.add(heard);
        tally.add(DescribedSong {
            artist,
            artist_mbid: artist_mbid.as_deref(),
            title,
            album: None,
            heard,
            last_played_at: *at,
        });
    }
    let (Some(first), Some(last), Some(top)) =
        (plays.first(), plays.last(), tally.top_songs(1).pop())
    else {
        return Ok(None);
    };
    Ok(Some(DayHeard {
        year: day.year,
        heard: total,
        first_played_at: time(first.0)?,
        last_played_at: time(last.0)?,
        top,
    }))
}

#[cfg(test)]
#[path = "play_insights_tests.rs"]
mod tests;
