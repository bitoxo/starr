//! The adapters this build knows: the single registry from adapter type id
//! to descriptor, auth scheme and capability implementations.

use secrecy::SecretString;
use starr_adapter_kit::{AuthScheme, ClientOptions, Endpoint, LoginCredential, ServiceClient};
use starr_core::accounts::{
    Accounts, CreateOutcome, DeletePlan, NewAccount, NonEmpty, RemoteAccount,
};
use starr_core::adapters::{AdapterDescriptor, AdapterError, Listing, Probe, ProbeReport, Version};
use starr_core::audio::AudioSource;
use starr_core::library::{ItemLink, Library, LibraryContent};
use starr_core::members::Category;
use starr_core::playlists::Playlists;
use starr_core::plays::PlayHistory;
use starr_core::scan::{Scan, ScanState};
use starr_core::source::{
    AddOutcome, AddRequest, Lookup, MetadataProfile, MonitorScope, NaturalKey, Progress,
    QualityProfile, RootFolder, Source, SourceLibrary, WatchedArtist, WriteReport,
};
use starr_core::tracks::TrackInventory;

use url::Url;
use uuid::Uuid;

use crate::services::Failure;
use crate::wishlist::Wishlist;

struct Entry {
    descriptor: &'static AdapterDescriptor,
    auth: AuthScheme,
    /// Categories the adapter can serve (Radarr movies, Sonarr series,
    /// Lidarr music; media servers every category they can hold a library
    /// of).
    categories: &'static [Category],
}

/// What Jellyfin and Emby serve: not podcasts and audiobooks, so their
/// libraries and account plans never change because of those categories.
const MEDIA_SERVER_CATEGORIES: &[Category] = &[
    Category::Movies,
    Category::Series,
    Category::Music,
    Category::Adult,
];

const REGISTRY: [Entry; 13] = [
    Entry {
        descriptor: &starr_adapter_radarr::DESCRIPTOR,
        auth: starr_adapter_radarr::AUTH,
        categories: &[Category::Movies],
    },
    Entry {
        descriptor: &starr_adapter_sonarr::DESCRIPTOR,
        auth: starr_adapter_sonarr::AUTH,
        categories: &[Category::Series],
    },
    Entry {
        descriptor: &starr_adapter_lidarr::DESCRIPTOR,
        auth: starr_adapter_lidarr::AUTH,
        categories: &[Category::Music],
    },
    Entry {
        descriptor: &starr_adapter_whisparr::DESCRIPTOR,
        auth: starr_adapter_whisparr::AUTH,
        categories: &[Category::Adult],
    },
    Entry {
        descriptor: &starr_adapter_tmdb::DESCRIPTOR,
        auth: starr_adapter_tmdb::AUTH,
        categories: &[Category::Movies, Category::Series],
    },
    Entry {
        descriptor: &starr_adapter_musicbrainz::DESCRIPTOR,
        auth: starr_adapter_musicbrainz::AUTH,
        categories: &[Category::Music],
    },
    Entry {
        descriptor: &starr_adapter_deezer::DESCRIPTOR,
        auth: starr_adapter_deezer::AUTH,
        categories: &[Category::Music],
    },
    Entry {
        descriptor: &starr_adapter_stashdb::DESCRIPTOR,
        auth: starr_adapter_stashdb::AUTH,
        categories: &[Category::Adult],
    },
    Entry {
        descriptor: &starr_adapter_itunes::DESCRIPTOR,
        auth: starr_adapter_itunes::AUTH,
        categories: &[Category::Podcasts],
    },
    Entry {
        descriptor: &starr_adapter_jellyfin::DESCRIPTOR,
        auth: starr_adapter_jellyfin::AUTH,
        categories: MEDIA_SERVER_CATEGORIES,
    },
    Entry {
        descriptor: &starr_adapter_emby::DESCRIPTOR,
        auth: starr_adapter_emby::AUTH,
        categories: MEDIA_SERVER_CATEGORIES,
    },
    Entry {
        descriptor: &starr_adapter_navidrome::DESCRIPTOR,
        auth: starr_adapter_navidrome::AUTH,
        categories: &[Category::Music],
    },
    Entry {
        descriptor: &starr_adapter_audiobookshelf::DESCRIPTOR,
        auth: starr_adapter_audiobookshelf::AUTH,
        categories: &[Category::Podcasts, Category::Audiobooks],
    },
];

/// Every adapter type, in display order.
pub fn descriptors() -> impl Iterator<Item = &'static AdapterDescriptor> {
    REGISTRY.iter().map(|e| e.descriptor)
}

/// The descriptor of `type_id`, if this build knows it.
#[must_use]
pub fn descriptor(type_id: &str) -> Option<&'static AdapterDescriptor> {
    descriptors().find(|d| d.type_id == type_id)
}

/// How adapter type `type_id` authenticates.
pub(crate) fn auth(type_id: &str) -> Option<AuthScheme> {
    REGISTRY
        .iter()
        .find(|e| e.descriptor.type_id == type_id)
        .map(|e| e.auth)
}

/// Whether adapter type `type_id` takes a credential (an API key or token);
/// `MusicBrainz` takes none. Unknown types count as taking one.
#[must_use]
pub fn needs_credential(type_id: &str) -> bool {
    auth(type_id) != Some(AuthScheme::None)
}

/// Whether adapter type `type_id` takes an account's username and password
/// instead of an API key (Navidrome, [`AuthScheme::Session`]).
#[must_use]
pub fn takes_login(type_id: &str) -> bool {
    matches!(auth(type_id), Some(AuthScheme::Session(_)))
}

/// The credential value of a login ([`takes_login`]), as it is sealed and
/// stored.
#[must_use]
pub fn login_credential(username: &str, password: &SecretString) -> SecretString {
    starr_adapter_kit::LoginCredential::encode(username, password)
}

/// The base URL most operators enter for adapter type `type_id`: the
/// public service's own (TMDB, `MusicBrainz`); `None` for self-hosted
/// services.
#[must_use]
pub fn default_base_url(type_id: &str) -> Option<&'static str> {
    match type_id {
        "tmdb" => Some(starr_adapter_tmdb::API_BASE),
        "musicbrainz" => Some(starr_adapter_musicbrainz::API_BASE),
        "deezer" => Some(starr_adapter_deezer::API_BASE),
        "stashdb" => Some(starr_adapter_stashdb::API_BASE),
        "itunes" => Some(starr_adapter_itunes::API_BASE),
        _ => None,
    }
}

/// How the client of an instance of `type_id` at `base_url` is built in a
/// process that holds `percent` of the host's budget for it: `MusicBrainz`,
/// `StashDB`, Deezer and the iTunes directory split their per-host budget between
/// web and worker in split mode (`MusicBrainz` and `StashDB` read 503 as
/// "slow down"; a `MusicBrainz` mirror, any host but `musicbrainz.org` and
/// its subdomains, gets the higher mirror budget); `StashDB` and Whisparr
/// hold private content (no paths or service words in logs and errors);
/// every other adapter keeps its descriptor's budget whole.
pub(crate) fn client_options(
    descriptor: &AdapterDescriptor,
    base_url: &Url,
    percent: u32,
) -> ClientOptions {
    match descriptor.type_id {
        "musicbrainz" => starr_adapter_musicbrainz::service_options(base_url, percent),
        "stashdb" => starr_adapter_stashdb::client_options(percent),
        "deezer" => starr_adapter_deezer::client_options(percent),
        "itunes" => starr_adapter_itunes::client_options(percent),
        "whisparr" => starr_adapter_whisparr::client_options(),
        _ => ClientOptions::of(descriptor),
    }
}

/// The categories adapter type `type_id` can serve (empty if unknown).
#[must_use]
pub fn categories(type_id: &str) -> &'static [Category] {
    REGISTRY
        .iter()
        .find(|e| e.descriptor.type_id == type_id)
        .map_or(&[], |e| e.categories)
}

/// Whether adapter type `type_id` can serve `category` (a Sonarr is no
/// source for movies, whatever its capabilities).
#[must_use]
pub fn serves(type_id: &str, category: Category) -> bool {
    categories(type_id).contains(&category)
}

/// Whether a source of adapter type `type_id` takes a library and folder
/// in its settings (Audiobookshelf: where podcasts are subscribed).
#[must_use]
pub fn has_source_libraries(type_id: &str) -> bool {
    type_id == starr_adapter_audiobookshelf::DESCRIPTOR.type_id
}

/// What a category's source settings are picked from.
#[derive(Debug)]
pub(crate) struct SourceLists {
    pub(crate) quality_profiles: Listing<QualityProfile>,
    pub(crate) root_folders: Listing<RootFolder>,
    /// Empty for sources without metadata profiles.
    pub(crate) metadata_profiles: Listing<MetadataProfile>,
    /// Audiobookshelf's `podcast` libraries with their folders; empty for
    /// every other source.
    pub(crate) libraries: Listing<SourceLibrary>,
}

fn none<T>() -> Listing<T> {
    Listing {
        items: Vec::new(),
        complete: true,
    }
}

/// Quality profiles, root folders, metadata profiles and libraries of a
/// source; `None` if adapter type `type_id` is no source.
pub(crate) async fn source_lists(
    type_id: &str,
    client: ServiceClient,
) -> Option<Result<SourceLists, AdapterError>> {
    async fn read(source: impl Source) -> Result<SourceLists, AdapterError> {
        Ok(SourceLists {
            quality_profiles: source.quality_profiles().await?,
            root_folders: source.root_folders().await?,
            metadata_profiles: source.metadata_profiles().await?,
            libraries: none(),
        })
    }
    match type_id {
        "radarr" => Some(read(starr_adapter_radarr::Radarr::new(client)).await),
        "sonarr" => Some(read(starr_adapter_sonarr::Sonarr::new(client)).await),
        "lidarr" => Some(read(starr_adapter_lidarr::Lidarr::new(client)).await),
        "whisparr" => Some(read(starr_adapter_whisparr::Whisparr::new(client)).await),
        "audiobookshelf" => Some(
            starr_adapter_audiobookshelf::Audiobookshelf::new(client)
                .podcast_libraries()
                .await
                .map(|libraries| SourceLists {
                    quality_profiles: none(),
                    root_folders: none(),
                    metadata_profiles: none(),
                    libraries,
                }),
        ),
        _ => None,
    }
}

/// Whether sources of adapter type `type_id` look for new albums of artists
/// by themselves and say of which (Lidarr).
#[must_use]
pub fn watches_artists(type_id: &str) -> bool {
    type_id == starr_adapter_lidarr::DESCRIPTOR.type_id
}

/// The artists a source looks for new albums of; `None` if adapter type
/// `type_id` does no such thing ([`watches_artists`]).
pub(crate) async fn watched_artists(
    type_id: &str,
    client: ServiceClient,
) -> Option<Result<Vec<WatchedArtist>, AdapterError>> {
    if !watches_artists(type_id) {
        return None;
    }
    Some(
        starr_adapter_lidarr::Lidarr::new(client)
            .watched_artists()
            .await,
    )
}

/// A source adapter of one of the known types. [`Source`] is not object
/// safe (its methods return `impl Future`), so the worker dispatches here.
pub(crate) enum AnySource {
    Radarr(starr_adapter_radarr::Radarr),
    Sonarr(starr_adapter_sonarr::Sonarr),
    Lidarr(starr_adapter_lidarr::Lidarr),
    Whisparr(starr_adapter_whisparr::Whisparr),
    Audiobookshelf(starr_adapter_audiobookshelf::PodcastSource),
    /// Built in: no client, no service behind it.
    Wishlist(Wishlist),
}

impl AnySource {
    /// Audiobookshelf as the podcast source in library `library_id`,
    /// finding a podcast by `feed_hash` too.
    pub(crate) fn podcasts(
        client: ServiceClient,
        library_id: String,
        feed_hash: Option<String>,
    ) -> Self {
        Self::Audiobookshelf(
            starr_adapter_audiobookshelf::Audiobookshelf::new(client)
                .podcast_source(library_id, feed_hash),
        )
    }

    /// The source adapter of type `type_id`; `None` if it is no source.
    pub(crate) fn new(type_id: &str, client: ServiceClient) -> Option<Self> {
        match type_id {
            "radarr" => Some(Self::Radarr(starr_adapter_radarr::Radarr::new(client))),
            "sonarr" => Some(Self::Sonarr(starr_adapter_sonarr::Sonarr::new(client))),
            "lidarr" => Some(Self::Lidarr(starr_adapter_lidarr::Lidarr::new(client))),
            "whisparr" => Some(Self::Whisparr(starr_adapter_whisparr::Whisparr::new(
                client,
            ))),
            _ => None,
        }
    }

    pub(crate) async fn lookup(&self, key: NaturalKey) -> Result<Lookup, AdapterError> {
        match self {
            Self::Radarr(s) => s.lookup(key).await,
            Self::Sonarr(s) => s.lookup(key).await,
            Self::Lidarr(s) => s.lookup(key).await,
            Self::Whisparr(s) => s.lookup(key).await,
            Self::Audiobookshelf(s) => s.lookup(key).await,
            Self::Wishlist(s) => s.lookup(key).await,
        }
    }

    pub(crate) async fn add(&self, request: &AddRequest) -> Result<AddOutcome, AdapterError> {
        match self {
            Self::Radarr(s) => s.add(request).await,
            Self::Sonarr(s) => s.add(request).await,
            Self::Lidarr(s) => s.add(request).await,
            Self::Whisparr(s) => s.add(request).await,
            Self::Audiobookshelf(s) => s.add(request).await,
            Self::Wishlist(s) => s.add(request).await,
        }
    }

    pub(crate) async fn extend_monitoring(
        &self,
        key: NaturalKey,
        scope: &MonitorScope,
        search: bool,
    ) -> Result<WriteReport, AdapterError> {
        match self {
            Self::Radarr(s) => s.extend_monitoring(key, scope, search).await,
            Self::Sonarr(s) => s.extend_monitoring(key, scope, search).await,
            Self::Lidarr(s) => s.extend_monitoring(key, scope, search).await,
            Self::Whisparr(s) => s.extend_monitoring(key, scope, search).await,
            Self::Audiobookshelf(s) => s.extend_monitoring(key, scope, search).await,
            Self::Wishlist(s) => s.extend_monitoring(key, scope, search).await,
        }
    }

    pub(crate) async fn stop_monitoring(
        &self,
        key: NaturalKey,
        scope: &MonitorScope,
    ) -> Result<WriteReport, AdapterError> {
        match self {
            Self::Radarr(s) => s.stop_monitoring(key, scope).await,
            Self::Sonarr(s) => s.stop_monitoring(key, scope).await,
            Self::Lidarr(s) => s.stop_monitoring(key, scope).await,
            Self::Whisparr(s) => s.stop_monitoring(key, scope).await,
            Self::Audiobookshelf(s) => s.stop_monitoring(key, scope).await,
            Self::Wishlist(s) => s.stop_monitoring(key, scope).await,
        }
    }

    /// Have the source search one album of `artist` again, if it still
    /// monitors it ([`starr_adapter_lidarr::Lidarr::search_again`]);
    /// `false` if nothing was sent, as by every source but Lidarr.
    pub(crate) async fn search_album_again(
        &self,
        artist: Uuid,
        release_group: Uuid,
    ) -> Result<bool, AdapterError> {
        match self {
            Self::Lidarr(s) => s.search_again(artist, release_group).await,
            Self::Radarr(_)
            | Self::Sonarr(_)
            | Self::Whisparr(_)
            | Self::Audiobookshelf(_)
            | Self::Wishlist(_) => Ok(false),
        }
    }

    pub(crate) async fn progress(&self, key: NaturalKey) -> Result<Progress, AdapterError> {
        match self {
            Self::Radarr(s) => s.progress(key).await,
            Self::Sonarr(s) => s.progress(key).await,
            Self::Lidarr(s) => s.progress(key).await,
            Self::Whisparr(s) => s.progress(key).await,
            Self::Audiobookshelf(s) => s.progress(key).await,
            Self::Wishlist(s) => s.progress(key).await,
        }
    }
}

/// Run the probe of adapter type `type_id` over `client`. Audiobookshelf
/// tells a key that works but is not good enough apart (own codes).
pub(crate) async fn probe(type_id: &str, client: ServiceClient) -> Result<ProbeReport, Failure> {
    if type_id == starr_adapter_audiobookshelf::DESCRIPTOR.type_id {
        return Ok(starr_adapter_audiobookshelf::Audiobookshelf::new(client)
            .check()
            .await?);
    }
    Ok(adapter_probe(type_id, client).await?)
}

async fn adapter_probe(type_id: &str, client: ServiceClient) -> Result<ProbeReport, AdapterError> {
    match type_id {
        "radarr" => starr_adapter_radarr::Radarr::new(client).probe().await,
        "sonarr" => starr_adapter_sonarr::Sonarr::new(client).probe().await,
        "lidarr" => starr_adapter_lidarr::Lidarr::new(client).probe().await,
        "whisparr" => starr_adapter_whisparr::Whisparr::new(client).probe().await,
        "tmdb" => starr_adapter_tmdb::Tmdb::new(client).probe().await,
        "musicbrainz" => {
            starr_adapter_musicbrainz::MusicBrainz::new(client)
                .probe()
                .await
        }
        "stashdb" => starr_adapter_stashdb::StashDb::new(client).probe().await,
        "itunes" => starr_adapter_itunes::ITunes::new(client).probe().await,
        "deezer" => starr_adapter_deezer::Deezer::new(client).probe().await,
        "jellyfin" => starr_adapter_jellyfin::Jellyfin::new(client).probe().await,
        "emby" => starr_adapter_emby::Emby::new(client).probe().await,
        "navidrome" => {
            starr_adapter_navidrome::Navidrome::new(client)
                .probe()
                .await
        }
        other => Err(AdapterError::Unknown(format!(
            "adapter type {other:?} has no probe"
        ))),
    }
}

/// Whether sources of adapter type `type_id` have metadata profiles to pick
/// per category (Lidarr).
#[must_use]
pub fn has_metadata_profiles(type_id: &str) -> bool {
    type_id == starr_adapter_lidarr::DESCRIPTOR.type_id
}

/// Admin notices for an instance of adapter type `type_id` at `version`
/// (the version of its last check): codes the admin UI explains, e.g. an
/// update that fixes access control. Empty for most.
#[must_use]
pub fn notices(type_id: &str, version: &str) -> &'static [&'static str] {
    match (type_id, version.parse()) {
        ("audiobookshelf", Ok(version)) => starr_adapter_audiobookshelf::notices(version),
        _ => &[],
    }
}

/// Whether adapter type `type_id` implements [`Library`] (consume read).
#[must_use]
pub fn has_library(type_id: &str) -> bool {
    matches!(
        type_id,
        "jellyfin" | "emby" | "navidrome" | "audiobookshelf"
    )
}

/// Whether adapter type `type_id` implements [`Accounts`] (`accounts.scan`
/// reads, `accounts.reconcile` writes).
#[must_use]
pub fn has_accounts(type_id: &str) -> bool {
    matches!(
        type_id,
        "jellyfin" | "emby" | "navidrome" | "audiobookshelf"
    )
}

/// The static account rules of adapter type `type_id`; `None` if it has no
/// accounts (shown to members before a password switch).
#[must_use]
pub fn account_rules(type_id: &str) -> Option<&'static starr_core::accounts::AccountRules> {
    match type_id {
        "jellyfin" => Some(&starr_adapter_jellyfin::ACCOUNT_RULES),
        "emby" => Some(&starr_adapter_emby::ACCOUNT_RULES),
        "navidrome" => Some(&starr_adapter_navidrome::ACCOUNT_RULES),
        "audiobookshelf" => Some(&starr_adapter_audiobookshelf::ACCOUNT_RULES),
        _ => None,
    }
}

/// An [`Accounts`] adapter of one of the known types ([`Accounts`] is not
/// object safe, so the worker dispatches here). Only the writes a live run
/// or a password handoff executes are exposed (deletes only with a
/// `DeletePlan`).
pub(crate) enum AnyAccounts {
    Jellyfin(starr_adapter_jellyfin::Jellyfin),
    Emby(starr_adapter_emby::Emby),
    Navidrome(starr_adapter_navidrome::Navidrome),
    Audiobookshelf(starr_adapter_audiobookshelf::Audiobookshelf),
}

impl AnyAccounts {
    /// The accounts adapter of type `type_id`; `None` if it has none.
    pub(crate) fn new(type_id: &str, client: ServiceClient) -> Option<Self> {
        match type_id {
            "jellyfin" => Some(Self::Jellyfin(starr_adapter_jellyfin::Jellyfin::new(
                client,
            ))),
            "emby" => Some(Self::Emby(starr_adapter_emby::Emby::new(client))),
            "navidrome" => Some(Self::Navidrome(starr_adapter_navidrome::Navidrome::new(
                client,
            ))),
            "audiobookshelf" => Some(Self::Audiobookshelf(
                starr_adapter_audiobookshelf::Audiobookshelf::new(client),
            )),
            _ => None,
        }
    }

    /// Whether Starr may write here at all, checked right before a run's
    /// writes: the service answers, accepts the credential and is not older
    /// than the adapter's minimum version. Audiobookshelf also: the key's
    /// user must be an admin (or root) with access to every library, every
    /// tag and explicit content, else listings are silently short; the
    /// failure names what is missing.
    pub(crate) async fn ready(&self) -> Result<(), Failure> {
        match self {
            Self::Jellyfin(a) => a.probe().await?,
            Self::Emby(a) => a.probe().await?,
            Self::Navidrome(a) => a.probe().await?,
            Self::Audiobookshelf(a) => a.check().await?,
        };
        Ok(())
    }

    /// The adapter's static account rules.
    pub(crate) fn rules(&self) -> &'static starr_core::accounts::AccountRules {
        match self {
            Self::Jellyfin(a) => a.account_rules(),
            Self::Emby(a) => a.account_rules(),
            Self::Navidrome(a) => a.account_rules(),
            Self::Audiobookshelf(a) => a.account_rules(),
        }
    }

    pub(crate) async fn set_enabled(
        &self,
        remote_id: &str,
        enabled: bool,
    ) -> Result<RemoteAccount, AdapterError> {
        match self {
            Self::Jellyfin(a) => a.set_enabled(remote_id, enabled).await,
            Self::Emby(a) => a.set_enabled(remote_id, enabled).await,
            Self::Navidrome(a) => a.set_enabled(remote_id, enabled).await,
            Self::Audiobookshelf(a) => a.set_enabled(remote_id, enabled).await,
        }
    }

    pub(crate) async fn set_libraries(
        &self,
        remote_id: &str,
        libraries: &NonEmpty<String>,
    ) -> Result<RemoteAccount, AdapterError> {
        match self {
            Self::Jellyfin(a) => a.set_libraries(remote_id, libraries).await,
            Self::Emby(a) => a.set_libraries(remote_id, libraries).await,
            Self::Navidrome(a) => a.set_libraries(remote_id, libraries).await,
            Self::Audiobookshelf(a) => a.set_libraries(remote_id, libraries).await,
        }
    }

    pub(crate) async fn account(&self, remote_id: &str) -> Result<RemoteAccount, AdapterError> {
        match self {
            Self::Jellyfin(a) => a.account(remote_id).await,
            Self::Emby(a) => a.account(remote_id).await,
            Self::Navidrome(a) => a.account(remote_id).await,
            Self::Audiobookshelf(a) => a.account(remote_id).await,
        }
    }

    /// Only from a password handoff (`accounts.password`).
    pub(crate) async fn set_password(
        &self,
        remote_id: &str,
        password: &SecretString,
    ) -> Result<(), AdapterError> {
        match self {
            Self::Jellyfin(a) => a.set_password(remote_id, password).await,
            Self::Emby(a) => a.set_password(remote_id, password).await,
            Self::Navidrome(a) => a.set_password(remote_id, password).await,
            Self::Audiobookshelf(a) => a.set_password(remote_id, password).await,
        }
    }

    /// Only with the planner's [`DeletePlan`] of a due deletion.
    pub(crate) async fn delete_account(
        &self,
        remote_id: &str,
        plan: &DeletePlan,
    ) -> Result<(), AdapterError> {
        match self {
            Self::Jellyfin(a) => a.delete_account(remote_id, plan).await,
            Self::Emby(a) => a.delete_account(remote_id, plan).await,
            Self::Navidrome(a) => a.delete_account(remote_id, plan).await,
            Self::Audiobookshelf(a) => a.delete_account(remote_id, plan).await,
        }
    }

    /// Only from a password handoff (`accounts.password`).
    pub(crate) async fn create_account(
        &self,
        new: &NewAccount<'_>,
    ) -> Result<CreateOutcome, AdapterError> {
        match self {
            Self::Jellyfin(a) => a.create_account(new).await,
            Self::Emby(a) => a.create_account(new).await,
            Self::Navidrome(a) => a.create_account(new).await,
            Self::Audiobookshelf(a) => a.create_account(new).await,
        }
    }
}

/// Since which version adapter type `type_id` implements [`PlayHistory`];
/// `None` if it does not.
#[must_use]
pub fn play_history_since(type_id: &str) -> Option<Version> {
    match type_id {
        "navidrome" => Some(starr_adapter_navidrome::PLAY_HISTORY_MIN_VERSION),
        _ => None,
    }
}

/// The play history of a service of type `type_id` at `base_url`; `None` if
/// it has none. The client is this reading's own: a member's session never
/// mixes with Starr's, and what it answers stays out of logs and errors.
pub(crate) fn play_history(
    type_id: &str,
    base_url: Url,
) -> Option<Result<impl PlayHistory + use<>, AdapterError>> {
    let descriptor = match type_id {
        "navidrome" => &starr_adapter_navidrome::DESCRIPTOR,
        _ => return None,
    };
    let options = ClientOptions {
        private_content: true,
        ..client_options(descriptor, &base_url, crate::services::FULL_SHARE)
    };
    let endpoint = Endpoint {
        base_url,
        auth: starr_adapter_navidrome::AUTH,
        // The member's login is not kept by the client.
        credential: LoginCredential::encode("", &SecretString::from(String::new())),
    };
    let client = ServiceClient::with_options(descriptor, endpoint, options);
    Some(client.map(starr_adapter_navidrome::NavidromePlays::new))
}

/// Whether adapter type `type_id` implements [`TrackInventory`].
#[must_use]
pub(crate) fn has_tracks(type_id: &str) -> bool {
    matches!(type_id, "navidrome")
}

/// The tracks of a service of type `type_id`; `None` if it lists none.
pub(crate) fn track_inventory(
    type_id: &str,
    client: ServiceClient,
) -> Option<impl TrackInventory + use<>> {
    has_tracks(type_id).then(|| starr_adapter_navidrome::Navidrome::new(client))
}

/// Whether adapter type `type_id` implements [`Scan`].
#[must_use]
pub fn has_scans(type_id: &str) -> bool {
    matches!(type_id, "jellyfin" | "emby" | "navidrome")
}

/// A [`Scan`] adapter of one of the known types.
pub(crate) enum AnyScan {
    Jellyfin(starr_adapter_jellyfin::Jellyfin),
    Emby(starr_adapter_emby::Emby),
    Navidrome(starr_adapter_navidrome::Navidrome),
}

macro_rules! on_scan {
    ($any:expr, $adapter:ident => $what:expr) => {
        match $any {
            AnyScan::Jellyfin($adapter) => $what,
            AnyScan::Emby($adapter) => $what,
            AnyScan::Navidrome($adapter) => $what,
        }
    };
}

impl AnyScan {
    /// The adapter of type `type_id`; `None` if it scans nothing on demand.
    pub(crate) fn new(type_id: &str, client: ServiceClient) -> Option<Self> {
        match type_id {
            "jellyfin" => Some(Self::Jellyfin(starr_adapter_jellyfin::Jellyfin::new(
                client,
            ))),
            "emby" => Some(Self::Emby(starr_adapter_emby::Emby::new(client))),
            "navidrome" => Some(Self::Navidrome(starr_adapter_navidrome::Navidrome::new(
                client,
            ))),
            _ => None,
        }
    }

    /// The IDs of the libraries with music.
    pub(crate) async fn music_libraries(&self) -> Result<Vec<String>, AdapterError> {
        let found = on_scan!(self, a => a.libraries().await)?;
        let music = found.items.into_iter();
        Ok(music
            .filter(|l| l.content == LibraryContent::Music)
            .map(|l| l.id)
            .collect())
    }

    /// How its scans are going, on a version Starr may start some on.
    pub(crate) async fn ready(&self, libraries: &[String]) -> Result<ScanState, AdapterError> {
        on_scan!(self, a => a.probe().await)?;
        self.state(libraries).await
    }

    pub(crate) async fn state(&self, libraries: &[String]) -> Result<ScanState, AdapterError> {
        on_scan!(self, a => a.scan_state(libraries).await)
    }

    pub(crate) async fn start(&self, libraries: &[String]) -> Result<(), AdapterError> {
        on_scan!(self, a => a.start_scan(libraries).await)
    }
}

/// Whether adapter type `type_id` implements [`Playlists`].
#[must_use]
pub fn has_playlists(type_id: &str) -> bool {
    matches!(type_id, "navidrome")
}

/// The playlists of a service of type `type_id`; `None` if Starr can write
/// none there.
#[must_use]
pub fn playlists(type_id: &str, client: ServiceClient) -> Option<impl Playlists + use<>> {
    has_playlists(type_id).then(|| starr_adapter_navidrome::Navidrome::new(client))
}

/// Whether adapter type `type_id` implements [`AudioSource`].
#[must_use]
pub fn has_audio(type_id: &str) -> bool {
    matches!(type_id, "navidrome")
}

/// The files of a service of type `type_id`; `None` if it hands out none.
#[must_use]
pub fn audio_source(type_id: &str, client: ServiceClient) -> Option<impl AudioSource + use<>> {
    has_audio(type_id).then(|| starr_adapter_navidrome::Navidrome::new(client))
}

/// The "open in" URL of an item in a service of type `type_id`; `None` for
/// types without [`Library`]. Pure: the web process calls it with stored
/// inventory data (public URL, server ID, remote ID).
#[must_use]
pub fn item_url(type_id: &str, link: &ItemLink<'_>) -> Option<String> {
    match type_id {
        "jellyfin" => Some(starr_adapter_jellyfin::Jellyfin::item_url(link)),
        "emby" => Some(starr_adapter_emby::Emby::item_url(link)),
        "navidrome" => Some(starr_adapter_navidrome::Navidrome::item_url(link)),
        "audiobookshelf" => Some(starr_adapter_audiobookshelf::Audiobookshelf::item_url(link)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_ids_are_unique_and_have_auth() {
        let ids: Vec<_> = descriptors().map(|d| d.type_id).collect();
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(ids.len(), unique.len(), "{ids:?}");
        assert_ne!(ids, Vec::<&str>::new());
        for id in ids {
            assert!(auth(id).is_some(), "{id}");
            assert_eq!(descriptor(id).map(|d| d.type_id), Some(id));
        }
        assert!(serves("lidarr", Category::Music));
        assert!(!serves("lidarr", Category::Series));
        assert!(serves("radarr", Category::Movies));
        assert!(!serves("radarr", Category::Series));
        assert!(serves("sonarr", Category::Series));
        assert!(serves("tmdb", Category::Series));
        assert!(!serves("tmdb", Category::Music));
        assert!(serves("musicbrainz", Category::Music));
        assert!(!serves("musicbrainz", Category::Movies));
        assert!(!needs_credential("musicbrainz"));
        assert!(needs_credential("tmdb"));
        assert!(needs_credential("lidarr"));
        assert!(serves("navidrome", Category::Music));
        assert!(!serves("navidrome", Category::Movies));
        assert!(needs_credential("navidrome") && takes_login("navidrome"));
        assert!(!takes_login("jellyfin") && !takes_login("musicbrainz"));
        assert_eq!(
            default_base_url("musicbrainz"),
            Some("https://musicbrainz.org")
        );
        assert_eq!(default_base_url("radarr"), None);
    }

    #[test]
    fn itunes_is_a_public_podcast_catalog_with_a_split_budget() {
        assert!(serves("itunes", Category::Podcasts));
        for other in [
            Category::Movies,
            Category::Series,
            Category::Music,
            Category::Adult,
            Category::Audiobooks,
        ] {
            assert!(!serves("itunes", other), "{other:?}");
        }
        assert!(!needs_credential("itunes") && !takes_login("itunes"));
        assert_eq!(default_base_url("itunes"), Some("https://itunes.apple.com"));
        let itunes = descriptor("itunes").unwrap();
        let base = Url::parse("https://itunes.apple.com").unwrap();
        assert_eq!(
            client_options(itunes, &base, 30),
            starr_adapter_itunes::client_options(30)
        );
    }

    #[test]
    fn deezer_is_a_keyless_music_catalog_with_a_split_budget() {
        assert_eq!(categories("deezer"), [Category::Music]);
        assert!(!needs_credential("deezer") && !takes_login("deezer"));
        assert_eq!(default_base_url("deezer"), Some("https://api.deezer.com"));
        let deezer = descriptor("deezer").unwrap();
        assert_eq!(
            deezer.secret_class,
            starr_core::adapters::SecretClass::CatalogReadToken
        );
        assert_eq!(deezer.lists.len(), 0);
        let base = Url::parse("https://api.deezer.com").unwrap();
        for percent in [30, 70, 100] {
            assert_eq!(
                client_options(deezer, &base, percent),
                starr_adapter_deezer::client_options(percent)
            );
        }
    }

    #[test]
    fn only_musicbrainz_splits_its_budget_and_throttles_on_503() {
        let public = Url::parse("https://musicbrainz.org").unwrap();
        let mb = client_options(&starr_adapter_musicbrainz::DESCRIPTOR, &public, 70);
        assert!(mb.unavailable_is_throttle);
        assert!(mb.rate_limit.per > std::time::Duration::from_secs(1));
        let tmdb_base = Url::parse("https://api.themoviedb.org").unwrap();
        let tmdb = client_options(&starr_adapter_tmdb::DESCRIPTOR, &tmdb_base, 70);
        assert_eq!(tmdb, ClientOptions::of(&starr_adapter_tmdb::DESCRIPTOR));
    }

    #[test]
    fn a_musicbrainz_mirror_gets_the_mirror_budget_in_both_process_modes() {
        // The host rule and the budgets are tested in the adapter; here only
        // that the worker builds the MusicBrainz client by its URL.
        for base in ["http://musicbrainz:5000", "https://musicbrainz.org"] {
            let base = Url::parse(base).unwrap();
            for percent in [100, 70, 30] {
                assert_eq!(
                    client_options(&starr_adapter_musicbrainz::DESCRIPTOR, &base, percent),
                    starr_adapter_musicbrainz::service_options(&base, percent)
                );
            }
        }
    }

    #[test]
    fn whisparr_serves_adult_only_and_its_client_keeps_private_content_out_of_logs() {
        assert!(serves("whisparr", Category::Adult));
        for other in [Category::Movies, Category::Series, Category::Music] {
            assert!(!serves("whisparr", other), "{other:?}");
        }
        assert!(needs_credential("whisparr") && !takes_login("whisparr"));
        assert!(!has_metadata_profiles("whisparr"));
        let whisparr = descriptor("whisparr").unwrap();
        let base = Url::parse("http://whisparr:6969").unwrap();
        // Every process builds it the same way, whatever its share.
        for percent in [30, 70, 100] {
            assert!(client_options(whisparr, &base, percent).private_content);
        }
        // No other source is private.
        for other in ["radarr", "sonarr", "lidarr"] {
            assert!(!client_options(descriptor(other).unwrap(), &base, 100).private_content);
        }
    }

    #[test]
    fn library_adapters_declare_libraries_and_build_links() {
        use starr_core::adapters::Capability;
        for d in descriptors() {
            assert_eq!(
                has_library(d.type_id),
                d.capabilities.contains(&Capability::Libraries),
                "{}",
                d.type_id
            );
            assert_eq!(
                has_accounts(d.type_id),
                d.capabilities.contains(&Capability::Accounts),
                "{}",
                d.type_id
            );
            assert_eq!(
                play_history_since(d.type_id).is_some(),
                d.capabilities.contains(&Capability::PlayHistory),
                "{}",
                d.type_id
            );
            assert_eq!(
                has_tracks(d.type_id),
                d.capabilities.contains(&Capability::Tracks),
                "{}",
                d.type_id
            );
            assert_eq!(
                has_playlists(d.type_id),
                d.capabilities.contains(&Capability::Playlists),
                "{}",
                d.type_id
            );
            assert_eq!(
                has_audio(d.type_id),
                d.capabilities.contains(&Capability::Audio),
                "{}",
                d.type_id
            );
            let url = Url::parse("http://service.invalid").unwrap();
            assert_eq!(
                play_history(d.type_id, url).is_some(),
                play_history_since(d.type_id).is_some(),
                "{}",
                d.type_id
            );
        }
        let link = ItemLink {
            public_url: "https://watch.example.com",
            server_id: Some("s"),
            remote_id: "1",
        };
        assert!(item_url("jellyfin", &link).is_some_and(|u| u.contains("/web/#/details?id=1")));
        assert!(item_url("emby", &link).is_some_and(|u| u.contains("#!/item?id=1")));
        assert_eq!(
            item_url("navidrome", &link).as_deref(),
            Some("https://watch.example.com/app/#/album/1/show")
        );
        assert_eq!(
            item_url("audiobookshelf", &link).as_deref(),
            Some("https://watch.example.com/item/1")
        );
        assert_eq!(item_url("radarr", &link), None);
    }

    #[test]
    fn audiobookshelf_serves_podcasts_and_audiobooks_only() {
        assert_eq!(
            categories("audiobookshelf"),
            [Category::Podcasts, Category::Audiobooks]
        );
        for other in [
            Category::Movies,
            Category::Series,
            Category::Music,
            Category::Adult,
        ] {
            assert!(!serves("audiobookshelf", other), "{other:?}");
        }
        // Nothing else serves them, but the podcast directory (a catalog).
        for d in descriptors().filter(|d| !matches!(d.type_id, "audiobookshelf" | "itunes")) {
            for category in [Category::Podcasts, Category::Audiobooks] {
                assert!(!serves(d.type_id, category), "{} {category:?}", d.type_id);
            }
        }
        assert!(needs_credential("audiobookshelf") && !takes_login("audiobookshelf"));
        assert!(has_library("audiobookshelf"));
        assert!(has_accounts("audiobookshelf"));
        assert!(account_rules("audiobookshelf").is_some_and(|r| !r.password_change_signs_out));
        assert_eq!(default_base_url("audiobookshelf"), None);
    }

    #[test]
    fn audiobookshelf_has_a_write_adapter() {
        let client = ServiceClient::new(
            &starr_adapter_audiobookshelf::DESCRIPTOR,
            starr_adapter_kit::Endpoint {
                base_url: Url::parse("http://abs.invalid").unwrap(),
                auth: starr_adapter_audiobookshelf::AUTH,
                credential: SecretString::from("k".to_owned()),
            },
        )
        .unwrap();
        let abs = AnyAccounts::new("audiobookshelf", client).unwrap();
        assert_eq!(abs.rules(), &starr_adapter_audiobookshelf::ACCOUNT_RULES);
    }

    #[test]
    fn audiobookshelf_before_the_access_fixes_gets_a_notice() {
        assert_eq!(
            notices("audiobookshelf", "2.37.2.0"),
            ["audiobookshelf_access_fixes"]
        );
        assert_eq!(notices("audiobookshelf", "2.38.0.0"), [] as [&str; 0]);
        assert_eq!(notices("audiobookshelf", "garbage"), [] as [&str; 0]);
        assert_eq!(notices("jellyfin", "10.0.0.0"), [] as [&str; 0]);
    }
}
