//! The key of a service the admin runs (`Authorization: Bearer …`), which
//! reads the wishlist and reports how far it is.
//!
//! It opens the [`ENDPOINTS`] and nothing else: every other endpoint reads
//! only the session cookie. The other way round, these never read a cookie,
//! so no session opens them, and a page in a browser cannot use one (which
//! is why they need no `Origin`).

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, header};

use super::crypto::hash_token;
use super::{method_name, path_matches};
use crate::AppState;
use crate::api::error::ApiError;
use crate::rate::RateLimits;

/// The endpoints that take the key instead of a session.
pub const ENDPOINTS: &[(&str, &str)] = &[
    ("GET", "/api/v1/acquisition/wanted"),
    ("POST", "/api/v1/acquisition/wanted/{id}/status"),
];

/// Calls a minute with the key: a list every few seconds and the progress
/// of several albums.
const CALLS_PER_MINUTE: usize = 120;

/// Calls a minute without it, from everyone together. The key itself is
/// checked first, so these never keep the service out.
const REFUSED_PER_MINUTE: usize = 30;

/// What was used of both limits; whether the key was right is the sender.
pub type KeyLimits = RateLimits<bool>;

pub(super) fn is_endpoint(method: &Method, path: &str) -> bool {
    ENDPOINTS
        .iter()
        .any(|(m, p)| *m == method_name(method) && path_matches(p, path))
}

/// The request came with the key. Placed by [`super::require_session`].
#[derive(Debug, Clone, Copy)]
pub struct ServiceKey(());

/// Check the key of a request to one of the [`ENDPOINTS`].
pub(super) async fn check(state: &AppState, headers: &HeaderMap) -> Result<ServiceKey, ApiError> {
    let now = state.clock.now();
    let known = match presented(headers) {
        Some(key) => {
            let hash = hash_token(key);
            state.db.use_acquisition_key(&hash, now).await?
        }
        None => false,
    };
    let limit = if known {
        CALLS_PER_MINUTE
    } else {
        REFUSED_PER_MINUTE
    };
    state
        .service_key_limits
        .spend(known, 1, limit, now)
        .map_err(|retry_after| ApiError::RateLimited {
            code: "acquisition.too_many_requests",
            retry_after,
        })?;
    if known {
        Ok(ServiceKey(()))
    } else {
        Err(ApiError::Unauthenticated)
    }
}

fn presented(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .split_once(' ')
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, key)| key.trim())
}

impl<S: Send + Sync> FromRequestParts<S> for ServiceKey {
    type Rejection = ApiError;
    /// Without the auth layer in front this is a wiring bug: fail loudly.
    fn from_request_parts(
        parts: &mut Parts,
        _: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        std::future::ready(parts.extensions.get::<Self>().copied().ok_or_else(|| {
            tracing::error!(path = %parts.uri.path(), "service key extractor used on an endpoint that is not listed");
            ApiError::Internal
        }))
    }
}
