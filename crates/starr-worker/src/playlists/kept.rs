//! Editions of mixes a member keeps (`starr_db::kept_mixes`): a second
//! playlist with the tracks and the cover the member saw, made once.
//!
//! Exactly one: before the first request it is noted that Starr began, and
//! which playlists of that name the account had. Whoever goes on after an
//! interruption looks for the playlist first, and makes one only if there is
//! none.
//!
//! Never touched again: its cover is set by the run that made it, or never.
//! Nothing here renames, refills or deletes, and `playlists.write` does that
//! only to the playlists of mixes, which it knows by their own rows.

use chrono::{DateTime, Utc};
use starr_core::adapters::AdapterError;
use starr_core::language::Language;
use starr_core::members::Category;
use starr_core::playlists::{CoverOutcome, Playlist, PlaylistRef, PlaylistText, Playlists};
use starr_db::kept_mixes::{KeptMix, KeptState};
use starr_db::mixes::AccountOwner;
use starr_db::{Database, DbError};
use starr_mix::About;

use super::{
    CODE_NOTHING_TO_WRITE, CODE_UNLISTED, Covers, Done, ON_HOLD, RETRY_AFTER, WriteError, is_paused,
};
use crate::{mix_covers, mixes};

/// The member cannot have mixes at the moment.
const CODE_UNAVAILABLE: &str = "unavailable";

/// So many attempts at the playlist, not counting those while the server
/// cannot be reached, before the member has to ask again.
const ATTEMPTS: u32 = 3;

/// So many at its cover, one right after the other.
const COVER_ATTEMPTS: u32 = 2;

/// Nothing to be done before `next`, because of `code`.
pub(super) async fn wait(
    db: &Database,
    kept: &mut KeptMix,
    code: &str,
    next: DateTime<Utc>,
) -> Result<Done, DbError> {
    kept.trouble = Some(code.to_owned());
    db.finish_kept_mix(kept, Some(next)).await?;
    Ok(Done::Waiting)
}

/// An attempt failed, and not because of the server: again later, or not at
/// all if it was the last one.
pub(super) async fn failed(
    db: &Database,
    kept: &mut KeptMix,
    code: &str,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    kept.failures += 1;
    if kept.failures < ATTEMPTS {
        wait(db, kept, code, now + RETRY_AFTER).await?;
        return Ok(());
    }
    give_up(db, kept, code).await
}

async fn give_up(db: &Database, kept: &mut KeptMix, code: &str) -> Result<(), DbError> {
    kept.state = KeptState::Failed;
    kept.trouble = Some(code.to_owned());
    db.finish_kept_mix(kept, None).await?;
    Ok(())
}

/// Record the state before going on; an error if somebody else is at it.
async fn save(db: &Database, kept: &KeptMix) -> Result<(), WriteError> {
    if db.save_kept_mix(kept).await? {
        Ok(())
    } else {
        Err(WriteError::TakenOver)
    }
}

/// Make the playlist, or go on where an earlier run stopped.
pub(super) async fn write_one(
    db: &Database,
    server: &impl Playlists,
    kept: &mut KeptMix,
    covers: &mut Covers,
    now: DateTime<Utc>,
) -> Result<Done, WriteError> {
    if kept.state == KeptState::Kept {
        // Starr stopped while it was at the cover.
        db.finish_kept_mix(kept, None).await?;
        return Ok(Done::Unchanged);
    }
    let owner = db.kept_mix_owner(kept).await?;
    match owner.account {
        AccountOwner::Theirs => {}
        AccountOwner::Unlisted => {
            return Ok(wait(db, kept, CODE_UNLISTED, now + ON_HOLD).await?);
        }
        // An older release took the account away and did not know of this.
        AccountOwner::SomebodyElses | AccountOwner::Nobodys => {
            db.drop_kept_mix(kept).await?;
            return Ok(Done::Unchanged);
        }
    }
    if !mixes::may_have_music(db, kept.member_id).await?
        || !db.watches_in(Category::Music, kept.service_id).await?
    {
        return Ok(wait(db, kept, CODE_UNAVAILABLE, now + ON_HOLD).await?);
    }

    let mut rows = db.playlist_tracks(&kept.tracks).await?;
    let tracks: Vec<String> = kept
        .tracks
        .iter()
        .filter_map(|id| rows.remove(id))
        .filter(|track| track.present)
        .map(|track| track.remote_id)
        .collect();
    if let Some(playlist) = made_before(db, server, kept, &tracks).await? {
        // Not its cover any more: the member may have set one since.
        made(kept, &playlist);
        db.finish_kept_mix(kept, None).await?;
        return Ok(Done::Created);
    }
    if tracks.is_empty() {
        give_up(db, kept, CODE_NOTHING_TO_WRITE).await?;
        return Ok(Done::Waiting);
    }
    if kept.namesakes.is_none() {
        let named = server.find_playlists(&kept.owner_id, &kept.name).await?;
        kept.namesakes = Some(named.into_iter().map(|p| p.remote_id).collect());
    }
    save(db, kept).await?;
    let text = PlaylistText {
        name: kept.name.clone(),
        description: About::kept_description(language(kept)).to_owned(),
    };
    let written = server
        .create_playlist(&kept.owner_id, &text, &tracks)
        .await?;
    made(kept, &written.playlist);
    save(db, kept).await?;
    set_cover(db, server, kept, covers).await?;
    Ok(Done::Created)
}

fn language(kept: &KeptMix) -> Language {
    Language::or_default(Some(&kept.language))
}

fn made(kept: &mut KeptMix, playlist: &Playlist) {
    kept.state = KeptState::Kept;
    kept.playlist_id = Some(playlist.remote_id.clone());
    kept.failures = 0;
    kept.trouble = None;
}

/// The playlist an interrupted run made: the answer to creating it got lost,
/// or Starr stopped before noting its ID.
async fn made_before(
    db: &Database,
    server: &impl Playlists,
    kept: &KeptMix,
    tracks: &[String],
) -> Result<Option<Playlist>, WriteError> {
    let Some(namesakes) = &kept.namesakes else {
        return Ok(None);
    };
    let mut found = server.find_playlists(&kept.owner_id, &kept.name).await?;
    // Another edition of the same mix and day has the same name.
    let others = db.kept_playlists(kept.service_id, Some(kept.id)).await?;
    found.retain(|p| !namesakes.contains(&p.remote_id) && !others.contains(&p.remote_id));
    // Best the one that looks like Starr's. If none does, the member changed
    // it since: a second one is not what they asked for. Unless it may be the
    // one of another edition that was interrupted too.
    let best = match found.iter().position(|p| is_part_of(&p.tracks, tracks)) {
        None if !found.is_empty() && !db.has_kept_twin(kept).await? => Some(0),
        best => best,
    };
    Ok(best.map(|best| found.swap_remove(best)))
}

/// Whether `part` is `whole` without some of it, in the same order: a server
/// leaves out what it cannot play.
fn is_part_of(part: &[String], whole: &[String]) -> bool {
    let mut whole = whole.iter();
    !part.is_empty() && part.iter().all(|id| whole.any(|other| other == id))
}

/// Give the new playlist its cover, and be done with it. If the server does not
/// take it, it stays without: later the member may have set one of their own.
/// The only errors are Starr's own.
async fn set_cover(
    db: &Database,
    server: &impl Playlists,
    kept: &mut KeptMix,
    covers: &mut Covers,
) -> Result<(), WriteError> {
    if let Some(remote_id) = &kept.playlist_id
        // Else it was made by a newer release.
        && let Ok(about) = serde_json::from_str::<About>(&kept.about)
        && !is_paused(db, kept.service_id).await?
    {
        let at = PlaylistRef {
            remote_id,
            owner_id: &kept.owner_id,
        };
        match mix_covers::drawn(about, language(kept), kept.seed).await {
            Ok(image) => upload(server, at, &image, kept.service_id, covers).await,
            Err(err) => {
                tracing::warn!(error = %err, "a cover could not be drawn");
                covers.failed += 1;
            }
        }
    }
    db.finish_kept_mix(kept, None).await?;
    Ok(())
}

async fn upload(
    server: &impl Playlists,
    at: PlaylistRef<'_>,
    image: &[u8],
    service: i64,
    covers: &mut Covers,
) {
    for _ in 0..COVER_ATTEMPTS {
        match server.set_cover(at, image).await {
            Ok(outcome) => {
                covers.set += u64::from(outcome == CoverOutcome::Set);
                return;
            }
            // Deleted, or not the member's own any more.
            Err(AdapterError::NotFound(_) | AdapterError::Rejected(_)) => return,
            Err(err) => tracing::warn!(service, code = err.code(), "setting a cover failed"),
        }
    }
    covers.failed += 1;
}
