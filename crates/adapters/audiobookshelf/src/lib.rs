//! Audiobookshelf adapter: [`Probe`], [`Library`] — its `podcast` and
//! `book` libraries and their items, keyed by iTunes ID or feed URL
//! (podcasts) and ASIN or ISBN (audiobooks) — and the read half of
//! [`starr_core::accounts::Accounts`] ([`accounts`]). Read only: every
//! request is a `GET`; account writes are refused without a request.
//!
//! The credential is an API key of a dedicated Audiobookshelf admin user,
//! sent as `Authorization: Bearer` (never `?token=`). What the key lists
//! follows its user's rights: without access to every library, every tag
//! and explicit content the listings look complete while they are not, so
//! the probe refuses such a key ([`CheckError::MissingRights`]) and the
//! library listing is never complete with it.
//!
//! User objects (`GET /api/me`, `GET /api/users`) carry each user's
//! non-expiring legacy token: they are decoded here into the few fields
//! Starr reads, and their bodies are never logged or quoted, not even when
//! they do not parse.
//!
//! Facts and their evidence: `docs/concept/capabilities.md`, section
//! "Audiobookshelf"; recorded answers of Audiobookshelf 2.38.0 in
//! `fixtures/2.38.0/recorded/`.

pub mod accounts;

pub use accounts::{ACCOUNT_RULES, AccountListing, READ_ONLY};

use std::collections::HashSet;
use std::fmt;
use std::fmt::Write as _;
use std::future::Future;
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use starr_adapter_kit::{AuthScheme, ServiceClient};
use starr_core::adapters::{
    AdapterDescriptor, AdapterError, Budgets, Capability, IdentityRule, Listing, Probe,
    ProbeReport, RateLimit, SecretClass, Version,
};
use starr_core::library::{
    ItemKind, ItemLink, Library, LibraryContent, MediaItem, MediaLibrary, ProviderIds, UnitCounts,
    encode_component, normalize_asin, normalize_feed_url, normalize_isbn,
};

/// The API key travels as `Authorization: Bearer`.
pub const AUTH: AuthScheme = AuthScheme::Bearer;

/// Items per page of `GET /api/libraries/:id/items`.
pub const PAGE_SIZE: usize = 100;
/// Upper bound on pages for one listing, against a server that never
/// reaches its total.
const MAX_PAGES: usize = 10_000;
/// Largest `/status` answer read.
const MAX_STATUS_BODY: usize = 1024 * 1024;
/// Largest `/api/me` answer read: it carries the user's listening progress
/// and bookmarks, which grow with use.
const MAX_ME_BODY: usize = 16 * 1024 * 1024;

/// Most characters of a server-supplied string quoted in an error.
const MAX_QUOTED: usize = 32;

/// `text` cut to [`MAX_QUOTED`] characters: a broken or hostile server
/// cannot fill error texts (stored and shown to admins).
fn shortened(text: &str) -> String {
    text.chars().take(MAX_QUOTED).collect()
}

/// The first version with API keys (`capabilities.md`).
pub const MIN_VERSION: Version = Version::new(2, 26, 0, 0);
/// The version that fixed access control around empty allow lists: older
/// ones work, the admin is told to update ([`NOTICE_ACCESS_FIXES`]).
pub const ACCESS_FIXES_VERSION: Version = Version::new(2, 38, 0, 0);
/// Notice code shown for versions older than [`ACCESS_FIXES_VERSION`].
pub const NOTICE_ACCESS_FIXES: &str = "audiobookshelf_access_fixes";

pub const DESCRIPTOR: AdapterDescriptor = AdapterDescriptor {
    type_id: "audiobookshelf",
    display_name: "Audiobookshelf",
    // Accounts: the read half only in this release (`accounts`).
    capabilities: &[Capability::Libraries, Capability::Accounts],
    min_version: MIN_VERSION,
    budgets: Budgets {
        // Audiobookshelf documents no limit for API-key requests (its login
        // limit does not apply to them); item pages are database work on
        // small home servers.
        rate_limit: RateLimit {
            requests: 10,
            per: Duration::from_secs(1),
        },
        login_limit: None,
        expensive_endpoints: &["api/libraries"],
    },
    identity: IdentityRule::RemoteId,
    // An admin API key: opened only by the worker.
    secret_class: SecretClass::ServiceCredential,
    lists: &[],
};

/// What a feed-only podcast is keyed by: the SHA-256 (lower-case hex) of
/// its normalised feed URL. The URL itself is never stored: private feeds
/// carry a per-subscriber secret in their path or query. `None` when the
/// URL is not an absolute http(s) URL.
#[must_use]
pub fn feed_hash(raw: &str) -> Option<String> {
    let normalized = normalize_feed_url(raw)?;
    let digest = Sha256::digest(normalized.as_bytes());
    Some(digest.iter().fold(String::with_capacity(64), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    }))
}

/// Admin notices for an instance at `version` (empty when none applies).
#[must_use]
pub fn notices(version: Version) -> &'static [&'static str] {
    if version < ACCESS_FIXES_VERSION {
        &[NOTICE_ACCESS_FIXES]
    } else {
        &[]
    }
}

/// `GET /status` (no credential): product and version.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    #[serde(default)]
    app: Option<String>,
    #[serde(default)]
    server_version: Option<String>,
}

/// The key's user from `GET /api/me`: only type and permissions; the rest
/// (its legacy token among it) is never decoded.
#[derive(Debug, Deserialize)]
struct Me {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    permissions: Permissions,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
// The three rights the key's user needs, as Audiobookshelf names them.
#[allow(clippy::struct_excessive_bools)]
struct Permissions {
    #[serde(default)]
    access_all_libraries: bool,
    #[serde(default)]
    access_all_tags: bool,
    #[serde(default)]
    access_explicit_content: bool,
}

/// A right the key's user needs for a complete view of the libraries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Right {
    /// "Can access all libraries" (`accessAllLibraries`).
    AllLibraries,
    /// "Can access all tags" (`accessAllTags`).
    AllTags,
    /// "Can access explicit content" (`accessExplicitContent`).
    ExplicitContent,
}

impl Right {
    /// The permission's name in Audiobookshelf's API.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AllLibraries => "accessAllLibraries",
            Self::AllTags => "accessAllTags",
            Self::ExplicitContent => "accessExplicitContent",
        }
    }
}

impl Permissions {
    fn missing(&self) -> Vec<Right> {
        [
            (self.access_all_libraries, Right::AllLibraries),
            (self.access_all_tags, Right::AllTags),
            (self.access_explicit_content, Right::ExplicitContent),
        ]
        .into_iter()
        .filter_map(|(has, right)| (!has).then_some(right))
        .collect()
    }
}

/// Why a check failed: the adapter taxonomy, or a key that works but is
/// not good enough for Starr.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CheckError {
    #[error(transparent)]
    Adapter(#[from] AdapterError),
    /// The key's user is no admin (`user`, `guest`): it cannot manage users.
    #[error("the API key belongs to an Audiobookshelf user of type {kind:?}; Starr needs an admin")]
    NotAdmin { version: Version, kind: String },
    /// The key's user lacks rights, so listings would silently miss items.
    #[error("the API key's Audiobookshelf user lacks {}", MissingList(.missing))]
    MissingRights {
        version: Version,
        missing: Vec<Right>,
    },
}

struct MissingList<'a>(&'a [Right]);

impl fmt::Display for MissingList<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, right) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            f.write_str(right.as_str())?;
        }
        Ok(())
    }
}

impl CheckError {
    /// The version the service reported, when the check got that far.
    #[must_use]
    pub const fn version(&self) -> Option<Version> {
        match self {
            Self::Adapter(AdapterError::VersionUnsupported { found, .. }) => Some(*found),
            Self::Adapter(_) => None,
            Self::NotAdmin { version, .. } | Self::MissingRights { version, .. } => Some(*version),
        }
    }
}

/// One library of `GET /api/libraries`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireLibrary {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    media_type: String,
}

#[derive(Debug, Deserialize)]
struct Libraries {
    libraries: Vec<WireLibrary>,
}

/// One page of `GET /api/libraries/:id/items`.
#[derive(Debug, Deserialize)]
struct ItemPage {
    results: Vec<WireItem>,
    total: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireItem {
    id: String,
    #[serde(default)]
    media_type: String,
    /// The item's folder is gone; Audiobookshelf keeps it until removed.
    #[serde(default)]
    is_missing: bool,
    #[serde(default)]
    is_invalid: bool,
    #[serde(default)]
    media: WireMedia,
}

#[derive(Debug, Default, Deserialize)]
struct WireMedia {
    #[serde(default)]
    metadata: WireMetadata,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireMetadata {
    #[serde(default)]
    title: Option<String>,
    /// Podcasts: a string of digits (numbers are converted on create).
    #[serde(default)]
    itunes_id: Option<serde_json::Value>,
    #[serde(default)]
    feed_url: Option<String>,
    #[serde(default)]
    asin: Option<String>,
    #[serde(default)]
    isbn: Option<String>,
    /// Books: the year as text.
    #[serde(default)]
    published_year: Option<String>,
}

/// The version in `serverVersion` (`2.38.0`).
fn server_version(raw: &str) -> Option<Version> {
    raw.trim().parse().ok()
}

/// What a library holds (`Other` for a type Starr does not read).
fn content(media_type: &str) -> LibraryContent {
    match media_type {
        "podcast" => LibraryContent::Podcasts,
        "book" => LibraryContent::Books,
        _ => LibraryContent::Other,
    }
}

fn itunes_id(value: Option<&serde_json::Value>) -> Option<u64> {
    let id = match value? {
        serde_json::Value::String(s) => s.trim().parse().ok(),
        serde_json::Value::Number(n) => n.as_u64(),
        _ => None,
    };
    id.filter(|id| *id > 0)
}

/// The item as Starr keeps it; `None` for a media type Starr does not read.
fn media_item(item: WireItem) -> Option<MediaItem> {
    let metadata = item.media.metadata;
    let (kind, provider_ids, year) = match item.media_type.as_str() {
        "podcast" => (
            ItemKind::Podcast,
            ProviderIds {
                itunes_podcast: itunes_id(metadata.itunes_id.as_ref()),
                feed_hash: metadata.feed_url.as_deref().and_then(feed_hash),
                ..ProviderIds::default()
            },
            None,
        ),
        "book" => (
            ItemKind::Audiobook,
            ProviderIds {
                asin: metadata.asin.as_deref().and_then(normalize_asin),
                isbn: metadata.isbn.as_deref().and_then(normalize_isbn),
                ..ProviderIds::default()
            },
            metadata
                .published_year
                .as_deref()
                .and_then(|y| y.trim().parse().ok())
                .filter(|y| *y > 0),
        ),
        _ => return None,
    };
    Some(MediaItem {
        remote_id: item.id,
        kind,
        provider_ids,
        title: metadata.title.unwrap_or_default(),
        year,
        units: UnitCounts::Whole,
    })
}

/// `body` decoded; one that does not parse is reported by its error
/// position only, never quoted (user objects carry tokens).
fn decode_quiet<T: DeserializeOwned>(path: &str, body: &[u8]) -> Result<T, AdapterError> {
    serde_json::from_slice(body).map_err(|err| {
        AdapterError::Unknown(format!(
            "response of GET {path} is not the expected JSON (line {}, column {})",
            err.line(),
            err.column()
        ))
    })
}

#[derive(Debug)]
pub struct Audiobookshelf {
    client: ServiceClient,
}

impl Audiobookshelf {
    #[must_use]
    pub fn new(client: ServiceClient) -> Self {
        Self { client }
    }

    /// `GET` a small JSON answer and decode it without ever quoting the
    /// body: with `credential` off nothing identifies Starr (`/status`);
    /// either way a body that does not parse is reported by its error
    /// position only (user objects carry tokens).
    async fn get_quiet<T: DeserializeOwned>(
        &self,
        path: &str,
        credential: bool,
    ) -> Result<T, AdapterError> {
        if credential {
            return self.get_quiet_limited(path, MAX_ME_BODY).await;
        }
        let accept = Some("application/json");
        let response = self
            .client
            .get_bytes_anonymous(path, &[], accept, MAX_STATUS_BODY, |_| false)
            .await?;
        decode_quiet(path, &response.body)
    }

    /// `GET` with the credential, at most `max_body` bytes, decoded like
    /// [`Self::get_quiet`]: a body that does not parse is never quoted.
    async fn get_quiet_limited<T: DeserializeOwned>(
        &self,
        path: &str,
        max_body: usize,
    ) -> Result<T, AdapterError> {
        let response = self
            .client
            .get_bytes(path, Some("application/json"), max_body)
            .await?;
        decode_quiet(path, &response.body)
    }

    /// The key's user's type (at most [`MAX_QUOTED`] characters, as it
    /// ends up in error text) and missing rights (empty: none missing).
    async fn key_user(&self) -> Result<(String, Vec<Right>), AdapterError> {
        let me: Me = self.get_quiet("api/me", true).await?;
        let missing = me.permissions.missing();
        Ok((shortened(&me.kind), missing))
    }

    /// The probe with Starr's own failure reasons: product and version from
    /// `GET /status` (no credential), the version gate, then the key's user
    /// from `GET /api/me`: an admin (or root) with access to every library,
    /// every tag and explicit content.
    pub async fn check(&self) -> Result<ProbeReport, CheckError> {
        let status: Status = self.get_quiet("status", false).await?;
        if status.app.as_deref() != Some("audiobookshelf") {
            return Err(AdapterError::Unknown(
                "the service at this URL is no Audiobookshelf".to_owned(),
            )
            .into());
        }
        let raw = status.server_version.unwrap_or_default();
        let version = server_version(&raw).ok_or_else(|| {
            AdapterError::Unknown(format!(
                "unparseable version {:?}",
                shortened(&self.client.redactor().redact(&raw))
            ))
        })?;
        // Older versions have no API keys: the key cannot be checked.
        DESCRIPTOR.check_version(version)?;
        let (kind, missing) = self.key_user().await?;
        if !matches!(kind.as_str(), "admin" | "root") {
            return Err(CheckError::NotAdmin { version, kind });
        }
        if !missing.is_empty() {
            return Err(CheckError::MissingRights { version, missing });
        }
        Ok(ProbeReport { version })
    }
}

impl Probe for Audiobookshelf {
    fn descriptor(&self) -> &'static AdapterDescriptor {
        &DESCRIPTOR
    }

    /// [`Audiobookshelf::check`], with a key that is not good enough as
    /// [`AdapterError::Rejected`].
    async fn probe(&self) -> Result<ProbeReport, AdapterError> {
        self.check().await.map_err(|err| match err {
            CheckError::Adapter(err) => err,
            other => AdapterError::Rejected(other.to_string()),
        })
    }
}

impl Library for Audiobookshelf {
    /// Audiobookshelf has no server ID.
    fn server_id(&self) -> impl Future<Output = Result<Option<String>, AdapterError>> + Send {
        std::future::ready(Ok(None))
    }

    /// `GET /api/libraries`, unpaged: complete unless an ID repeats or the
    /// key's user lacks a right (then Audiobookshelf leaves libraries or
    /// items out without saying so).
    async fn libraries(&self) -> Result<Listing<MediaLibrary>, AdapterError> {
        let (_, missing) = self.key_user().await?;
        let listed: Libraries = self.client.get_json("api/libraries").await?;
        let mut complete = missing.is_empty();
        let mut seen = HashSet::new();
        let mut items = Vec::with_capacity(listed.libraries.len());
        for library in listed.libraries {
            if !seen.insert(library.id.clone()) {
                complete = false;
                continue;
            }
            items.push(MediaLibrary {
                grant_id: Some(library.id.clone()),
                content: content(&library.media_type),
                id: library.id,
                name: library.name,
            });
        }
        Ok(Listing { items, complete })
    }

    /// The items of one library, page by page from page 0: complete only
    /// when every page reported the same total and exactly that many
    /// distinct items arrived. Missing or invalid items (their folder is
    /// gone) are counted, not listed.
    async fn items(&self, library_id: &str) -> Result<Listing<MediaItem>, AdapterError> {
        let path = format!("api/libraries/{}/items", encode_component(library_id));
        let mut items = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut total: Option<u64> = None;
        let mut unread = false;
        for page in 0..MAX_PAGES {
            let query = [("limit", PAGE_SIZE.to_string()), ("page", page.to_string())];
            let reply: ItemPage = self.client.get_json_cached(&path, &query, None).await?;
            if total.is_some_and(|t| t != reply.total) {
                return Ok(Listing {
                    items,
                    complete: false,
                });
            }
            total = Some(reply.total);
            let received = reply.results.len();
            let before = seen.len();
            for item in reply.results {
                if !seen.insert(item.id.clone()) || item.is_missing || item.is_invalid {
                    continue;
                }
                match media_item(item) {
                    Some(item) => items.push(item),
                    None => unread = true,
                }
            }
            if received > 0 && seen.len() == before {
                // A page with nothing new: the server ignores `page` (or
                // its order shifted). Stop instead of asking until the cap.
                return Ok(Listing {
                    items,
                    complete: false,
                });
            }
            if received == 0 || seen.len() as u64 >= reply.total {
                let complete = !unread && seen.len() as u64 == reply.total;
                return Ok(Listing { items, complete });
            }
        }
        Ok(Listing {
            items,
            complete: false,
        })
    }

    /// `<public url>/item/<id>`, the item page of Audiobookshelf's web
    /// client.
    fn item_url(link: &ItemLink<'_>) -> String {
        format!(
            "{}/item/{}",
            link.public_url.trim_end_matches('/'),
            encode_component(link.remote_id)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_strings_in_errors_are_cut_short() {
        assert_eq!(shortened("user"), "user");
        assert_eq!(shortened(&"x".repeat(10_000)).len(), MAX_QUOTED);
        assert_eq!(shortened("äöü"), "äöü");
    }

    #[test]
    fn a_private_feed_never_ends_up_in_its_key() {
        let url = "https://www.example.com/rss/show?auth=SECRET-TOKEN";
        let hash = feed_hash(url).unwrap();
        assert_eq!(hash.len(), 64);
        assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(!hash.contains("SECRET"));
        // Same feed, same key: scheme, host case and a trailing slash do not count.
        assert_eq!(
            feed_hash("HTTP://Feeds.Example.com/one/"),
            feed_hash("https://feeds.example.com/one")
        );
        assert_ne!(
            feed_hash("https://feeds.example.com/one"),
            feed_hash("https://feeds.example.com/two")
        );
        assert_eq!(feed_hash("ftp://feeds.example.com/one"), None);
    }

    #[test]
    fn versions_are_read_from_the_server_version() {
        assert_eq!(server_version("2.38.0"), Some(Version::new(2, 38, 0, 0)));
        assert_eq!(server_version(" 2.26.1 "), Some(Version::new(2, 26, 1, 0)));
        assert_eq!(server_version("v2.38.0"), None);
        assert_eq!(server_version(""), None);
    }

    #[test]
    fn versions_before_the_access_fixes_get_a_notice() {
        assert_eq!(notices(Version::new(2, 26, 0, 0)), [NOTICE_ACCESS_FIXES]);
        assert_eq!(notices(Version::new(2, 37, 2, 0)), [NOTICE_ACCESS_FIXES]);
        assert_eq!(notices(Version::new(2, 38, 0, 0)), [] as [&str; 0]);
        assert_eq!(notices(Version::new(3, 0, 0, 0)), [] as [&str; 0]);
    }

    #[test]
    fn links_open_the_item_page() {
        let link = ItemLink {
            public_url: "https://listen.example.com/audiobookshelf/",
            server_id: None,
            remote_id: "1456eb6a-7276-4217-8c19-1adc33f2b791",
        };
        assert_eq!(
            Audiobookshelf::item_url(&link),
            "https://listen.example.com/audiobookshelf/item/1456eb6a-7276-4217-8c19-1adc33f2b791"
        );
        let odd = ItemLink {
            remote_id: "a/b c",
            ..link
        };
        assert!(Audiobookshelf::item_url(&odd).ends_with("/item/a%2Fb%20c"));
    }

    #[test]
    fn itunes_ids_are_read_from_text_or_numbers() {
        let id = |v: serde_json::Value| itunes_id(Some(&v));
        assert_eq!(id(serde_json::json!("1000000001")), Some(1_000_000_001));
        assert_eq!(id(serde_json::json!(42)), Some(42));
        assert_eq!(id(serde_json::json!("0")), None);
        assert_eq!(id(serde_json::json!("abc")), None);
        assert_eq!(id(serde_json::Value::Null), None);
    }
}
