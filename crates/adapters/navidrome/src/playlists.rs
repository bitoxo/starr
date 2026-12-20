//! Navidrome's [`Playlists`], through the native API with the admin session.
//! Verified against throwaway 0.58.5, 0.61.0, 0.64.2 and 0.65.0 servers;
//! facts in `docs/concept/capabilities.md`, "Navidrome".
//!
//! Requests sent (and nothing else):
//! - `GET /rest/ping` without a credential, for the version;
//! - `GET /api/playlist`: every playlist. One that is gone is told from a
//!   server in trouble only by this list: 0.61 and older answer 500 to its
//!   ID;
//! - `GET /api/playlist/{id}/tracks?_sort=id&_order=ASC`;
//! - `GET /api/song?id=…&id=…`: which of the wanted tracks the owner can
//!   play. Navidrome says nothing about the others: unknown ones, those
//!   whose file is gone and those in a library the owner does not see;
//! - `GET /api/user/{id}`: the owner and the owner's libraries;
//! - `POST /api/playlist {name, comment, public}`;
//! - `PUT /api/playlist/{id} {name, comment, public, ownerId}`, always in
//!   full: 0.61 empties what is missing;
//! - `POST /api/playlist/{id}/tracks {ids}`, which appends, and `DELETE
//!   /api/playlist/{id}/tracks?id=…`, which removes positions;
//! - `POST /api/playlist/{id}/image`, a form (since 0.61.0);
//! - `DELETE /api/playlist/{id}`.
//!
//! A new playlist belongs to Starr's login until it has its tracks; until
//! then it is called [`UNFINISHED`]. If Starr is interrupted there, the next
//! create removes it.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::{Value, json};
use starr_adapter_kit::SerialGuard;
use starr_core::accounts::{Accounts, LibraryGrant};
use starr_core::adapters::{AdapterError, Version};
use starr_core::library::encode_component;
use starr_core::playlists::{
    CoverOutcome, Playlist, PlaylistRef, PlaylistText, Playlists, WrittenPlaylist, dropped_tracks,
};

use crate::{DESCRIPTOR, Navidrome};

/// `POST /api/playlist/{id}/image` exists since this version.
const COVERS_SINCE: Version = Version::new(0, 61, 0, 0);

/// Name and description of a playlist that has not been handed over yet.
/// Never change them: they are how a later Starr knows its leftovers.
const UNFINISHED: &str = "Starr (unfinished)";
const UNFINISHED_COMMENT: &str = "Starr is still writing this playlist and removes it by itself.";

/// One create at a time, so that none removes what another is writing.
const CREATE_LOCK: &str = "playlists.create";

/// Song IDs asked for at once: an address well below what proxies accept.
const IDS: usize = 100;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePlaylist {
    id: String,
    name: String,
    #[serde(default)]
    comment: String,
    owner_id: String,
    owner_name: String,
    public: bool,
    /// Of a smart playlist, which the server fills by itself.
    #[serde(default)]
    rules: Option<Value>,
    #[serde(default)]
    uploaded_image: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireEntry {
    /// The position, from 1.
    id: String,
    media_file_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireFile {
    id: String,
    library_id: u64,
    #[serde(default)]
    missing: bool,
}

#[derive(Deserialize)]
struct WireId {
    id: String,
}

impl WirePlaylist {
    fn with(self, entries: Vec<WireEntry>) -> Playlist {
        Playlist {
            remote_id: self.id,
            owner_id: self.owner_id,
            text: PlaylistText {
                name: self.name,
                description: self.comment,
            },
            public: self.public,
            tracks: tracks_of(entries),
        }
    }
}

fn tracks_of(entries: Vec<WireEntry>) -> Vec<String> {
    entries.into_iter().map(|e| e.media_file_id).collect()
}

fn path(remote_id: &str) -> String {
    format!("api/playlist/{}", encode_component(remote_id))
}

fn tracks_path(remote_id: &str) -> String {
    format!("{}/tracks", path(remote_id))
}

fn gone() -> AdapterError {
    AdapterError::NotFound("the playlist is gone".to_owned())
}

fn none_taken() -> AdapterError {
    AdapterError::Rejected("the server took none of the tracks".to_owned())
}

fn not_as_written() -> AdapterError {
    AdapterError::Unknown("read-back after the write shows another playlist".to_owned())
}

fn refuse_empty(tracks: &[String]) -> Result<(), AdapterError> {
    if tracks.is_empty() {
        return Err(AdapterError::Rejected(
            "an empty playlist is never written".to_owned(),
        ));
    }
    Ok(())
}

impl Navidrome {
    async fn writable_version(&self) -> Result<Version, AdapterError> {
        let version = self.version().await?;
        DESCRIPTOR.check_version(version)?;
        Ok(version)
    }

    /// Every playlist on the server.
    async fn all_playlists(&self) -> Result<Vec<WirePlaylist>, AdapterError> {
        let request = session!(
            self,
            self.client.get_json_counted_private("api/playlist", &[])
        );
        let (all, total): (Vec<WirePlaylist>, _) = request.map_err(|err| match err {
            // The address is wrong; that says nothing about a playlist.
            AdapterError::NotFound(what) => AdapterError::Unknown(what),
            err => err,
        })?;
        if total != Some(all.len() as u64) {
            return Err(AdapterError::Unknown(
                "the list of playlists is incomplete".to_owned(),
            ));
        }
        Ok(all)
    }

    async fn entries(&self, remote_id: &str) -> Result<Vec<WireEntry>, AdapterError> {
        let path = tracks_path(remote_id);
        let query = [("_sort", "id".to_owned()), ("_order", "ASC".to_owned())];
        let request = session!(self, self.client.get_json_counted_private(&path, &query));
        Ok(request?.0)
    }

    async fn find(&self, remote_id: &str) -> Result<Option<WirePlaylist>, AdapterError> {
        let all = self.all_playlists().await?;
        Ok(all.into_iter().find(|p| p.id == remote_id))
    }

    /// The playlist to write, if it is one Starr may write.
    async fn writable(&self, at: PlaylistRef<'_>) -> Result<WirePlaylist, AdapterError> {
        let playlist = self.find(at.remote_id).await?.ok_or_else(gone)?;
        if playlist.public || playlist.owner_id != at.owner_id || playlist.rules.is_some() {
            return Err(AdapterError::Rejected(
                "the playlist is public, of another account or filled by the server".to_owned(),
            ));
        }
        Ok(playlist)
    }

    async fn read_back(&self, remote_id: &str) -> Result<Playlist, AdapterError> {
        self.playlist(remote_id).await?.ok_or_else(gone)
    }

    /// Those of `tracks` this account can play.
    async fn playable(
        &self,
        owner_id: &str,
        tracks: &[String],
    ) -> Result<Vec<String>, AdapterError> {
        let libraries = self.account(owner_id).await?.libraries;
        let sees = |file: &WireFile| match &libraries {
            LibraryGrant::All => true,
            LibraryGrant::Only(ids) => ids.contains(&file.library_id.to_string()),
        };
        let mut playable = HashSet::new();
        for ids in tracks.chunks(IDS) {
            let query: Vec<_> = ids.iter().map(|id| ("id", id.clone())).collect();
            let request = session!(
                self,
                self.client.get_json_counted_private("api/song", &query)
            );
            let (files, _): (Vec<WireFile>, _) = request?;
            let files = files.into_iter().filter(|f| !f.missing && sees(f));
            playable.extend(files.map(|file| file.id));
        }
        let mut tracks = tracks.to_vec();
        tracks.retain(|id| playable.contains(id));
        if tracks.is_empty() {
            return Err(none_taken());
        }
        Ok(tracks)
    }

    async fn append(&self, remote_id: &str, tracks: &[String]) -> Result<(), AdapterError> {
        self.post(&tracks_path(remote_id), &json!({ "ids": tracks }))
            .await
            .map(drop)
            .map_err(|err| match err {
                // Navidrome answers 400 to whatever goes wrong here, also
                // to a busy database, and may have added some by then.
                AdapterError::Rejected(what) => AdapterError::Transient(what),
                err => err,
            })
    }

    async fn describe(
        &self,
        remote_id: &str,
        owner_id: &str,
        text: &PlaylistText,
    ) -> Result<(), AdapterError> {
        let body = json!({
            "name": text.name,
            "comment": text.description,
            "public": false,
            "ownerId": owner_id,
        });
        self.put(&path(remote_id), &body, true).await
    }

    /// Remove a playlist that was never finished; the next create tries again.
    async fn discard(&self, remote_id: &str) {
        match self.delete(&path(remote_id)).await {
            Ok(()) | Err(AdapterError::NotFound(_)) => {}
            Err(err) => tracing::warn!(
                code = err.code(),
                "an unfinished playlist stays in Navidrome until the next one is created"
            ),
        }
    }

    /// One write to a playlist at a time: tracks are removed by position.
    async fn lock(&self, at: PlaylistRef<'_>) -> SerialGuard {
        self.client
            .serialize(&format!("playlist.{}", at.remote_id))
            .await
    }

    /// Remove what interrupted creates left with Starr's login.
    async fn remove_unfinished(&self) -> Result<(), AdapterError> {
        let login = self.client.login().map(|login| login.username.trim());
        for playlist in self.all_playlists().await? {
            let own = login
                .is_some_and(|login| playlist.owner_name.to_lowercase() == login.to_lowercase());
            if own
                && !playlist.public
                && playlist.name == UNFINISHED
                && playlist.comment == UNFINISHED_COMMENT
            {
                self.discard(&playlist.id).await;
            }
        }
        Ok(())
    }

    /// Fill the new playlist, then hand it over.
    async fn finish(
        &self,
        remote_id: &str,
        owner_id: &str,
        text: &PlaylistText,
        tracks: &[String],
    ) -> Result<Playlist, AdapterError> {
        self.append(remote_id, tracks).await?;
        if self.entries(remote_id).await?.is_empty() {
            return Err(none_taken());
        }
        let handed_over = self.describe(remote_id, owner_id, text).await;
        // The read-back decides: the answer may have got lost.
        let playlist = self.read_back(remote_id).await?;
        if playlist.owner_id == owner_id && !playlist.public && playlist.text == *text {
            return Ok(playlist);
        }
        Err(handed_over.err().unwrap_or_else(not_as_written))
    }
}

impl Playlists for Navidrome {
    async fn create_playlist(
        &self,
        owner_id: &str,
        text: &PlaylistText,
        tracks: &[String],
    ) -> Result<WrittenPlaylist, AdapterError> {
        refuse_empty(tracks)?;
        self.writable_version().await?;
        let playable = self.playable(owner_id, tracks).await?;
        let _guard = self.client.serialize(CREATE_LOCK).await;
        self.remove_unfinished().await?;
        let body = json!({
            "name": UNFINISHED,
            "comment": UNFINISHED_COMMENT,
            "public": false,
        });
        let created = self.post("api/playlist", &body).await?;
        let WireId { id } = WireId::deserialize(created)
            .map_err(|_| AdapterError::Unknown("the create answer names no playlist".to_owned()))?;
        match self.finish(&id, owner_id, text, &playable).await {
            Ok(playlist) => Ok(WrittenPlaylist {
                dropped: dropped_tracks(tracks, &playlist.tracks),
                playlist,
            }),
            Err(err) => {
                // Nobody has learnt of it yet, whoever it belongs to now.
                self.discard(&id).await;
                Err(err)
            }
        }
    }

    async fn playlist(&self, remote_id: &str) -> Result<Option<Playlist>, AdapterError> {
        let Some(playlist) = self.find(remote_id).await? else {
            return Ok(None);
        };
        match self.entries(remote_id).await {
            Ok(entries) => Ok(Some(playlist.with(entries))),
            // Deleted since the list was read.
            Err(AdapterError::NotFound(_)) => Ok(None),
            Err(err) => Err(err),
        }
    }

    async fn find_playlists(
        &self,
        owner_id: &str,
        name: &str,
    ) -> Result<Vec<Playlist>, AdapterError> {
        let mut found = Vec::new();
        for playlist in self.all_playlists().await? {
            if playlist.owner_id == owner_id && playlist.name == name {
                match self.entries(&playlist.id).await {
                    Ok(entries) => found.push(playlist.with(entries)),
                    // Deleted since the list was read.
                    Err(AdapterError::NotFound(_)) => {}
                    Err(err) => return Err(err),
                }
            }
        }
        Ok(found)
    }

    async fn replace_tracks(
        &self,
        at: PlaylistRef<'_>,
        tracks: &[String],
    ) -> Result<WrittenPlaylist, AdapterError> {
        refuse_empty(tracks)?;
        self.writable_version().await?;
        let _guard = self.lock(at).await;
        let playlist = self.writable(at).await?;
        let playable = self.playable(at.owner_id, tracks).await?;
        let old = self.entries(at.remote_id).await?;
        if old.iter().map(|e| &e.media_file_id).eq(&playable) {
            return Ok(WrittenPlaylist {
                playlist: playlist.with(old),
                dropped: dropped_tracks(tracks, &playable),
            });
        }
        self.append(at.remote_id, &playable).await?;
        let both = self.entries(at.remote_id).await?;
        let same =
            |(a, b): (&WireEntry, &WireEntry)| a.id == b.id && a.media_file_id == b.media_file_id;
        if both.len() < old.len() || !old.iter().zip(&both).all(same) {
            return Err(AdapterError::Unknown(
                "the playlist changed while it was written".to_owned(),
            ));
        }
        if both.len() == old.len() {
            return Err(none_taken());
        }
        if !old.is_empty() {
            // In one request, which Navidrome does as a whole or not at all.
            let positions: Vec<String> = old
                .iter()
                .map(|e| format!("id={}", encode_component(&e.id)))
                .collect();
            let path = format!("{}?{}", tracks_path(at.remote_id), positions.join("&"));
            self.delete(&path).await?;
        }
        let playlist = self.read_back(at.remote_id).await?;
        let new = both[old.len()..].iter().map(|e| &e.media_file_id);
        if !playlist.tracks.iter().eq(new) {
            return Err(not_as_written());
        }
        Ok(WrittenPlaylist {
            dropped: dropped_tracks(tracks, &playlist.tracks),
            playlist,
        })
    }

    async fn describe_playlist(
        &self,
        at: PlaylistRef<'_>,
        text: &PlaylistText,
    ) -> Result<Playlist, AdapterError> {
        self.writable_version().await?;
        let _guard = self.lock(at).await;
        self.writable(at).await?;
        self.describe(at.remote_id, at.owner_id, text).await?;
        let playlist = self.read_back(at.remote_id).await?;
        if playlist.text != *text || playlist.owner_id != at.owner_id || playlist.public {
            return Err(not_as_written());
        }
        Ok(playlist)
    }

    /// Navidrome names the file after the playlist, so the read-back shows
    /// that there is a cover, not which one.
    async fn set_cover(
        &self,
        at: PlaylistRef<'_>,
        image: &[u8],
    ) -> Result<CoverOutcome, AdapterError> {
        if self.writable_version().await? < COVERS_SINCE {
            return Ok(CoverOutcome::Unsupported);
        }
        let _guard = self.lock(at).await;
        self.writable(at).await?;
        let path = format!("{}/image", path(at.remote_id));
        session!(self, self.client.post_file(&path, "image", image))?;
        let playlist = self.find(at.remote_id).await?.ok_or_else(gone)?;
        if playlist.uploaded_image.is_empty() {
            return Err(not_as_written());
        }
        Ok(CoverOutcome::Set)
    }

    async fn delete_playlist(&self, at: PlaylistRef<'_>) -> Result<(), AdapterError> {
        self.writable_version().await?;
        let _guard = self.lock(at).await;
        match self.writable(at).await {
            Ok(_) => {}
            Err(AdapterError::NotFound(_)) => return Ok(()),
            Err(err) => return Err(err),
        }
        match self.delete(&path(at.remote_id)).await {
            Ok(()) | Err(AdapterError::NotFound(_)) => {}
            Err(err) => return Err(err),
        }
        match self.find(at.remote_id).await? {
            None => Ok(()),
            Some(_) => Err(not_as_written()),
        }
    }
}
