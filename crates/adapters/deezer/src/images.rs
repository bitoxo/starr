//! Covers and artist pictures from Deezer's image CDN for Starr's image
//! proxy, so the browser never contacts Deezer. **Never stored**: the
//! proxy forwards each image and keeps no copy (Deezer's terms allow no
//! local copies).
//!
//! An image is kept as a reference, never as a URL: `cover:<md5>` or
//! `artist:<md5>` (32 lower-case hex digits, Deezer's `md5_image`). The
//! proxy builds the URL back from a validated reference only, so it always
//! asks `https://cdn-images.dzcdn.net/images/{cover|artist}/<md5>/<N>x<N>-000000-80-0-0.jpg`
//! and nothing else; redirects are not followed.
//!
//! An artist's picture can also be named by the Deezer artist ID alone
//! (`artist-id:<id>`, see [`artist_id_ref`]): where Starr knows only the
//! ID (its mapping to `MusicBrainz` keeps IDs, never images), the proxy
//! reads the picture's hash live from Deezer and then forwards the
//! picture as above.

use std::time::Duration;

use starr_adapter_kit::{BinaryResponse, ServiceClient};
use starr_core::adapters::{AdapterError, RateLimit};
use url::Url;

/// The `catalog` image convention: `<source>:<ref>`.
pub const POSTER_PREFIX: &str = "deezer:";

/// The one image host Starr asks (the only one seen in Deezer's answers).
pub const CDN_BASE: &str = "https://cdn-images.dzcdn.net";
const CDN_HOST: &str = "cdn-images.dzcdn.net";

/// The square sizes the proxy serves (pixels), all of which Deezer's CDN
/// answers.
pub const IMAGE_SIZES: &[&str] = &["250", "500", "1000"];

/// Largest image accepted (a 1000 px JPEG is about 100 KB).
pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;

/// The CDN documents no limit; a few requests per second, like the other
/// image hosts.
const CDN_RATE_LIMIT: RateLimit = RateLimit {
    requests: 8,
    per: Duration::from_secs(1),
};

/// What an image shows: an album's cover or an artist's picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageKind {
    Cover,
    Artist,
}

impl ImageKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Cover => "cover",
            Self::Artist => "artist",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "cover" => Some(Self::Cover),
            "artist" => Some(Self::Artist),
            _ => None,
        }
    }
}

/// Whether `md5` is Deezer's image hash: 32 lower-case hex digits.
fn valid_md5(md5: &str) -> bool {
    md5.len() == 32
        && md5
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The reference of an image hash: `cover:<md5>` or `artist:<md5>`; `None`
/// for anything that is not a hash.
#[must_use]
pub fn image_ref(kind: ImageKind, md5: &str) -> Option<String> {
    valid_md5(md5).then(|| format!("{}:{md5}", kind.as_str()))
}

/// The reference of a CDN image URL Deezer sent (`picture_xl`,
/// `cover_xl`): https on [`CDN_HOST`] with `/images/{cover|artist}/<md5>/…`
/// only; anything else (an empty hash, another host) is `None`.
#[must_use]
pub fn url_ref(raw: &str) -> Option<String> {
    let url = Url::parse(raw.trim()).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some(CDN_HOST)
        || url.port().is_some()
        || !url.username().is_empty()
    {
        return None;
    }
    let mut segments = url.path_segments()?;
    if segments.next() != Some("images") {
        return None;
    }
    let kind = ImageKind::parse(segments.next()?)?;
    image_ref(kind, segments.next()?)
}

/// The poster of an image reference: `deezer:<ref>`.
#[must_use]
pub fn poster(reference: &str) -> String {
    format!("{POSTER_PREFIX}{reference}")
}

/// What an artist picture named by its Deezer artist ID starts with.
const ARTIST_ID: &str = "artist-id:";

/// The reference of Deezer artist `id`'s picture, read live when the
/// image is asked for: `artist-id:<id>`.
#[must_use]
pub fn artist_id_ref(id: u64) -> String {
    format!("{ARTIST_ID}{id}")
}

/// The Deezer artist ID of an `artist-id:<id>` reference (canonical
/// digits, not 0); `None` for anything else.
#[must_use]
pub fn parse_artist_id_ref(reference: &str) -> Option<u64> {
    let digits = reference.strip_prefix(ARTIST_ID)?;
    digits
        .parse::<u64>()
        .ok()
        .filter(|id| *id > 0 && id.to_string() == digits)
}

/// Whether `size` is one of [`IMAGE_SIZES`].
#[must_use]
pub fn valid_size(size: &str) -> bool {
    IMAGE_SIZES.contains(&size)
}

fn parts(reference: &str) -> Option<(ImageKind, &str)> {
    let (kind, md5) = reference.split_once(':')?;
    let kind = ImageKind::parse(kind)?;
    valid_md5(md5).then_some((kind, md5))
}

/// Whether `reference` is one [`image_ref`] can produce.
#[must_use]
pub fn valid_ref(reference: &str) -> bool {
    parts(reference).is_some()
}

/// The CDN path (without a leading `/`) of a valid reference at a valid
/// size; `None` otherwise.
#[must_use]
pub fn image_path(reference: &str, size: &str) -> Option<String> {
    if !valid_size(size) {
        return None;
    }
    let (kind, md5) = parts(reference)?;
    Some(format!(
        "images/{}/{md5}/{size}x{size}-000000-80-0-0.jpg",
        kind.as_str()
    ))
}

/// Client for Deezer's image CDN, with its own budget.
#[derive(Debug, Clone)]
pub struct DeezerImages {
    client: ServiceClient,
}

impl DeezerImages {
    /// The client for Deezer's CDN.
    pub fn new() -> Result<Self, AdapterError> {
        let base = Url::parse(CDN_BASE)
            .map_err(|err| AdapterError::Unknown(format!("invalid Deezer image host: {err}")))?;
        Self::with_base(base)
    }

    /// The CDN answered by `base` instead (tests, development fakes).
    pub fn with_base(base: Url) -> Result<Self, AdapterError> {
        Ok(Self {
            client: ServiceClient::public("deezer-images", CDN_RATE_LIMIT, base)?,
        })
    }

    /// Fetch one image. Invalid sizes or references are rejected without
    /// a request; a redirect is refused, never followed.
    pub async fn fetch(&self, size: &str, reference: &str) -> Result<BinaryResponse, AdapterError> {
        let path = image_path(reference, size)
            .ok_or_else(|| AdapterError::Rejected("invalid Deezer image reference".to_owned()))?;
        self.client
            .get_bytes(
                &path,
                Some("image/jpeg,image/png,image/webp"),
                MAX_IMAGE_BYTES,
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MD5: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn references_name_a_cover_or_an_artist_hash_only() {
        assert_eq!(
            image_ref(ImageKind::Cover, MD5).as_deref(),
            Some("cover:0123456789abcdef0123456789abcdef")
        );
        assert_eq!(
            image_ref(ImageKind::Artist, MD5).as_deref(),
            Some("artist:0123456789abcdef0123456789abcdef")
        );
        for bad in [
            "",
            "0123",
            &MD5.to_uppercase(),
            &format!("{MD5}0"),
            "g".repeat(32).as_str(),
        ] {
            assert_eq!(image_ref(ImageKind::Cover, bad), None, "{bad}");
        }
        assert!(valid_ref(&format!("cover:{MD5}")));
        for bad in [
            format!("album:{MD5}"),
            format!("cover:{MD5}/x"),
            format!("cover:../{MD5}"),
            format!("cover:{}", MD5.to_uppercase()),
            MD5.to_owned(),
            "cover:".to_owned(),
        ] {
            assert!(!valid_ref(&bad), "{bad}");
        }
    }

    #[test]
    fn an_artist_id_names_their_picture_and_nothing_else() {
        assert_eq!(artist_id_ref(399), "artist-id:399");
        assert_eq!(parse_artist_id_ref("artist-id:399"), Some(399));
        for bad in [
            "artist-id:",
            "artist-id:0",
            "artist-id:0399",
            "artist-id:+1",
            "artist-id:1a",
            "artist-id:99999999999999999999999",
            "artist:399",
            "cover-id:399",
            "399",
        ] {
            assert_eq!(parse_artist_id_ref(bad), None, "{bad}");
        }
        // Never a hash reference: the proxy reads the hash first.
        assert!(!valid_ref("artist-id:399"));
    }

    #[test]
    fn urls_are_read_from_the_one_cdn_host() {
        let url =
            format!("https://cdn-images.dzcdn.net/images/artist/{MD5}/1000x1000-000000-80-0-0.jpg");
        assert_eq!(url_ref(&url), Some(format!("artist:{MD5}")));
        for bad in [
            url.replace("https://", "http://"),
            url.replace("cdn-images", "e-cdns-images"),
            url.replace("dzcdn.net", "dzcdn.net.evil.example"),
            url.replace("dzcdn.net", "dzcdn.net:8443"),
            url.replace(MD5, ""),
            url.replace("/artist/", "/playlist/"),
            "https://api.deezer.com/artist/399/image".to_owned(),
            String::new(),
        ] {
            assert_eq!(url_ref(&bad), None, "{bad}");
        }
    }

    #[test]
    fn sizes_map_to_deezers_square_variants() {
        assert_eq!(
            image_path(&format!("cover:{MD5}"), "500").as_deref(),
            Some("images/cover/0123456789abcdef0123456789abcdef/500x500-000000-80-0-0.jpg")
        );
        assert_eq!(
            image_path(&format!("artist:{MD5}"), "1000").as_deref(),
            Some("images/artist/0123456789abcdef0123456789abcdef/1000x1000-000000-80-0-0.jpg")
        );
        for size in ["1200", "56", "250x250", ""] {
            assert_eq!(image_path(&format!("cover:{MD5}"), size), None, "{size}");
        }
    }
}
