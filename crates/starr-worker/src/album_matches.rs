//! Recognise ordered albums on a music server that lists them without their
//! `MusicBrainz` ID. Part of `inventory.sync`, with the albums it reads
//! anyway, and only while an order waits or a match counts.
//!
//! The rules are `starr_core::album_match`: one clear match is confirmed
//! here, everything else becomes a suggestion for the admins. A match whose
//! album the server lists no longer (mostly: retagged, so it has a new ID)
//! is looked for again; if it stays away, the admins are asked. Nothing here
//! takes an album away.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Utc};
use starr_core::album_match::{self, Difference, Fit, ListedAlbum, OrderedAlbum, differences};
use starr_core::inventory::AbsencePolicy;
use starr_core::jobs::JobKind;
use starr_core::library::ItemKind;
use starr_db::requests::album_matches::{CountingMatch, MatchOrder, Suggestion};
use starr_db::requests::{Actor, EventTrigger};
use uuid::Uuid;

use crate::inventory::Listed;
use crate::requests::read_track_count;
use crate::services::Openers;
use crate::{JobContext, JobError};

const ACTOR: Actor<'static> = Actor {
    trigger: EventTrigger::System,
    name: JobKind::InventorySync.name(),
};

/// An album as one server listed it.
pub(crate) struct ServerAlbum {
    remote_id: String,
    release_group: Option<Uuid>,
    libraries: BTreeSet<String>,
    album: ListedAlbum,
}

/// The albums among `items`, each once.
pub(crate) fn albums(items: &[Listed]) -> Vec<ServerAlbum> {
    let mut albums: Vec<ServerAlbum> = Vec::new();
    let mut known: HashMap<&str, usize> = HashMap::new();
    for Listed { library_id, item } in items {
        if item.kind != ItemKind::Album {
            continue;
        }
        let at = *known.entry(&item.remote_id).or_insert_with(|| {
            albums.push(ServerAlbum {
                remote_id: item.remote_id.clone(),
                release_group: item.provider_ids.mb_release_group,
                libraries: BTreeSet::new(),
                album: ListedAlbum {
                    artist: item.artist.clone(),
                    artist_id: item.provider_ids.mb_artist,
                    title: item.title.clone(),
                    year: item.year,
                    tracks: item.units.tracks().filter(|n| *n > 0),
                },
            });
            albums.len() - 1
        });
        albums[at].libraries.insert(library_id.clone());
    }
    albums
}

/// Match what waits with the `albums` server `service` listed, after its
/// inventory was stored. Returns how many orders arrived by it.
pub(crate) async fn recognise(
    ctx: &JobContext,
    openers: Openers<'_>,
    service: i64,
    mut albums: Vec<ServerAlbum>,
    complete: bool,
    now: DateTime<Utc>,
) -> Result<u64, JobError> {
    let db = &ctx.db;
    db.settle_matches(now).await?;
    let counting = db.counting_matches(service).await?;
    if counting.is_empty() && !db.matches_wait().await? {
        // Nothing waits here any more: nor does a suggestion.
        db.store_suggestions(service, &[], true, now).await?;
        return Ok(0);
    }

    let libraries: BTreeSet<&str> = albums
        .iter()
        .flat_map(|a| a.libraries.iter().map(String::as_str))
        .collect();
    let libraries: Vec<&str> = libraries.into_iter().collect();
    let music: HashSet<String> = db
        .music_libraries(service, &libraries)
        .await?
        .into_iter()
        .collect();
    albums.retain(|a| a.libraries.iter().any(|l| music.contains(l)));

    let taken = still_there(ctx, counting, &albums, complete, now).await?;
    albums.retain(|a| a.release_group.is_none() && !taken.contains(&a.remote_id));
    let mut orders = db.orders_to_match().await?;
    let listed: Vec<ListedAlbum> = albums.iter().map(|a| a.album.clone()).collect();
    let refused: HashSet<(i64, String)> = db.refused_matches(service).await?.into_iter().collect();
    let is_refused = |order: &MatchOrder, album: usize| {
        refused.contains(&(order.acquisition_id, albums[album].remote_id.clone()))
    };
    count_tracks(ctx, openers, &mut orders, &listed, is_refused).await?;
    let ordered: Vec<OrderedAlbum> = orders.iter().map(|o| o.album.clone()).collect();

    let mut candidates: BTreeMap<usize, Vec<(usize, Fit)>> = BTreeMap::new();
    for found in album_match::find(&ordered, &listed, complete) {
        if !is_refused(&orders[found.order], found.album) {
            candidates
                .entry(found.order)
                .or_default()
                .push((found.album, found.fit));
        }
    }
    let (mut arrived, mut suggestions) = (0, Vec::new());
    // An album stands for one order. Those that had one come first.
    let mut given: HashSet<usize> = HashSet::new();
    let mut candidates: Vec<_> = candidates.into_iter().collect();
    candidates.sort_by_key(|(order, _)| orders[*order].lost.is_none());
    for (order, mut found) in candidates {
        found.retain(|(at, _)| !given.contains(at));
        let order = &orders[order];
        let suggestion = |at: usize| Suggestion {
            acquisition_id: order.acquisition_id,
            remote_id: albums[at].remote_id.clone(),
            album: listed[at].clone(),
        };
        let clear = found
            .iter()
            .find(|(_, fit)| *fit == Fit::Clear)
            .map(|(at, _)| *at);
        if let Some(lost) = &order.lost {
            let mut same = found
                .iter()
                .map(|(at, _)| *at)
                .filter(|at| complete && listed[*at].looks_like(&lost.album));
            let again = match (same.next(), same.next()) {
                (Some(only), None) => Some(only),
                _ => clear,
            };
            if let Some(at) = again
                && db
                    .match_moved(lost.id, service, &albums[at].remote_id, &listed[at], now)
                    .await?
            {
                given.insert(at);
                continue;
            }
        } else if let Some(at) = clear
            && db
                .match_unasked(service, &suggestion(at), ACTOR, now)
                .await?
        {
            given.insert(at);
            arrived += 1;
            continue;
        }
        suggestions.extend(found.iter().map(|(at, _)| suggestion(*at)));
    }
    db.store_suggestions(service, &suggestions, complete, now)
        .await?;
    Ok(arrived)
}

/// Note for each of the matches `counting` at a server whether it still
/// lists the album. Returns the IDs of the albums that are spoken for.
async fn still_there(
    ctx: &JobContext,
    counting: Vec<CountingMatch>,
    albums: &[ServerAlbum],
    complete: bool,
    now: DateTime<Utc>,
) -> Result<HashSet<String>, JobError> {
    let db = &ctx.db;
    let mut taken: HashSet<String> = HashSet::new();
    for m in counting {
        // Under another ID of MusicBrainz it is another album after all;
        // tagged with its own it may have a new one at the server.
        let own =
            |a: &&ServerAlbum| a.release_group.is_some() && a.release_group == m.release_group;
        let there = albums
            .iter()
            .find(|a| a.remote_id == m.remote_id && (a.release_group.is_none() || own(a)))
            .or_else(|| {
                // A part of it under its ID is not the whole that was matched.
                albums
                    .iter()
                    .filter(own)
                    .find(|a| a.album.tracks >= m.tracks)
            });
        if let Some(there) = there {
            db.match_seen(m.id, &there.remote_id, &there.album, now)
                .await?;
            taken.insert(there.remote_id.clone());
        } else if complete {
            let gone = AbsencePolicy::DEFAULT.proves_gone(m.missing_runs + 1, now - m.last_seen);
            db.match_missed(m.id, gone, now).await?;
        } else {
            taken.insert(m.remote_id);
        }
    }
    Ok(taken)
}

/// Read the number of tracks again of orders an album may be, where none is
/// stored or it differs: lists of an artist's albums never have one, and a
/// stored one may be old. `MusicBrainz` is asked only if that alone, or
/// nothing else, keeps them apart; an album it cannot be asked about now
/// keeps what is stored.
async fn count_tracks(
    ctx: &JobContext,
    openers: Openers<'_>,
    orders: &mut [MatchOrder],
    listed: &[ListedAlbum],
    is_refused: impl Fn(&MatchOrder, usize) -> bool,
) -> Result<(), JobError> {
    let ordered: Vec<OrderedAlbum> = orders.iter().map(|o| o.album.clone()).collect();
    let uncounted: BTreeSet<usize> = album_match::find(&ordered, listed, true)
        .into_iter()
        .filter(|f| !is_refused(&orders[f.order], f.album))
        .filter(|f| {
            ordered[f.order].tracks.is_none()
                || differences(&ordered[f.order], &listed[f.album]) == [Difference::Tracks]
        })
        .map(|f| f.order)
        // The usual number says nothing about another edition.
        .filter(|order| !orders[*order].counted)
        .collect();
    let mut failures = 0;
    for at in uncounted {
        let order = &mut orders[at];
        let read = tokio::select! {
            count = read_track_count(ctx, openers, order.release_group) => count,
            () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
        };
        match read {
            Ok(Some(tracks)) if order.album.tracks != Some(tracks) => {
                ctx.db
                    .record_track_count(order.release_group, tracks)
                    .await?;
                order.album.tracks = Some(tracks);
            }
            Ok(_) => {}
            Err(reason) => {
                tracing::warn!(reason, "an ordered album's track count could not be read");
                // One album may be the trouble, more of them mean MusicBrainz
                // is; the next reading asks again.
                failures += 1;
                if failures == 3 {
                    break;
                }
            }
        }
    }
    Ok(())
}
