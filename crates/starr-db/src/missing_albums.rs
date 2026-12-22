//! What is needed to tell which albums a member often played are missing in
//! the household's library ([`starr_core::missing`]); part of
//! [`crate::play_insights`]. Nothing here asks anybody outside Starr.

use std::collections::HashMap;

use sqlx::SqliteConnection;
use starr_core::matching;
use starr_core::missing::{HeardSong, MissingAlbum, OwnedTrack, Presence, Settled, missing_albums};

use crate::DbError;
use crate::play_insights::SongRow;

/// The most albums whose days are counted; a few of them are named.
const CANDIDATES: usize = 100;

/// Whether the services' tracks were ever listed to the end, and whether
/// every song was matched against them as they are.
const LISTINGS: &str = "SELECT l.listed_at IS NOT NULL, coalesce(l.matched_rules, 0) = ?2
     FROM json_each(?1) s LEFT JOIN track_listing l ON l.service_instance_id = s.value";

/// For each song on how many of the services it was looked for and found.
const LOOKED_FOR: &str = "SELECT song_id, COUNT(*), COUNT(track_id) FROM song_track
     WHERE service_instance_id IN (SELECT value FROM json_each(?)) GROUP BY song_id";

const TRACKS: &str = "SELECT artist, album_artist, title, album FROM track
     WHERE service_instance_id IN (SELECT value FROM json_each(?)) AND gone_since IS NULL";

/// Albums the member asked for, and those somebody got or is about to get:
/// by both names an artist can have there, and whether the album is here or
/// can still come.
const REQUESTED: &str = "SELECT artist, credit, title, acquired OR coalesce(open, 0) FROM (
         SELECT artist.title AS artist, album.metadata ->> 'artistCredit' AS credit, album.title,
             EXISTS (SELECT 1 FROM acquisition a WHERE a.catalog_item_id = album.id
                         AND a.state NOT IN ('failed', 'cancelled')) AS acquired,
             (SELECT MAX(i.decision = 'pending_approval') FROM request_item i
              WHERE i.catalog_item_id = album.id AND i.member_id = ?) AS open
         FROM catalog_item album JOIN catalog_item artist ON artist.id = album.parent_id
         WHERE album.kind = 'album')
     WHERE acquired OR open IS NOT NULL";

/// Albums only the household's other music servers have. Their artist is not
/// known, so the title has to do; where a listed server has the same album,
/// its tracks say more.
const ELSEWHERE: &str = "SELECT DISTINCT i.title FROM inventory i
     JOIN service_role r ON r.service_instance_id = i.service_instance_id
         AND r.kind = 'consume' AND r.category = 'music'
     WHERE i.kind = 'album' AND i.gone_since IS NULL
         AND i.service_instance_id NOT IN (SELECT value FROM json_each(?1))
         AND NOT EXISTS (SELECT 1 FROM inventory listed
                         WHERE listed.service_instance_id IN (SELECT value FROM json_each(?1))
                             AND listed.natural_key = i.natural_key
                             AND listed.gone_since IS NULL)";

/// What the household has and gets.
pub(crate) struct Stock {
    services: usize,
    matched: bool,
    looked_for: HashMap<i64, (usize, usize)>,
    tracks: Vec<(String, Option<String>, String, Option<String>)>,
    settled: Settled,
}

/// `None` without a service, and before the tracks of all `services` were
/// listed once: nobody knows then what is missing.
pub(crate) async fn stock(
    conn: &mut SqliteConnection,
    member_id: i64,
    services: &[i64],
) -> Result<Option<Stock>, DbError> {
    let ids = serde_json::to_string(services)?;
    let listings: Vec<(bool, bool)> = sqlx::query_as(LISTINGS)
        .bind(&ids)
        .bind(matching::RULES)
        .fetch_all(&mut *conn)
        .await?;
    if listings.is_empty() || listings.iter().any(|(listed, _)| !listed) {
        return Ok(None);
    }
    let looked_for: Vec<(i64, i64, i64)> = sqlx::query_as(LOOKED_FOR)
        .bind(&ids)
        .fetch_all(&mut *conn)
        .await?;
    let count = |n| usize::try_from(n).unwrap_or_default();
    let tracks = sqlx::query_as(TRACKS)
        .bind(&ids)
        .fetch_all(&mut *conn)
        .await?;
    let requested: Vec<(String, Option<String>, String, bool)> = sqlx::query_as(REQUESTED)
        .bind(member_id)
        .fetch_all(&mut *conn)
        .await?;
    let elsewhere: Vec<(String,)> = sqlx::query_as(ELSEWHERE).bind(&ids).fetch_all(conn).await?;
    let mut settled = Settled {
        elsewhere: elsewhere.into_iter().map(|(title,)| title).collect(),
        ..Settled::default()
    };
    for (artist, credit, title, comes) in requested {
        let albums = if comes {
            &mut settled.coming
        } else {
            &mut settled.refused
        };
        if let Some(credit) = credit {
            albums.push((credit, title.clone()));
        }
        albums.push((artist, title));
    }
    Ok(Some(Stock {
        services: listings.len(),
        matched: listings.iter().all(|(_, matched)| *matched),
        looked_for: looked_for
            .into_iter()
            .map(|(song, looked, found)| (song, (count(looked), count(found))))
            .collect(),
        tracks,
        settled,
    }))
}

impl Stock {
    /// The albums that may be named, the most played first. None while the
    /// member's songs are still matched for the first time. That looks the
    /// same as matching anew after tracks changed, with a song heard since:
    /// then there are none for as long as that takes.
    pub(crate) fn missing(&self, songs: &[SongRow]) -> Vec<MissingAlbum> {
        let heard: Vec<HeardSong<'_>> = songs
            .iter()
            .map(|(id, artist, title, album, plays, _, last, _)| HeardSong {
                id: *id,
                artist,
                title,
                album: album.as_deref(),
                plays: u64::try_from(*plays).unwrap_or_default(),
                last_played_at: *last,
                presence: self.presence(*id),
            })
            .collect();
        let unknown = |song: &HeardSong<'_>| song.presence == Presence::Unknown;
        if !self.matched && heard.iter().any(unknown) {
            return Vec::new();
        }
        let tracks: Vec<OwnedTrack<'_>> = self
            .tracks
            .iter()
            .map(|(artist, album_artist, title, album)| OwnedTrack {
                artist,
                album_artist: album_artist.as_deref(),
                title,
                album: album.as_deref(),
            })
            .collect();
        let mut missing = missing_albums(&heard, &tracks, &self.settled);
        missing.truncate(CANDIDATES);
        missing
    }

    fn presence(&self, song: i64) -> Presence {
        match self.looked_for.get(&song) {
            Some((_, 1..)) => Presence::Here,
            Some((looked, _)) if *looked == self.services => Presence::Missing,
            _ => Presence::Unknown,
        }
    }
}
