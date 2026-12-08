//! Podcast artwork from Apple's image CDN (`*.mzstatic.com`) for Starr's
//! image proxy, so the browser never contacts Apple.
//!
//! An artwork URL is stored as a reference, never as a URL: the host's
//! label under `mzstatic.com` and the path segments after `/image/thumb/`,
//! joined with `~` (`is1-ssl~Podcasts221~v4~…~mza_1.jpg`); the size
//! segment Apple appends (`600x600bb.jpg`) is dropped. The proxy builds
//! the URL back from a validated reference only, so it always asks
//! `https://<label>.mzstatic.com/image/thumb/…` and nothing else: no other
//! scheme, host, port, user or path can be expressed. Every sampled
//! artwork URL was on `is1-ssl.mzstatic.com` (capabilities.md, "Podcast
//! directories"); hosts `is1-ssl` to `is9-ssl` are accepted, nothing else,
//! so the proxy holds at most nine host clients.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use sha2::{Digest, Sha256};
use starr_adapter_kit::{BinaryResponse, ServiceClient};
use starr_core::adapters::{AdapterError, RateLimit};
use url::Url;

/// The `catalog_item` image convention: `<source>:<ref>`.
pub const POSTER_PREFIX: &str = "itunes:";

/// The domain every artwork host is under.
pub const CDN_DOMAIN: &str = "mzstatic.com";

/// Path every artwork lives under.
const THUMB_PATH: &str = "image/thumb";

/// Separator of a reference's parts (never in a host label or path
/// segment Starr accepts).
const SEPARATOR: char = '~';

/// The square sizes the proxy serves (pixels); Apple scales artwork to any
/// size on request.
pub const ARTWORK_SIZES: &[&str] = &["250", "500", "1200"];

/// Largest artwork accepted (a 1200 px JPEG is well below).
pub const MAX_ARTWORK_BYTES: usize = 10 * 1024 * 1024;

/// Longest reference accepted.
const MAX_REF_LEN: usize = 400;
/// Longest path segment accepted.
const MAX_SEGMENT_LEN: usize = 128;
/// The CDN documents no limit; Starr stays at a few requests per second
/// per host, like the other image hosts.
const CDN_RATE_LIMIT: RateLimit = RateLimit {
    requests: 8,
    per: Duration::from_secs(1),
};

/// `is1-ssl` to `is9-ssl`: the artwork hosts Apple's answers name.
fn valid_label(label: &str) -> bool {
    matches!(
        label.as_bytes(),
        [b'i', b's', b'1'..=b'9', b'-', b's', b's', b'l']
    )
}

fn valid_segment(segment: &str) -> bool {
    (1..=MAX_SEGMENT_LEN).contains(&segment.len())
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && segment.bytes().any(|b| b != b'.')
}

/// Whether `segment` is the size and crop Apple appends: `600x600bb.jpg`,
/// also with another crop code or a quality suffix (`600x600sr.jpg`,
/// `600x600bb-60.jpg`).
fn is_size_segment(segment: &str) -> bool {
    let Some((name, ext)) = segment.rsplit_once('.') else {
        return false;
    };
    if !matches!(ext, "jpg" | "png" | "webp") {
        return false;
    }
    let digits = |s: &str| !s.is_empty() && s.len() <= 5 && s.bytes().all(|b| b.is_ascii_digit());
    let name = match name.rsplit_once('-') {
        Some((name, quality)) if digits(quality) => name,
        _ => name,
    };
    let Some((w, rest)) = name.split_once('x') else {
        return false;
    };
    let split = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let (h, crop) = rest.split_at(split);
    digits(w) && digits(h) && crop.len() <= 3 && crop.bytes().all(|b| b.is_ascii_lowercase())
}

/// The reference of an Apple artwork URL; `None` for anything but https on
/// a host directly under `mzstatic.com` (no user, no port, no query) with
/// a path under `/image/thumb/`.
#[must_use]
pub fn artwork_ref(raw: &str) -> Option<String> {
    let raw = raw.trim();
    // Encodings and dot segments would be resolved by the parser into a
    // path Apple never sent: refused, not normalised.
    if raw.contains('%') || raw.split('/').any(|s| s == "." || s == "..") {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let host = url.host_str()?;
    let label = host.strip_suffix(CDN_DOMAIN)?.strip_suffix('.')?;
    if !valid_label(label) {
        return None;
    }
    let mut segments: Vec<&str> = url
        .path()
        .strip_prefix('/')?
        .strip_prefix(THUMB_PATH)?
        .strip_prefix('/')?
        .split('/')
        .collect();
    if segments.last().is_some_and(|s| is_size_segment(s)) {
        segments.pop();
    }
    if segments.is_empty() || !segments.iter().all(|s| valid_segment(s)) {
        return None;
    }
    let reference = format!("{label}{SEPARATOR}{}", segments.join("~"));
    (reference.len() <= MAX_REF_LEN).then_some(reference)
}

/// The poster of an artwork URL: `itunes:<ref>` ([`artwork_ref`]).
#[must_use]
pub fn poster(raw: &str) -> Option<String> {
    artwork_ref(raw).map(|r| format!("{POSTER_PREFIX}{r}"))
}

/// Whether `size` is one of [`ARTWORK_SIZES`].
#[must_use]
pub fn valid_size(size: &str) -> bool {
    ARTWORK_SIZES.contains(&size)
}

/// The host label and path segments of a reference, if it is valid.
fn parts(reference: &str) -> Option<(&str, Vec<&str>)> {
    if reference.len() > MAX_REF_LEN {
        return None;
    }
    let mut parts = reference.split(SEPARATOR);
    let label = parts.next().filter(|l| valid_label(l))?;
    let segments: Vec<&str> = parts.collect();
    (!segments.is_empty() && segments.iter().all(|s| valid_segment(s))).then_some((label, segments))
}

/// Whether `reference` is a reference [`artwork_ref`] can produce.
#[must_use]
pub fn valid_ref(reference: &str) -> bool {
    parts(reference).is_some()
}

/// The host label and the path (without a leading `/`) of a valid
/// reference at `size`, a JPEG; `None` for an invalid reference or size.
fn artwork_path(reference: &str, size: &str) -> Option<(&'static str, String)> {
    if !valid_size(size) {
        return None;
    }
    let (label, segments) = parts(reference)?;
    let label = LABELS.iter().copied().find(|l| *l == label)?;
    Some((
        label,
        format!("{THUMB_PATH}/{}/{size}x{size}bb.jpg", segments.join("/")),
    ))
}

/// The artwork hosts' labels ([`valid_label`]).
const LABELS: [&str; 9] = [
    "is1-ssl", "is2-ssl", "is3-ssl", "is4-ssl", "is5-ssl", "is6-ssl", "is7-ssl", "is8-ssl",
    "is9-ssl",
];

/// The artwork URL of a valid reference at `size` (a JPEG); `None` for an
/// invalid reference or size.
#[must_use]
pub fn artwork_url(reference: &str, size: &str) -> Option<Url> {
    let (label, path) = artwork_path(reference, size)?;
    Url::parse(&format!("https://{label}.{CDN_DOMAIN}/{path}")).ok()
}

/// A name for the cached file of a reference: letters and digits only
/// (SHA-256, lower-case hex).
#[must_use]
pub fn cache_stem(reference: &str) -> String {
    Sha256::digest(reference.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}

/// Client for Apple's artwork CDN: one client per artwork host, built on
/// first use (at most nine, one per accepted host).
#[derive(Debug)]
pub struct ArtworkCdn {
    /// Development and tests: every host is this base instead.
    base: Option<Url>,
    clients: Mutex<HashMap<String, ServiceClient>>,
}

impl ArtworkCdn {
    /// The client for Apple's CDN.
    #[must_use]
    pub fn new() -> Self {
        Self {
            base: None,
            clients: Mutex::new(HashMap::new()),
        }
    }

    /// Every artwork host answered by `base` instead (tests, development
    /// fakes); paths stay as they are.
    #[must_use]
    pub fn with_base(base: Url) -> Self {
        Self {
            base: Some(base),
            clients: Mutex::new(HashMap::new()),
        }
    }

    fn client(&self, label: &str) -> Result<ServiceClient, AdapterError> {
        let mut clients = self.clients.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(client) = clients.get(label) {
            return Ok(client.clone());
        }
        let base = match &self.base {
            Some(base) => base.clone(),
            None => Url::parse(&format!("https://{label}.{CDN_DOMAIN}/"))
                .map_err(|err| AdapterError::Unknown(format!("invalid artwork host: {err}")))?,
        };
        let client = ServiceClient::public("itunes-artwork", CDN_RATE_LIMIT, base)?;
        clients.insert(label.to_owned(), client.clone());
        Ok(client)
    }

    /// Fetch one artwork. Invalid sizes or references are rejected without
    /// a request.
    pub async fn fetch(&self, size: &str, reference: &str) -> Result<BinaryResponse, AdapterError> {
        let (label, path) = artwork_path(reference, size)
            .ok_or_else(|| AdapterError::Rejected("invalid artwork reference".to_owned()))?;
        self.client(label)?
            .get_bytes(&path, Some("image/jpeg,image/png"), MAX_ARTWORK_BYTES)
            .await
    }
}

impl Default for ArtworkCdn {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://is1-ssl.mzstatic.com/image/thumb/Podcasts221/v4/da/c1/8e/dac18e58-b4c2-525a-2322-b4ec96ee5008/mza_3318470252564262999.jpg/600x600bb.jpg";
    const REF: &str = "is1-ssl~Podcasts221~v4~da~c1~8e~dac18e58-b4c2-525a-2322-b4ec96ee5008~mza_3318470252564262999.jpg";

    #[test]
    fn apple_artwork_becomes_a_reference_and_back() {
        assert_eq!(artwork_ref(URL).as_deref(), Some(REF));
        assert_eq!(poster(URL), Some(format!("itunes:{REF}")));
        // The chart's 100 px PNG, other crops and quality suffixes name the
        // same artwork.
        for size in [
            "100x100bb.png",
            "600x600sr.jpg",
            "600x600bb-60.jpg",
            "1200x1200.webp",
        ] {
            assert_eq!(
                artwork_ref(&URL.replace("600x600bb.jpg", size)).as_deref(),
                Some(REF),
                "{size}"
            );
        }
        assert!(valid_ref(REF));
        assert_eq!(
            artwork_url(REF, "500").map(String::from).as_deref(),
            Some(URL.replace("600x600", "500x500").as_str())
        );
        // Another host under the CDN's domain stays that host.
        let other = URL.replace("is1-ssl", "is5-ssl");
        let other_ref = artwork_ref(&other).unwrap();
        assert!(
            artwork_url(&other_ref, "250")
                .unwrap()
                .as_str()
                .starts_with("https://is5-ssl.mzstatic.com/image/thumb/")
        );
    }

    #[test]
    fn other_schemes_hosts_and_paths_are_refused() {
        let path = "/image/thumb/Podcasts221/v4/da/mza_1.jpg/600x600bb.jpg";
        for bad in [
            format!("http://is1-ssl.mzstatic.com{path}"),
            format!("ftp://is1-ssl.mzstatic.com{path}"),
            format!("https://mzstatic.com{path}"),
            format!("https://evilmzstatic.com{path}"),
            format!("https://is1-ssl.mzstatic.com.evil.example{path}"),
            format!("https://a.b.mzstatic.com{path}"),
            // Only the artwork hosts Apple names, not any label.
            format!("https://aaaa.mzstatic.com{path}"),
            format!("https://is10-ssl.mzstatic.com{path}"),
            format!("https://is0-ssl.mzstatic.com{path}"),
            format!("https://is1.mzstatic.com{path}"),
            format!("https://example.com{path}"),
            format!("https://user@is1-ssl.mzstatic.com{path}"),
            format!("https://is1-ssl.mzstatic.com:8443{path}"),
            format!("https://is1-ssl.mzstatic.com{path}?x=1"),
            "https://is1-ssl.mzstatic.com/image/other/a.jpg".to_owned(),
            "https://is1-ssl.mzstatic.com/image/thumb/600x600bb.jpg".to_owned(),
            "https://is1-ssl.mzstatic.com/image/thumb/a/%2e%2e/b.jpg".to_owned(),
            "https://is1-ssl.mzstatic.com/image/thumb/a/../b.jpg".to_owned(),
            "https://is1-ssl.mzstatic.com/image/thumb/a/b~c/d.jpg".to_owned(),
            "not a url".to_owned(),
        ] {
            assert_eq!(artwork_ref(&bad), None, "{bad}");
        }
    }

    #[test]
    fn references_and_sizes_are_validated_before_any_url_is_built() {
        for bad in [
            "",
            "is1-ssl",
            "is1-ssl~",
            "is1-ssl~..",
            "is1-ssl~a~..~b",
            "IS1~a.jpg",
            "is1.evil.example~a.jpg",
            "is1-ssl~a/b.jpg",
            "is1-ssl~a%2fb.jpg",
            "is1-ssl~a?b",
            "-is1~a.jpg",
            "is1-ssl~a b.jpg",
            "aaaa~a.jpg",
            "is12-ssl~a.jpg",
            "is1-ssl-x~a.jpg",
        ] {
            assert!(!valid_ref(bad), "{bad:?}");
            assert_eq!(artwork_url(bad, "500"), None, "{bad:?}");
        }
        assert!(!valid_ref(&format!("is1-ssl~{}", "a".repeat(MAX_REF_LEN))));
        for bad in ["", "600", "w500", "500x500", "../500"] {
            assert!(!valid_size(bad), "{bad:?}");
            assert_eq!(artwork_url(REF, bad), None);
        }
        assert!(valid_size("1200"));
    }

    #[test]
    fn cache_stems_are_plain_and_stable() {
        let stem = cache_stem(REF);
        assert_eq!(stem.len(), 64);
        assert!(stem.bytes().all(|b| b.is_ascii_alphanumeric()));
        assert_eq!(stem, cache_stem(REF));
        assert_ne!(stem, cache_stem("is5-ssl~a.jpg"));
    }
}
