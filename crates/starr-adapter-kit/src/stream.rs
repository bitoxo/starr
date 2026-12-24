//! Answers too large for memory, piece by piece.

use std::time::Duration;

use reqwest::Method;
use reqwest::header::{CONTENT_LENGTH, CONTENT_TYPE, TRANSFER_ENCODING};
use starr_core::adapters::AdapterError;

use crate::{DEFAULT_THROTTLE, ServiceClient, describe};

/// Longest wait for the answer to begin and for each piece of it: a disk may
/// have to spin up first. The time all of it takes has no limit here.
const IDLE: Duration = Duration::from_mins(1);
/// Replaces the client's limit for a whole request, which `reqwest` can only
/// change, not lift.
const NO_LIMIT: Duration = Duration::from_hours(24 * 365);

/// An answer on its way ([`ServiceClient::stream_form`]). Dropping it closes
/// the connection.
pub struct Transfer {
    client: ServiceClient,
    path: String,
    response: reqwest::Response,
    idle: Duration,
}

impl std::fmt::Debug for Transfer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Transfer(..)")
    }
}

impl ServiceClient {
    /// `POST` a form (`application/x-www-form-urlencoded`) to a path relative
    /// to the base URL and stream the answer. For endpoints that take the
    /// credential as a form field: the instance's own is not sent, and no
    /// field or error reply is ever logged or quoted.
    pub async fn stream_form(
        &self,
        path: &str,
        form: &[(&str, &str)],
    ) -> Result<Transfer, AdapterError> {
        self.stream_form_within(path, form, IDLE).await
    }

    async fn stream_form_within(
        &self,
        path: &str,
        form: &[(&str, &str)],
        idle: Duration,
    ) -> Result<Transfer, AdapterError> {
        if let Some(remaining) = self.throttle_remaining() {
            return Err(AdapterError::Throttled {
                retry_after: Some(remaining),
            });
        }
        self.wait_turn().await?;
        let url = self
            .inner
            .base_url
            .join(path)
            .map_err(|err| AdapterError::Unknown(format!("invalid path {path:?}: {err}")))?;
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form)
            .finish();
        let request = self
            .builder(Method::POST, url, true)
            .timeout(NO_LIMIT)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body);
        let response = tokio::time::timeout(idle, request.send())
            .await
            .map_err(|_| self.broke_off(path, "timed out"))?
            .map_err(|err| self.broke_off(path, &describe(&err)))?;

        let (status, headers) = (response.status(), response.headers());
        let log_path = self.log_path(path);
        let service = self.inner.service;
        tracing::debug!(
            service,
            path = log_path,
            status = status.as_u16(),
            "service stream"
        );
        if !status.is_success() {
            tracing::warn!(
                service,
                path = log_path,
                status = status.as_u16(),
                "service returned an error"
            );
            let err = self.classify(status, headers, &format!("POST {log_path}: HTTP {status}"));
            if let AdapterError::Throttled { retry_after } = &err {
                self.throttle_for(retry_after.unwrap_or(DEFAULT_THROTTLE));
            }
            return Err(err);
        }
        // Without a length or chunks, a broken connection looks like the end.
        let chunked = headers
            .get_all(TRANSFER_ENCODING)
            .iter()
            .next_back()
            .and_then(|codings| codings.to_str().ok()?.rsplit(',').next())
            .is_some_and(|last| last.trim().eq_ignore_ascii_case("chunked"));
        if !headers.contains_key(CONTENT_LENGTH) && !chunked {
            return Err(AdapterError::Unknown(format!(
                "POST {log_path}: an answer that does not say where it ends"
            )));
        }
        self.on_success(headers);
        Ok(Transfer {
            client: self.clone(),
            path: path.to_owned(),
            response,
            idle,
        })
    }

    fn broke_off(&self, path: &str, why: &str) -> AdapterError {
        let detail = self.inner.redactor.redact(why);
        tracing::warn!(service = self.inner.service, path = self.log_path(path), detail = %self.log_text(&detail), "stream failed");
        AdapterError::Transient(detail)
    }
}

impl Transfer {
    /// The service's `Content-Type`, if it sent a readable one.
    #[must_use]
    pub fn content_type(&self) -> Option<&str> {
        self.response.headers().get(CONTENT_TYPE)?.to_str().ok()
    }

    /// The next piece; `None` once everything arrived. An answer that breaks
    /// off or stands still is [`AdapterError::Transient`].
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>, AdapterError> {
        match tokio::time::timeout(self.idle, self.response.chunk()).await {
            Ok(Ok(piece)) => Ok(piece.map(Vec::from)),
            Ok(Err(err)) => Err(self.client.broke_off(&self.path, &describe(&err))),
            Err(_) => Err(self.client.broke_off(&self.path, "timed out")),
        }
    }
}

#[cfg(test)]
mod tests {
    use starr_core::adapters::RateLimit;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use url::Url;

    use super::*;

    const SHORT: Duration = Duration::from_millis(200);

    /// A client of a server that sends `answer` to every request, then
    /// closes the connection or, with `stall`, keeps it open.
    async fn answering(answer: &'static str, stall: bool) -> ServiceClient {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0; 4096];
                let _ = socket.read(&mut request).await;
                socket.write_all(answer.as_bytes()).await.unwrap();
                if stall {
                    tokio::time::sleep(Duration::from_mins(1)).await;
                }
            }
        });
        let limit = RateLimit {
            requests: 100,
            per: Duration::from_secs(1),
        };
        let url = Url::parse(&format!("http://{address}")).unwrap();
        ServiceClient::public("test", limit, url).unwrap()
    }

    async fn all(client: &ServiceClient) -> Result<Vec<u8>, AdapterError> {
        let mut transfer = client.stream_form_within("file", &[], SHORT).await?;
        let mut body = Vec::new();
        while let Some(piece) = transfer.next().await? {
            body.extend(piece);
        }
        Ok(body)
    }

    #[tokio::test]
    async fn a_whole_answer_arrives_with_a_length_or_in_chunks() {
        for answer in [
            "HTTP/1.1 200 OK\r\ncontent-length: 4\r\n\r\nabcd",
            "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n2\r\nab\r\n2\r\ncd\r\n0\r\n\r\n",
        ] {
            assert_eq!(all(&answering(answer, false).await).await.unwrap(), b"abcd");
        }
    }

    #[tokio::test]
    async fn an_answer_that_breaks_off_is_an_error() {
        for answer in [
            "HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nabcd",
            "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n2\r\nab\r\n",
        ] {
            let result = all(&answering(answer, false).await).await;
            assert!(
                matches!(result, Err(AdapterError::Transient(_))),
                "{result:?}"
            );
        }
    }

    /// Without a length nobody can tell a broken connection from the end.
    #[tokio::test]
    async fn an_answer_that_does_not_say_where_it_ends_is_refused() {
        for answer in [
            "HTTP/1.1 200 OK\r\n\r\nabcd",
            "HTTP/1.1 200 OK\r\ntransfer-encoding: identity\r\n\r\nabcd",
        ] {
            let result = all(&answering(answer, false).await).await;
            assert!(
                matches!(result, Err(AdapterError::Unknown(_))),
                "{result:?}"
            );
        }
    }

    #[tokio::test]
    async fn an_answer_that_stands_still_ends_after_the_idle_time() {
        for answer in ["", "HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nabcd"] {
            let result = all(&answering(answer, true).await).await;
            assert!(
                matches!(result, Err(AdapterError::Transient(_))),
                "{result:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_refusal_is_typed_and_pauses_the_client() {
        let refusal = "HTTP/1.1 429 Slow\r\nretry-after: 7\r\ncontent-length: 6\r\n\r\nsecret";
        let client = answering(refusal, false).await;
        let retry_after = Some(Duration::from_secs(7));
        assert_eq!(
            all(&client).await,
            Err(AdapterError::Throttled { retry_after })
        );
        assert!(client.throttled_for().is_some());

        let redirect =
            "HTTP/1.1 302 Found\r\nlocation: http://other.invalid/x\r\ncontent-length: 0\r\n\r\n";
        let result = all(&answering(redirect, false).await).await;
        let to = "POST file: HTTP 302 Found: redirects to http://other.invalid";
        assert_eq!(result, Err(AdapterError::Rejected(to.to_owned())));
    }
}
