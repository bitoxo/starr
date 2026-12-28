//! What Starr asks Navidrome's Subsonic API: always `POST` with everything in
//! a form body. That API ignores the session header, but takes the same
//! session token as the field `jwt`; in the address it would end up in the
//! logs of proxies.

use secrecy::ExposeSecret;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use starr_adapter_kit::Transfer;
use starr_core::adapters::AdapterError;

use crate::Navidrome;

/// Largest answer that is no file worth reading.
const MAX_ANSWER: usize = 16 * 1024;

#[derive(Deserialize)]
struct Answer {
    #[serde(rename = "subsonic-response")]
    response: serde_json::Value,
}

/// Comes with status 200. Its message can hold the path of a file: never
/// read.
#[derive(Deserialize)]
struct Refusal {
    error: SubsonicError,
}

#[derive(Deserialize)]
struct SubsonicError {
    code: u32,
}

/// The Subsonic answer in `answer`, or the error it stands for. `wanted` says
/// what should have come.
pub(crate) async fn read(
    path: &str,
    mut answer: Transfer,
    wanted: &str,
) -> Result<serde_json::Value, AdapterError> {
    let mut body = Vec::new();
    while let Some(piece) = answer.next().await? {
        body.extend(piece);
        if body.len() > MAX_ANSWER {
            break;
        }
    }
    let Ok(Answer { response }) = serde_json::from_slice(&body) else {
        return Err(AdapterError::Unknown(format!(
            "POST {path}: an answer that is no {wanted}"
        )));
    };
    let Ok(Refusal { error }) = Refusal::deserialize(&response) else {
        return Ok(response);
    };
    let context = format!("POST {path}: Subsonic error {}", error.code);
    Err(match error.code {
        // Anything that went wrong inside, a missing file included.
        0 => AdapterError::Transient(context),
        40..=44 => AdapterError::CredentialsInvalid,
        70 => AdapterError::NotFound(context),
        _ => AdapterError::Rejected(context),
    })
}

impl Navidrome {
    /// `POST` to `path` with `fields` and the session there is.
    pub(crate) async fn subsonic(
        &self,
        path: &str,
        fields: &[(&str, &str)],
    ) -> Result<Transfer, AdapterError> {
        let (Some(login), Some(token)) = (self.client.login(), self.client.session_token()) else {
            return Err(AdapterError::CredentialsInvalid);
        };
        let mut form = vec![
            ("u", &*login.username),
            ("jwt", token.expose_secret()),
            ("v", "1.16.1"),
            ("c", "starr"),
            ("f", "json"),
        ];
        form.extend_from_slice(fields);
        self.client.stream_form(path, &form).await
    }

    /// The field `name` of the answer to `path`.
    pub(crate) async fn subsonic_json<T: DeserializeOwned>(
        &self,
        path: &str,
        name: &str,
    ) -> Result<T, AdapterError> {
        let answer = self.subsonic(path, &[]).await?;
        let mut response = read(path, answer, "Subsonic answer").await?;
        serde_json::from_value(response[name].take())
            .map_err(|_| AdapterError::Unknown(format!("POST {path}: an answer without {name:?}")))
    }
}
