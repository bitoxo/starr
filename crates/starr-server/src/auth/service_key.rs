//! The keys of the services an admin runs (`Authorization: Bearer …`), which
//! read the wishlist and report how far they are.
//!
//! A key opens the [`ENDPOINTS`] and nothing else: every other endpoint reads
//! only the session cookie. The other way round, these never read a cookie,
//! so no session opens them, and a page in a browser cannot use one (which
//! is why they need no `Origin`).

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, header};

use starr_db::acquisition_services::Caller;

use super::crypto::hash_token;
use super::{method_name, path_matches};
use crate::AppState;
use crate::api::error::ApiError;
use crate::rate::RateLimits;

/// The endpoints that take the key instead of a session.
pub const ENDPOINTS: &[(&str, &str)] = &[
    ("POST", "/api/v1/acquisition/hello"),
    ("GET", "/api/v1/acquisition/wanted"),
    ("GET", "/api/v1/acquisition/wanted/{id}"),
    ("GET", "/api/v1/acquisition/open"),
    ("POST", "/api/v1/acquisition/wanted/{id}/status"),
];

/// Those that only a sorter calls: an adapter's key gets a 403.
const FOR_SORTERS: &[(&str, &str)] = &[
    ("GET", "/api/v1/acquisition/wanted/{id}/cover"),
    ("GET", "/api/v1/acquisition/corrections/{id}"),
    ("POST", "/api/v1/acquisition/corrections/{id}"),
];

/// Calls a minute with one key: a list every few seconds and the progress
/// of several albums.
const CALLS_PER_MINUTE: usize = 120;

/// Calls a minute without one, from everyone together. The key itself is
/// checked first, so these never keep a service out.
const REFUSED_PER_MINUTE: usize = 30;

/// What was used of both limits, by service; `None` for everyone without a
/// key.
pub type KeyLimits = RateLimits<Option<i64>>;

pub(super) fn is_endpoint(method: &Method, path: &str) -> bool {
    ENDPOINTS
        .iter()
        .chain(FOR_SORTERS)
        .any(|(m, p)| *m == method_name(method) && path_matches(p, path))
}

/// The request came with the key of this service. Placed by [`super::require_session`].
#[derive(Debug, Clone, Copy)]
pub struct ServiceKey(pub Caller);

/// Check the key of a request to one of the [`ENDPOINTS`].
pub(super) async fn check(state: &AppState, headers: &HeaderMap) -> Result<ServiceKey, ApiError> {
    let now = state.clock.now();
    let caller = match presented(headers) {
        Some(key) => {
            let hash = hash_token(key);
            state.db.use_acquisition_key(&hash, now).await?
        }
        None => None,
    };
    let limit = if caller.is_some() {
        CALLS_PER_MINUTE
    } else {
        REFUSED_PER_MINUTE
    };
    state
        .service_key_limits
        .spend(caller.map(|c| c.id), 1, limit, now)
        .map_err(|retry_after| ApiError::RateLimited {
            code: "acquisition.too_many_requests",
            retry_after,
        })?;
    caller.map(ServiceKey).ok_or(ApiError::Unauthenticated)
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
