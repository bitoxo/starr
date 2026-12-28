//! Audiobookshelf as the podcast source ([`Source`]): podcasts subscribed in
//! one `podcast` library, looked up by iTunes ID and then by feed, created
//! with auto-download on, the newest feed episode downloaded once, and
//! auto-download turned off again when nobody wants the podcast. Evidence:
//! `docs/concept/capabilities.md`, "Audiobookshelf" › Podcasts (verified on
//! 2.38.0 in a disposable container), recorded answers in
//! `fixtures/2.38.0/recorded/podcasts/`.
//!
//! Rules (each one a contract test):
//! - Audiobookshelf dedupes creates **only by path**: the same feed at
//!   another path becomes a second podcast. So every add looks the podcast
//!   up first, by iTunes ID and then by the hash of its normalised feed URL,
//!   under a per-instance lock, and only creates when neither is there;
//! - the path is `<folder>/<title made safe for a folder name>`; when that
//!   path is taken (by another podcast, possibly in another library) the
//!   iTunes ID is appended;
//! - a new subscription downloads nothing, and `download-episodes` stores a
//!   second copy of an episode that is already there. So the newest feed
//!   episode is downloaded only while the podcast has no episode, and only
//!   when neither its GUID nor its enclosure URL is queued, downloading or
//!   present (queue first, then the item: an episode leaves the queue only
//!   after it was stored). A retry never downloads twice;
//! - Starr never sets `maxEpisodesToKeep` (it deletes episodes and every
//!   user's progress), leaves the episode limit and schedule at
//!   Audiobookshelf's defaults, and never deletes a podcast or an episode;
//!   stopping only turns auto-download off;
//! - Audiobookshelf turns auto-download off itself after repeated failed
//!   feed checks: the item then reads as not monitored, which the caller
//!   tells apart from its own stop;
//! - every write needs an admin key (checked before anything is sent);
//! - feed URLs and episode enclosure URLs are secrets (private feeds carry
//!   tokens in them): replies carrying them are decoded without ever being
//!   quoted, requests carrying them are sent as sensitive (an error reply is
//!   neither logged nor quoted), and they never show in `Debug` output.
//!
//! Requests sent (and nothing else): `GET /api/libraries`,
//! `GET /api/libraries/{id}/items?limit=&page=`, `GET /api/items/{id}`,
//! `GET /api/libraries/{id}/episode-downloads`, `POST /api/podcasts`,
//! `POST /api/podcasts/feed`, `POST /api/podcasts/{id}/download-episodes`,
//! `PATCH /api/items/{id}/media {autoDownloadEpisodes}`; for the admin
//! check `GET /status` and `GET /api/me`.

use std::collections::HashSet;
use std::fmt;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use starr_core::adapters::{AdapterDescriptor, AdapterError, Listing, Probe, ProbeReport};
use starr_core::library::encode_component;
use starr_core::source::{
    AddOutcome, AddRequest, Deviation, Files, LibraryFolder, LibraryItem, Lookup, MonitorScope,
    NaturalKey, PodcastAdd, Progress, QualityProfile, QueueEntry, QueueState, RootFolder, Source,
    SourceLibrary, WriteReport,
};

use crate::{
    Audiobookshelf, DESCRIPTOR, Libraries, MAX_PAGES, PAGE_SIZE, WireLibrary, decode_quiet,
    feed_hash, itunes_id,
};

/// Serializes podcast writes per instance: two adds of one podcast would
/// otherwise both pass the lookup and create twins at different paths.
const WRITE_LOCK: &str = "podcasts.write";
/// Largest answer read for one items page, one item or the queue.
pub(crate) const MAX_BODY: usize = 32 * 1024 * 1024;
/// Most characters of a podcast's folder name.
const MAX_FOLDER_NAME: usize = 120;

/// A URL that may carry a secret (a feed or an episode enclosure): kept
/// for the request that needs it, never shown.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
struct Hidden(String);

impl fmt::Debug for Hidden {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[withheld]")
    }
}

/// One page of `GET /api/libraries/{id}/items`, as the source reads it.
#[derive(Debug, Deserialize)]
struct Page {
    results: Vec<Item>,
    total: u64,
}

/// A library item as the source reads it (`GET /api/items/{id}` or an
/// items page).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    id: String,
    #[serde(default)]
    folder_id: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    added_at: Option<i64>,
    #[serde(default)]
    media_type: String,
    #[serde(default)]
    is_missing: bool,
    #[serde(default)]
    is_invalid: bool,
    #[serde(default)]
    media: Media,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Media {
    #[serde(default)]
    auto_download_episodes: bool,
    /// Items pages count the episodes; single items list them.
    #[serde(default)]
    num_episodes: Option<u64>,
    #[serde(default)]
    /// Only counted (each carries its enclosure URL: never decoded).
    episodes: Vec<serde::de::IgnoredAny>,
    #[serde(default)]
    metadata: Metadata,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    itunes_id: Option<Value>,
    #[serde(default)]
    feed_url: Option<Hidden>,
}

impl Item {
    fn is_listed_podcast(&self) -> bool {
        self.media_type == "podcast" && !self.is_missing && !self.is_invalid
    }

    fn episode_count(&self) -> u64 {
        (self.media.episodes.len() as u64).max(self.media.num_episodes.unwrap_or(0))
    }

    fn itunes(&self) -> Option<u64> {
        itunes_id(self.media.metadata.itunes_id.as_ref())
    }

    fn feed_hash(&self) -> Option<String> {
        self.media
            .metadata
            .feed_url
            .as_ref()
            .and_then(|url| feed_hash(&url.0))
    }
}

/// `{id}` of the item `POST /api/podcasts` answers (the rest, the feed URL
/// among it, is never decoded).
#[derive(Debug, Deserialize)]
struct Created {
    id: String,
}

/// `POST /api/podcasts/feed`: the feed as Audiobookshelf parsed it. The
/// episodes stay JSON: the newest goes back to Audiobookshelf as it came.
#[derive(Deserialize)]
struct FeedReply {
    podcast: FeedPodcast,
}

#[derive(Deserialize)]
struct FeedPodcast {
    #[serde(default)]
    episodes: Vec<Value>,
}

/// `GET /api/libraries/{id}/episode-downloads`: the running download
/// (absent while idle) and the waiting ones.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Queue {
    #[serde(default)]
    current_download: Option<Download>,
    queue: Vec<Download>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Download {
    #[serde(default)]
    library_item_id: Option<String>,
    #[serde(default)]
    guid: Option<String>,
    #[serde(default)]
    url: Option<Hidden>,
}

impl Queue {
    /// The entries of item `id`: the running one first.
    fn of<'a>(&'a self, id: &'a str) -> impl Iterator<Item = (QueueState, &'a Download)> + 'a {
        self.current_download
            .iter()
            .map(|d| (QueueState::Downloading, d))
            .chain(self.queue.iter().map(|d| (QueueState::Queued, d)))
            .filter(move |(_, d)| d.library_item_id.as_deref() == Some(id))
    }
}

/// `title` made safe as a folder name the way Audiobookshelf's own "add
/// podcast" dialog does it (`sanitizeFilename`): the first colon becomes
/// ` - `, characters no file system takes and control characters go,
/// whitespace collapses, trailing dots and spaces go; capped in length.
fn folder_name(title: &str) -> String {
    let replaced = title.replacen(':', " - ", 1);
    let kept: String = replaced
        .chars()
        .filter(|c| {
            !matches!(c, '/' | '?' | '<' | '>' | '\\' | ':' | '*' | '|' | '"')
                && !c.is_control()
                && !('\u{80}'..='\u{9f}').contains(c)
        })
        .collect();
    let collapsed = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let capped: String = collapsed.chars().take(MAX_FOLDER_NAME).collect();
    let name = capped.trim_end_matches(['.', ' ']);
    let reserved = {
        let stem = name
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
            || ((stem.starts_with("com") || stem.starts_with("lpt"))
                && stem.len() == 4
                && stem.ends_with(|c: char| c.is_ascii_digit()))
    };
    if reserved || name.chars().all(|c| c == '.') {
        String::new()
    } else {
        name.to_owned()
    }
}

/// The newest episode of a parsed feed by publication date (the feed's
/// order is not reliable), among those with an enclosure to download.
fn newest_episode(episodes: &[Value]) -> Option<&Value> {
    episodes
        .iter()
        .filter(|e| {
            e["enclosure"]["url"]
                .as_str()
                .is_some_and(|u| !u.is_empty())
        })
        .filter_map(|e| e["publishedAt"].as_i64().map(|at| (at, e)))
        .fold(None, |best: Option<(i64, &Value)>, (at, e)| match best {
            Some((top, _)) if top >= at => best,
            _ => Some((at, e)),
        })
        .map(|(_, e)| e)
}

/// The podcast's iTunes ID; anything else is no podcast key.
fn itunes_key(key: NaturalKey) -> Result<u64, AdapterError> {
    match key {
        NaturalKey::ItunesPodcast(id) => Ok(id),
        other => Err(AdapterError::Rejected(format!(
            "Audiobookshelf subscribes podcasts, not {other}"
        ))),
    }
}

/// Podcasts have no units (no seasons Starr monitors one by one).
fn whole(scope: &MonitorScope) -> Result<(), AdapterError> {
    match scope {
        MonitorScope::Item => Ok(()),
        MonitorScope::Units(_) => Err(AdapterError::Rejected(
            "podcasts have no seasons or albums to monitor".to_owned(),
        )),
    }
}

/// Audiobookshelf as the source of one `podcast` library, from
/// [`Audiobookshelf::podcast_source`].
#[derive(Debug)]
pub struct PodcastSource {
    abs: Audiobookshelf,
    library_id: String,
    /// The feed hash of the podcast asked about (catalog key
    /// `podcast_feed`): podcasts imported from a feed carry no iTunes ID.
    feed_hash: Option<String>,
}

impl Audiobookshelf {
    /// The podcast source half for library `library_id`: podcasts are
    /// looked up there by iTunes ID, then by `feed_hash` (SHA-256 of the
    /// normalised feed URL, [`feed_hash`]; an add also uses its own feed).
    #[must_use]
    pub fn podcast_source(self, library_id: String, feed_hash: Option<String>) -> PodcastSource {
        PodcastSource {
            abs: self,
            library_id,
            feed_hash,
        }
    }

    /// The `podcast` libraries with their folders, as a podcast source's
    /// settings pick from. Complete unless an ID repeats or the key's user
    /// lacks a right (then Audiobookshelf leaves libraries out).
    pub async fn podcast_libraries(&self) -> Result<Listing<SourceLibrary>, AdapterError> {
        let (_, missing) = self.key_user().await?;
        let listed: Libraries = self.client.get_json("api/libraries").await?;
        let mut complete = missing.is_empty();
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        for library in listed.libraries {
            if !seen.insert(library.id.clone()) {
                complete = false;
                continue;
            }
            if library.media_type == "podcast" {
                items.push(source_library(library));
            }
        }
        Ok(Listing { items, complete })
    }
}

fn source_library(library: WireLibrary) -> SourceLibrary {
    SourceLibrary {
        id: library.id,
        name: library.name,
        folders: library
            .folders
            .into_iter()
            .map(|f| LibraryFolder {
                id: f.id,
                path: f.full_path,
            })
            .collect(),
    }
}

impl PodcastSource {
    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, AdapterError> {
        let response = self
            .abs
            .client
            .get_bytes(path, Some("application/json"), MAX_BODY)
            .await?;
        decode_quiet(path, &response.body)
    }

    /// The source's library with its folders; refused if it is gone or
    /// holds no podcasts.
    async fn library(&self) -> Result<SourceLibrary, AdapterError> {
        let listed: Libraries = self.abs.client.get_json("api/libraries").await?;
        let library = listed
            .libraries
            .into_iter()
            .find(|l| l.id == self.library_id)
            .ok_or_else(|| {
                AdapterError::Rejected(
                    "the podcast library chosen for this category is gone from Audiobookshelf"
                        .to_owned(),
                )
            })?;
        if library.media_type != "podcast" {
            return Err(AdapterError::Rejected(
                "the library chosen for this category holds no podcasts".to_owned(),
            ));
        }
        Ok(source_library(library))
    }

    /// Every item of the library; an error unless the listing is complete
    /// (a short listing could make Starr subscribe a podcast twice).
    async fn items(&self) -> Result<Vec<Item>, AdapterError> {
        let base = format!("api/libraries/{}/items", encode_component(&self.library_id));
        let mut items = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut total: Option<u64> = None;
        for page in 0..MAX_PAGES {
            let reply: Page = self
                .get(&format!("{base}?limit={PAGE_SIZE}&page={page}"))
                .await?;
            if total.is_some_and(|t| t != reply.total) {
                break;
            }
            total = Some(reply.total);
            let received = reply.results.len();
            let before = seen.len();
            for item in reply.results {
                if seen.insert(item.id.clone()) {
                    items.push(item);
                }
            }
            if received > 0 && seen.len() == before {
                break;
            }
            if received == 0 || seen.len() as u64 >= reply.total {
                if seen.len() as u64 == reply.total {
                    return Ok(items);
                }
                break;
            }
        }
        Err(AdapterError::Transient(
            "the podcast library's listing did not complete; nothing is subscribed until it does"
                .to_owned(),
        ))
    }

    /// The podcast with iTunes ID `id`, else the one with the feed: the
    /// oldest when there are several (Audiobookshelf lets the same feed in
    /// twice under different paths). Its index in `items`.
    fn find(items: &[Item], id: u64, feed: Option<&str>) -> Option<usize> {
        let oldest = |matches: &dyn Fn(&Item) -> bool| {
            items
                .iter()
                .enumerate()
                .filter(|(_, i)| i.is_listed_podcast() && matches(i))
                .min_by(|(_, a), (_, b)| {
                    (a.added_at.unwrap_or(i64::MAX), &a.id)
                        .cmp(&(b.added_at.unwrap_or(i64::MAX), &b.id))
                })
                .map(|(at, _)| at)
        };
        oldest(&|i| i.itunes() == Some(id))
            .or_else(|| feed.and_then(|feed| oldest(&|i| i.feed_hash().as_deref() == Some(feed))))
    }

    async fn item(&self, id: &str) -> Result<Item, AdapterError> {
        self.get(&format!("api/items/{}", encode_component(id)))
            .await
    }

    async fn queue(&self) -> Result<Queue, AdapterError> {
        self.get(&format!(
            "api/libraries/{}/episode-downloads",
            encode_component(&self.library_id)
        ))
        .await
    }

    /// Whether Starr may write: version and an admin key with every right.
    async fn ready(&self) -> Result<(), AdapterError> {
        self.abs.probe().await.map(|_| ())
    }

    fn library_item(item: &Item, key: NaturalKey, library: &SourceLibrary) -> LibraryItem {
        LibraryItem {
            remote_id: item.id.clone(),
            key,
            title: item.media.metadata.title.clone().unwrap_or_default(),
            monitored: item.media.auto_download_episodes,
            quality_profile_id: 0,
            root_folder_path: library
                .folders
                .iter()
                .find(|f| f.id == item.folder_id)
                .map(|f| f.path.clone()),
            units: Vec::new(),
        }
    }

    /// The podcast `key` names, looked up in the library.
    async fn found(
        &self,
        key: NaturalKey,
        feed: Option<&str>,
    ) -> Result<(SourceLibrary, Option<Item>), AdapterError> {
        let id = itunes_key(key)?;
        let library = self.library().await?;
        Ok((library, self.listed(id, feed).await?))
    }

    /// The podcast with iTunes ID `id`, else the one with the feed, as the
    /// library lists it now.
    async fn listed(&self, id: u64, feed: Option<&str>) -> Result<Option<Item>, AdapterError> {
        let mut items = self.items().await?;
        let feed = feed.or(self.feed_hash.as_deref());
        Ok(Self::find(&items, id, feed).map(|at| items.swap_remove(at)))
    }

    /// Download the newest feed episode of `item` if it has no episode yet
    /// and that episode is neither queued nor present. Returns whether a
    /// download was asked for.
    async fn download_newest(&self, item: &Item) -> Result<bool, AdapterError> {
        if item.episode_count() > 0 {
            return Ok(false);
        }
        let feed = item.media.metadata.feed_url.as_ref().ok_or_else(|| {
            AdapterError::Rejected("the podcast has no feed in Audiobookshelf".to_owned())
        })?;
        let parsed: FeedReply = self
            .abs
            .client
            .post_json_sensitive("api/podcasts/feed", &json!({ "rssFeed": feed.0 }), true)
            .await?;
        let Some(newest) = newest_episode(&parsed.podcast.episodes) else {
            return Ok(false);
        };
        let guid = newest["guid"].as_str().filter(|g| !g.is_empty());
        let url = newest["enclosure"]["url"]
            .as_str()
            .map(|u| Hidden(u.to_owned()));
        // The queue first: an episode leaves it only after it was stored.
        let queue = self.queue().await?;
        let queued = queue.of(&item.id).any(|(_, d)| {
            (guid.is_some() && d.guid.as_deref() == guid) || (url.is_some() && d.url == url)
        });
        if queued {
            return Ok(false);
        }
        let fresh = self.item(&item.id).await?;
        if fresh.episode_count() > 0 {
            return Ok(false);
        }
        self.abs
            .client
            .post_json_no_reply(
                &format!(
                    "api/podcasts/{}/download-episodes",
                    encode_component(&item.id)
                ),
                &[],
                &json!([newest]),
                true,
            )
            .await?;
        Ok(true)
    }

    /// Create the podcast at `path`; `Ok(None)` when Audiobookshelf refused
    /// it (the path is taken, by a podcast Starr cannot see or by this one
    /// created meanwhile).
    async fn create(
        &self,
        podcast: &PodcastAdd,
        id: u64,
        path: &str,
    ) -> Result<Option<String>, AdapterError> {
        let body = json!({
            "libraryId": self.library_id,
            "folderId": podcast.folder_id,
            "path": path,
            "media": {
                "metadata": {
                    "title": podcast.title,
                    "author": podcast.author,
                    "feedUrl": podcast.feed_url.expose(),
                    // Audiobookshelf fetches the cover from any `http*`
                    // URL: only https goes out.
                    "imageUrl": podcast.image_url.as_deref().filter(|u| u.starts_with("https://")),
                    "itunesId": id.to_string(),
                },
                "autoDownloadEpisodes": true,
            },
        });
        match self
            .abs
            .client
            .post_json_sensitive::<_, Created>("api/podcasts", &body, true)
            .await
        {
            Ok(created) => Ok(Some(created.id)),
            Err(AdapterError::Rejected(_)) => Ok(None),
            Err(err) => Err(err),
        }
    }
}

impl Probe for PodcastSource {
    fn descriptor(&self) -> &'static AdapterDescriptor {
        &DESCRIPTOR
    }

    async fn probe(&self) -> Result<ProbeReport, AdapterError> {
        self.abs.probe().await
    }
}

impl Source for PodcastSource {
    /// Audiobookshelf has no quality profiles.
    fn quality_profiles(
        &self,
    ) -> impl Future<Output = Result<Listing<QualityProfile>, AdapterError>> + Send {
        std::future::ready(Ok(Listing {
            items: Vec::new(),
            complete: true,
        }))
    }

    /// Audiobookshelf has libraries with folders instead
    /// ([`Audiobookshelf::podcast_libraries`]).
    fn root_folders(
        &self,
    ) -> impl Future<Output = Result<Listing<RootFolder>, AdapterError>> + Send {
        std::future::ready(Ok(Listing {
            items: Vec::new(),
            complete: true,
        }))
    }

    async fn lookup(&self, key: NaturalKey) -> Result<Lookup, AdapterError> {
        let (library, item) = self.found(key, None).await?;
        Ok(match item {
            Some(item) => Lookup::InLibrary(Self::library_item(&item, key, &library)),
            None => Lookup::NotInLibrary,
        })
    }

    /// Subscribe a podcast that is in neither the library nor (by feed)
    /// under another path: auto-download on, at
    /// `<folder>/<title>` (taken: `<folder>/<title>-<iTunes ID>`), then
    /// (with `search`) the newest feed episode once.
    async fn add(&self, request: &AddRequest) -> Result<AddOutcome, AdapterError> {
        let id = itunes_key(request.key)?;
        let podcast = request.podcast.as_ref().ok_or_else(|| {
            AdapterError::Rejected("subscribing a podcast needs its folder and feed".to_owned())
        })?;
        self.ready().await?;
        let _guard = self.abs.client.serialize(WRITE_LOCK).await;
        let feed = feed_hash(podcast.feed_url.expose());
        let library = self.library().await?;
        let items = self.items().await?;
        let feed_or_asked = feed.as_deref().or(self.feed_hash.as_deref());
        if let Some(at) = Self::find(&items, id, feed_or_asked) {
            return Ok(AddOutcome::AlreadyExists(Self::library_item(
                &items[at],
                request.key,
                &library,
            )));
        }
        let folder = library
            .folders
            .iter()
            .find(|f| f.id == podcast.folder_id)
            .ok_or_else(|| {
                AdapterError::Rejected(
                    "the folder chosen for this category is not in its podcast library".to_owned(),
                )
            })?;
        let base = folder.path.trim_end_matches(['/', '\\']);
        let name = match folder_name(&podcast.title) {
            name if name.is_empty() => format!("Podcast {id}"),
            name => name,
        };
        let plain = format!("{base}/{name}");
        let suffixed = format!("{base}/{name}-{id}");
        let taken = |path: &str| items.iter().any(|i| i.path == path);
        let mut created = None;
        for path in [&plain, &suffixed] {
            if taken(path) {
                continue;
            }
            if let Some(remote) = self.create(podcast, id, path).await? {
                created = Some(remote);
                break;
            }
            // Refused: created meanwhile (a lost answer of ours), or the
            // path is taken outside this library.
            if let (_, Some(item)) = self.found(request.key, feed.as_deref()).await? {
                return Ok(AddOutcome::AlreadyExists(Self::library_item(
                    &item,
                    request.key,
                    &library,
                )));
            }
        }
        let remote = created.ok_or_else(|| {
            AdapterError::Rejected(
                "Audiobookshelf refused the podcast at both folder names Starr tries".to_owned(),
            )
        })?;
        // Created: from here on an error would hide that Starr added the
        // podcast (and turned auto-download on), and a retry would take it
        // for someone else's. A failed read-back or download is reported
        // as written all the same; the next ask with `search` catches up.
        let mut deviations = Vec::new();
        let added = match self.item(&remote).await {
            Ok(item) => {
                if !item.media.auto_download_episodes {
                    deviations.push(Deviation::ItemNotMonitored);
                }
                let added = Self::library_item(&item, request.key, &library);
                if item.folder_id != podcast.folder_id {
                    deviations.push(Deviation::RootFolder {
                        expected: folder.path.clone(),
                        found: added.root_folder_path.clone(),
                    });
                }
                if request.search
                    && let Err(err) = self.download_newest(&item).await
                {
                    tracing::warn!(item = %remote, error = %err, "podcast subscribed, its newest episode not asked for yet");
                    deviations.push(Deviation::NewestEpisodeNotRequested);
                }
                added
            }
            Err(err) => {
                tracing::warn!(item = %remote, error = %err, "podcast subscribed, its read-back failed");
                LibraryItem {
                    remote_id: remote,
                    key: request.key,
                    title: podcast.title.clone(),
                    monitored: true,
                    quality_profile_id: 0,
                    root_folder_path: Some(folder.path.clone()),
                    units: Vec::new(),
                }
            }
        };
        Ok(AddOutcome::Added(WriteReport {
            item: added,
            written: true,
            deviations,
        }))
    }

    /// Turn auto-download on if it is off (`written` says whether Starr
    /// did) and, with `search`, download the newest feed episode while the
    /// podcast has none (not counted as written: it changes nothing a stop
    /// would revert).
    async fn extend_monitoring(
        &self,
        key: NaturalKey,
        scope: &MonitorScope,
        search: bool,
    ) -> Result<WriteReport, AdapterError> {
        whole(scope)?;
        itunes_key(key)?;
        self.ready().await?;
        let _guard = self.abs.client.serialize(WRITE_LOCK).await;
        let (library, item) = self.found(key, None).await?;
        let item = item.ok_or_else(|| {
            AdapterError::NotFound(format!("{key} is not in the podcast library"))
        })?;
        let written = !item.media.auto_download_episodes;
        if written {
            self.set_auto_download(&item.id, true).await?;
        }
        let mut deviations = Vec::new();
        // Once auto-download was turned on, an error would hide that Starr
        // did (a stop must revert it): read-back and download failures are
        // reported in the write report instead.
        let after = match self.item(&item.id).await {
            Ok(after) => after,
            Err(err) if written => {
                tracing::warn!(item = %item.id, error = %err, "auto-download turned on, its read-back failed");
                let mut assumed = Self::library_item(&item, key, &library);
                assumed.monitored = true;
                return Ok(WriteReport {
                    item: assumed,
                    written,
                    deviations,
                });
            }
            Err(err) => return Err(err),
        };
        if search && let Err(err) = self.download_newest(&after).await {
            // Nothing changed yet and it may pass on a retry: try again.
            if !written
                && matches!(
                    err,
                    AdapterError::Transient(_) | AdapterError::Throttled { .. }
                )
            {
                return Err(err);
            }
            tracing::warn!(item = %item.id, error = %err, "newest episode not asked for");
            deviations.push(Deviation::NewestEpisodeNotRequested);
        }
        if !after.media.auto_download_episodes {
            deviations.push(Deviation::ItemNotMonitored);
        }
        Ok(WriteReport {
            item: Self::library_item(&after, key, &library),
            written,
            deviations,
        })
    }

    /// Turn auto-download off; never deletes the podcast or an episode.
    async fn stop_monitoring(
        &self,
        key: NaturalKey,
        scope: &MonitorScope,
    ) -> Result<WriteReport, AdapterError> {
        whole(scope)?;
        itunes_key(key)?;
        self.ready().await?;
        let _guard = self.abs.client.serialize(WRITE_LOCK).await;
        let (library, item) = self.found(key, None).await?;
        let item = item.ok_or_else(|| {
            AdapterError::NotFound(format!("{key} is not in the podcast library"))
        })?;
        let written = item.media.auto_download_episodes;
        if written {
            self.set_auto_download(&item.id, false).await?;
        }
        let after = self.item(&item.id).await?;
        let mut deviations = Vec::new();
        if after.media.auto_download_episodes {
            deviations.push(Deviation::ItemStillMonitored);
        }
        Ok(WriteReport {
            item: Self::library_item(&after, key, &library),
            written,
            deviations,
        })
    }

    /// Available once one episode is downloaded; the queue is the
    /// library's download queue for this podcast (no sizes: Audiobookshelf
    /// reports none).
    async fn progress(&self, key: NaturalKey) -> Result<Progress, AdapterError> {
        let id = itunes_key(key)?;
        // The library first: the queue of one that is gone answers 404,
        // which would read as the podcast being gone.
        let library = self.library().await?;
        // The queue before the episodes: one stored in between then shows in
        // both, never in neither (which reads as "nothing there").
        let queue = self.queue().await?;
        let item = self.listed(id, None).await?.ok_or_else(|| {
            AdapterError::NotFound(format!("{key} is not in the podcast library"))
        })?;
        let items = queue
            .of(&item.id)
            .map(|(state, _)| QueueEntry {
                unit: None,
                size_bytes: 0,
                size_left_bytes: 0,
                state,
                message: None,
            })
            .collect();
        Ok(Progress {
            files: Files::Movie {
                has_file: item.episode_count() > 0,
            },
            item: Self::library_item(&item, key, &library),
            queue: Listing {
                items,
                complete: true,
            },
        })
    }
}

impl PodcastSource {
    async fn set_auto_download(&self, id: &str, on: bool) -> Result<(), AdapterError> {
        self.abs
            .client
            .patch_json_sensitive(
                &format!("api/items/{}/media", encode_component(id)),
                &json!({ "autoDownloadEpisodes": on }),
                true,
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names_follow_audiobookshelf() {
        assert_eq!(folder_name("Placeholder Show One"), "Placeholder Show One");
        assert_eq!(folder_name("News: Daily / Weekly?"), "News - Daily Weekly");
        // Control characters go before whitespace collapses, as in Audiobookshelf.
        assert_eq!(folder_name("  a\tb\n c  "), "ab c");
        assert_eq!(folder_name("Trailing dots..."), "Trailing dots");
        assert_eq!(folder_name("con"), "");
        assert_eq!(folder_name("COM1.txt"), "");
        assert_eq!(folder_name("..."), "");
        assert_eq!(folder_name("a:b:c"), "a - bc");
        assert_eq!(folder_name(&"x".repeat(500)).len(), MAX_FOLDER_NAME);
    }

    #[test]
    fn the_newest_episode_is_found_by_date_not_feed_order() {
        let ep = |guid: &str, at: i64| json!({ "guid": guid, "publishedAt": at, "enclosure": { "url": "u" } });
        let episodes = vec![
            ep("1", 10),
            ep("3", 30),
            ep("2", 20),
            json!({ "guid": "x", "publishedAt": 99 }),
        ];
        assert_eq!(newest_episode(&episodes).unwrap()["guid"], "3");
        assert!(newest_episode(&[]).is_none());
    }

    #[test]
    fn hidden_urls_never_show() {
        let item: Item = serde_json::from_value(json!({
            "id": "i", "media": { "metadata": { "feedUrl": "https://x.example/s3cret" },
                                  "episodes": [{ "guid": "g", "enclosure": { "url": "https://x.example/s3cret.mp3" } }] }
        }))
        .unwrap();
        let shown = format!("{item:?}");
        assert!(!shown.contains("s3cret"), "{shown}");
    }
}
