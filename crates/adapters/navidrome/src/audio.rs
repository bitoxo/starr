//! Navidrome's [`AudioSource`]: the file of a track, byte for byte. Verified
//! against throwaway 0.58.0 and 0.66.0 servers.
//!
//! Request sent (and nothing else, but the admin login): `POST /rest/stream`
//! with everything in a form body. The Subsonic API ignores the session
//! header, but takes the same session token as the field `jwt`; in the
//! address it would end up in the logs of proxies. `format=raw` wins over
//! any transcoding set for a player, and only a scrobble counts as a play.
//! The server's switch for downloads does not apply to this endpoint.
//!
//! Navidrome lists Starr as a player of the admin account from then on.

use secrecy::ExposeSecret;
use serde::Deserialize;
use starr_adapter_kit::Transfer;
use starr_core::adapters::AdapterError;
use starr_core::audio::AudioSource;

use crate::Navidrome;

const STREAM: &str = "rest/stream";
/// Largest error answer worth reading.
const MAX_REFUSAL: usize = 16 * 1024;

/// A Subsonic error, which comes with status 200.
#[derive(Deserialize)]
struct Refusal {
    #[serde(rename = "subsonic-response")]
    response: RefusalResponse,
}

#[derive(Deserialize)]
struct RefusalResponse {
    error: SubsonicError,
}

/// Its message can hold the path of the file: never read.
#[derive(Deserialize)]
struct SubsonicError {
    code: u32,
}

/// Whether an answer of this type can be a track. Errors are JSON or XML, and
/// a sign-in page in front of the server is HTML.
fn is_audio(content_type: &str) -> bool {
    let kind = content_type.split(';').next().unwrap_or_default().trim();
    let kind = kind.to_ascii_lowercase();
    kind.starts_with("audio/")
        || kind.starts_with("video/")
        || matches!(&*kind, "application/ogg" | "application/octet-stream")
}

async fn refusal(mut answer: Transfer) -> Result<AdapterError, AdapterError> {
    let mut body = Vec::new();
    while let Some(piece) = answer.next().await? {
        body.extend(piece);
        if body.len() > MAX_REFUSAL {
            break;
        }
    }
    let Ok(refusal) = serde_json::from_slice::<Refusal>(&body) else {
        return Ok(AdapterError::Unknown(format!(
            "POST {STREAM}: an answer that is no audio"
        )));
    };
    let code = refusal.response.error.code;
    let context = format!("POST {STREAM}: Subsonic error {code}");
    Ok(match code {
        // Anything that went wrong inside, a missing file included.
        0 => AdapterError::Transient(context),
        40..=44 => AdapterError::CredentialsInvalid,
        70 => AdapterError::NotFound(context),
        _ => AdapterError::Rejected(context),
    })
}

impl Navidrome {
    async fn stream(&self, remote_id: &str) -> Result<Transfer, AdapterError> {
        let (Some(login), Some(token)) = (self.client.login(), self.client.session_token()) else {
            return Err(AdapterError::CredentialsInvalid);
        };
        let form = [
            ("u", &*login.username),
            ("jwt", token.expose_secret()),
            ("v", "1.16.1"),
            ("c", "starr"),
            ("f", "json"),
            ("id", remote_id),
            ("format", "raw"),
        ];
        let answer = self.client.stream_form(STREAM, &form).await?;
        if answer.content_type().is_some_and(is_audio) {
            Ok(answer)
        } else {
            Err(refusal(answer).await?)
        }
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
