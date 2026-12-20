//! Playlists Starr keeps for a member on their music server: what it reads
//! of one ([`Playlist`]) and the contract of a server it can write them to
//! ([`Playlists`]).

use std::collections::HashMap;
use std::fmt;
use std::future::Future;

use crate::adapters::AdapterError;

/// What people see of a playlist besides its tracks and cover.
#[derive(Clone, PartialEq, Eq)]
pub struct PlaylistText {
    pub name: String,
    pub description: String,
}

/// A playlist as the server has it.
#[derive(Clone, PartialEq, Eq)]
pub struct Playlist {
    pub remote_id: String,
    /// The server's ID of the account it belongs to.
    pub owner_id: String,
    pub text: PlaylistText,
    /// Other members see it.
    pub public: bool,
    /// The server's track IDs, in order.
    pub tracks: Vec<String>,
}

/// Names nothing: what a member listens to stays out of logs.
impl fmt::Debug for PlaylistText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PlaylistText(..)")
    }
}

/// Names nothing, like [`PlaylistText`].
impl fmt::Debug for Playlist {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Playlist(..)")
    }
}

/// The playlist a write is meant for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaylistRef<'a> {
    pub remote_id: &'a str,
    /// The account Starr made it for.
    pub owner_id: &'a str,
}

/// The result of writing tracks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenPlaylist {
    /// Read back after the write.
    pub playlist: Playlist,
    /// The wanted tracks that are not in it, in order: the server does not
    /// have them, their file is gone, or the account cannot see them.
    pub dropped: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverOutcome {
    /// The server has it; it may show it a little later.
    Set,
    /// This version of the server takes no covers. Nothing was sent.
    Unsupported,
}

/// Keeps private playlists in the accounts of a music server.
///
/// Every write makes sure that the server is new enough, reads the playlist
/// first and reads it back afterwards. It answers [`AdapterError::NotFound`]
/// if the playlist is gone, and [`AdapterError::Rejected`], without having
/// changed anything, if it is public or belongs to another account than
/// [`PlaylistRef::owner_id`], if the list of tracks is empty (then without
/// any request), or if the account could play none of the tracks.
///
/// Whether the member edited the playlist is the caller's to find out, from
/// what it last wrote.
pub trait Playlists: Send + Sync {
    /// Make a private playlist for an account. The account never sees it
    /// unfinished. [`AdapterError::NotFound`]: there is no such account.
    ///
    /// After any other error the account may have the finished playlist
    /// all the same (the answer got lost): look with
    /// [`Self::find_playlists`] before creating it again.
    fn create_playlist(
        &self,
        owner_id: &str,
        text: &PlaylistText,
        tracks: &[String],
    ) -> impl Future<Output = Result<WrittenPlaylist, AdapterError>> + Send;

    /// `None` if the server answered and has no playlist with this ID. That
    /// also happens when the server gave out new IDs: look with
    /// [`Self::find_playlists`] before taking it as deleted.
    fn playlist(
        &self,
        remote_id: &str,
    ) -> impl Future<Output = Result<Option<Playlist>, AdapterError>> + Send;

    /// The playlists of an account with exactly this name.
    fn find_playlists(
        &self,
        owner_id: &str,
        name: &str,
    ) -> impl Future<Output = Result<Vec<Playlist>, AdapterError>> + Send;

    /// Give the playlist these tracks instead of its own. It is never empty
    /// on the way: if this fails, it has the old tracks, or the old ones
    /// followed by new ones. Doing it again puts that right.
    fn replace_tracks(
        &self,
        playlist: PlaylistRef<'_>,
        tracks: &[String],
    ) -> impl Future<Output = Result<WrittenPlaylist, AdapterError>> + Send;

    /// Change name and description.
    fn describe_playlist(
        &self,
        playlist: PlaylistRef<'_>,
        text: &PlaylistText,
    ) -> impl Future<Output = Result<Playlist, AdapterError>> + Send;

    /// Set or change the cover, a PNG or JPEG.
    fn set_cover(
        &self,
        playlist: PlaylistRef<'_>,
        image: &[u8],
    ) -> impl Future<Output = Result<CoverOutcome, AdapterError>> + Send;

    /// Delete it. One that is gone already is fine.
    fn delete_playlist(
        &self,
        playlist: PlaylistRef<'_>,
    ) -> impl Future<Output = Result<(), AdapterError>> + Send;
}

/// Those of `wanted` that are missing in `kept`, the tracks a playlist has. A
/// track can be wanted more than once.
#[must_use]
pub fn dropped_tracks(wanted: &[String], kept: &[String]) -> Vec<String> {
    let mut left: HashMap<&str, usize> = HashMap::new();
    for track in kept {
        *left.entry(track).or_default() += 1;
    }
    let mut missing = wanted.to_vec();
    missing.retain(|track| match left.get_mut(track.as_str()) {
        Some(count) if *count > 0 => {
            *count -= 1;
            false
        }
        _ => true,
    });
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn dropped_tracks_are_those_the_server_left_out() {
        let wanted = ids(&["a", "b", "a", "c"]);
        for (kept, dropped) in [
            (ids(&["a", "b", "a", "c"]), ids(&[])),
            (ids(&["a", "a", "c"]), ids(&["b"])),
            (ids(&["a", "b", "c"]), ids(&["a"])),
            (ids(&["x", "a", "b", "c", "a"]), ids(&[])),
            (ids(&[]), wanted.clone()),
        ] {
            assert_eq!(dropped_tracks(&wanted, &kept), dropped);
        }
    }

    #[test]
    fn debug_output_names_nothing() {
        let written = WrittenPlaylist {
            playlist: Playlist {
                remote_id: "p".into(),
                owner_id: "mia".into(),
                text: PlaylistText {
                    name: "Secret".into(),
                    description: "Secret".into(),
                },
                public: false,
                tracks: Vec::new(),
            },
            dropped: Vec::new(),
        };
        let shown = format!("{written:?} {:?}", written.playlist.text);
        assert!(!shown.contains("Secret"), "{shown}");
    }
}
