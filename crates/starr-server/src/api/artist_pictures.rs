//! One picture rule for an artist, wherever an artist is shown (search
//! cards, the artist page, followed artists, Discover): Deezer's picture of
//! the artist while Deezer is a music catalog and the artist is mapped to
//! it, else the newest album's cover, else none (the web draws a
//! monogram).
//!
//! Nothing of Deezer is stored, not even an image reference: Starr keeps
//! the mapping of Deezer artist IDs to MBIDs only, so the picture is named
//! by the Deezer artist ID (`deezer:artist-id:<id>`) at read time, and the
//! image proxy reads the picture from Deezer when the browser asks for it
//! and forwards it without keeping a copy. Loading a page asks Deezer
//! nothing. Where a picture was just read live from Deezer (Deezer's
//! search, a page standing in), its own reference (`deezer:artist:<md5>`)
//! is kept as is. The stored picture of an artist (`catalog_item`) is only
//! ever the newest album's cover from `MusicBrainz`.

use std::collections::HashMap;

use starr_adapter_deezer::images::{self as deezer_images, POSTER_PREFIX};
use starr_db::deezer::DeezerKind;
use uuid::Uuid;

use super::error::ApiError;
use crate::AppState;

/// What a Deezer picture read live looks like: `deezer:artist:<md5>`.
fn live_deezer_picture(poster: &str) -> bool {
    poster
        .strip_prefix(POSTER_PREFIX)
        .is_some_and(|r| r.starts_with("artist:"))
}

/// The rule for one artist: Deezer's picture for an artist mapped to
/// Deezer artist `deezer_id` (the one read live when `fallback` is it,
/// else by ID), else `fallback`, the newest album's cover where known.
#[must_use]
pub(crate) fn pick(deezer_id: Option<u64>, fallback: Option<String>) -> Option<String> {
    match deezer_id {
        Some(_) if fallback.as_deref().is_some_and(live_deezer_picture) => fallback,
        Some(id) => Some(deezer_images::poster(&deezer_images::artist_id_ref(id))),
        None => fallback,
    }
}

/// The Deezer artist IDs of the artists asked for, while Deezer is a music
/// catalog (empty otherwise): one read of the music roles and one of the
/// mapping.
#[derive(Debug, Default)]
pub(crate) struct ArtistPictures {
    deezer_ids: HashMap<Uuid, u64>,
}

impl ArtistPictures {
    /// The pictures of the artists with MBIDs `artists`.
    pub(crate) async fn load(state: &AppState, artists: &[Uuid]) -> Result<Self, ApiError> {
        if artists.is_empty() {
            return Ok(Self::default());
        }
        let deezer =
            super::categories::music_catalog(state, starr_adapter_deezer::DESCRIPTOR.type_id)
                .await?;
        if deezer.is_none() {
            return Ok(Self::default());
        }
        Ok(Self {
            deezer_ids: state.db.deezer_ids_of(DeezerKind::Artist, artists).await?,
        })
    }

    /// The picture of artist `mbid` (as written in a card or page id; any
    /// other id has no Deezer picture) with `fallback`, the newest album's
    /// cover where known (`<source>:<ref>`).
    pub(crate) fn picture(&self, mbid: &str, fallback: Option<String>) -> Option<String> {
        let id = Uuid::parse_str(mbid)
            .ok()
            .and_then(|m| self.deezer_ids.get(&m).copied());
        pick(id, fallback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COVER: &str = "caa:c4d5e6f7-0a1b-4c2d-8e3f-4a5b6c7d8e9f";
    const LIVE: &str = "deezer:artist:0123456789abcdef0123456789abcdef";

    #[test]
    fn deezers_picture_then_the_newest_album_then_none() {
        // Mapped: Deezer's picture, by ID unless it was read just now.
        assert_eq!(
            pick(Some(399), Some(COVER.to_owned())).as_deref(),
            Some("deezer:artist-id:399")
        );
        assert_eq!(
            pick(Some(399), None).as_deref(),
            Some("deezer:artist-id:399")
        );
        assert_eq!(
            pick(Some(399), Some(LIVE.to_owned())).as_deref(),
            Some(LIVE)
        );
        // A Deezer album cover is no artist picture.
        assert_eq!(
            pick(
                Some(399),
                Some("deezer:cover:0123456789abcdef0123456789abcdef".to_owned())
            )
            .as_deref(),
            Some("deezer:artist-id:399")
        );
        // Not mapped (or Deezer off): the newest album's cover, else none.
        assert_eq!(pick(None, Some(COVER.to_owned())).as_deref(), Some(COVER));
        assert_eq!(pick(None, None), None);
    }
}
