//! [`Source`] for Lidarr: artists keyed by `MusicBrainz` artist MBID,
//! monitored per album (release group).
//!
//! What Starr writes, and nothing else:
//! - `POST /album` with the album and its artist embedded: for an artist
//!   not in Lidarr yet the artist gets the category's profiles and folder,
//!   `monitored: true`, `monitorNewItems: "none"` and `addOptions
//!   {monitor: "unknown", albumsToMonitor: <requested>,
//!   searchForMissingAlbums: <search>}`, so the artist stays monitored,
//!   only the requested albums are, and Lidarr searches them; for an artist
//!   already there the artist is embedded exactly as read (Lidarr keeps
//!   using it, its settings stay untouched);
//! - `PUT /album/monitor` with `monitored: true` for albums Lidarr has but
//!   does not monitor, and `monitored: false` to stop exactly those again;
//! - `POST /command` `AlbumSearch` for the requested albums, right away and
//!   again later for one that was not found ([`Lidarr::search_again`]).
//!
//! The artist itself is never written (no `PUT`/`DELETE /artist`), nothing
//! is deleted. Endpoints and their evidence: `docs/concept/capabilities.md`,
//! section "Lidarr".

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Map, Value, json};
use starr_adapter_kit::servarr::{Folder, Profile, QueueRecord};
use starr_core::adapters::{AdapterError, Listing, Probe};
use starr_core::source::{
    AddOutcome, AddRequest, Files, LibraryItem, Lookup, MetadataProfile, MonitorScope, NaturalKey,
    Progress, QualityProfile, QueueEntry, RootFolder, Source, UnitId, UnitMonitoring, UnitProgress,
    WatchedArtist, WriteReport, check_added, check_extended, check_stopped,
};
use uuid::Uuid;

use crate::Lidarr;

/// The part of an `ArtistResource` Starr reads.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Artist {
    id: i64,
    #[serde(rename = "artistName")]
    name: String,
    monitored: bool,
    quality_profile_id: i64,
    #[serde(default)]
    root_folder_path: Option<String>,
}

/// What `monitorNewItems` says when Lidarr leaves new albums alone; the other
/// values are `all` and `new` (`NewItemMonitorTypes`).
const NO_NEW_ITEMS: &str = "none";

/// Largest answer to `GET /artist` accepted: every artist comes with its
/// overview, links, pictures and two albums, 10 KB and more each.
const MAX_ARTISTS_BODY: usize = 64 * 1024 * 1024;

/// How long that answer may take: Lidarr computes the statistics of the whole
/// library first. Less than the minute `sources.lists` has.
const ARTISTS_TIMEOUT: Duration = Duration::from_secs(45);

/// The part of an `ArtistResource` that says whether Lidarr looks for new
/// albums.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListedArtist {
    #[serde(default)]
    artist_name: Option<String>,
    #[serde(default)]
    foreign_artist_id: Option<String>,
    monitored: bool,
    /// Lidarr always sends it (since its schema 56, long before 3.0).
    #[serde(default)]
    monitor_new_items: Option<String>,
}

impl ListedArtist {
    /// A new album is monitored unless `monitorNewItems` is `none`
    /// (`MonitorNewAlbumService`), and nothing of an unmonitored artist is
    /// fetched (`MonitoredAlbumSpecification`). Starr adds artists with
    /// `none` ([`new_artist`]), so one that is there only for a request is
    /// not watched.
    fn watched(&self) -> bool {
        self.monitored
            && self
                .monitor_new_items
                .as_deref()
                .is_none_or(|new| !new.eq_ignore_ascii_case(NO_NEW_ITEMS))
    }
}

impl From<ListedArtist> for WatchedArtist {
    fn from(a: ListedArtist) -> Self {
        Self {
            name: a.artist_name.unwrap_or_default(),
            mbid: a
                .foreign_artist_id
                .and_then(|id| Uuid::parse_str(&id).ok())
                .filter(|id| !id.is_nil()),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Statistics {
    #[serde(default)]
    track_file_count: u32,
    /// Tracks of the monitored release that are wanted or have a file.
    #[serde(default)]
    track_count: u32,
}

/// The part of an `AlbumResource` Starr reads.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Album {
    id: i64,
    foreign_album_id: String,
    monitored: bool,
    #[serde(default)]
    statistics: Option<Statistics>,
}

impl Album {
    /// The release group, if Lidarr's id is one (it always is for albums
    /// from `MusicBrainz`; anything else is skipped).
    fn release_group(&self) -> Option<Uuid> {
        Uuid::parse_str(&self.foreign_album_id).ok()
    }

    /// Every track of the monitored release has a file: nothing to search.
    fn complete(&self) -> bool {
        self.statistics
            .as_ref()
            .is_some_and(|s| s.track_count > 0 && s.track_file_count >= s.track_count)
    }

    fn has_files(&self) -> bool {
        self.statistics
            .as_ref()
            .is_some_and(|s| s.track_file_count > 0)
    }
}

/// `GET /api/v1/metadataprofile` item.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MetadataProfileResource {
    id: i64,
    name: String,
    #[serde(default)]
    primary_album_types: Vec<TypeItem>,
    #[serde(default)]
    secondary_album_types: Vec<TypeItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TypeItem {
    album_type: TypeName,
    allowed: bool,
}

#[derive(Debug, Deserialize)]
struct TypeName {
    name: String,
}

fn allowed(items: Vec<TypeItem>) -> Vec<String> {
    items
        .into_iter()
        .filter(|i| i.allowed)
        .map(|i| i.album_type.name)
        .collect()
}

impl From<MetadataProfileResource> for MetadataProfile {
    fn from(p: MetadataProfileResource) -> Self {
        Self {
            id: p.id,
            name: p.name,
            primary_types: allowed(p.primary_album_types),
            secondary_types: allowed(p.secondary_album_types),
        }
    }
}

/// An artist as Lidarr has it, with its albums.
struct InLidarr {
    artist: Artist,
    /// The resource as read, embedded unchanged in album adds.
    raw: Map<String, Value>,
    albums: Vec<Album>,
}

impl InLidarr {
    fn item(&self, mbid: Uuid) -> LibraryItem {
        LibraryItem {
            remote_id: self.artist.id.to_string(),
            key: NaturalKey::MbArtist(mbid),
            title: self.artist.name.clone(),
            monitored: self.artist.monitored,
            quality_profile_id: self.artist.quality_profile_id,
            root_folder_path: self
                .artist
                .root_folder_path
                .clone()
                .filter(|p| !p.is_empty()),
            units: self
                .albums
                .iter()
                .filter_map(|a| {
                    Some(UnitMonitoring {
                        unit: UnitId::ReleaseGroup(a.release_group()?),
                        monitored: a.monitored,
                    })
                })
                .collect(),
        }
    }

    fn album(&self, release_group: Uuid) -> Option<&Album> {
        self.albums
            .iter()
            .find(|a| a.release_group() == Some(release_group))
    }
}

fn mb_artist(key: NaturalKey) -> Result<Uuid, AdapterError> {
    match key {
        NaturalKey::MbArtist(id) => Ok(id),
        NaturalKey::TmdbMovie(_)
        | NaturalKey::TvdbSeries(_)
        | NaturalKey::StashScene(_)
        | NaturalKey::ItunesPodcast(_) => Err(AdapterError::Rejected(format!(
            "Lidarr keeps artists by MusicBrainz ID, not {key}"
        ))),
    }
}

fn album_scope(scope: &MonitorScope) -> Result<BTreeSet<Uuid>, AdapterError> {
    let rejected = || {
        AdapterError::Rejected("Lidarr artists are monitored per album; name the albums".to_owned())
    };
    match scope {
        MonitorScope::Units(units) if !units.is_empty() => units
            .iter()
            .map(|unit| match unit {
                UnitId::ReleaseGroup(id) => Ok(*id),
                UnitId::Season(_) => Err(rejected()),
            })
            .collect(),
        MonitorScope::Units(_) | MonitorScope::Item => Err(rejected()),
    }
}

/// An HTTP 404 from an album write's other requests (an endpoint that is
/// not there): not to be taken for an album Lidarr's metadata does not
/// know, which Starr waits for.
fn not_an_unknown_album(err: AdapterError) -> AdapterError {
    match err {
        AdapterError::NotFound(context) => AdapterError::Unknown(context),
        other => other,
    }
}

fn not_in_lidarr(mbid: Uuid) -> AdapterError {
    AdapterError::NotFound(format!("mbartist:{mbid} is not in Lidarr"))
}

/// Whether a JSON id field names `mbid`.
fn names(value: Option<&Value>, mbid: Uuid) -> bool {
    value
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        == Some(mbid)
}

impl Lidarr {
    /// The artist with MBID `mbid` and its albums, if Lidarr has it.
    /// `GET /artist?mbId=` answers `[]` for an unknown MBID (recorded,
    /// 3.1.6). Only entries whose `foreignArtistId` is `mbid` count, so an
    /// ignored filter cannot hand back another artist.
    async fn find(&self, mbid: Uuid) -> Result<Option<InLidarr>, AdapterError> {
        let Some((artist, raw)) = self.find_artist(mbid).await? else {
            return Ok(None);
        };
        let albums = self.albums(artist.id).await?;
        Ok(Some(InLidarr {
            artist,
            raw,
            albums,
        }))
    }

    /// [`Self::find`] without the albums: the artist, also as read.
    async fn find_artist(
        &self,
        mbid: Uuid,
    ) -> Result<Option<(Artist, Map<String, Value>)>, AdapterError> {
        let found: Vec<Value> = self
            .client
            .get_json(&format!("api/v1/artist?mbId={mbid}"))
            .await?;
        let mut matching = found.into_iter().filter_map(|a| match a {
            Value::Object(a) if names(a.get("foreignArtistId"), mbid) => Some(Value::Object(a)),
            _ => None,
        });
        let first = matching.next();
        if matching.next().is_some() {
            return Err(AdapterError::Unknown(format!(
                "Lidarr lists more than one artist with MusicBrainz ID {mbid}"
            )));
        }
        let Some(value) = first else {
            return Ok(None);
        };
        let artist = Artist::deserialize(&value)
            .map_err(|e| AdapterError::Unknown(format!("unexpected artist resource: {e}")))?;
        let Value::Object(raw) = value else {
            return Err(AdapterError::Unknown(
                "unexpected artist resource".to_owned(),
            ));
        };
        Ok(Some((artist, raw)))
    }

    /// The albums of the artist with Lidarr ID `artist`.
    async fn albums(&self, artist: i64) -> Result<Vec<Album>, AdapterError> {
        self.client
            .get_json(&format!("api/v1/album?artistId={artist}"))
            .await
    }

    /// Lidarr's queue entries of the artist with Lidarr ID `artist`.
    async fn queue(&self, artist: i64) -> Result<Vec<QueueRecord>, AdapterError> {
        self.client
            .get_json(&format!("api/v1/queue/details?artistId={artist}"))
            .await
    }

    async fn find_required(&self, mbid: Uuid) -> Result<InLidarr, AdapterError> {
        self.find(mbid).await?.ok_or_else(|| not_in_lidarr(mbid))
    }

    /// The artist as Lidarr has it during or after an album write. Gone by
    /// then is not "not found": in an album add or extend that means only
    /// "Lidarr's metadata does not know the album yet" (Starr waits for it).
    async fn read_back(&self, mbid: Uuid) -> Result<InLidarr, AdapterError> {
        self.find(mbid)
            .await
            .map_err(not_an_unknown_album)?
            .ok_or_else(|| {
                AdapterError::Unknown(format!(
                    "mbartist:{mbid} is no longer in Lidarr after the write"
                ))
            })
    }

    /// Lidarr's metadata for release group `release_group` of artist `mbid`
    /// (`GET /album/lookup?term=lidarr:<mbid>`), the body of an add.
    /// [`AdapterError::NotFound`] when Lidarr's metadata does not know the
    /// album (yet): the lookup answers 200 with an empty list (observed,
    /// 3.1.6.5079). In album adds and extends this is the only "not found"
    /// besides an absent artist in [`Source::extend_monitoring`].
    async fn album_metadata(
        &self,
        mbid: Uuid,
        release_group: Uuid,
    ) -> Result<Map<String, Value>, AdapterError> {
        let results: Vec<Map<String, Value>> = self
            .client
            .get_json(&format!(
                "api/v1/album/lookup?term=lidarr%3A{release_group}"
            ))
            .await
            .map_err(not_an_unknown_album)?;
        let album = results
            .into_iter()
            .find(|r| names(r.get("foreignAlbumId"), release_group))
            .ok_or_else(|| {
                AdapterError::NotFound(format!(
                    "Lidarr's metadata does not know album {release_group}"
                ))
            })?;
        let artist = album.get("artist").and_then(|a| a.get("foreignArtistId"));
        if !names(artist, mbid) {
            return Err(AdapterError::Rejected(format!(
                "album {release_group} is not by artist {mbid} in Lidarr's metadata"
            )));
        }
        Ok(album)
    }

    /// `POST /album`: the album from Lidarr's metadata with `artist`
    /// embedded, monitored, optionally searched right away.
    async fn post_album(
        &self,
        mut album: Map<String, Value>,
        artist: Map<String, Value>,
        search: bool,
    ) -> Result<(), AdapterError> {
        album.insert("artist".into(), Value::Object(artist));
        album.insert("monitored".into(), json!(true));
        album.insert("addOptions".into(), json!({ "searchForNewAlbum": search }));
        let _: Value = self.client.post_json("api/v1/album", &album).await?;
        Ok(())
    }

    async fn set_monitored(
        &self,
        album_ids: Vec<i64>,
        monitored: bool,
    ) -> Result<(), AdapterError> {
        self.client
            .put_json(
                "api/v1/album/monitor",
                &json!({ "albumIds": album_ids, "monitored": monitored }),
            )
            .await
            .map_err(not_an_unknown_album)
    }

    async fn search(&self, album_ids: Vec<i64>) -> Result<(), AdapterError> {
        let _: Value = self
            .client
            .post_json(
                "api/v1/command",
                &json!({ "name": "AlbumSearch", "albumIds": album_ids }),
            )
            .await
            .map_err(not_an_unknown_album)?;
        Ok(())
    }

    /// Search album `release_group` of artist `artist` once more, if Lidarr
    /// still wants it: album and artist monitored, no file and nothing in
    /// the queue. Unlike
    /// [`Source::extend_monitoring`] this never switches monitoring on nor
    /// adds anything, whatever changed in Lidarr since the caller looked:
    /// the only write is the search. `false` if there was nothing to search.
    pub async fn search_again(
        &self,
        artist: Uuid,
        release_group: Uuid,
    ) -> Result<bool, AdapterError> {
        self.probe().await?;
        let _serial = self
            .client
            .serialize(&NaturalKey::MbArtist(artist).to_string())
            .await;
        let Some((artist, raw)) = self.find_artist(artist).await? else {
            return Ok(false);
        };
        // The queue before the files, as in `progress`: an import that ends
        // in between must not look like an album still missing.
        let queue = self.queue(artist.id).await?;
        let found = InLidarr {
            albums: self.albums(artist.id).await?,
            artist,
            raw,
        };
        let wanted = found
            .album(release_group)
            .filter(|album| found.artist.monitored && album.monitored && !album.has_files());
        let Some(album) = wanted else {
            return Ok(false);
        };
        if queue.iter().any(|entry| entry.album_id() == Some(album.id)) {
            return Ok(false);
        }
        self.search(vec![album.id]).await?;
        Ok(true)
    }

    /// The artists Lidarr looks for new albums of, in Lidarr's order: one
    /// `GET /artist` for the whole library, nothing per artist and no write.
    pub async fn watched_artists(&self) -> Result<Vec<WatchedArtist>, AdapterError> {
        let artists: Vec<ListedArtist> = self
            .client
            .get_json_large("api/v1/artist", MAX_ARTISTS_BODY, ARTISTS_TIMEOUT)
            .await?;
        Ok(artists
            .into_iter()
            .filter(ListedArtist::watched)
            .map(WatchedArtist::from)
            .collect())
    }

    /// Monitor `wanted` under the artist as `found`: albums Lidarr has but
    /// does not monitor are switched on, albums it does not have (not
    /// refreshed yet, or outside the artist's metadata profile) are added
    /// with the artist embedded as read. With `search` the requested albums
    /// are searched. Returns the artist as read back and whether anything
    /// was written.
    async fn monitor(
        &self,
        mbid: Uuid,
        found: InLidarr,
        wanted: &BTreeSet<Uuid>,
        search: bool,
    ) -> Result<(InLidarr, bool), AdapterError> {
        // Albums Lidarr has but does not monitor: switch them on. Albums it
        // does not have (e.g. not refreshed yet, or outside the artist's
        // metadata profile): add them under the artist as it is.
        let switch_on: Vec<i64> = wanted
            .iter()
            .filter_map(|&rg| found.album(rg))
            .filter(|a| !a.monitored)
            .map(|a| a.id)
            .collect();
        let missing: Vec<Uuid> = wanted
            .iter()
            .copied()
            .filter(|&rg| found.album(rg).is_none())
            .collect();
        // Read before writing: an album Lidarr's metadata does not know yet
        // fails the call before anything is written.
        let mut metadata = Vec::with_capacity(missing.len());
        for &release_group in &missing {
            metadata.push(self.album_metadata(mbid, release_group).await?);
        }
        let mut written = false;
        if !switch_on.is_empty() {
            self.set_monitored(switch_on, true).await?;
            written = true;
        }
        let artist_monitored = found.artist.monitored;
        let mut raw = Some(found.raw);
        for album in metadata {
            let artist = match raw.take() {
                Some(artist) => artist,
                None => self.read_back(mbid).await?.raw,
            };
            // Searched with the add: Lidarr searches a new album itself.
            self.post_album(album, artist, search && artist_monitored)
                .await?;
            written = true;
        }

        let after = if written {
            self.read_back(mbid).await?
        } else {
            InLidarr {
                artist: found.artist,
                raw: Map::new(),
                albums: found.albums,
            }
        };
        // Search the requested albums that were there already, also when
        // nothing had to be written: a retry after a failed search must
        // not lose it. Albums with every track on disk are there already
        // (no write at all for them).
        if search && after.artist.monitored {
            let ids: Vec<i64> = wanted
                .iter()
                .filter(|rg| !missing.contains(rg))
                .filter_map(|&rg| after.album(rg))
                .filter(|a| a.monitored && !a.complete())
                .map(|a| a.id)
                .collect();
            if !ids.is_empty() {
                self.search(ids).await?;
            }
        }
        Ok((after, written))
    }
}

/// The embedded artist of an add that creates it: Lidarr's metadata with
/// the category's settings, monitoring only what Starr adds.
///
/// `monitor` is `"unknown"`, never `"none"`: Lidarr adds an artist with
/// `monitor: "none"` unmonitored whatever `monitored` says
/// (`AddArtistService`), and it never searches albums of an unmonitored
/// artist. `albumsToMonitor` names the requested albums: after the
/// artist's first scan Lidarr monitors exactly those and unmonitors the
/// rest (`AlbumMonitoredService`); `"unknown"` with an empty list would
/// leave every album as it is, `"existing"` would unmonitor the
/// requested album (it has no files yet).
///
/// The search of a new artist's albums is `searchForMissingAlbums`: Lidarr
/// runs it right after applying `albumsToMonitor`, so it finds exactly the
/// requested albums. The album's own `searchForNewAlbum` would only run on
/// the artist's next scan (`ArtistScannedHandler`), hours later.
fn new_artist(
    mut artist: Map<String, Value>,
    request: &AddRequest,
    metadata_profile_id: i64,
    albums: &BTreeSet<Uuid>,
) -> Map<String, Value> {
    artist.insert("qualityProfileId".into(), json!(request.quality_profile_id));
    artist.insert("metadataProfileId".into(), json!(metadata_profile_id));
    artist.insert("rootFolderPath".into(), json!(request.root_folder_path));
    artist.insert("monitored".into(), json!(true));
    // New albums are Starr's business (follows): without this Lidarr would
    // pick them up by itself, unrequested and unattributed.
    artist.insert("monitorNewItems".into(), json!(NO_NEW_ITEMS));
    artist.insert(
        "addOptions".into(),
        json!({
            "monitor": "unknown",
            "albumsToMonitor": albums.iter().map(Uuid::to_string).collect::<Vec<_>>(),
            "searchForMissingAlbums": request.search,
        }),
    );
    artist
}

impl Source for Lidarr {
    async fn quality_profiles(&self) -> Result<Listing<QualityProfile>, AdapterError> {
        let profiles: Vec<Profile> = self.client.get_json("api/v1/qualityprofile").await?;
        Ok(Listing {
            items: profiles.into_iter().map(QualityProfile::from).collect(),
            // Unpaged: the endpoint returns every profile.
            complete: true,
        })
    }

    async fn root_folders(&self) -> Result<Listing<RootFolder>, AdapterError> {
        let folders: Vec<Folder> = self.client.get_json("api/v1/rootfolder").await?;
        Ok(Listing {
            items: folders.into_iter().map(RootFolder::from).collect(),
            complete: true,
        })
    }

    async fn metadata_profiles(&self) -> Result<Listing<MetadataProfile>, AdapterError> {
        let profiles: Vec<MetadataProfileResource> =
            self.client.get_json("api/v1/metadataprofile").await?;
        Ok(Listing {
            items: profiles.into_iter().map(MetadataProfile::from).collect(),
            complete: true,
        })
    }

    async fn lookup(&self, key: NaturalKey) -> Result<Lookup, AdapterError> {
        let mbid = mb_artist(key)?;
        Ok(match self.find(mbid).await? {
            Some(found) => Lookup::InLibrary(found.item(mbid)),
            None => Lookup::NotInLibrary,
        })
    }

    async fn add(&self, request: &AddRequest) -> Result<AddOutcome, AdapterError> {
        let mbid = mb_artist(request.key)?;
        let wanted = album_scope(&request.scope)?;
        let metadata_profile_id = request.metadata_profile_id.ok_or_else(|| {
            AdapterError::Rejected(
                "Lidarr needs a metadata profile for a new artist; pick one in the category's source settings"
                    .to_owned(),
            )
        })?;
        // Writes only from the minimum version on.
        self.probe().await?;
        // Two album adds of one new artist could create it twice: one add
        // per artist MBID at a time.
        let _serial = self.client.serialize(&request.key.to_string()).await;
        if let Some(existing) = self.find(mbid).await? {
            return Ok(AddOutcome::AlreadyExists(existing.item(mbid)));
        }

        let mut rest = wanted.iter().copied();
        let Some(first) = rest.next() else {
            return Err(AdapterError::Rejected("no album to add".to_owned()));
        };
        let mut album = self.album_metadata(mbid, first).await?;
        // Read before writing: an album Lidarr's metadata does not know yet
        // fails the add before the artist is created (the other albums are
        // read again once the artist exists).
        for release_group in rest.clone() {
            self.album_metadata(mbid, release_group).await?;
        }
        let Some(Value::Object(metadata)) = album.remove("artist") else {
            return Err(AdapterError::Unknown(format!(
                "Lidarr's metadata for album {first} has no artist"
            )));
        };
        let artist = new_artist(metadata, request, metadata_profile_id, &wanted);
        match self.post_album(album, artist, request.search).await {
            Ok(()) => {}
            // "already added" or a lost race: if the artist is there now, it
            // exists and is left untouched.
            Err(AdapterError::Rejected(reason)) => {
                return match self.find(mbid).await? {
                    Some(existing) => Ok(AddOutcome::AlreadyExists(existing.item(mbid))),
                    None => Err(AdapterError::Rejected(reason)),
                };
            }
            Err(err) => return Err(err),
        }
        // Further albums go under the artist that exists now; Lidarr may
        // already list them (unmonitored) after its refresh.
        let rest: BTreeSet<Uuid> = rest.collect();
        if !rest.is_empty() {
            let found = self.read_back(mbid).await?;
            self.monitor(mbid, found, &rest, request.search).await?;
        }
        // The reply is not the result: read it back.
        let item = self.read_back(mbid).await?.item(mbid);
        let deviations = check_added(request, &item);
        Ok(AddOutcome::Added(WriteReport {
            item,
            written: true,
            deviations,
        }))
    }

    async fn extend_monitoring(
        &self,
        key: NaturalKey,
        scope: &MonitorScope,
        search: bool,
    ) -> Result<WriteReport, AdapterError> {
        let mbid = mb_artist(key)?;
        let wanted = album_scope(scope)?;
        self.probe().await?;
        let _serial = self.client.serialize(&key.to_string()).await;
        let found = self.find_required(mbid).await?;
        let before = found.item(mbid);

        let (after, written) = self.monitor(mbid, found, &wanted, search).await?;
        let after_item = after.item(mbid);
        let deviations = check_extended(&before, scope, &after_item);
        Ok(WriteReport {
            item: after_item,
            written,
            deviations,
        })
    }

    async fn stop_monitoring(
        &self,
        key: NaturalKey,
        scope: &MonitorScope,
    ) -> Result<WriteReport, AdapterError> {
        let mbid = mb_artist(key)?;
        let stopped = album_scope(scope)?;
        self.probe().await?;
        let _serial = self.client.serialize(&key.to_string()).await;
        let found = self.find_required(mbid).await?;
        let before = found.item(mbid);
        let ids: Vec<i64> = stopped
            .iter()
            .filter_map(|&rg| found.album(rg))
            .filter(|a| a.monitored)
            .map(|a| a.id)
            .collect();
        if ids.is_empty() {
            return Ok(WriteReport {
                item: before,
                written: false,
                deviations: Vec::new(),
            });
        }
        // Only these albums go off; the artist stays as it is, its other
        // albums, files and the queue are untouched.
        self.set_monitored(ids, false).await?;
        let after = self.find_required(mbid).await?.item(mbid);
        let deviations = check_stopped(&before, scope, &after);
        Ok(WriteReport {
            item: after,
            written: true,
            deviations,
        })
    }

    async fn progress(&self, key: NaturalKey) -> Result<Progress, AdapterError> {
        let mbid = mb_artist(key)?;
        let (artist, raw) = self
            .find_artist(mbid)
            .await?
            .ok_or_else(|| not_in_lidarr(mbid))?;
        // The queue before the files: an import that ends in between then
        // shows in both, never in neither (which reads as "nothing there").
        let records = self.queue(artist.id).await?;
        let found = InLidarr {
            albums: self.albums(artist.id).await?,
            artist,
            raw,
        };
        let units: Vec<UnitProgress> = found
            .albums
            .iter()
            .filter_map(|album| {
                let stats = album.statistics.as_ref();
                let tracks = stats.map_or(0, |s| s.track_count);
                let files = stats.map_or(0, |s| s.track_file_count);
                Some(UnitProgress {
                    unit: UnitId::ReleaseGroup(album.release_group()?),
                    monitored: album.monitored,
                    expected: tracks,
                    expected_with_file: files.min(tracks),
                    with_file: files,
                })
            })
            .collect();
        let release_groups: HashMap<i64, Uuid> = found
            .albums
            .iter()
            .filter_map(|a| Some((a.id, a.release_group()?)))
            .collect();
        let queue = records
            .into_iter()
            .map(|record| {
                let unit = record
                    .album_id()
                    .and_then(|id| release_groups.get(&id))
                    .map(|&rg| UnitId::ReleaseGroup(rg));
                QueueEntry {
                    unit,
                    ..QueueEntry::from(record)
                }
            })
            .collect();
        Ok(Progress {
            item: found.item(mbid),
            // The album list is unpaged per artist; the queue details are
            // unpaged and filtered server-side by artist.
            files: Files::Units(Listing {
                items: units,
                complete: true,
            }),
            queue: Listing {
                items: queue,
                complete: true,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_artist_monitors_nothing_but_what_starr_adds() {
        let request = AddRequest {
            key: NaturalKey::MbArtist(Uuid::nil()),
            quality_profile_id: 2,
            root_folder_path: "/music".into(),
            scope: MonitorScope::Units(BTreeSet::new()),
            search: true,
            minimum_availability: None,
            metadata_profile_id: Some(5),
            podcast: None,
        };
        let metadata: Map<String, Value> = serde_json::from_value(json!({
            "artistName": "Radiohead",
            "foreignArtistId": "a74b1b7f-71a5-4011-9441-d0b5e4122711",
            "monitored": false,
            "monitorNewItems": "all",
            "qualityProfileId": 0,
            "metadataProfileId": 0
        }))
        .unwrap();
        let rg = Uuid::from_u128(7);
        let artist = new_artist(metadata, &request, 5, &[rg].into());
        assert_eq!(artist["monitored"], json!(true));
        assert_eq!(artist["monitorNewItems"], json!("none"));
        assert_eq!(artist["qualityProfileId"], json!(2));
        assert_eq!(artist["metadataProfileId"], json!(5));
        assert_eq!(artist["rootFolderPath"], json!("/music"));
        // Not `monitor: "none"`: Lidarr would add the artist unmonitored,
        // and it never searches albums of an unmonitored artist. The
        // search runs once Lidarr has applied `albumsToMonitor`.
        assert_eq!(
            artist["addOptions"],
            json!({
                "monitor": "unknown",
                "albumsToMonitor": [rg.to_string()],
                "searchForMissingAlbums": true
            })
        );
        assert_eq!(artist["artistName"], json!("Radiohead"));

        let quiet = AddRequest {
            search: false,
            ..request
        };
        let artist = new_artist(Map::new(), &quiet, 5, &[rg].into());
        assert_eq!(artist["addOptions"]["searchForMissingAlbums"], json!(false));
    }

    #[test]
    fn scopes_must_name_albums() {
        assert!(album_scope(&MonitorScope::Item).is_err());
        assert!(album_scope(&MonitorScope::Units(BTreeSet::new())).is_err());
        assert!(album_scope(&MonitorScope::seasons([1])).is_err());
        let rg = Uuid::from_u128(7);
        assert_eq!(
            album_scope(&MonitorScope::Units([UnitId::ReleaseGroup(rg)].into())).unwrap(),
            [rg].into()
        );
    }
}
