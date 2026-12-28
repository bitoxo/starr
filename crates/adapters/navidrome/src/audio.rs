//! Navidrome's [`AudioSource`]: the file of a track, byte for byte. Verified
//! against throwaway 0.58.0 and 0.66.0 servers.
//!
//! Request sent (and nothing else, but the admin login): `POST /rest/stream`
//! (`subsonic.rs`). `format=raw` wins over any transcoding set for a player,
//! and only a scrobble counts as a play.
//! The server's switch for downloads does not apply to this endpoint.
//!
//! Navidrome lists Starr as a player of the admin account from then on.

use starr_adapter_kit::Transfer;
use starr_core::adapters::AdapterError;
use starr_core::audio::AudioSource;

use crate::Navidrome;
use crate::subsonic::read;

const STREAM: &str = "rest/stream";
/// Whether an answer of this type can be a track. Errors are JSON or XML, and
/// a sign-in page in front of the server is HTML.
fn is_audio(content_type: &str) -> bool {
    let kind = content_type.split(';').next().unwrap_or_default().trim();
    let kind = kind.to_ascii_lowercase();
    kind.starts_with("audio/")
        || kind.starts_with("video/")
        || matches!(&*kind, "application/ogg" | "application/octet-stream")
}

impl Navidrome {
    async fn stream(&self, remote_id: &str) -> Result<Transfer, AdapterError> {
        let fields = [("id", remote_id), ("format", "raw")];
        let answer = self.subsonic(STREAM, &fields).await?;
        if answer.content_type().is_some_and(is_audio) {
            return Ok(answer);
        }
        read(STREAM, answer, "audio").await?;
        Err(AdapterError::Unknown(format!(
            "POST {STREAM}: an answer that is no audio"
        )))
    }
}

impl AudioSource for Navidrome {
    type Transfer = Transfer;

    async fn audio(&self, remote_id: &str) -> Result<Transfer, AdapterError> {
        session!(self, self.stream(remote_id))
    }

    async fn next(transfer: &mut Transfer) -> Result<Option<Vec<u8>>, AdapterError> {
        transfer.next().await
    }
}
