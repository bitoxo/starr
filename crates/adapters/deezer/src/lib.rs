//! Deezer adapter: [`Probe`] and [`Catalog`] over Deezer's public API
//! (search artists and albums, an album, an artist with their albums,
//! the album charts), plus the image client for Starr's image proxy ([`images`]).
//!
//! An optional, keyless music source an admin switches on next to
//! `MusicBrainz`: fast and popularity-sorted search. **Nothing Deezer
//! answers is stored**: the adapter takes no response cache, its entries
//! carry `deezer:<id>` ids that no record path accepts, and its images are
//! forwarded, never kept (Deezer's terms: private, non-commercial use, no
//! local copies). `MusicBrainz` IDs stay the only identity Starr stores
//! and sends to Lidarr.
//!
//! Deezer answers errors with HTTP 200 and an `error` object: code 800 is
//! "no data" ([`AdapterError::NotFound`]), code 4 the quota
//! ([`AdapterError::Throttled`], pausing every caller), any other error
//! object [`AdapterError::Transient`]. A refusal (403, a bot challenge) is
//! [`AdapterError::Rejected`]: Starr sends its own User-Agent, keeps no
//! cookies and never imitates a browser, and rather accepts being blocked.

pub mod images;
mod wire;

pub use wire::AlbumGenres;

use std::collections::HashMap;
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use starr_adapter_kit::{AuthScheme, ClientOptions, ServiceClient};
use starr_core::adapters::{
    AdapterDescriptor, AdapterError, Budgets, Capability, IdentityRule, Probe, ProbeReport,
    RateLimit, SecretClass, Version,
};
use starr_core::catalog::{
    Catalog, CatalogConfiguration, CatalogDetails, CatalogEntry, CatalogRef, Child, Genre,
    ListQuery, MediaKind, Page, SearchQuery, SecondaryType, SongHit, TitleFacts, WatchProvider,
    song_key,
};

/// Deezer's public API needs no credential.
pub const AUTH: AuthScheme = AuthScheme::None;

/// Base URL operators enter for Deezer's public API.
pub const API_BASE: &str = "https://api.deezer.com";

/// Deezer's terms of use for its API, shown to the admin who adds it and
/// to members under Deezer's results.
pub const TERMS_URL: &str = "https://developers.deezer.com/termsofuse";

/// The API has no version; this stands for "the current one".
const API_VERSION: Version = Version::new(1, 0, 0, 0);

/// A public album the probe reads.
const PROBE_ALBUM: &str = "302127";

/// The prefix of a Deezer title's id at Starr's API edge (`deezer:<id>`).
pub const ID_PREFIX: &str = "deezer:";

/// Results per search kind and page.
pub const PAGE_SIZE: u32 = 25;

/// Pages a search goes at most.
pub const PAGE_CAP: u32 = 20;

/// Albums an artist page lists at most (one request).
pub const ARTIST_ALBUMS: u32 = 100;

/// Albums of the charts read (one request): twice the lane, so it stays
/// full when the admin's release types leave some out. Deezer answers up
/// to about 300.
pub const CHART_ALBUMS: u32 = 100;

/// Longest a request waits for its turn in the budget: Deezer is the fast
/// path, so when it would wait, `MusicBrainz` answers instead.
pub const MAX_WAIT: Duration = Duration::from_secs(2);

/// Longest a search takes in all (its turn plus about three seconds for
/// the answer) before it fails and `MusicBrainz` answers.
pub const SEARCH_WAIT: Duration = Duration::from_secs(5);

/// Songs a song search answers at most.
pub const SONGS: usize = 10;

/// Albums read per song, and album reads one song search makes, at most:
/// they tell a sampler from the artist's own album and leave most of
/// the budget to the searches beside it.
const SONG_ALBUMS: usize = 3;
pub const SONG_ALBUM_READS: usize = 8;

/// Longest a song search waits for those reads; Deezer's own order holds
/// where they come too late.
const SONG_READS_WAIT: Duration = Duration::from_secs(2);

/// Longest the charts take in all before they are left out.
pub const CHART_WAIT: Duration = Duration::from_secs(5);

/// How long every caller pauses after Deezer's quota error (code 4).
pub const QUOTA_PAUSE: Duration = Duration::from_secs(5);

/// Half of the ~50 requests per 5 s Deezer allows per IP, per host.
pub const RATE_LIMIT: RateLimit = RateLimit {
    requests: 25,
    per: Duration::from_secs(5),
};

pub const DESCRIPTOR: AdapterDescriptor = AdapterDescriptor {
    type_id: "deezer",
    display_name: "Deezer",
    capabilities: &[Capability::Metadata],
    min_version: API_VERSION,
    budgets: Budgets {
        rate_limit: RATE_LIMIT,
        login_limit: None,
        expensive_endpoints: &[],
    },
    identity: IdentityRule::SingleUser,
    // No credential at all; the catalog class lets the web process use it
    // for search (like MusicBrainz).
    secret_class: SecretClass::CatalogReadToken,
    lists: &[],
};

/// Deezer's error codes Starr tells apart.
const CODE_QUOTA: i64 = 4;
const CODE_NO_DATA: i64 = 800;

/// Client options in a process that holds `percent` of the host's budget
/// (100 in single-process mode; web 70, worker 30 in split mode). A 503
/// pauses every caller.
#[must_use]
pub fn client_options(percent: u32) -> ClientOptions {
    ClientOptions {
        rate_limit: starr_adapter_kit::share_of(RATE_LIMIT, percent),
        unavailable_is_throttle: true,
        max_wait: Some(MAX_WAIT),
        private_content: false,
    }
}

/// The id of a Deezer title at the API edge: `deezer:<id>`.
#[must_use]
pub fn item_id(id: u64) -> String {
    format!("{ID_PREFIX}{id}")
}

/// The Deezer id of `deezer:<id>` (canonical digits, not 0); `None` for
/// anything else.
#[must_use]
pub fn parse_id(raw: &str) -> Option<u64> {
    let digits = raw.strip_prefix(ID_PREFIX)?;
    digits
        .parse::<u64>()
        .ok()
        .filter(|id| *id > 0 && id.to_string() == digits)
}

/// An album with the ref of its (first) artist, for the album view's link,
/// and what maps it to `MusicBrainz` (read live, never stored).
#[derive(Debug, Clone, PartialEq)]
pub struct DeezerAlbum {
    pub details: CatalogDetails,
    pub artist: Option<CatalogRef>,
    /// The barcode Deezer lists, as it spells it.
    pub upc: Option<String>,
    /// The Deezer ids of the credited (main) artists; the album's artist
    /// when Deezer names no contributors.
    pub credited: Vec<u64>,
}

/// The Deezer adapter. Cheap to clone. It has no cache on purpose.
#[derive(Debug, Clone)]
pub struct Deezer {
    client: ServiceClient,
}

impl Deezer {
    #[must_use]
    pub fn new(client: ServiceClient) -> Self {
        Self { client }
    }

    /// `GET` `path` with `query` and decode it, reading Deezer's error
    /// object first (it comes with HTTP 200).
    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, AdapterError> {
        let raw: serde_json::Value = self
            .client
            .get_json_cached(path, query, None)
            .await
            .map_err(refused)?;
        if let Some(error) = raw.get("error") {
            return Err(self.body_error(path, error));
        }
        T::deserialize(raw).map_err(|err| AdapterError::Unknown(format!("{path}: {err}")))
    }

    fn body_error(&self, path: &str, error: &serde_json::Value) -> AdapterError {
        let error = wire::ErrorWire::deserialize(error).unwrap_or(wire::ErrorWire {
            code: None,
            kind: None,
        });
        match error.code {
            Some(CODE_NO_DATA) => AdapterError::NotFound(format!("{path}: no data")),
            Some(CODE_QUOTA) => {
                self.client.pause_for(QUOTA_PAUSE);
                AdapterError::Throttled {
                    retry_after: Some(QUOTA_PAUSE),
                }
            }
            code => AdapterError::Transient(format!(
                "{path}: Deezer error {} ({})",
                code.map_or_else(|| "without a code".to_owned(), |c| c.to_string()),
                error.kind.as_deref().unwrap_or("no type")
            )),
        }
    }

    async fn search_kind<T: DeserializeOwned>(
        &self,
        kind: &str,
        text: &str,
        index: u32,
    ) -> Result<wire::ListWire<T>, AdapterError> {
        self.get(
            &format!("search/{kind}"),
            &[
                ("q", text.to_owned()),
                ("index", index.to_string()),
                ("limit", PAGE_SIZE.to_string()),
            ],
        )
        .await
    }

    async fn search_now(
        &self,
        text: &str,
        kinds: &[MediaKind],
        page: u32,
    ) -> Result<Page<CatalogEntry>, AdapterError> {
        let index = (page - 1) * PAGE_SIZE;
        let artists = async {
            if kinds.contains(&MediaKind::Artist) {
                self.search_kind::<wire::ArtistWire>("artist", text, index)
                    .await
                    .map(Some)
            } else {
                Ok(None)
            }
        };
        let albums = async {
            if kinds.contains(&MediaKind::Album) {
                self.search_kind::<wire::AlbumWire>("album", text, index)
                    .await
                    .map(Some)
            } else {
                Ok(None)
            }
        };
        let (artists, albums) = tokio::try_join!(artists, albums)?;
        let mut items = Vec::new();
        let mut more = false;
        if let Some(found) = artists {
            more |= has_more(index, found.data.len(), found.total, found.next.as_deref());
            items.extend(
                found
                    .data
                    .into_iter()
                    .filter_map(wire::ArtistWire::into_entry),
            );
        }
        if let Some(found) = albums {
            more |= has_more(index, found.data.len(), found.total, found.next.as_deref());
            items.extend(
                found
                    .data
                    .into_iter()
                    .filter_map(wire::AlbumWire::into_entry),
            );
        }
        Ok(Page {
            items,
            next: (more && page < PAGE_CAP).then_some(page + 1),
        })
    }

    /// Songs matching `text`, in Deezer's order (popular first), at most
    /// [`SONGS`]: one search of [`PAGE_SIZE`] hits, the hits of one song
    /// ([`song_key`]) as one row. Where a song came on several albums, the
    /// artist's own go before samplers: a hit does not say which it is, so
    /// its first albums are read ([`SONG_ALBUM_READS`] at most, kept
    /// nowhere). An album not read goes before a known sampler.
    pub async fn songs(&self, text: &str) -> Result<Vec<SongHit>, AdapterError> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(Vec::new());
        }
        let found: wire::ListWire<wire::SongWire> =
            tokio::time::timeout(SEARCH_WAIT, self.search_kind("track", text, 0))
                .await
                .map_err(|_| AdapterError::Transient("Deezer answered too late".to_owned()))??;
        let mut songs: Vec<Vec<wire::Song>> = Vec::new();
        let mut rows = HashMap::new();
        for hit in found.data.into_iter().filter_map(wire::SongWire::into_song) {
            let row = *rows
                .entry(song_key(&hit.title, &hit.artist))
                .or_insert(songs.len());
            if row == songs.len() {
                songs.push(vec![hit]);
            } else if let Some(song) = songs.get_mut(row)
                && song.iter().all(|s| s.album.item != hit.album.item)
            {
                song.push(hit);
            }
        }
        songs.truncate(SONGS);
        self.own_albums_first(&mut songs).await;
        Ok(songs.into_iter().filter_map(song_hit).collect())
    }

    /// Order each song's hits (Deezer's order within): on an album by the
    /// song's artist, on one Deezer was not asked about, on a sampler.
    async fn own_albums_first(&self, songs: &mut [Vec<wire::Song>]) {
        let mut reads = tokio::task::JoinSet::new();
        for hit in songs
            .iter()
            .filter(|hits| hits.len() > 1)
            .flat_map(|hits| hits.iter().take(SONG_ALBUMS))
            .take(SONG_ALBUM_READS)
        {
            if let Some(id) = parse_id(&hit.album.item.id) {
                let this = self.clone();
                reads.spawn(async move { this.album(id).await });
            }
        }
        let mut albums = HashMap::new();
        let deadline = tokio::time::Instant::now() + SONG_READS_WAIT;
        while let Ok(Some(read)) = tokio::time::timeout_at(deadline, reads.join_next()).await {
            if let Ok(Ok(album)) = read {
                let entry = album.details.entry;
                albums.insert(entry.item.id.clone(), entry);
            }
        }
        for hits in songs {
            hits.sort_by_key(|hit| match albums.get(&hit.album.item.id) {
                Some(album) if is_own(album, &hit.artist) => 0,
                None => 1,
                Some(_) => 2,
            });
            for hit in hits {
                // What the read knows more: credit, types, date, tracks.
                if let Some(mut album) = albums.get(&hit.album.item.id).cloned() {
                    if let Some(facts) = album.album.as_mut() {
                        facts.tracks = Vec::new();
                    }
                    hit.album = album;
                }
            }
        }
    }

    /// Album `id` with its tracklist and its artist's ref.
    pub async fn album(&self, id: u64) -> Result<DeezerAlbum, AdapterError> {
        let mut wire: wire::AlbumWire = self.get(&format!("album/{id}"), &[]).await?;
        let upc = wire
            .upc
            .take()
            .map(|u| u.trim().to_owned())
            .filter(|u| !u.is_empty());
        let mut credited: Vec<u64> = std::mem::take(&mut wire.contributors)
            .into_iter()
            .filter(|c| c.id > 0 && c.role.as_deref() == Some("Main"))
            .map(|c| c.id)
            .collect();
        credited.dedup();
        if credited.is_empty()
            && let Some(artist) = wire.artist.as_ref().filter(|a| a.id > 0)
        {
            credited.push(artist.id);
        }
        let artist = wire
            .artist
            .as_ref()
            .filter(|a| a.id > 0)
            .map(|a| CatalogRef {
                kind: MediaKind::Artist,
                id: item_id(a.id),
            });
        let mut entry = wire
            .into_entry()
            .ok_or_else(|| AdapterError::Unknown(format!("album {id} without a title")))?;
        // The details carry the genres (as `MusicBrainz`'s do), not the facts.
        let genres = entry
            .album
            .as_mut()
            .map_or_default(|a| std::mem::take(&mut a.genres));
        Ok(DeezerAlbum {
            details: details(entry, genres, Vec::new()),
            artist,
            upc,
            credited,
        })
    }

    /// The top [`CHART_ALBUMS`] albums of Deezer's charts, in chart
    /// order: one request, read live and kept nowhere, within
    /// [`CHART_WAIT`]. Deezer picks the country by the asking IP (Starr's
    /// server).
    pub async fn chart_albums(&self) -> Result<Vec<CatalogEntry>, AdapterError> {
        let query = [("limit", CHART_ALBUMS.to_string())];
        let found: wire::ListWire<wire::AlbumWire> =
            tokio::time::timeout(CHART_WAIT, self.get("chart/0/albums", &query))
                .await
                .map_err(|_| AdapterError::Transient("Deezer answered too late".to_owned()))??;
        Ok(found
            .data
            .into_iter()
            .filter_map(wire::AlbumWire::into_entry)
            .collect())
    }

    /// What album `id`'s Deezer genres say: whether it has any, and the
    /// secondary types they stand for (Kids as audio drama, Films/Games as
    /// soundtrack, Comedy as spoken word, Audiobooks as audiobook; music
    /// genres as none): one request, kept nowhere. The charts carry no
    /// genres, so their filter reads them per album.
    pub async fn album_genres(&self, id: u64) -> Result<AlbumGenres, AdapterError> {
        let album: wire::AlbumWire = self.get(&format!("album/{id}"), &[]).await?;
        Ok(album.genres_of())
    }

    /// The country Deezer serves the asking IP (Starr's server) as, the
    /// one [`Self::chart_albums`] are of: `infos`' ISO 3166-1 alpha-2 code
    /// (`CH`), one request within [`CHART_WAIT`], kept nowhere. `None`
    /// when Deezer names no well-formed code.
    pub async fn country(&self) -> Result<Option<String>, AdapterError> {
        #[derive(Deserialize)]
        struct InfosWire {
            country_iso: Option<String>,
        }
        let infos: InfosWire = tokio::time::timeout(CHART_WAIT, self.get("infos", &[]))
            .await
            .map_err(|_| AdapterError::Transient("Deezer answered too late".to_owned()))??;
        Ok(infos
            .country_iso
            .filter(|code| code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())))
    }

    /// The reference of artist `id`'s picture for the image proxy
    /// (`artist:<md5>`), read live (one request, the artist alone);
    /// `None` when Deezer has no picture of them.
    pub async fn artist_picture(&self, id: u64) -> Result<Option<String>, AdapterError> {
        let artist: wire::ArtistWire = self.get(&format!("artist/{id}"), &[]).await?;
        Ok(artist.picture_ref())
    }

    /// Artist `id` with up to [`ARTIST_ALBUMS`] of their albums (two
    /// requests, side by side).
    pub async fn artist(&self, id: u64) -> Result<CatalogDetails, AdapterError> {
        let (artist_path, albums_path) = (format!("artist/{id}"), format!("artist/{id}/albums"));
        let albums_query = [("limit", ARTIST_ALBUMS.to_string())];
        let (artist, albums) = tokio::try_join!(
            self.get::<wire::ArtistWire>(&artist_path, &[]),
            self.get::<wire::ListWire<wire::AlbumWire>>(&albums_path, &albums_query),
        )?;
        let artist_name = artist.name();
        let entry = artist
            .into_entry()
            .ok_or_else(|| AdapterError::Unknown(format!("artist {id} without a name")))?;
        let children = albums
            .data
            .into_iter()
            .filter_map(wire::AlbumWire::into_entry)
            .map(|mut album| {
                // The artist's own albums: their credit is the artist.
                if let (Some(facts), Some(name)) = (album.album.as_mut(), artist_name.as_ref())
                    && facts.artist_credit.is_empty()
                {
                    facts.artist_credit.clone_from(name);
                }
                Child::Album(Box::new(album))
            })
            .collect();
        Ok(details(entry, Vec::new(), children))
    }
}

/// Whether `album` is by `artist` (both as Deezer names them) and no
/// compilation.
fn is_own(album: &CatalogEntry, artist: &str) -> bool {
    album.album.as_ref().is_some_and(|facts| {
        facts.artist_credit.to_lowercase() == artist.to_lowercase()
            && !facts.secondary_types.contains(&SecondaryType::Compilation)
    })
}

/// A song's hits as one, called as on its first album.
fn song_hit(hits: Vec<wire::Song>) -> Option<SongHit> {
    let first = hits.first()?;
    Some(SongHit {
        title: first.title.clone(),
        artist: first.artist.clone(),
        releases: hits.into_iter().map(|hit| hit.album).collect(),
    })
}

/// A 403 (Deezer's bot protection refusing Starr) is a refusal, not a
/// wrong credential: there is none.
fn refused(err: AdapterError) -> AdapterError {
    match err {
        AdapterError::CredentialsInvalid => {
            AdapterError::Rejected("Deezer refuses Starr's requests".to_owned())
        }
        other => other,
    }
}

/// Whether a search page has another after it.
fn has_more(index: u32, got: usize, total: Option<u64>, next: Option<&str>) -> bool {
    if got == 0 {
        return false;
    }
    next.is_some() || total.is_some_and(|total| u64::from(index) + (got as u64) < total)
}

fn details(entry: CatalogEntry, genres: Vec<String>, children: Vec<Child>) -> CatalogDetails {
    let kind = entry.item.kind;
    CatalogDetails {
        entry,
        external_ids: Vec::new(),
        genres: genres
            .into_iter()
            .map(|name| Genre { kind, id: 0, name })
            .collect(),
        trailer: None,
        certifications: Vec::new(),
        watch_offers: Vec::new(),
        children,
        facts: TitleFacts::default(),
    }
}

impl Probe for Deezer {
    fn descriptor(&self) -> &'static AdapterDescriptor {
        &DESCRIPTOR
    }

    async fn probe(&self) -> Result<ProbeReport, AdapterError> {
        let _: wire::AlbumWire = self.get(&format!("album/{PROBE_ALBUM}"), &[]).await?;
        Ok(ProbeReport {
            version: API_VERSION,
        })
    }
}

impl Catalog for Deezer {
    /// Nothing to configure: the empty value means "not offered".
    fn configuration(
        &self,
    ) -> impl std::future::Future<Output = Result<CatalogConfiguration, AdapterError>> + Send {
        std::future::ready(Ok(CatalogConfiguration::default()))
    }

    fn providers(
        &self,
        _kind: MediaKind,
        _region: &str,
    ) -> impl std::future::Future<Output = Result<Vec<WatchProvider>, AdapterError>> + Send {
        std::future::ready(Ok(Vec::new()))
    }

    /// Artists, then albums, each in Deezer's order (popular first): one
    /// request per kind, side by side, [`PAGE_SIZE`] each. Fails as a
    /// whole (so `MusicBrainz` answers) when either fails or the two take
    /// longer than [`SEARCH_WAIT`]. Labels are not searched here.
    async fn search(&self, query: &SearchQuery<'_>) -> Result<Page<CatalogEntry>, AdapterError> {
        let text = query.text.trim();
        if text.is_empty() || !(1..=PAGE_CAP).contains(&query.page) {
            return Ok(Page::end());
        }
        tokio::time::timeout(SEARCH_WAIT, self.search_now(text, query.kinds, query.page))
            .await
            .map_err(|_| AdapterError::Transient("Deezer answered too late".to_owned()))?
    }

    /// No lists (yet).
    fn list(
        &self,
        _query: &ListQuery<'_>,
    ) -> impl std::future::Future<Output = Result<Page<CatalogEntry>, AdapterError>> + Send {
        std::future::ready(Ok(Page::end()))
    }

    /// An album or an artist by its `deezer:<id>`.
    async fn details(
        &self,
        item: &CatalogRef,
        _language: &str,
    ) -> Result<CatalogDetails, AdapterError> {
        let id = parse_id(&item.id)
            .ok_or_else(|| AdapterError::NotFound(format!("not a Deezer id: {:?}", item.id)))?;
        match item.kind {
            MediaKind::Album => Ok(self.album(id).await?.details),
            MediaKind::Artist => self.artist(id).await,
            MediaKind::Movie
            | MediaKind::Series
            | MediaKind::Scene
            | MediaKind::Performer
            | MediaKind::Studio
            | MediaKind::Podcast
            | MediaKind::Label => Err(AdapterError::NotFound(format!(
                "not a Deezer kind: {}",
                item.kind.as_str()
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_is_half_of_deezers_split_seventy_thirty() {
        assert_eq!(RATE_LIMIT.requests, 25);
        assert_eq!(RATE_LIMIT.per, Duration::from_secs(5));
        let per_second = |percent| {
            let limit = client_options(percent).rate_limit;
            f64::from(limit.requests) / limit.per.as_secs_f64()
        };
        assert!((per_second(100) - 5.0).abs() < 0.01);
        assert!((per_second(70) - 3.5).abs() < 0.01);
        assert!((per_second(30) - 1.5).abs() < 0.01);
        let options = client_options(70);
        assert_eq!(options.max_wait, Some(Duration::from_secs(2)));
        assert!(options.unavailable_is_throttle);
        assert!(!options.private_content);
    }

    #[test]
    fn ids_are_canonical_digits_behind_the_prefix() {
        assert_eq!(item_id(302_127), "deezer:302127");
        assert_eq!(parse_id("deezer:302127"), Some(302_127));
        for bad in [
            "302127",
            "deezer:",
            "deezer:0",
            "deezer:0302127",
            "deezer:+1",
            "deezer: 1",
            "deezer:1a",
            "Deezer:1",
            "deezer:99999999999999999999999",
            "b1392450-e666-3926-a536-22c65f834433",
        ] {
            assert_eq!(parse_id(bad), None, "{bad}");
        }
    }

    #[test]
    fn more_pages_follow_next_or_the_total() {
        assert!(has_more(
            0,
            25,
            None,
            Some("https://api.deezer.com/search?index=25")
        ));
        assert!(has_more(0, 25, Some(40), None));
        assert!(!has_more(25, 15, Some(40), None));
        assert!(!has_more(0, 0, Some(40), Some("x")));
    }
}
