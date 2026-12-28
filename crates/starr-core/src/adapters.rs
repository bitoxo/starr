//! Adapter contract: what every service adapter declares and guarantees.
//! Pure types and traits; HTTP lives in `starr-adapter-kit`, adapters in
//! `crates/adapters/<name>`.

use std::cmp::Ordering;
use std::fmt;
use std::future::Future;
use std::str::FromStr;
use std::time::Duration;

/// What an adapter can do for Starr. Each capability maps to capability
/// traits the adapter implements; [`Probe`] is implied for every adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Capability {
    /// Catalog metadata (titles, posters, IDs).
    Metadata,
    /// Fulfils requests (adds titles to the service).
    Requests,
    /// Manages accounts in the service.
    Accounts,
    /// Libraries in the service: reading what they hold ([`Library`](crate::library::Library));
    /// granting access to them comes with accounts (phase 2).
    Libraries,
    /// Hands an account the plays it recorded
    /// ([`PlayHistory`](crate::plays::PlayHistory)).
    PlayHistory,
    /// Lists every music track it holds
    /// ([`TrackInventory`](crate::tracks::TrackInventory)).
    Tracks,
    /// Keeps private playlists in its accounts
    /// ([`Playlists`](crate::playlists::Playlists)).
    Playlists,
    /// Hands out the original files of its music tracks
    /// ([`AudioSource`](crate::audio::AudioSource)).
    Audio,
    /// Scans its files when asked to ([`Scan`](crate::scan::Scan)).
    Scan,
}

impl Capability {
    pub const ALL: [Self; 9] = [
        Self::Metadata,
        Self::Requests,
        Self::Accounts,
        Self::Libraries,
        Self::PlayHistory,
        Self::Tracks,
        Self::Playlists,
        Self::Audio,
        Self::Scan,
    ];

    /// Stable name used in the database and the API.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Metadata => "metadata",
            Self::Requests => "requests",
            Self::Accounts => "accounts",
            Self::Libraries => "libraries",
            Self::PlayHistory => "play_history",
            Self::Tracks => "tracks",
            Self::Playlists => "playlists",
            Self::Audio => "audio",
            Self::Scan => "scan",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == s)
    }
}

/// A service version as reported by the service, up to four numeric parts
/// (`5.14.0.9383`). Missing parts count as zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Version([u64; 4]);

impl Version {
    #[must_use]
    pub const fn new(major: u64, minor: u64, patch: u64, build: u64) -> Self {
        Self([major, minor, patch, build])
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.cmp(&other.0)
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch, build] = self.0;
        write!(f, "{major}.{minor}.{patch}.{build}")
    }
}

/// The string is not a version of the form `1`, `1.2`, `1.2.3` or `1.2.3.4`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a version: {0:?}")]
pub struct VersionParseError(pub String);

impl FromStr for Version {
    type Err = VersionParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || VersionParseError(s.to_owned());
        let mut parts = [0u64; 4];
        for (index, piece) in s.trim().split('.').enumerate() {
            let slot = parts.get_mut(index).ok_or_else(err)?;
            if piece.is_empty() || !piece.bytes().all(|b| b.is_ascii_digit()) {
                return Err(err());
            }
            *slot = piece.parse().map_err(|_| err())?;
        }
        Ok(Self(parts))
    }
}

/// At most `requests` calls per `per`, with bursts up to `requests`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimit {
    pub requests: u32,
    pub per: Duration,
}

/// What a service tolerates. All calls to one service instance share one
/// limiter built from `rate_limit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budgets {
    pub rate_limit: RateLimit,
    /// Limit on logins, if the service has one (health checks never log in).
    pub login_limit: Option<RateLimit>,
    /// Endpoints that are expensive for the service; callers use them sparingly.
    pub expensive_endpoints: &'static [&'static str],
}

/// How the service identifies the people using it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityRule {
    /// The service has one operator account and no per-person identity;
    /// Starr acts as that account and never provisions users.
    SingleUser,
    /// The service keys users by its own ID (Jellyfin, Emby); names may
    /// change, so Starr owns accounts by that remote ID.
    RemoteId,
}

/// Which key seals an adapter's credential.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecretClass {
    /// Write-capable admin keys (Radarr, Sonarr, Jellyfin, Emby, …): sealed
    /// with the worker's `secret.key`, opened only by worker code.
    ServiceCredential,
    /// Read-only catalog tokens (TMDB, later `MusicBrainz`, `StashDB`, …):
    /// sealed with the web-held `web.key`, so interactive search and
    /// discover can call the catalog from the web process.
    CatalogReadToken,
}

impl SecretClass {
    /// Stable name used in the database.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ServiceCredential => "service",
            Self::CatalogReadToken => "catalog",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        [Self::ServiceCredential, Self::CatalogReadToken]
            .into_iter()
            .find(|c| c.as_str() == s)
    }
}

/// Static description of an adapter type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdapterDescriptor {
    /// Stable id stored with each service instance, e.g. `radarr`.
    pub type_id: &'static str,
    /// Product name shown in the UI.
    pub display_name: &'static str,
    /// Declared capabilities. Phase 0 adapters may declare a capability they
    /// do not implement yet; Starr only calls traits the adapter implements.
    pub capabilities: &'static [Capability],
    /// Oldest service version the adapter supports. There is no upper
    /// bound: newer releases are accepted.
    pub min_version: Version,
    pub budgets: Budgets,
    pub identity: IdentityRule,
    /// Which key seals the instance's credential.
    pub secret_class: SecretClass,
    /// Browse lists a catalog serves, in display order; empty for
    /// adapters without [`Capability::Metadata`].
    pub lists: &'static [crate::catalog::ListKind],
}

impl AdapterDescriptor {
    /// Accept the minimum version and anything newer.
    pub fn check_version(&self, found: Version) -> Result<(), AdapterError> {
        if found >= self.min_version {
            Ok(())
        } else {
            Err(AdapterError::VersionUnsupported {
                found,
                min: self.min_version,
            })
        }
    }
}

/// The fixed error taxonomy. Retry, alerting and display decide on the
/// variant only; the strings are for logs and run reports and must never
/// contain secrets. Deliberately not `#[non_exhaustive]`, so every match is
/// exhaustive.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AdapterError {
    /// Network trouble, timeout or server error; retrying later may help.
    #[error("transient failure: {0}")]
    Transient(String),
    /// The service asked us to slow down.
    #[error("throttled by the service (retry after {retry_after:?})")]
    Throttled { retry_after: Option<Duration> },
    /// The service rejected the credentials.
    #[error("credentials rejected by the service")]
    CredentialsInvalid,
    /// The addressed object does not exist in the service.
    #[error("not found: {0}")]
    NotFound(String),
    /// The service permanently refused the request.
    #[error("rejected by the service: {0}")]
    Rejected(String),
    /// The service runs a version older than the adapter's minimum.
    #[error("version {found} is older than the minimum supported {min}")]
    VersionUnsupported { found: Version, min: Version },
    /// Anything else, e.g. a response that does not parse.
    #[error("unexpected response: {0}")]
    Unknown(String),
}

impl AdapterError {
    /// Stable machine-readable code (stored as `last_error`, shown by the UI).
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Transient(_) => "transient",
            Self::Throttled { .. } => "throttled",
            Self::CredentialsInvalid => "credentials_invalid",
            Self::NotFound(_) => "not_found",
            Self::Rejected(_) => "rejected",
            Self::VersionUnsupported { .. } => "version_unsupported",
            Self::Unknown(_) => "unknown",
        }
    }
}

/// Result of a list operation. Decisions about absence ("not in the
/// service") are only allowed on a `complete` listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing<T> {
    pub items: Vec<T>,
    /// `true` only with proof that `items` is everything the service has.
    pub complete: bool,
}

/// What a successful probe proved: reachable, credentials accepted, and
/// this version (at least the adapter's minimum).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbeReport {
    pub version: Version,
}

/// The cheapest call that proves reachability, credentials and version.
/// Never a login. Every adapter implements it.
pub trait Probe: Send + Sync {
    fn descriptor(&self) -> &'static AdapterDescriptor;

    fn probe(&self) -> impl Future<Output = Result<ProbeReport, AdapterError>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_parse_and_compare() {
        let v: Version = "5.14.0.9383".parse().unwrap();
        assert_eq!(v, Version::new(5, 14, 0, 9383));
        assert_eq!("6".parse::<Version>().unwrap(), Version::new(6, 0, 0, 0));
        assert!(Version::new(5, 2, 0, 0) < Version::new(5, 10, 0, 0));
        assert_eq!(v.to_string(), "5.14.0.9383");
        for bad in ["", "5.", "v5", "5.1.2.3.4", "5.x", "-1", "5 .1"] {
            assert!(bad.parse::<Version>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn descriptor_accepts_the_minimum_and_newer_and_rejects_older() {
        let descriptor = AdapterDescriptor {
            type_id: "x",
            display_name: "X",
            capabilities: &[],
            min_version: Version::new(5, 0, 0, 0),
            budgets: Budgets {
                rate_limit: RateLimit {
                    requests: 1,
                    per: Duration::from_secs(1),
                },
                login_limit: None,
                expensive_endpoints: &[],
            },
            identity: IdentityRule::SingleUser,
            secret_class: SecretClass::ServiceCredential,
            lists: &[],
        };
        assert!(descriptor.check_version(Version::new(5, 0, 0, 0)).is_ok());
        assert!(descriptor.check_version(Version::new(5, 1, 0, 0)).is_ok());
        // No upper bound: far newer releases are accepted.
        assert!(
            descriptor
                .check_version(Version::new(7, 0, 3, 10918))
                .is_ok()
        );
        assert!(descriptor.check_version(Version::new(99, 0, 0, 0)).is_ok());
        let err = descriptor
            .check_version(Version::new(4, 7, 5, 7809))
            .unwrap_err();
        assert_eq!(err.code(), "version_unsupported");
        assert_eq!(
            err.to_string(),
            "version 4.7.5.7809 is older than the minimum supported 5.0.0.0"
        );
    }

    #[test]
    fn secret_class_names_round_trip() {
        for c in [
            SecretClass::ServiceCredential,
            SecretClass::CatalogReadToken,
        ] {
            assert_eq!(SecretClass::parse(c.as_str()), Some(c));
        }
        assert_eq!(SecretClass::parse("totp"), None);
    }

    #[test]
    fn capability_names_round_trip() {
        for c in Capability::ALL {
            assert_eq!(Capability::parse(c.as_str()), Some(c));
        }
        assert_eq!(Capability::parse("nope"), None);
    }
}
